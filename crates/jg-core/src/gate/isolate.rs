//! Isolated gate re-run.
//!
//! In the shared checkout a gate runs over the whole tree, so it can fail on
//! another task's uncommitted work. When that happens, `finish` runs the gate
//! a second time in an [`IsolatedTree`]: a temporary git worktree at HEAD
//! with only this task's files copied in from the shared tree. If that run
//! passes, the failure was caused by other work and the task is done. If it
//! fails, the failure is the task's own.
//!
//! The worktree is one of a few fixed slots under the repository's git dir
//! (`.git/jg-gate/slot-N`, one per concurrent gate, each held through a
//! lock on `slot-N.lock`), so no tool that scans the shared tree sees it
//! and its path stays the same from gate to gate. (Cargo does not hash
//! workspace packages by absolute path: a copy at another path reuses the
//! same units. What once grew `target/` by ~100 GB a day was the copy's
//! own `.cargo/config.toml` read twice, see
//! [`IsolatedTree::dedupe_cargo_config`].) The slot is reset to HEAD when taken and when the
//! [`IsolatedTree`] is dropped: after the run, on a timeout and on a panic.
//! Only slot worktrees are reset or removed; other worktrees are never
//! touched (no `git worktree prune`).

use super::{cargo_locks, git, git_ok, run_task_gate};
use jg_proto::{Error, GateResult, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn yes() -> bool {
    true
}

fn default_env() -> Vec<String> {
    vec!["CARGO_TARGET_DIR={root}/target".into()]
}

fn default_copy() -> Vec<String> {
    vec![".jonggrang/*.py".into(), ".jonggrang/*.sh".into()]
}

/// The `gate:` block of `jonggrang.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateConfig {
    /// Re-run a failed gate in an isolated copy of the tree. On by default.
    #[serde(default = "yes")]
    pub isolate_on_fail: bool,
    /// Environment for the isolated run. `NAME=VALUE` sets a variable;
    /// `{root}` in VALUE is the shared tree's path. A bare `NAME` keeps its
    /// current value, with a relative path made absolute against the shared
    /// tree. Default: `CARGO_TARGET_DIR={root}/target`, to reuse the build
    /// cache.
    #[serde(default = "default_env")]
    pub isolate_env: Vec<String>,
    /// Globs of untracked or ignored files the gate needs, copied from the
    /// shared tree into the isolated one (a worktree has tracked files only).
    #[serde(default = "default_copy")]
    pub isolate_copy: Vec<String>,
}

impl Default for GateConfig {
    fn default() -> Self {
        GateConfig {
            isolate_on_fail: true,
            isolate_env: default_env(),
            isolate_copy: default_copy(),
        }
    }
}

impl GateConfig {
    pub fn is_default(&self) -> bool {
        *self == GateConfig::default()
    }

    /// The `gate:` block of `<root>/jonggrang.yaml`. Default when the file
    /// or the block is missing, or the block does not parse (the team file
    /// loader reports parse errors; the gate never fails on them).
    pub fn load(root: &Path) -> GateConfig {
        let Ok(text) = std::fs::read_to_string(root.join("jonggrang.yaml")) else {
            return GateConfig::default();
        };
        let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&text) else {
            return GateConfig::default();
        };
        match doc.get("gate") {
            Some(v) if !v.is_null() => serde_yaml::from_value(v.clone()).unwrap_or_default(),
            _ => GateConfig::default(),
        }
    }

    /// The environment of the isolated run, for the shared tree `root`.
    pub fn env_for(&self, root: &Path) -> Vec<(String, String)> {
        let root_s = root.to_string_lossy();
        let mut out = Vec::new();
        for e in &self.isolate_env {
            let e = e.trim();
            if e.is_empty() {
                continue;
            }
            match e.split_once('=') {
                Some((k, v)) => out.push((k.trim().to_string(), v.replace("{root}", &root_s))),
                None => {
                    let Ok(v) = std::env::var(e) else { continue };
                    let p = Path::new(&v);
                    let v = if !v.is_empty() && p.is_relative() {
                        root.join(p).to_string_lossy().into_owned()
                    } else {
                        v
                    };
                    out.push((e.to_string(), v));
                }
            }
        }
        out
    }
}

/// Name of slot `i`'s worktree dir under `.git/jg-gate/`.
fn slot_name(i: usize) -> String {
    format!("slot-{i}")
}

/// The gate-copy base dir, `<git common dir>/jg-gate`.
pub fn gate_base(shared: &Path) -> Result<PathBuf> {
    Ok(abs_git_path(shared, &["rev-parse", "--git-common-dir"])?.join("jg-gate"))
}

/// An isolated gate tree: one of a few fixed slot worktrees
/// (`.git/jg-gate/slot-N`), held through an exclusive lock on
/// `slot-N.lock`. The same paths are reused gate after gate, so cargo
/// (which hashes workspace packages by their source path) reuses its build
/// artifacts and incremental state instead of growing `target/` by one set
/// per gate. A free slot is reset to HEAD when taken and after the gate
/// (on drop: also on a timeout or a panic). A crashed gate's lock goes
/// with its process, so its slot is simply reset by the next gate.
pub struct IsolatedTree {
    shared: PathBuf,
    dir: PathBuf,
    /// Held for the tree's life; dropping it frees the slot.
    _lock: std::fs::File,
}

fn abs_git_path(root: &Path, args: &[&str]) -> Result<PathBuf> {
    let o = git_ok(root, args)?;
    let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    Ok(if p.is_relative() { root.join(p) } else { p })
}

/// Take the first free slot under `base`: its index and held lock file.
fn take_slot(base: &Path, label: &str) -> Result<(usize, std::fs::File)> {
    use std::io::Write;
    for i in 0.. {
        let p = base.join(format!("{}.lock", slot_name(i)));
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&p)
            .map_err(|e| Error::Other(format!("open {}: {e}", p.display())))?;
        match f.try_lock() {
            Ok(()) => {
                // Who holds it, for `jonggrang clean` and humans.
                let _ = f.set_len(0);
                let _ = writeln!(f, "{label} {}", std::process::id());
                return Ok((i, f));
            }
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(Error::Other(format!("lock {}: {e}", p.display())))
            }
        }
    }
    unreachable!("slot indexes are unbounded")
}

/// Whether `dir` is a worktree of the repository whose common dir is
/// `common` (not a leftover dir, not someone else's checkout).
fn is_our_worktree(dir: &Path, common: &Path) -> bool {
    // Without its `.git` file, git run in `dir` would find the main
    // repository's git dir around it instead.
    if !dir.join(".git").is_file() {
        return false;
    }
    let Ok(c) = abs_git_path(dir, &["rev-parse", "--git-common-dir"]) else {
        return false;
    };
    match (c.canonicalize(), common.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Make the slot worktree `dir` hold exactly the commit `head`: tracked
/// files as committed, no untracked or ignored files (but a `target/` at
/// its top, a build cache when the gate builds there). Unchanged files keep
/// their mtimes, so cargo still sees them as fresh.
fn reset_tree(dir: &Path, head: &str) -> Result<()> {
    git_ok(dir, &["checkout", "--detach", "--force", "--quiet", head])?;
    git_ok(dir, &["clean", "-ffdxq", "-e", "/target"])?;
    Ok(())
}

/// Remove a gate worktree `dir` of `shared`: `git worktree remove`, then
/// the dir and its admin dir by hand when that failed. Never
/// `git worktree prune` (it would touch other worktrees).
pub fn remove_tree(shared: &Path, dir: &Path) {
    let admin = if dir.join(".git").is_file() {
        abs_git_path(dir, &["rev-parse", "--absolute-git-dir"]).ok()
    } else {
        None
    };
    let d = dir.to_string_lossy().into_owned();
    let _ = git(shared, &["worktree", "remove", "--force", "--force", &d]);
    if dir.symlink_metadata().is_ok() {
        let _ = std::fs::remove_dir_all(dir);
    }
    if let Some(a) = admin {
        if a.is_dir() && a.parent().and_then(|p| p.file_name()) == Some("worktrees".as_ref()) {
            let _ = std::fs::remove_dir_all(&a);
        }
    }
}

impl IsolatedTree {
    /// Take a free slot worktree under `.git/jg-gate/` and reset it to
    /// HEAD of `shared`. `label` (a task id) is written into the slot's
    /// lock file.
    pub fn create(shared: &Path, label: &str) -> Result<IsolatedTree> {
        let common = abs_git_path(shared, &["rev-parse", "--git-common-dir"])?;
        let base = common.join("jg-gate");
        std::fs::create_dir_all(&base)
            .map_err(|e| Error::Other(format!("create {}: {e}", base.display())))?;
        let (i, lock) = take_slot(&base, label)?;
        let dir = base.join(slot_name(i));
        let head = String::from_utf8_lossy(&git_ok(shared, &["rev-parse", "HEAD"])?.stdout)
            .trim()
            .to_string();
        let reused = is_our_worktree(&dir, &common) && reset_tree(&dir, &head).is_ok();
        if !reused {
            remove_tree(shared, &dir);
            let d = dir.to_string_lossy().into_owned();
            // `-f`: a slot whose dir is gone but is still registered.
            git_ok(
                shared,
                &["worktree", "add", "-f", "--detach", "--quiet", &d, &head],
            )?;
        }
        Ok(IsolatedTree {
            shared: shared.to_path_buf(),
            dir,
            _lock: lock,
        })
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Drop the slot's top-level cargo config files that the shared tree
    /// has byte for byte. The slot lies inside the shared tree, so cargo
    /// (which reads the config of every ancestor dir) would read both
    /// copies: array values such as `rustflags` add up, the flags differ
    /// from the shared tree's, and every unit, crates.io dependencies
    /// included, builds a second time under a new hash. Without its own
    /// copy the slot reads the shared tree's file once, as the shared run
    /// does. Call it after [`IsolatedTree::apply`].
    pub fn dedupe_cargo_config(&self) {
        let (Ok(shared), Ok(dir)) = (self.shared.canonicalize(), self.dir.canonicalize()) else {
            return;
        };
        if !dir.starts_with(&shared) || dir == shared {
            return;
        }
        for rel in [".cargo/config.toml", ".cargo/config"] {
            let mine = self.dir.join(rel);
            let theirs = self.shared.join(rel);
            match (std::fs::read(&mine), std::fs::read(&theirs)) {
                (Ok(a), Ok(b)) if a == b => {
                    let _ = std::fs::remove_file(&mine);
                }
                _ => {}
            }
        }
    }

    /// Copy `paths` (root-relative) from the shared tree: a file or symlink
    /// is copied, a path missing there is deleted here.
    pub fn apply(&self, paths: &[String]) -> Result<()> {
        for p in paths {
            let src = self.shared.join(p);
            let dst = self.dir.join(p);
            copy_one(&src, &dst).map_err(|e| Error::Other(format!("isolate: copy {p}: {e}")))?;
        }
        Ok(())
    }

    /// Copy files matching `globs` that the isolated tree lacks (untracked
    /// or ignored files the gate needs).
    pub fn copy_globs(&self, globs: &[String]) -> Result<()> {
        for g in globs {
            let prefix: Vec<&str> = g
                .split('/')
                .take_while(|c| !c.contains(['*', '?', '[', '{']))
                .collect();
            // A literal path: the whole glob.
            let start = if prefix.len() == g.split('/').count() {
                prefix[..prefix.len().saturating_sub(1)].join("/")
            } else {
                prefix.join("/")
            };
            let mut found = Vec::new();
            walk(&self.shared, &start, 0, &mut found);
            for rel in found {
                if !crate::glob::matches(g, &rel) {
                    continue;
                }
                let dst = self.dir.join(&rel);
                if dst.symlink_metadata().is_ok() {
                    continue;
                }
                copy_one(&self.shared.join(&rel), &dst)
                    .map_err(|e| Error::Other(format!("isolate: copy {rel}: {e}")))?;
            }
        }
        Ok(())
    }

    /// Reset the slot to its HEAD for the next gate; a slot that cannot
    /// be reset is removed (the next gate makes it again).
    fn cleanup(&mut self) {
        if reset_tree(&self.dir, "HEAD").is_err() {
            remove_tree(&self.shared, &self.dir);
        }
    }
}

impl Drop for IsolatedTree {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// A gate dir under `.git/jg-gate/` that `jonggrang clean` removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleGateDir {
    pub path: PathBuf,
    /// Why it is stale, for the report.
    pub why: String,
}

/// Gate dirs nobody uses: per-gate copies of older versions
/// (`<task>-<pid>-<nanos>`) whose process is gone, and free slots that are
/// no longer a worktree of this repository. A slot in use (its lock held)
/// and a healthy free slot are kept: the next gate reuses it.
pub fn stale_gate_dirs(shared: &Path) -> Result<Vec<StaleGateDir>> {
    let common = abs_git_path(shared, &["rev-parse", "--git-common-dir"])?;
    let base = common.join("jg-gate");
    let Ok(rd) = std::fs::read_dir(&base) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(i) = name.strip_prefix("slot-") {
            if i.parse::<usize>().is_err() {
                continue;
            }
            let lock = base.join(format!("{name}.lock"));
            let free = std::fs::OpenOptions::new()
                .write(true)
                .open(&lock)
                .map(|f| f.try_lock().is_ok())
                .unwrap_or(true);
            if free && !is_our_worktree(&path, &common) {
                out.push(StaleGateDir {
                    path,
                    why: "broken slot (not a worktree any more)".into(),
                });
            }
            continue;
        }
        // `<task>-<pid>-<nanos>`: the per-gate copies of older versions.
        let mut parts = name.rsplitn(3, '-');
        let (Some(_nanos), Some(pid), Some(_task)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if !pid_alive(pid) {
            out.push(StaleGateDir {
                path,
                why: format!("old per-gate copy (process {pid} is gone)"),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Whether process `pid` exists, portably (Linux and macOS): `kill(pid, 0)`
/// succeeds, or fails with EPERM (alive, owned by another user). `/proc`
/// does not exist on macOS, so never test for `/proc/<pid>`.
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        if pid <= 0 {
            // 0 and negatives address process groups, not one process.
            return false;
        }
        // SAFETY: signal 0 only checks that the process can be signalled.
        if unsafe { libc::kill(pid, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        // No portable check: treat as alive so nothing live is removed.
        let _ = pid;
        true
    }
}

/// Remove a dir [`stale_gate_dirs`] listed. A slot is removed under its
/// lock, so a gate that took it meanwhile keeps it (false).
pub fn remove_stale_gate_dir(shared: &Path, d: &StaleGateDir) -> bool {
    let name = d.path.file_name().map(|n| n.to_string_lossy().into_owned());
    let _held = match name.as_deref() {
        Some(n) if n.starts_with("slot-") => {
            let lock = d.path.with_file_name(format!("{n}.lock"));
            let f = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock);
            match f {
                Ok(f) if f.try_lock().is_ok() => Some(f),
                _ => return false,
            }
        }
        _ => None,
    };
    remove_tree(shared, &d.path);
    d.path.symlink_metadata().is_err()
}

fn copy_one(src: &Path, dst: &Path) -> std::io::Result<()> {
    match src.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() => {
            let target = std::fs::read_link(src)?;
            if let Some(p) = dst.parent() {
                std::fs::create_dir_all(p)?;
            }
            let _ = std::fs::remove_file(dst);
            std::os::unix::fs::symlink(target, dst)
        }
        Ok(m) if m.is_file() => {
            if let Some(p) = dst.parent() {
                std::fs::create_dir_all(p)?;
            }
            if dst
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink())
            {
                std::fs::remove_file(dst)?;
            }
            std::fs::copy(src, dst).map(|_| ())
        }
        Ok(_) => Ok(()),
        Err(_) => match std::fs::remove_file(dst) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Root-relative regular files under `root/rel`, skipping `.git` and build
/// output.
fn walk(root: &Path, rel: &str, depth: usize, out: &mut Vec<String>) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let child = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if name == ".git" || super::is_build_artifact(&child) {
                continue;
            }
            walk(root, &child, depth + 1, out);
        } else if ft.is_file() {
            out.push(child);
        }
    }
}

/// Run `cmd` in an isolated tree holding HEAD plus `own` (this task's files,
/// root-relative) as they are in the shared tree `root`. The `Cargo.lock`
/// next to a changed `Cargo.toml` comes along. The slot is reset and freed
/// before this returns, also when the gate times out.
pub fn run_isolated(
    root: &Path,
    label: &str,
    cmd: &str,
    timeout: Duration,
    own: &[String],
    cfg: &GateConfig,
) -> Result<GateResult> {
    let tree = IsolatedTree::create(root, label)?;
    let mut paths = own.to_vec();
    paths.extend(cargo_locks(root, own));
    tree.apply(&paths)?;
    tree.copy_globs(&cfg.isolate_copy)?;
    tree.dedupe_cargo_config();
    let env = cfg.env_for(root);
    let r = run_task_gate(root, tree.path(), label, "isolated", cmd, timeout, &env);
    drop(tree);
    r
}

/// Changed files outside this task (`own`), each as `path` or
/// `path (task tN)` when a lease in `foreign` (glob, task id) covers it,
/// and the task ids that hold them.
pub fn dirty_outside(
    changed: &[String],
    own: &[String],
    foreign: &[(String, String)],
) -> (Vec<String>, Vec<String>) {
    let mut dirty = Vec::new();
    let mut holders: Vec<String> = Vec::new();
    for p in changed {
        if own.contains(p) || p.starts_with(".jonggrang/") {
            continue;
        }
        match foreign.iter().find(|(g, _)| crate::glob::matches(g, p)) {
            Some((_, t)) => {
                dirty.push(format!("{p} (task {t})"));
                if !holders.contains(t) {
                    holders.push(t.clone());
                }
            }
            None => dirty.push(p.clone()),
        }
    }
    (dirty, holders)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pid_alive_portable() {
        assert!(super::pid_alive(std::process::id()));
        assert!(!super::pid_alive(0));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!super::pid_alive(pid));
    }

    use super::*;

    #[test]
    fn config_defaults_and_env() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(GateConfig::load(d.path()), GateConfig::default());
        std::fs::write(
            d.path().join("jonggrang.yaml"),
            "agents: []\ngate:\n  isolate_on_fail: false\n  isolate_env: [\"X={root}/t\", JG_NO_SUCH_VAR_X]\n",
        )
        .unwrap();
        let c = GateConfig::load(d.path());
        assert!(!c.isolate_on_fail);
        assert_eq!(c.isolate_copy, default_copy());
        let env = c.env_for(Path::new("/r"));
        assert_eq!(env, vec![("X".to_string(), "/r/t".to_string())]);
    }

    #[test]
    fn dirty_names_holders() {
        let changed = vec!["a.rs".to_string(), "b.rs".into(), "c.rs".into()];
        let (dirty, holders) =
            dirty_outside(&changed, &["a.rs".into()], &[("b.rs".into(), "t2".into())]);
        assert_eq!(dirty, vec!["b.rs (task t2)", "c.rs"]);
        assert_eq!(holders, vec!["t2"]);
    }
}
