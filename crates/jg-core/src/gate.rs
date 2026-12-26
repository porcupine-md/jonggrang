//! Gate runner and git commit of a task's touched paths.

use jg_proto::{Error, GateResult, Result};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

pub mod isolate;
mod merge;
mod rerun;
pub mod summary;
pub use isolate::{GateConfig, IsolatedTree};
pub use merge::{commit_merge, merge_in_progress};
pub use rerun::{decided_by, isolated_line, rerun_line, EVENT as ISOLATED_EVENT};

pub const GATE_TIMEOUT: Duration = Duration::from_secs(600);
pub const TAIL_BYTES: usize = 4096;

fn tail(buf: &[u8]) -> String {
    let start = buf.len().saturating_sub(TAIL_BYTES);
    String::from_utf8_lossy(&buf[start..]).into_owned()
}

/// Run `sh -c <cmd>` in `root`; combined stdout+stderr, last 4 KiB kept.
pub fn run_gate(root: &Path, cmd: &str, timeout: Duration) -> Result<GateResult> {
    run_gate_env(root, cmd, timeout, &[])
}

/// [`run_gate`] with extra environment variables.
pub fn run_gate_env(
    root: &Path,
    cmd: &str,
    timeout: Duration,
    env: &[(String, String)],
) -> Result<GateResult> {
    let r = run_raw(root, cmd, timeout, env)?;
    Ok(GateResult {
        passed: r.passed(),
        output: tail(&r.output),
        ..Default::default()
    })
}

/// Run `task`'s gate in `dir` (the shared tree or an isolated copy). A pass
/// keeps the last 4 KiB as [`run_gate`] does. A failure saves the full
/// output to `<root>/.jonggrang/gates/<task>-<n>.log` and returns a short
/// summary ([`summary::summarize`]) as the output. `run` names the run in
/// the log header (`shared`, `isolated`).
pub fn run_task_gate(
    root: &Path,
    dir: &Path,
    task: &str,
    run: &str,
    cmd: &str,
    timeout: Duration,
    env: &[(String, String)],
) -> Result<GateResult> {
    let r = run_raw(dir, cmd, timeout, env)?;
    let passed = r.passed();
    let output = if passed {
        tail(&r.output)
    } else {
        let header = format!(
            "# jonggrang gate of task {task} ({run} run in {})\n# $ {}\n# {}\n",
            dir.display(),
            cmd.lines().collect::<Vec<_>>().join(" ; "),
            r.exit
        );
        let log = summary::save_log(root, task, &header, &r.output);
        summary::summarize(cmd, r.exit, &r.output, log.as_deref())
    };
    Ok(GateResult {
        passed,
        output,
        ..Default::default()
    })
}

/// Most output kept in memory for the log; beyond it the start is dropped.
pub const FULL_BYTES: usize = 64 << 20;

struct RawRun {
    exit: summary::Exit,
    /// Combined output, at most [`FULL_BYTES`] (plus the timeout note).
    output: Vec<u8>,
}

impl RawRun {
    fn passed(&self) -> bool {
        self.exit == summary::Exit::Code(0)
    }
}

fn run_raw(root: &Path, cmd: &str, timeout: Duration, env: &[(String, String)]) -> Result<RawRun> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(format!("exec 2>&1\n{cmd}"))
        .current_dir(root)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| Error::Other(format!("gate: spawn sh: {e}")))?;
    let mut out = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut keep: Vec<u8> = Vec::new();
        let mut dropped = 0usize;
        let mut chunk = [0u8; 8192];
        loop {
            match out.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    keep.extend_from_slice(&chunk[..n]);
                    if keep.len() > FULL_BYTES + FULL_BYTES / 4 {
                        let cut = keep.len() - FULL_BYTES;
                        dropped += cut;
                        keep.drain(..cut);
                    }
                }
            }
        }
        if dropped > 0 {
            let mut v = format!("[first {dropped} bytes of output dropped]\n").into_bytes();
            v.extend_from_slice(&keep);
            keep = v;
        }
        keep
    });
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() >= deadline => {
                timed_out = true;
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(Error::Other(format!("gate: wait: {e}"))),
        }
    };
    let mut output = reader.join().unwrap_or_default();
    let exit = if timed_out {
        output.extend_from_slice(
            format!("\n[gate timed out after {}s]\n", timeout.as_secs()).as_bytes(),
        );
        summary::Exit::TimedOut(timeout.as_secs())
    } else {
        match status.and_then(|s| s.code()) {
            Some(c) => summary::Exit::Code(c),
            None => summary::Exit::Signal,
        }
    };
    Ok(RawRun { exit, output })
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::Other(format!("git {}: {e}", args.first().unwrap_or(&""))))
}

pub(crate) fn git_ok(root: &Path, args: &[&str]) -> Result<Output> {
    let o = git(root, args)?;
    if !o.status.success() {
        return Err(Error::Other(format!(
            "git {} failed: {}{}",
            args.join(" "),
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )));
    }
    Ok(o)
}

pub fn is_work_tree(root: &Path) -> bool {
    git(root, &["rev-parse", "--is-inside-work-tree"])
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false)
}

fn has_config(root: &Path, key: &str) -> bool {
    git(root, &["config", key])
        .map(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
        .unwrap_or(false)
}

/// How long a commit waits for `.git/index.lock` held by another git process
/// (an agent's own `git` in Bash, an editor, ...).
pub const INDEX_LOCK_WAIT: Duration = Duration::from_secs(10);

/// Is this a failure caused by another git process holding the index lock?
fn index_locked(o: &Output) -> bool {
    !o.status.success() && String::from_utf8_lossy(&o.stderr).contains("index.lock")
}

/// Like [`git_ok`], but retries while `.git/index.lock` is held, for up to
/// `wait`.
fn git_retry(root: &Path, args: &[&str], wait: Duration) -> Result<Output> {
    let deadline = Instant::now() + wait;
    loop {
        let o = git(root, args)?;
        if index_locked(&o) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if !o.status.success() {
            return Err(Error::Other(format!(
                "git {} failed: {}{}",
                args.join(" "),
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )));
        }
        return Ok(o);
    }
}

/// Exclusive per-project commit lock: `<root>/.jonggrang/commit.lock`
/// (flock; released when the returned file is dropped, also on crash).
pub fn commit_lock(root: &Path) -> Result<std::fs::File> {
    let dir = root.join(".jonggrang");
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Other(format!("create {}: {e}", dir.display())))?;
    let path = dir.join("commit.lock");
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| Error::Other(format!("open {}: {e}", path.display())))?;
    f.lock()
        .map_err(|e| Error::Other(format!("lock {}: {e}", path.display())))?;
    Ok(f)
}

/// Commit exactly `paths` (root-relative). Returns the short sha, or None
/// when there is nothing to commit.
///
/// Commits of one project are serialised by [`commit_lock`], and every git
/// call that touches the index retries for up to [`INDEX_LOCK_WAIT`] while
/// another git process holds `.git/index.lock`. If the commit still fails,
/// the paths staged here are unstaged again (`git reset -- <paths>`), so a
/// failed `done` leaves the index as it found it (modulo paths the user had
/// staged themselves) and can simply be re-run.
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<Option<String>> {
    commit_paths_wait(root, paths, message, INDEX_LOCK_WAIT)
}

/// [`commit_paths`] with an explicit index-lock wait (tests).
pub fn commit_paths_wait(
    root: &Path,
    paths: &[String],
    message: &str,
    wait: Duration,
) -> Result<Option<String>> {
    let _lock = commit_lock(root)?;
    let locks = cargo_locks(root, paths);
    let mut keep: Vec<&str> = Vec::new();
    // Paths whose deletion is already staged (in HEAD, gone from the index and
    // the worktree): `git add` rejects them, but `git commit -- p` commits them.
    let mut staged_gone: Vec<&str> = Vec::new();
    for p in paths.iter().chain(&locks) {
        if keep.contains(&p.as_str()) {
            continue;
        }
        let exists = root.join(p).symlink_metadata().is_ok();
        let in_index = !exists && non_empty(root, &["ls-files", "--", p]);
        let in_head =
            !exists && !in_index && non_empty(root, &["ls-tree", "--name-only", "HEAD", "--", p]);
        if !exists && !in_index && !in_head {
            continue;
        }
        let ignored = git(root, &["check-ignore", "-q", "--", p])
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ignored || in_head {
            keep.push(p);
            if in_head {
                staged_gone.push(p);
            }
        }
    }
    if keep.is_empty() {
        return Ok(None);
    }
    let add_paths: Vec<&str> = keep
        .iter()
        .copied()
        .filter(|p| !staged_gone.contains(p))
        .collect();
    if !add_paths.is_empty() {
        let mut add = vec!["add", "-A", "--"];
        add.extend(&add_paths);
        git_retry(root, &add, wait)?;
    }
    let r = commit_staged(root, &keep, message, wait);
    if r.is_err() {
        // A deletion that was staged before we started stays staged.
        unstage(root, &add_paths, wait);
    }
    r
}

/// Does `git <args>` succeed with non-empty output?
fn non_empty(root: &Path, args: &[&str]) -> bool {
    git(root, args)
        .map(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
        .unwrap_or(false)
}

/// The diff of commit `sha` (`git show`, no message), or None when `sha` is
/// not a commit of this repo. Project memory nodes (`.jonggrang/memory/`)
/// come last, after the code.
pub fn commit_diff(root: &Path, sha: &str) -> Option<String> {
    if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let spec = format!("{sha}^{{commit}}");
    if !git(root, &["rev-parse", "-q", "--verify", &spec])
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return None;
    }
    let show = |paths: &[&str]| -> Option<String> {
        let mut args = vec![
            "show",
            "--format=",
            "--no-color",
            "--no-ext-diff",
            "--no-renames",
            sha,
            "--",
        ];
        args.extend(paths);
        let o = git(root, &args).ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let mem_exclude = format!(":(exclude){}", crate::memory::MEMORY_DIR);
    let mut out = show(&[".", &mem_exclude])?;
    out.push_str(&show(&[crate::memory::MEMORY_DIR])?);
    Some(out)
}

/// The content of `path` in HEAD, or None when HEAD has no such file.
pub fn head_blob(root: &Path, path: &str) -> Option<Vec<u8>> {
    let o = git(root, &["show", &format!("HEAD:./{path}")]).ok()?;
    o.status.success().then_some(o.stdout)
}

/// Which of `paths` git tracks (in the index). One `git ls-files` call.
pub fn tracked_paths(root: &Path, paths: &[String]) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    if paths.is_empty() {
        return out;
    }
    // Literal: a touched path is a file name, never a pathspec pattern.
    let mut args = vec!["--literal-pathspecs", "ls-files", "-z", "--"];
    args.extend(paths.iter().map(String::as_str));
    if let Ok(o) = git(root, &args) {
        if o.status.success() {
            for p in o.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
                out.insert(String::from_utf8_lossy(p).into_owned());
            }
        }
    }
    out
}

/// Every path with a change git can see, root-relative: tracked paths that
/// differ from HEAD in the worktree or the index (modified, added, deleted,
/// already-staged `git rm` included), index entries changed or missing in the
/// worktree, and untracked files that are neither ignored nor build output
/// ([`is_build_artifact`]). task_done commits those under the task's own
/// leases even when no hook recorded them as touched. Empty outside a work tree.
pub fn changed_paths(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let lists: [&[&str]; 3] = [
        &[
            "diff",
            "-z",
            "--relative",
            "--name-only",
            "--no-renames",
            "HEAD",
            "--",
        ],
        // Without a HEAD (no commit yet) the diff above fails; these still work.
        &["ls-files", "-z", "--modified", "--deleted"],
        &["ls-files", "-z", "--others", "--exclude-standard"],
    ];
    for (i, args) in lists.iter().enumerate() {
        let Ok(o) = git(root, args) else { continue };
        if !o.status.success() {
            continue;
        }
        for p in o.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            let p = String::from_utf8_lossy(p).into_owned();
            // Untracked build output is a side effect of running the gate.
            if i == 2 && is_build_artifact(&p) {
                continue;
            }
            if seen.insert(p.clone()) {
                out.push(p);
            }
        }
    }
    out
}

/// Build output that a project forgot to ignore (bytecode, deps, dist dirs).
/// Mirrors `is_build_artifact` in jg-hook's bashwatch (jg-hook does not
/// depend on jg-core); keep the two lists in step.
pub fn is_build_artifact(path: &str) -> bool {
    const DIRS: &[&str] = &[
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".tox",
        ".venv",
        "node_modules",
        ".next",
        ".nuxt",
        ".turbo",
        ".parcel-cache",
        "dist",
        "build",
        "target",
        "coverage",
        ".gradle",
        ".DS_Store",
    ];
    const EXTS: &[&str] = &[
        ".pyc", ".pyo", ".o", ".obj", ".class", ".so", ".dylib", ".log",
    ];
    path.split('/').any(|seg| DIRS.contains(&seg)) || EXTS.iter().any(|e| path.ends_with(e))
}

/// Cargo writes `Cargo.lock` itself when a `Cargo.toml` dependency changes,
/// so the hooks never attribute it to the task. For each touched
/// `Cargo.toml`, the nearest `Cargo.lock` at or above it (inside `root`) is
/// added when git shows it changed (or untracked) and it isn't listed yet.
pub(crate) fn cargo_locks(root: &Path, paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let p = Path::new(p);
        if p.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml") {
            continue;
        }
        let lock = p
            .ancestors()
            .skip(1)
            .map(|d| d.join("Cargo.lock"))
            .find(|l| root.join(l).is_file());
        let Some(lock) = lock.and_then(|l| l.to_str().map(str::to_string)) else {
            continue;
        };
        if paths.contains(&lock) || out.contains(&lock) {
            continue;
        }
        let dirty = git(root, &["status", "--porcelain", "--", &lock])
            .map(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
            .unwrap_or(false);
        if dirty {
            out.push(lock);
        }
    }
    out
}

fn commit_staged(
    root: &Path,
    keep: &[&str],
    message: &str,
    wait: Duration,
) -> Result<Option<String>> {
    let mut diff = vec!["diff", "--cached", "--quiet", "--"];
    diff.extend(keep);
    if git(root, &diff)?.status.success() {
        return Ok(None);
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
    commit.extend(["commit", "-q", "-m", message, "--"]);
    commit.extend(keep);
    git_retry(root, &commit, wait)?;
    let o = git_ok(root, &["rev-parse", "--short", "HEAD"])?;
    Ok(Some(String::from_utf8_lossy(&o.stdout).trim().to_string()))
}

/// Best effort: take `keep` out of the index again after a failed commit.
fn unstage(root: &Path, keep: &[&str], wait: Duration) {
    let has_head = git(root, &["rev-parse", "-q", "--verify", "HEAD"])
        .map(|o| o.status.success())
        .unwrap_or(false);
    let mut args: Vec<&str> = if has_head {
        vec!["reset", "-q", "--"]
    } else {
        vec!["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--"]
    };
    args.extend(keep);
    let _ = git_retry(root, &args, wait);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_pass_fail_tail_timeout() {
        let d = tempfile::tempdir().unwrap();
        let r = run_gate(d.path(), "echo out; echo err >&2", GATE_TIMEOUT).unwrap();
        assert!(r.passed);
        assert!(r.output.contains("out") && r.output.contains("err"));
        let r = run_gate(d.path(), "echo bad; exit 3", GATE_TIMEOUT).unwrap();
        assert!(!r.passed);
        assert_eq!(r.output.trim(), "bad");
        let r = run_gate(d.path(), "yes x | head -c 20000; echo END", GATE_TIMEOUT).unwrap();
        assert!(r.output.len() <= TAIL_BYTES && r.output.ends_with("END\n"));
        let t = Instant::now();
        let r = run_gate(d.path(), "sleep 30", Duration::from_millis(300)).unwrap();
        assert!(!r.passed && r.output.contains("timed out"));
        assert!(t.elapsed() < Duration::from_secs(10));
    }
}
