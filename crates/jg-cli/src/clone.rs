//! `jonggrang branch` (old name `clone`): an isolated team on its own branch worktree.
//!
//! `clone [branch]` takes a git branch name as the user wrote it
//! (`feat/login-page`, `fix/x`, `login`): that is the worktree's branch,
//! verbatim. It must pass `git check-ref-format --branch` and must not be
//! checked out in another worktree. An existing branch (local, or on origin
//! after the fetch) is checked out; a new one starts from `--base`, else
//! `branch: {base: …}` in jonggrang.yaml, else the latest main branch
//! (origin's HEAD branch after the fetch; without a remote, local `main` /
//! `master`). Without a branch a short name is generated.
//!
//! Only the derived names use the branch's slug ([`slug`]: `feat/login-page`
//! → `feat-login-page`, with a `-2`, `-3` … suffix on a collision): the
//! worktree folder `<repo-parent>/<repo>.clones/<slug>` and the workspace
//! label. Every clone is recorded (branch, slug, path, workspace) in
//! [`RECORD_FILE`] in the repository's git directory; [`clone_of`] and
//! [`list`] read it, and also recognise a worktree under `<repo>.clones/`
//! and the older `clone/<name>` branches.
//!
//! The clone is its own project: a fresh `.jonggrang/` ledger (the committed
//! memory comes with the checkout). Its team is a new workspace `<slug>` in
//! the session the user is in (`$CANDI_SESSION`, else the parent project's
//! live session, else the parent's default session), started by
//! [`crate::orchestrate::up`] with the same team config resolution as `up`
//! (see [`crate::runtime::up_place`]). The clone's runtime.json records that
//! session and workspace. `--session` opts into another session.
//!
//! `branch list` shows the clones and their workspaces; `branch close
//! [branch-or-slug]` pushes the branch or (after a warning) drops the
//! worktree, then closes the clone's workspace, and only that one. The
//! branch always stays in the repository.
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::{Args, Subcommand};
use serde_json::json;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Branch prefix of clones made before branch names were kept verbatim:
/// still recognised (listed, closable), never made.
pub const LEGACY_BRANCH_PREFIX: &str = "clone/";

/// File in the repository's git common directory recording every clone.
pub const RECORD_FILE: &str = "jonggrang-clones.json";

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct CloneArgs {
    #[command(subcommand)]
    pub cmd: Option<CloneCmd>,
    /// Branch name, used verbatim (e.g. `feat/login-page`); an existing
    /// branch is checked out. Its slug (`feat-login-page`) names the folder
    /// `<repo>.clones/<slug>` and the workspace. Default: a generated name.
    pub branch: Option<String>,
    /// Branch a new branch starts from (origin's, else a local one), and
    /// the target of its pull request. Default: `branch: {base: …}` in
    /// jonggrang.yaml, else the remote's default branch.
    #[arg(long, value_name = "BRANCH")]
    pub base: Option<String>,
    /// Create the worktree (and its .jonggrang/) but start no team.
    #[arg(long)]
    pub no_team: bool,
    #[command(flatten)]
    pub up: crate::orchestrate::UpArgs,
}

#[derive(Subcommand)]
pub enum CloneCmd {
    /// Branches of this repository with their own team: slug, branch,
    /// path, workspace (live?)
    List,
    /// Push the branch or drop its changes, then close its workspace
    /// (stopping its team) and remove the worktree (the branch stays in
    /// the repository). No name: the branch worktree you are in.
    Close(CloseArgs),
}

#[derive(Args)]
pub struct CloseArgs {
    /// The branch or its slug (default: the branch worktree the current
    /// project is).
    pub name: Option<String>,
    /// Push the branch to origin first (no question).
    #[arg(long, conflicts_with = "no_push")]
    pub push: bool,
    /// Do not push (no question).
    #[arg(long)]
    pub no_push: bool,
    /// Confirm deleting the worktree folder without asking.
    #[arg(long, short)]
    pub yes: bool,
}

/// One clone of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clone {
    /// Slug of the branch: folder and workspace label.
    pub name: String,
    /// The git branch, as the user wrote it.
    pub branch: String,
    /// The branch it was started from, when jonggrang made the branch.
    pub base: Option<String>,
    pub path: PathBuf,
    /// Session and workspace its team was started in (runtime.json).
    pub session: Option<String>,
    pub workspace: Option<String>,
}

// ───────────────────────────── git ─────────────────────────────

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| format!("run git {}", args.join(" ")))?;
    if !o.status.success() {
        bail!(
            "git {} failed in {}: {}",
            args.join(" "),
            dir.display(),
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim_end().to_string())
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn git_common_dir(dir: &Path) -> anyhow::Result<PathBuf> {
    let common = git(
        dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .with_context(|| format!("{} is not in a git repository", dir.display()))?;
    let common = PathBuf::from(common);
    Ok(common.canonicalize().unwrap_or(common))
}

/// The main worktree of the repository holding `dir` (also from inside a
/// clone): the parent of the common git dir.
pub fn main_repo(dir: &Path) -> anyhow::Result<PathBuf> {
    let common = git_common_dir(dir)?;
    if common.file_name().is_some_and(|n| n == ".git") {
        if let Some(p) = common.parent() {
            return Ok(p.to_path_buf());
        }
    }
    bail!(
        "{}: a bare repository has no main worktree to branch from",
        common.display()
    )
}

fn repo_name(repo: &Path) -> String {
    crate::project::project_name(repo)
}

/// `<repo-parent>/<repo>.clones`.
pub fn clones_dir(repo: &Path) -> PathBuf {
    let parent = repo.parent().unwrap_or(repo);
    parent.join(format!("{}.clones", repo_name(repo)))
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

// ───────────────────────────── names ─────────────────────────────

/// The slug of a branch name, for folders and workspace labels: `/` (and
/// any other separator) becomes `-`, lowercase, only `[a-z0-9-]` kept,
/// runs of `-` collapsed, at most 40 characters. `feat/login-page` →
/// `feat-login-page`. Never empty (`clone`).
pub fn slug(branch: &str) -> String {
    let mut s = String::new();
    for c in branch.chars().flat_map(char::to_lowercase) {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
            c
        } else if c.is_alphanumeric() {
            continue;
        } else {
            '-'
        };
        if c == '-' && (s.is_empty() || s.ends_with('-')) {
            continue;
        }
        s.push(c);
    }
    s.truncate(40);
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() {
        "clone".to_string()
    } else {
        s
    }
}

/// Refuse a branch name git would refuse (`git check-ref-format --branch`),
/// one it would expand (`@{-1}`: the output differs from the input), `@`
/// and `HEAD` (git reads them as the current commit), and one that starts
/// with `-` (it would read as an option).
pub fn check_branch(repo: &Path, branch: &str) -> anyhow::Result<()> {
    let ok = !branch.is_empty()
        && !branch.starts_with('-')
        && branch != "@"
        && branch != "HEAD"
        && git(repo, &["check-ref-format", "--branch", branch]).is_ok_and(|o| o == branch);
    if !ok {
        bail!(
            "{branch:?} is not a valid git branch name (e.g. feat/login-page; see git check-ref-format)"
        );
    }
    Ok(())
}

const WORDS_A: &[&str] = &[
    "amber", "brisk", "calm", "deft", "eager", "fond", "glad", "hazy", "keen", "lucid", "mild",
    "noble", "plucky", "quiet", "rapid", "sly", "tidy", "vivid", "wry", "zesty",
];
const WORDS_B: &[&str] = &[
    "badger", "crane", "dingo", "egret", "ferret", "gecko", "heron", "ibis", "jackal", "koala",
    "lemur", "marten", "newt", "otter", "panda", "quail", "raven", "stoat", "tapir", "wombat",
];

/// A short readable name (`brisk-otter`), from `seed`.
pub fn generated_name(seed: u64) -> String {
    let a = WORDS_A[(seed % WORDS_A.len() as u64) as usize];
    let b = WORDS_B[((seed / WORDS_A.len() as u64) % WORDS_B.len() as u64) as usize];
    format!("{a}-{b}")
}

fn seed() -> u64 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    t ^ u64::from(std::process::id()).rotate_left(32)
}

fn ref_exists(repo: &Path, full: &str) -> bool {
    git_ok(repo, &["show-ref", "--verify", "--quiet", full])
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    ref_exists(repo, &format!("refs/heads/{branch}"))
}

fn has_origin(repo: &Path) -> bool {
    git(repo, &["remote"]).is_ok_and(|r| r.lines().any(|r| r.trim() == "origin"))
}

/// The ref a new branch starts from when no base is chosen. With an
/// `origin` remote: `origin/<its HEAD branch>` (asked from the remote, so a
/// missing local `origin/HEAD` does not matter). Without one: local `main`,
/// else `master`.
fn default_base(repo: &Path) -> anyhow::Result<String> {
    if has_origin(repo) {
        let sym = git(repo, &["ls-remote", "--symref", "origin", "HEAD"])?;
        let head = sym.lines().find_map(|l| {
            l.strip_prefix("ref: refs/heads/")
                .and_then(|r| r.split_whitespace().next())
                .map(str::to_string)
        });
        if let Some(b) = head {
            return Ok(format!("origin/{b}"));
        }
        for b in ["main", "master"] {
            if ref_exists(repo, &format!("refs/remotes/origin/{b}")) {
                return Ok(format!("origin/{b}"));
            }
        }
        bail!("origin has no HEAD branch, no main and no master");
    }
    for b in ["main", "master"] {
        if branch_exists(repo, b) {
            return Ok(b.to_string());
        }
    }
    bail!("no origin remote and no local main or master branch to start the branch from")
}

/// The ref of the chosen base branch `name` (`develop` or `origin/develop`):
/// origin's, else the local one.
fn named_base(repo: &Path, name: &str) -> anyhow::Result<String> {
    let short = base_branch(name);
    check_branch(repo, short)?;
    if ref_exists(repo, &format!("refs/remotes/origin/{short}")) && on_origin(repo, short) {
        return Ok(format!("origin/{short}"));
    }
    if branch_exists(repo, short) {
        return Ok(short.to_string());
    }
    bail!("no base branch {name}: it is neither on origin nor a local branch")
}

/// Whether origin has `branch` now. Asked from the remote: a fetch keeps the
/// tracking ref of a branch deleted there.
pub fn on_origin(repo: &Path, branch: &str) -> bool {
    let full = format!("refs/heads/{branch}");
    has_origin(repo) && git_ok(repo, &["ls-remote", "--exit-code", "origin", &full])
}

/// The branch name of a base ref: `origin/develop` → `develop`.
fn base_branch(from: &str) -> &str {
    from.strip_prefix("origin/").unwrap_or(from)
}

/// `branch: {base: …}` of the repository's team config.
fn configured_base(repo: &Path) -> anyhow::Result<Option<String>> {
    Ok(crate::team::Team::load_or_default(repo)?.branch.base)
}

/// Git config key of the branch `branch` was started from. It outlives the
/// worktree, and `git branch -d` removes it with the branch.
fn base_key(branch: &str) -> String {
    format!("branch.{branch}.jonggrang-base")
}

fn recorded_base(repo: &Path, branch: &str) -> Option<String> {
    git(repo, &["config", "--get", &base_key(branch)])
        .ok()
        .filter(|b| !b.is_empty())
}

/// The branch a pull request of `branch` goes into: the one it was started
/// from, else `branch: {base: …}`. `None`: the forge's default branch.
pub fn review_base(repo: &Path, branch: &str) -> Option<String> {
    recorded_base(repo, branch).or_else(|| {
        let b = configured_base(repo).ok().flatten()?;
        Some(base_branch(&b).to_string())
    })
}

// ───────────────────────────── worktrees and the record ─────────────────────────────

/// `(path, branch)` of every worktree of `repo` (branch `None` when detached).
fn worktrees(repo: &Path) -> anyhow::Result<Vec<(PathBuf, Option<String>)>> {
    let out = git(repo, &["worktree", "list", "--porcelain"])?;
    let mut all = Vec::new();
    let mut cur: Option<(PathBuf, Option<String>)> = None;
    for line in out.lines().chain(std::iter::once("")) {
        if let Some(p) = line.strip_prefix("worktree ") {
            cur = Some((PathBuf::from(p), None));
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            if let Some(c) = cur.as_mut() {
                c.1 = Some(b.to_string());
            }
        } else if line.is_empty() {
            all.extend(cur.take());
        }
    }
    Ok(all)
}

/// One recorded clone (the record keeps what `git worktree list` cannot say:
/// that a worktree is a clone, and its slug).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Record {
    pub branch: String,
    pub slug: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
}

fn record_path(repo: &Path) -> anyhow::Result<PathBuf> {
    Ok(git_common_dir(repo)?.join(RECORD_FILE))
}

/// The recorded clones of `repo` (none when the file is missing or unreadable).
pub fn records(repo: &Path) -> Vec<Record> {
    record_path(repo)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_records(repo: &Path, recs: &[Record]) -> anyhow::Result<()> {
    let p = record_path(repo)?;
    if recs.is_empty() {
        let _ = std::fs::remove_file(&p);
        return Ok(());
    }
    std::fs::write(&p, serde_json::to_string_pretty(recs)?)
        .with_context(|| format!("write {}", p.display()))
}

/// Record (or replace, by path) a clone.
fn add_record(repo: &Path, r: Record) -> anyhow::Result<()> {
    let mut recs = records(repo);
    recs.retain(|x| canon(&x.path) != canon(&r.path));
    recs.push(r);
    save_records(repo, &recs)
}

fn drop_record(repo: &Path, path: &Path) -> anyhow::Result<()> {
    let mut recs = records(repo);
    let n = recs.len();
    recs.retain(|x| canon(&x.path) != canon(path));
    if recs.len() != n {
        save_records(repo, &recs)?;
    }
    Ok(())
}

/// The slug of the clone at worktree `path` on `branch`, when it is one: its
/// record, else an older `clone/<name>` branch, else a folder directly in
/// `<repo>.clones/`. `None` for any other worktree.
fn clone_slug(repo: &Path, recs: &[Record], path: &Path, branch: Option<&str>) -> Option<String> {
    let here = canon(path);
    if here == canon(repo) {
        return None;
    }
    if let Some(r) = recs.iter().find(|r| canon(&r.path) == here) {
        return Some(r.slug.clone());
    }
    if let Some(name) = branch
        .and_then(|b| b.strip_prefix(LEGACY_BRANCH_PREFIX))
        .filter(|n| !n.is_empty())
    {
        return Some(name.to_string());
    }
    let dir = canon(&clones_dir(repo));
    (here.parent() == Some(dir.as_path()))
        .then(|| here.file_name().map(|n| n.to_string_lossy().into_owned()))
        .flatten()
}

/// The clone `(repo, slug)` whose worktree is `root` (see [`clone_slug`]);
/// `None` for the main worktree and any other project.
pub fn clone_of(root: &Path) -> Option<(PathBuf, String)> {
    let repo = main_repo(root).ok()?;
    let here = root.canonicalize().ok()?;
    let top = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"]).ok()?);
    if canon(&top) != here {
        return None;
    }
    let branch = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
    let slug = clone_slug(&repo, &records(&repo), &here, branch.as_deref())?;
    Some((repo, slug))
}

/// The dedicated session older clones ran in (and `clone --no-team`
/// suggested): `<repo>-<name>`, as a session slug.
pub fn session_name(repo: &Path, name: &str) -> String {
    crate::runtime::session_slug(&format!("{}-{name}", repo_name(repo)))
}

/// `base`, or `base-2`, `base-3` … : the first slug no clone uses and no
/// folder in `<repo>.clones/` holds.
fn free_slug(repo: &Path, base: &str) -> anyhow::Result<String> {
    let dir = clones_dir(repo);
    let taken: Vec<String> = list(repo)?.into_iter().map(|c| c.name).collect();
    (1..1000)
        .map(|i| {
            if i == 1 {
                base.to_string()
            } else {
                format!("{base}-{i}")
            }
        })
        .find(|s| !taken.contains(s) && !dir.join(s).exists())
        .context("no free folder name for the branch")
}

/// Fetch and add the worktree for `branch` (generated when `None`): an
/// existing local branch is checked out, one only on origin is checked out
/// tracking it, else a new branch starts from `base`, the configured base or
/// [`default_base`], in that order. Records the clone. Returns it and what
/// it started from.
pub fn create(
    repo: &Path,
    branch: Option<&str>,
    base: Option<&str>,
) -> anyhow::Result<(Clone, String)> {
    if let Some(b) = branch {
        check_branch(repo, b)?;
    }
    if has_origin(repo) {
        git(repo, &["fetch", "--quiet", "origin"]).context("git fetch")?;
    }
    let branch = match branch {
        Some(b) => b.to_string(),
        None => {
            let s = seed();
            (0..64u64)
                .map(|i| generated_name(s.wrapping_add(i.wrapping_mul(7919))))
                .find(|n| {
                    !clones_dir(repo).join(n).exists()
                        && !branch_exists(repo, n)
                        && !ref_exists(repo, &format!("refs/remotes/origin/{n}"))
                })
                .context("no free generated branch name: pass a branch name")?
        }
    };
    if let Some((p, _)) = worktrees(repo)?
        .into_iter()
        .find(|(_, b)| b.as_deref() == Some(branch.as_str()))
    {
        bail!(
            "branch {branch} is already checked out in {}: close that branch first (jonggrang branch close), or pick another branch",
            p.display()
        );
    }
    let remote = format!("origin/{branch}");
    let local = branch_exists(repo, &branch);
    let tracked = has_origin(repo) && ref_exists(repo, &format!("refs/remotes/{remote}"));
    let start = if local || tracked {
        if base.is_some() {
            bail!("branch {branch} already exists: --base only applies to a new branch (pick another name, or delete that branch first)");
        }
        None
    } else {
        Some(match (base, configured_base(repo)) {
            (Some(b), _) => named_base(repo, b)?,
            (None, Ok(Some(b))) => named_base(repo, &b)
                .with_context(|| format!("branch: {{base: {b}}} in the team config"))?,
            (None, Ok(None)) => default_base(repo)?,
            (None, Err(e)) => return Err(e),
        })
    };
    let name = free_slug(repo, &slug(&branch))?;
    let dir = clones_dir(repo);
    let path = dir.join(&name);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let p = path.to_string_lossy().into_owned();
    let base = match &start {
        Some(s) => Some(base_branch(s).to_string()),
        None => recorded_base(repo, &branch),
    };
    let from = if let Some(start) = start {
        git(
            repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "--no-track",
                "-b",
                &branch,
                &p,
                &start,
            ],
        )?;
        git(repo, &["config", &base_key(&branch), base_branch(&start)])?;
        start
    } else if local {
        git(repo, &["worktree", "add", "--quiet", &p, &branch])?;
        format!("existing branch {branch}")
    } else {
        git(
            repo,
            &[
                "worktree", "add", "--quiet", "--track", "-b", &branch, &p, &remote,
            ],
        )?;
        remote
    };
    add_record(
        repo,
        Record {
            branch: branch.clone(),
            slug: name.clone(),
            path: canon(&path),
            workspace: None,
        },
    )?;
    Ok((
        Clone {
            name,
            branch,
            base,
            path,
            session: None,
            workspace: None,
        },
        from,
    ))
}

/// Every clone of `repo`: recorded ones, older `clone/*` branches and
/// worktrees directly in `<repo>.clones/` (see [`clone_slug`]).
pub fn list(repo: &Path) -> anyhow::Result<Vec<Clone>> {
    let recs = records(repo);
    Ok(worktrees(repo)?
        .into_iter()
        .filter_map(|(p, b)| {
            let name = clone_slug(repo, &recs, &p, b.as_deref())?;
            let branch = b
                .or_else(|| {
                    recs.iter()
                        .find(|r| canon(&r.path) == canon(&p))
                        .map(|r| r.branch.clone())
                })
                .unwrap_or_default();
            let base = recorded_base(repo, &branch);
            Some(Clone {
                name,
                branch,
                base,
                session: crate::runtime::recorded_session(&p).flatten(),
                workspace: crate::runtime::recorded_workspace(&p),
                path: p,
            })
        })
        .collect())
}

/// Whether the clone's workspace is still open in its session.
pub fn workspace_alive(c: &Clone) -> bool {
    let (Some(s), Some(w)) = (&c.session, &c.workspace) else {
        return false;
    };
    jg_runtime::Candi::for_session(s)
        .and_then(|h| h.call("workspace.get", json!({ "workspace_id": w })))
        .is_ok()
}

/// File in the clone's `.jonggrang/` listing the untracked files `init`
/// made there (`.gitignore`, `jonggrang.yaml` when the repo has none), with
/// their content, so `close` does not count them as the user's changes.
const GENERATED_FILE: &str = "clone-generated.json";

/// Remember the untracked files in the fresh clone (all made by `init`).
fn record_generated(path: &Path) -> anyhow::Result<()> {
    let mut files = serde_json::Map::new();
    for l in git(path, &["status", "--porcelain", "--untracked-files=all"])?.lines() {
        if let Some(f) = l.strip_prefix("?? ") {
            if let Ok(text) = std::fs::read_to_string(path.join(f)) {
                files.insert(f.to_string(), json!(text));
            }
        }
    }
    let p = path.join(".jonggrang").join(GENERATED_FILE);
    std::fs::write(&p, serde_json::to_string_pretty(&files)?)
        .with_context(|| format!("write {}", p.display()))
}

/// `git status --porcelain` lines of a worktree: what closing would lose.
/// Files `init` generated when the clone was made, still unchanged, are left out.
pub fn uncommitted(path: &Path) -> anyhow::Result<Vec<String>> {
    let generated: serde_json::Map<String, serde_json::Value> =
        std::fs::read_to_string(path.join(".jonggrang").join(GENERATED_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    let ours = |f: &str| {
        generated
            .get(f)
            .and_then(|v| v.as_str())
            .is_some_and(|text| std::fs::read_to_string(path.join(f)).is_ok_and(|now| now == text))
    };
    Ok(
        git(path, &["status", "--porcelain", "--untracked-files=all"])?
            .lines()
            .filter(|l| l.strip_prefix("?? ").is_none_or(|f| !ours(f)))
            .map(str::to_string)
            .collect(),
    )
}

// ───────────────────────────── commands ─────────────────────────────

/// `jonggrang branch [branch]`: create the worktree, then (unless `--no-team`)
/// start its team with `up`.
pub fn run(root: &Path, a: CloneArgs, json: bool) -> anyhow::Result<i32> {
    match a.cmd {
        Some(CloneCmd::List) => return list_cmd(root, json),
        Some(CloneCmd::Close(c)) => return close_cmd(root, c, json),
        None => {}
    }
    let repo = main_repo(root)?;
    let (c, from) = create(&repo, a.branch.as_deref(), a.base.as_deref())?;
    if !json {
        eprintln!(
            "{} branch {} from {} in {}",
            green("✔"),
            bold(&c.branch),
            from,
            c.path.display()
        );
    }
    if a.base.is_none() {
        if let Some(w) = other_base_warning(root, &repo, &c, &from) {
            eprintln!("{} {w}", yellow("!"));
        }
    }
    // No example jonggrang.yaml: the branch team uses the parent's config
    // (`inherited_config`), so `up` never asks "project or global?".
    crate::setup::auto_init_with(&c.path, None, false)?;
    record_generated(&c.path)?;
    if a.no_team {
        if json {
            print_json(&clone_json(&c, false));
        } else {
            println!("  start its team: cd {} && jonggrang up", c.path.display());
        }
        return Ok(0);
    }
    // No --session: `up` makes the clone a workspace in the session the
    // user is in (runtime::up_place), never a new session.
    let p = crate::project::open(&c.path)?;
    let mut up = a.up;
    if up.config.is_none() {
        up.config = inherited_config(
            &repo,
            &c.path,
            crate::team::global_path().filter(|g| g.is_file()),
        );
    }
    let code = crate::orchestrate::up(&p, up, json)?;
    if code == 0 {
        crate::projects::record(&c.path);
    }
    if let Some(ws) = crate::runtime::recorded_workspace(&c.path) {
        let _ = add_record(
            &repo,
            Record {
                branch: c.branch.clone(),
                slug: c.name.clone(),
                path: canon(&c.path),
                workspace: Some(ws),
            },
        );
    }
    if !json && code == 0 {
        if let (Some(ws), Some(Some(s))) = (
            crate::runtime::recorded_workspace(&c.path),
            crate::runtime::recorded_session(&c.path),
        ) {
            // The candi menu focuses the workspace named on this line.
            println!("branch {}: workspace {ws} in session {s}", c.name);
        }
    }
    Ok(code)
}

/// The warning for a new branch that took the default base while the user is
/// on another branch. None when `branch: {base: …}` chose the base.
fn other_base_warning(root: &Path, repo: &Path, c: &Clone, from: &str) -> Option<String> {
    let base = c.base.as_deref().filter(|b| *b == base_branch(from))?;
    let here = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()?;
    if here == base || configured_base(repo).ok().flatten().is_some() {
        return None;
    }
    Some(format!(
        "{} starts from {from}, not from your current branch {here} (to start from it: --base {here})",
        c.branch
    ))
}

/// The `--config` the branch team's `up` gets: the parent's choice, so a
/// branch never asks "project or global?". The parent's choice is the
/// config its running team recorded (runtime.json `team_config`), else its
/// own jonggrang.yaml, else the global file (`global`, existing), else none
/// (the lead alone). The parent's jonggrang.yaml maps to the worktree's
/// copy when the branch has one, else to the parent's file itself.
fn inherited_config(repo: &Path, worktree: &Path, global: Option<PathBuf>) -> Option<String> {
    let parent_file = crate::team::path(repo);
    let recorded = std::fs::read_to_string(crate::link::runtime_file(repo))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["team_config"].as_str().map(PathBuf::from))
        .filter(|p| p.is_file());
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    };
    let project = || {
        if crate::team::path(worktree).is_file() {
            "project".to_string()
        } else {
            parent_file.display().to_string()
        }
    };
    match recorded {
        Some(r) if global.as_deref().is_some_and(|g| same(&r, g)) => Some("global".into()),
        Some(r) if same(&r, &parent_file) => Some(project()),
        Some(r) => Some(r.display().to_string()),
        None if parent_file.is_file() => Some(project()),
        None => global.map(|_| "global".into()),
    }
}

fn clone_json(c: &Clone, alive: bool) -> serde_json::Value {
    json!({"name": c.name, "branch": c.branch, "base": c.base, "path": c.path, "session": c.session,
        "workspace": c.workspace, "alive": alive})
}

fn list_cmd(root: &Path, json: bool) -> anyhow::Result<i32> {
    let repo = main_repo(root)?;
    let clones = list(&repo)?;
    if json {
        let v: Vec<_> = clones
            .iter()
            .map(|c| clone_json(c, workspace_alive(c)))
            .collect();
        print_json(&json!(v));
        return Ok(0);
    }
    if clones.is_empty() {
        println!(
            "no branches with their own team in {} (start one: jonggrang branch [name], e.g. feat/login)",
            repo.display()
        );
        return Ok(0);
    }
    for c in &clones {
        let alive = workspace_alive(c);
        let place = match (&c.workspace, &c.session) {
            (Some(w), Some(s)) => format!("workspace {w} in session {s}"),
            _ => "no team started".to_string(),
        };
        println!(
            "{} {}  {}  {}  {}",
            if alive { green("●") } else { dim("○") },
            bold(&pad(&c.name, 16)),
            pad(&c.branch, 24),
            c.path.display(),
            if alive {
                place
            } else if c.workspace.is_some() {
                dim(&format!("{place} (closed)"))
            } else {
                dim(&place)
            }
        );
    }
    Ok(0)
}

/// The clone whose branch or slug is `name`, or the one whose worktree
/// holds `root`.
fn find(repo: &Path, root: &Path, name: Option<&str>) -> anyhow::Result<Clone> {
    let clones = list(repo)?;
    match name {
        Some(n) => {
            let by_branch = clones.iter().position(|c| c.branch == n);
            let i = by_branch.or_else(|| clones.iter().position(|c| c.name == n));
            i.map(|i| clones[i].clone())
                .with_context(|| format!("no branch or slug {n:?} (see `jonggrang branch list`)"))
        }
        None => {
            let here = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            clones
                .into_iter()
                .find(|c| {
                    let p = c.path.canonicalize().unwrap_or_else(|_| c.path.clone());
                    here.starts_with(&p)
                })
                .context("not inside a branch worktree: name the branch to close (see `jonggrang branch list`)")
        }
    }
}

fn ask(question: &str) -> anyhow::Result<bool> {
    use std::io::Write;
    eprint!("{question} [y/N] ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("read answer")?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// What `close` was told or answered.
#[derive(Debug, PartialEq, Eq)]
pub enum CloseChoice {
    Push,
    Drop,
    Cancel,
}

fn close_cmd(root: &Path, a: CloseArgs, json: bool) -> anyhow::Result<i32> {
    let repo = main_repo(root)?;
    let c = find(&repo, root, a.name.as_deref())?;
    let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let dirty = uncommitted(&c.path).unwrap_or_default();
    let warn_dirty = || {
        if !dirty.is_empty() {
            eprintln!(
                "  {} uncommitted changes in {} will be lost:",
                yellow("!"),
                c.path.display()
            );
            for l in dirty.iter().take(40) {
                eprintln!("      {l}");
            }
            if dirty.len() > 40 {
                eprintln!("      … and {} more", dirty.len() - 40);
            }
        }
    };
    let choice = if a.push {
        CloseChoice::Push
    } else if a.no_push {
        CloseChoice::Drop
    } else if tty {
        if ask(&format!(
            "Push branch {} to origin before closing?",
            c.branch
        ))? {
            CloseChoice::Push
        } else {
            CloseChoice::Drop
        }
    } else {
        bail!(
            "no terminal to ask on: pass --push, or --no-push --yes to delete the worktree without pushing"
        );
    };
    // Deleting the folder needs a confirmation: always without a push, and
    // with one when uncommitted changes would go with it.
    let confirm_needed = choice == CloseChoice::Drop || !dirty.is_empty();
    let choice = if confirm_needed && !a.yes {
        eprintln!(
            "  {} the worktree folder {} will be deleted (branch {} stays in the repository)",
            yellow("!"),
            c.path.display(),
            c.branch
        );
        warn_dirty();
        if !tty {
            bail!("pass --yes to confirm deleting {}", c.path.display());
        }
        if ask(&format!("Delete {}?", c.path.display()))? {
            choice
        } else {
            CloseChoice::Cancel
        }
    } else {
        if confirm_needed {
            warn_dirty();
        }
        choice
    };
    if choice == CloseChoice::Cancel {
        eprintln!("{} nothing closed", dim("·"));
        return Ok(1);
    }
    if choice == CloseChoice::Push {
        if c.branch.is_empty() {
            bail!(
                "{} is not on a branch: nothing to push, nothing was closed",
                c.path.display()
            );
        }
        git(&c.path, &["push", "--quiet", "-u", "origin", &c.branch])
            .with_context(|| format!("push {}: nothing was closed", c.branch))?;
        if !json {
            eprintln!("{} pushed {} to origin", green("✔"), c.branch);
        }
    }
    let stopped = close(&repo, &c)?;
    if json {
        print_json(
            &json!({"closed": c.name, "branch": c.branch, "path": c.path,
            "session": c.session, "workspace": c.workspace,
            "pushed": choice == CloseChoice::Push, "workspace_closed": stopped}),
        );
    } else {
        println!(
            "{} closed {}: worktree removed, branch {} kept{}",
            green("✔"),
            bold(&c.name),
            c.branch,
            match (stopped, &c.workspace) {
                (true, Some(w)) => format!(", workspace {w} closed"),
                _ => String::new(),
            }
        );
    }
    Ok(0)
}

/// Close the clone's workspace (its team's panes go with it) in `h`, and
/// only that one. A dedicated `<repo>-<name>` session (older clones, or
/// `--session` pointed at it) left with no workspace is stopped too.
/// Returns whether the workspace was closed.
pub fn close_team(h: &jg_runtime::Candi, repo: &Path, c: &Clone) -> bool {
    let Some(ws) = &c.workspace else {
        return false;
    };
    let closed = h
        .call(
            "workspace.close",
            json!({ "workspace_id": ws, "close_group": false }),
        )
        .is_ok();
    let dedicated = c.session.as_deref() == Some(session_name(repo, &c.name).as_str());
    if closed && dedicated {
        let empty = h
            .call("workspace.list", json!({}))
            .is_ok_and(|r| r["workspaces"].as_array().is_none_or(|a| a.is_empty()));
        if empty {
            let _ = h.call("server.stop", json!({}));
        }
    }
    closed
}

/// Workspace of the pane this process runs in (`CANDI_PANE_ID`), on `h`.
fn own_workspace(h: &jg_runtime::Candi) -> Option<String> {
    let pane = std::env::var("CANDI_PANE_ID")
        .ok()
        .filter(|p| !p.is_empty())?;
    let r = h.call("pane.get", json!({ "pane_id": pane })).ok()?;
    r["pane"]["workspace_id"].as_str().map(str::to_string)
}

/// Remove the worktree at `path` (forced: the caller checked it), drop its
/// clone record and an empty `<repo>.clones/`. Touches no other worktree
/// (no `git worktree prune`).
pub fn remove_worktree(repo: &Path, path: &Path) -> anyhow::Result<()> {
    let key = canon(path);
    if path.exists() {
        let p = path.to_string_lossy().into_owned();
        git(repo, &["worktree", "remove", "--force", &p])?;
    }
    drop_record(repo, &key)?;
    let _ = std::fs::remove_dir(clones_dir(repo)); // only when empty
    Ok(())
}

/// Whether `path` is a worktree jonggrang made (recorded in the clone
/// record file), not one the user added.
pub fn is_recorded(repo: &Path, path: &Path) -> bool {
    let here = canon(path);
    records(repo).iter().any(|r| canon(&r.path) == here)
}

/// Close the clone's workspace and remove its worktree (forced: the caller
/// confirmed), prune, and drop an empty `<repo>.clones/`. When this process
/// runs in a pane of that workspace, the worktree goes first: closing the
/// workspace ends this process too. Returns whether the workspace was closed.
pub fn close(repo: &Path, c: &Clone) -> anyhow::Result<bool> {
    let h = c
        .session
        .as_deref()
        .and_then(|s| jg_runtime::Candi::for_session(s).ok());
    let inside = std::env::var("CANDI_SESSION").ok() == c.session
        && c.workspace.is_some()
        && h.as_ref().and_then(own_workspace) == c.workspace;
    let mut closed = false;
    if let (false, Some(h)) = (inside, &h) {
        closed = close_team(h, repo, c);
    }
    remove_worktree(repo, &c.path)?;
    git(repo, &["worktree", "prune"])?;
    if let (true, Some(h)) = (inside, &h) {
        eprintln!(
            "{} closing workspace {} (this pane closes)",
            dim("·"),
            c.workspace.as_deref().unwrap_or_default()
        );
        closed = close_team(h, repo, c);
    }
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("feat/login-page"), "feat-login-page");
        assert_eq!(slug("Fix/Some_Bug.v2"), "fix-some-bug-v2");
        assert_eq!(slug("login"), "login");
        assert_eq!(slug("a//b--c/"), "a-b-c");
        assert_eq!(slug("/"), "clone");
        assert!(slug(&"x/".repeat(40)).len() <= 40);
        for s in 0..500 {
            let n = generated_name(s);
            assert_eq!(slug(&n), n);
        }
        assert_ne!(generated_name(1), generated_name(2));
    }

    fn sh(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(st.status.success(), "{args:?}: {st:?}");
    }

    /// A repository `app` (one commit on main) in a temp dir.
    fn repo() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().canonicalize().unwrap().join("app");
        std::fs::create_dir_all(&repo).unwrap();
        sh(&repo, &["init", "--quiet", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        sh(&repo, &["add", "a.txt"]);
        sh(&repo, &["commit", "--quiet", "-m", "init"]);
        (t, repo)
    }

    fn record(root: &Path, v: serde_json::Value) {
        std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
        std::fs::write(crate::link::runtime_file(root), v.to_string()).unwrap();
    }

    fn place(
        root: &Path,
        flag: Option<&str>,
        env: Option<&str>,
        alive: &[&str],
    ) -> crate::runtime::Place {
        let clone = clone_of(root);
        crate::runtime::up_place(
            root,
            &crate::project::project_name(root),
            clone.as_ref().map(|(r, n)| (r.as_path(), n.as_str())),
            flag.map(str::to_string),
            env.map(str::to_string),
            |s| alive.contains(&s),
            |s, w| alive.contains(&s) && w == "w3",
            |r| format!("default:{}", r.file_name().unwrap().to_string_lossy()),
        )
    }

    /// A clone's team is a workspace `<slug>` in the parent's
    /// session: never a session of its own, and two clones share it.
    #[test]
    fn a_clone_is_a_workspace_in_the_parent_session() {
        let (_t, repo) = repo();
        assert_eq!(clone_of(&repo), None);
        let (a, _) = create(&repo, Some("feat"), None).unwrap();
        let (b, _) = create(&repo, Some("two"), None).unwrap();
        assert_eq!(clone_of(&a.path), Some((repo.clone(), "feat".into())));
        // The parent's team runs in session `main`.
        record(&repo, json!({"session": "main", "workspace": "w1"}));
        let pa = place(&a.path, None, None, &["main"]);
        let pb = place(&b.path, None, None, &["main"]);
        assert_eq!(pa.session, "main");
        assert_eq!(pb.session, "main");
        assert_eq!(pa.label, "feat");
        assert_eq!(pb.label, "two");
        assert_eq!((pa.reuse, pb.reuse), (None, None));
        // From a pane: the session the caller is in.
        assert_eq!(
            place(&a.path, None, Some("mine"), &["main"]).session,
            "mine"
        );
        // Parent stopped, nothing else: the parent's default session.
        assert_eq!(place(&a.path, None, None, &[]).session, "default:app");
        // --session opts into another session.
        assert_eq!(
            place(&a.path, Some("x"), Some("mine"), &["main"]).session,
            "x"
        );
        // The parent project itself is unchanged.
        let pp = place(&repo, None, None, &["main"]);
        assert_eq!(
            (pp.session.as_str(), pp.label.as_str()),
            ("main", "jonggrang:app")
        );
    }

    /// `up` in a clone reuses its workspace while it is live in its session.
    #[test]
    fn up_in_a_clone_reuses_its_live_workspace() {
        let (_t, repo) = repo();
        let (a, _) = create(&repo, Some("feat"), None).unwrap();
        record(
            &a.path,
            json!({"session": "main", "workspace": "w3", "clone": "feat"}),
        );
        let p = place(&a.path, None, Some("other"), &["main"]);
        assert_eq!(
            (p.session.as_str(), p.reuse.as_deref()),
            ("main", Some("w3"))
        );
        // Its workspace was closed: a new one.
        record(&a.path, json!({"session": "main", "workspace": "w9"}));
        assert_eq!(place(&a.path, None, None, &["main"]).reuse, None);
        // Its session is gone: no reuse, the parent's default.
        let p = place(&a.path, None, None, &[]);
        assert_eq!((p.session.as_str(), p.reuse), ("default:app", None));
        // list reads session and workspace from runtime.json.
        record(&a.path, json!({"session": "main", "workspace": "w3"}));
        let l = list(&repo).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].session.as_deref(), Some("main"));
        assert_eq!(l[0].workspace.as_deref(), Some("w3"));
    }

    /// `feat/login-page`: the branch verbatim, the slug for folder and label,
    /// recorded in the parent's git dir.
    #[test]
    fn a_branch_name_is_kept_and_slugged_for_the_folder() {
        let (_t, repo) = repo();
        let (c, from) = create(&repo, Some("feat/login-page"), None).unwrap();
        assert_eq!(c.branch, "feat/login-page");
        assert_eq!(c.name, "feat-login-page");
        assert_eq!(from, "main");
        assert_eq!(c.path, clones_dir(&repo).join("feat-login-page"));
        let head = git(&c.path, &["symbolic-ref", "--short", "HEAD"]).unwrap();
        assert_eq!(head, "feat/login-page");
        assert_eq!(
            clone_of(&c.path),
            Some((repo.clone(), "feat-login-page".into()))
        );
        assert_eq!(
            place(&c.path, None, None, &["main"]).label,
            "feat-login-page"
        );
        let recs = records(&repo);
        assert_eq!(recs.len(), 1);
        assert_eq!(
            (recs[0].branch.as_str(), recs[0].slug.as_str()),
            ("feat/login-page", "feat-login-page")
        );
        let l = list(&repo).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].name.as_str(), l[0].branch.as_str()),
            ("feat-login-page", "feat/login-page")
        );
        // The same slug from another branch: a suffix.
        let (d, _) = create(&repo, Some("feat/Login_Page"), None).unwrap();
        assert_eq!(d.name, "feat-login-page-2");
        assert_eq!(d.branch, "feat/Login_Page");
        // Already checked out in a clone: refused.
        let e = create(&repo, Some("feat/login-page"), None).unwrap_err();
        assert!(e.to_string().contains("already checked out"), "{e}");
        // The main worktree's branch too.
        assert!(create(&repo, Some("main"), None).is_err());
    }

    #[test]
    fn an_invalid_branch_name_is_refused() {
        let (_t, repo) = repo();
        for bad in [
            "", "-x", "a b", "a..b", "feat/", "x.lock", "a~b", "@", "@{-1}",
        ] {
            let e = create(&repo, Some(bad), None).unwrap_err();
            assert!(
                e.to_string().contains("not a valid git branch name"),
                "{bad:?}: {e}"
            );
        }
        assert!(!clones_dir(&repo).exists());
    }

    /// An existing branch is checked out with its commits, not recreated.
    #[test]
    fn an_existing_branch_is_checked_out() {
        let (_t, repo) = repo();
        sh(&repo, &["branch", "fix/x"]);
        sh(
            &repo,
            &["commit", "--quiet", "--allow-empty", "-m", "on main"],
        );
        let tip = git(&repo, &["rev-parse", "fix/x"]).unwrap();
        let (c, from) = create(&repo, Some("fix/x"), None).unwrap();
        assert_eq!(from, "existing branch fix/x");
        assert_eq!(c.name, "fix-x");
        assert_eq!(git(&c.path, &["rev-parse", "HEAD"]).unwrap(), tip);
    }

    /// A branch only on origin is checked out tracking it.
    #[test]
    fn a_branch_on_origin_is_checked_out_tracking_it() {
        let (_t, upstream) = repo();
        sh(&upstream, &["branch", "feat/remote"]);
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().canonicalize().unwrap().join("app");
        sh(
            t.path(),
            &[
                "clone",
                "--quiet",
                &upstream.to_string_lossy(),
                &repo.to_string_lossy(),
            ],
        );
        let (c, from) = create(&repo, Some("feat/remote"), None).unwrap();
        assert_eq!(from, "origin/feat/remote");
        let up = git(&c.path, &["rev-parse", "--abbrev-ref", "@{upstream}"]).unwrap();
        assert_eq!(up, "origin/feat/remote");
        // A new branch starts from origin's HEAD branch.
        let (_, from) = create(&repo, Some("feat/new"), None).unwrap();
        assert_eq!(from, "origin/main");
    }

    /// `repo` cloned from an upstream whose `develop` is one commit ahead of
    /// its default branch `main`; `develop` is checked out.
    fn git_flow_repo() -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let (up, upstream) = repo();
        sh(&upstream, &["switch", "--quiet", "-c", "develop"]);
        sh(
            &upstream,
            &["commit", "--quiet", "--allow-empty", "-m", "on develop"],
        );
        sh(&upstream, &["switch", "--quiet", "main"]);
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().canonicalize().unwrap().join("app");
        sh(
            t.path(),
            &[
                "clone",
                "--quiet",
                &upstream.to_string_lossy(),
                &repo.to_string_lossy(),
            ],
        );
        sh(&repo, &["switch", "--quiet", "develop"]);
        (up, t, repo)
    }

    fn rev(dir: &Path, r: &str) -> String {
        git(dir, &["rev-parse", r]).unwrap()
    }

    #[test]
    fn a_new_branch_starts_from_the_chosen_base() {
        let (_up, _t, repo) = git_flow_repo();
        for (branch, base) in [("fix/a", "develop"), ("fix/b", "origin/develop")] {
            let (c, from) = create(&repo, Some(branch), Some(base)).unwrap();
            assert_eq!(from, "origin/develop");
            assert_eq!(rev(&c.path, "HEAD"), rev(&repo, "origin/develop"));
            assert_eq!(c.base.as_deref(), Some("develop"));
            assert_eq!(review_base(&repo, branch).as_deref(), Some("develop"));
        }
        // A base only in this repository.
        sh(&repo, &["branch", "local-only"]);
        for (branch, base) in [("fix/c", "local-only"), ("fix/d", "origin/local-only")] {
            let (_, from) = create(&repo, Some(branch), Some(base)).unwrap();
            assert_eq!(from, "local-only");
        }
    }

    #[test]
    fn a_reopened_branch_keeps_its_base() {
        let (_up, _t, repo) = git_flow_repo();
        let (c, _) = create(&repo, Some("fix/a"), Some("develop")).unwrap();
        close(&repo, &c).unwrap();
        let (c, from) = create(&repo, Some("fix/a"), None).unwrap();
        assert_eq!(from, "existing branch fix/a");
        assert_eq!(c.base.as_deref(), Some("develop"));
        assert_eq!(review_base(&repo, "fix/a").as_deref(), Some("develop"));
        assert_eq!(other_base_warning(&repo, &repo, &c, &from), None);
        // Deleted and made again: nothing is left of the old base.
        close(&repo, &c).unwrap();
        sh(&repo, &["branch", "--quiet", "-D", "fix/a"]);
        assert_eq!(review_base(&repo, "fix/a"), None);
    }

    #[test]
    fn a_base_that_cannot_apply_is_refused() {
        let (up, _t, repo) = git_flow_repo();
        let e = create(&repo, Some("fix/x"), Some("nope")).unwrap_err();
        assert!(e.to_string().contains("no base branch nope"), "{e}");
        sh(&repo, &["branch", "fix/old"]);
        let e = create(&repo, Some("fix/old"), Some("develop")).unwrap_err();
        assert!(e.to_string().contains("already exists"), "{e}");
        let e = create(&repo, Some("fix/x"), Some("HEAD")).unwrap_err();
        assert!(e.to_string().contains("not a valid git branch name"), "{e}");
        // Deleted on origin, while the tracking ref is still here.
        sh(&repo, &["push", "--quiet", "origin", "main:gone"]);
        sh(&repo, &["config", "fetch.prune", "false"]);
        sh(&up.path().join("app"), &["branch", "--quiet", "-D", "gone"]);
        assert!(ref_exists(&repo, "refs/remotes/origin/gone"));
        let e = create(&repo, Some("fix/x"), Some("gone")).unwrap_err();
        assert!(e.to_string().contains("no base branch gone"), "{e}");
        assert!(!clones_dir(&repo).exists());
    }

    #[test]
    fn the_team_file_sets_the_default_base() {
        let (_up, _t, repo) = git_flow_repo();
        std::fs::write(
            crate::team::path(&repo),
            "branch: {base: develop}\ntabs: [{name: team, board: right}]\nagents: [{name: lead, role: lead, harness: claude, tab: team}]\n",
        )
        .unwrap();
        let (c, from) = create(&repo, Some("fix/a"), None).unwrap();
        assert_eq!(from, "origin/develop");
        assert_eq!(other_base_warning(&repo, &repo, &c, &from), None);
        // --base wins, also for the pull request.
        let (_, from) = create(&repo, Some("fix/b"), Some("main")).unwrap();
        assert_eq!(from, "origin/main");
        assert_eq!(review_base(&repo, "fix/b").as_deref(), Some("main"));
        // An existing branch is checked out as it is; its pull request goes
        // into the configured base.
        sh(&repo, &["branch", "fix/old", "origin/main"]);
        let (c, from) = create(&repo, Some("fix/old"), None).unwrap();
        assert_eq!(from, "existing branch fix/old");
        assert_eq!(rev(&c.path, "HEAD"), rev(&repo, "origin/main"));
        assert_eq!(review_base(&repo, "fix/old").as_deref(), Some("develop"));
        // A configured base that is missing: the error says where it is set.
        let src = std::fs::read_to_string(crate::team::path(&repo)).unwrap();
        std::fs::write(
            crate::team::path(&repo),
            src.replace("base: develop", "base: nope"),
        )
        .unwrap();
        let e = format!("{:#}", create(&repo, Some("fix/c"), None).unwrap_err());
        assert!(
            e.contains("team config") && e.contains("no base branch nope"),
            "{e}"
        );
    }

    #[test]
    fn the_default_base_warns_on_another_branch() {
        let (_up, _t, repo) = git_flow_repo();
        let (c, from) = create(&repo, Some("fix/a"), None).unwrap();
        assert_eq!(from, "origin/main");
        let w = other_base_warning(&repo, &repo, &c, &from).unwrap();
        assert!(
            w.contains("from origin/main, not from your current branch develop")
                && w.contains("--base develop"),
            "{w}"
        );
        sh(&repo, &["switch", "--quiet", "main"]);
        assert_eq!(other_base_warning(&repo, &repo, &c, &from), None);
        sh(&repo, &["switch", "--quiet", "--detach"]);
        assert_eq!(other_base_warning(&repo, &repo, &c, &from), None);
    }

    /// `close` finds a clone by branch or by slug, removes the worktree and
    /// the record, and keeps the branch.
    #[test]
    fn close_by_branch_and_by_slug() {
        let (_t, repo) = repo();
        let (a, _) = create(&repo, Some("feat/a"), None).unwrap();
        let (b, _) = create(&repo, Some("feat/b"), None).unwrap();
        let fa = find(&repo, &repo, Some("feat/a")).unwrap();
        assert_eq!(fa.path, a.path);
        let fb = find(&repo, &repo, Some("feat-b")).unwrap();
        assert_eq!(fb.path, b.path);
        // From inside the clone, no name.
        assert_eq!(find(&repo, &a.path, None).unwrap().branch, "feat/a");
        assert!(find(&repo, &repo, Some("nope")).is_err());
        close(&repo, &fa).unwrap();
        close(&repo, &fb).unwrap();
        assert!(!a.path.exists() && !b.path.exists());
        assert!(list(&repo).unwrap().is_empty());
        assert!(records(&repo).is_empty());
        assert!(branch_exists(&repo, "feat/a") && branch_exists(&repo, "feat/b"));
        assert!(!clones_dir(&repo).exists());
    }

    /// Clones made before (branch `clone/<name>`, no record) are still listed,
    /// recognised and closable by name or branch.
    #[test]
    fn legacy_clone_branches_are_still_clones() {
        let (_t, repo) = repo();
        let p = clones_dir(&repo).join("old");
        sh(
            &repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "clone/old",
                &p.to_string_lossy(),
                "main",
            ],
        );
        assert!(records(&repo).is_empty());
        assert_eq!(clone_of(&p), Some((repo.clone(), "old".into())));
        let l = list(&repo).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].name.as_str(), l[0].branch.as_str()),
            ("old", "clone/old")
        );
        assert_eq!(
            find(&repo, &repo, Some("clone/old")).unwrap().path,
            l[0].path
        );
        let c = find(&repo, &repo, Some("old")).unwrap();
        close(&repo, &c).unwrap();
        assert!(list(&repo).unwrap().is_empty());
        // A worktree elsewhere on another branch is no clone.
        let other = repo.parent().unwrap().join("elsewhere");
        sh(
            &repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "side",
                &other.to_string_lossy(),
                "main",
            ],
        );
        assert_eq!(clone_of(&other), None);
        assert!(list(&repo).unwrap().is_empty());
    }

    fn fake(dir: &Path) -> crate::fakecandi::FakeCandi {
        crate::fakecandi::FakeCandi::start(dir, |method, _| {
            Ok(match method {
                "workspace.list" => json!({"workspaces": []}),
                _ => json!({"type": "ok"}),
            })
        })
    }

    fn clone_in(ws: &str, session: &str, name: &str) -> Clone {
        Clone {
            name: name.into(),
            branch: format!("clone/{name}"),
            base: None,
            path: "/nowhere".into(),
            session: Some(session.into()),
            workspace: Some(ws.into()),
        }
    }

    /// Closing a clone closes its workspace only: the parent's (w1), another
    /// project's (w2) and the other clone's (w4) are never named, and the
    /// shared server keeps running.
    #[test]
    fn close_removes_only_the_clone_workspace() {
        let d = tempfile::tempdir().unwrap();
        let c = fake(d.path());
        let h = jg_runtime::Candi::with_socket(&c.socket);
        let repo = Path::new("/w/app");
        assert!(close_team(&h, repo, &clone_in("w3", "main", "feat")));
        let reqs = c.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1, "{reqs:?}");
        assert_eq!(reqs[0]["method"], "workspace.close");
        assert_eq!(reqs[0]["params"]["workspace_id"], "w3");
        for other in ["w1", "w2", "w4"] {
            assert!(!reqs.iter().any(|r| r.to_string().contains(other)));
        }
        // Nothing recorded: nothing closed.
        let mut none = clone_in("w3", "main", "feat");
        none.workspace = None;
        assert!(!close_team(&h, repo, &none));
        assert_eq!(c.requests.lock().unwrap().len(), 1);
    }

    /// An older clone in its own `<repo>-<name>` session: that session is
    /// stopped once its last workspace is closed.
    #[test]
    fn close_stops_an_emptied_dedicated_session() {
        let d = tempfile::tempdir().unwrap();
        let c = fake(d.path());
        let h = jg_runtime::Candi::with_socket(&c.socket);
        let repo = Path::new("/w/app");
        assert!(close_team(&h, repo, &clone_in("w1", "app-feat", "feat")));
        assert_eq!(c.calls("server.stop").len(), 1);
    }

    #[test]
    fn layout_beside_the_repo() {
        let repo = Path::new("/w/My Repo");
        assert_eq!(clones_dir(repo), Path::new("/w/My Repo.clones"));
        assert_eq!(session_name(repo, "brisk-otter"), "my-repo-brisk-otter");
    }

    /// The branch team takes the parent's config choice, never a question.
    #[test]
    fn branch_inherits_the_parents_team_config() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let (parent, wt) = (base.join("app"), base.join("app.clones/x"));
        std::fs::create_dir_all(&parent).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        let global = base.join("global.yaml");
        std::fs::write(&global, "agents: []\n").unwrap();
        let g = || Some(global.clone());

        // Nothing anywhere: the lead alone. Only a global file: global.
        assert_eq!(inherited_config(&parent, &wt, None), None);
        assert_eq!(
            inherited_config(&parent, &wt, g()).as_deref(),
            Some("global")
        );

        // The parent's own file: the worktree's copy when it has one,
        // else the parent's file (e.g. not committed).
        let pf = crate::team::path(&parent);
        std::fs::write(&pf, "agents: []\n").unwrap();
        assert_eq!(
            inherited_config(&parent, &wt, g()),
            Some(pf.display().to_string())
        );
        std::fs::write(crate::team::path(&wt), "agents: []\n").unwrap();
        assert_eq!(
            inherited_config(&parent, &wt, g()).as_deref(),
            Some("project")
        );

        // The running parent team's recorded choice wins.
        record(&parent, serde_json::json!({"team_config": global}));
        assert_eq!(
            inherited_config(&parent, &wt, g()).as_deref(),
            Some("global")
        );
        let other = base.join("other.yaml");
        std::fs::write(&other, "agents: []\n").unwrap();
        record(&parent, serde_json::json!({"team_config": other}));
        assert_eq!(
            inherited_config(&parent, &wt, g()),
            Some(other.display().to_string())
        );
        record(&parent, serde_json::json!({"team_config": pf}));
        assert_eq!(
            inherited_config(&parent, &wt, g()).as_deref(),
            Some("project")
        );
    }
}
