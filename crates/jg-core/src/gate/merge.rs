//! Commit a task that resolves a git merge (`MERGE_HEAD` exists).
//!
//! `git commit -- <paths>` is refused during a merge ("cannot do a partial
//! commit during a merge"), so a merge task commits the index as it is, with
//! the merge parents git recorded. Before that, every staged path must be the
//! task's (inside its leases, project memory, or a `Cargo.lock` of a touched
//! `Cargo.toml`) or come from the merge itself: its index content equals the
//! other side's (`MERGE_HEAD`) or git's own clean merge result. Anything else
//! staged is somebody else's change and refuses the commit. The task's own
//! paths are staged; nothing else is, and unstaged changes stay unstaged. A
//! failed merge commit never unstages anything: the staged resolution stays.

use super::{cargo_locks, commit_lock, git, git_ok, git_retry, has_config, INDEX_LOCK_WAIT};
use jg_proto::{Error, Result};
use std::collections::HashMap;
use std::path::Path;

/// Is a merge in progress in `root` (`MERGE_HEAD` exists)?
pub fn merge_in_progress(root: &Path) -> bool {
    git(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Commit the in-progress merge with `message`: stage the task's own
/// `paths` (those `allowed` accepts), check that every other staged change
/// comes from the merge, then `git commit` without a pathspec. Returns the
/// short sha of the merge commit.
pub fn commit_merge(
    root: &Path,
    paths: &[String],
    allowed: &dyn Fn(&str) -> bool,
    message: &str,
) -> Result<Option<String>> {
    let _lock = commit_lock(root)?;
    let wait = INDEX_LOCK_WAIT;
    let locks = cargo_locks(root, paths);
    let own = |p: &str| allowed(p) || locks.iter().any(|l| l == p);
    // Still-conflicted paths are reported below, once the task's own are staged.
    let conflicted = unmerged(root)?;
    let skip = |p: &str| own(p) || conflicted.iter().any(|c| c == p);
    let foreign = foreign_staged(root, &skip)?;
    if !foreign.is_empty() {
        return Err(Error::Other(format!(
            "a merge is in progress and the index has staged changes outside this task's \
             leases that are not part of the merge: {}. Unstage them (or lease them) and \
             run `task done` again; nothing was committed",
            foreign.join(", ")
        )));
    }
    // Stage the task's own changes (resolved files included). Paths gone from
    // both worktree and index need nothing: the index already lacks them.
    let add: Vec<&str> = paths
        .iter()
        .chain(&locks)
        .map(String::as_str)
        .filter(|p| own(p) && root.join(p).symlink_metadata().is_ok())
        .collect();
    if !add.is_empty() {
        let mut args = vec!["add", "-A", "--"];
        args.extend(&add);
        git_retry(root, &args, wait)?;
    }
    let unmerged = unmerged(root)?;
    if !unmerged.is_empty() {
        return Err(Error::Other(format!(
            "a merge is in progress and these paths are still unmerged: {}. Resolve them \
             and `git add` them, then run `task done` again; nothing was committed",
            unmerged.join(", ")
        )));
    }
    let mut commit: Vec<&str> = Vec::new();
    if !has_config(root, "user.name") || !has_config(root, "user.email") {
        commit.extend([
            "-c",
            "user.name=jonggrang",
            "-c",
            "user.email=jonggrang@localhost",
        ]);
    }
    commit.extend(["commit", "-q", "-m", message]);
    git_retry(root, &commit, wait)?;
    let o = git_ok(root, &["rev-parse", "--short", "HEAD"])?;
    Ok(Some(String::from_utf8_lossy(&o.stdout).trim().to_string()))
}

/// Staged paths (index differs from HEAD) that are neither `own` nor taken
/// from the merge: their index blob matches no `MERGE_HEAD` and not git's
/// clean merge of HEAD with the (single) `MERGE_HEAD`.
fn foreign_staged(root: &Path, own: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
    let staged = list(
        root,
        &[
            "diff",
            "--cached",
            "--relative",
            "--name-only",
            "-z",
            "--no-renames",
            "HEAD",
        ],
    )?;
    let staged: Vec<String> = staged.into_iter().filter(|p| !own(p)).collect();
    if staged.is_empty() {
        return Ok(staged);
    }
    let index = index_blobs(root)?;
    let mut refs: Vec<HashMap<String, String>> = Vec::new();
    let heads = merge_heads(root);
    for h in &heads {
        refs.push(tree_blobs(root, h)?);
    }
    if let [h] = heads.as_slice() {
        // Exit 1 means conflicts, but the tree id is still the first line.
        if let Ok(o) = git(root, &["merge-tree", "--write-tree", "HEAD", h]) {
            let out = String::from_utf8_lossy(&o.stdout);
            if let Some(tree) = out.lines().next().filter(|t| !t.is_empty()) {
                if let Ok(m) = tree_blobs(root, tree) {
                    refs.push(m);
                }
            }
        }
    }
    Ok(staged
        .into_iter()
        .filter(|p| {
            let mine = index.get(p);
            !refs.iter().any(|r| r.get(p) == mine)
        })
        .collect())
}

/// Paths with unmerged (conflict stage) index entries.
fn unmerged(root: &Path) -> Result<Vec<String>> {
    list(
        root,
        &["diff", "--relative", "--name-only", "-z", "--diff-filter=U"],
    )
}

/// Commit ids in `MERGE_HEAD` (one per merged branch).
fn merge_heads(root: &Path) -> Vec<String> {
    let Ok(o) = git(root, &["rev-parse", "--git-path", "MERGE_HEAD"]) else {
        return Vec::new();
    };
    let rel = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let path = root.join(rel);
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// NUL-separated output of `git <args>` as paths.
fn list(root: &Path, args: &[&str]) -> Result<Vec<String>> {
    let o = git_ok(root, args)?;
    Ok(o.stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect())
}

/// Path → blob id of the stage-0 index entries (cwd-relative).
fn index_blobs(root: &Path) -> Result<HashMap<String, String>> {
    let o = git_ok(root, &["ls-files", "-s", "-z"])?;
    let mut out = HashMap::new();
    for rec in o.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let rec = String::from_utf8_lossy(rec);
        let Some((meta, path)) = rec.split_once('\t') else {
            continue;
        };
        let f: Vec<&str> = meta.split(' ').collect();
        if let [_, oid, "0"] = f.as_slice() {
            out.insert(path.to_string(), (*oid).to_string());
        }
    }
    Ok(out)
}

/// Path → blob id of every file in `tree` (cwd-relative, like the index).
fn tree_blobs(root: &Path, tree: &str) -> Result<HashMap<String, String>> {
    let o = git_ok(root, &["ls-tree", "-r", "-z", tree])?;
    let mut out = HashMap::new();
    for rec in o.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let rec = String::from_utf8_lossy(rec);
        let Some((meta, path)) = rec.split_once('\t') else {
            continue;
        };
        if let Some(oid) = meta.split(' ').nth(2) {
            out.insert(path.to_string(), oid.to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
