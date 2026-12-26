//! Isolated gate re-run.
//!
//! In the shared checkout a gate runs over the whole tree, so it can fail on
//! another task's uncommitted work. When that happens, `finish` runs the gate
//! a second time in an [`IsolatedTree`]: a temporary git worktree at HEAD
//! with only this task's files copied in from the shared tree. If that run
//! passes, the failure was caused by other work and the task is done. If it
//! fails, the failure is the task's own.
//!
//! The worktree lives under the repository's git dir (`.git/jg-gate/`), so
//! no tool that scans the shared tree sees it. It is removed when the
//! [`IsolatedTree`] is dropped: after the run, on a timeout and on a panic.
//! Only the worktree this module made is removed; other worktrees are never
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

/// A temporary git worktree at HEAD, removed on drop.
pub struct IsolatedTree {
    shared: PathBuf,
    dir: PathBuf,
    /// The worktree's admin dir (`.git/worktrees/<name>`), once created.
    admin: Option<PathBuf>,
}

fn abs_git_path(root: &Path, args: &[&str]) -> Result<PathBuf> {
    let o = git_ok(root, args)?;
    let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    Ok(if p.is_relative() { root.join(p) } else { p })
}

impl IsolatedTree {
    /// Add a detached worktree at HEAD under `.git/jg-gate/`. `label` (a
    /// task id) goes into its name.
    pub fn create(shared: &Path, label: &str) -> Result<IsolatedTree> {
        let common = abs_git_path(shared, &["rev-parse", "--git-common-dir"])?;
        let base = common.join("jg-gate");
        std::fs::create_dir_all(&base)
            .map_err(|e| Error::Other(format!("create {}: {e}", base.display())))?;
        let safe: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let dir = base.join(format!("{safe}-{}-{nanos}", std::process::id()));
        // The guard exists before `git worktree add`, so a half-made tree is
        // cleaned up too.
        let mut tree = IsolatedTree {
            shared: shared.to_path_buf(),
            dir,
            admin: None,
        };
        let d = tree.dir.to_string_lossy().into_owned();
        git_ok(
            shared,
            &["worktree", "add", "--detach", "--quiet", &d, "HEAD"],
        )?;
        tree.admin = abs_git_path(&tree.dir, &["rev-parse", "--absolute-git-dir"]).ok();
        Ok(tree)
    }

    pub fn path(&self) -> &Path {
        &self.dir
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

    fn cleanup(&mut self) {
        let d = self.dir.to_string_lossy().into_owned();
        let _ = git(
            &self.shared,
            &["worktree", "remove", "--force", "--force", &d],
        );
        if self.dir.symlink_metadata().is_ok() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
        // `worktree remove` drops the admin dir. If it failed, drop ours by
        // hand (never `git worktree prune`: it would touch other worktrees).
        if let Some(a) = self.admin.take() {
            if a.is_dir() && a.parent().and_then(|p| p.file_name()) == Some("worktrees".as_ref()) {
                let _ = std::fs::remove_dir_all(&a);
            }
        }
    }
}

impl Drop for IsolatedTree {
    fn drop(&mut self) {
        self.cleanup();
    }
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
/// next to a changed `Cargo.toml` comes along. The tree is removed before
/// this returns, also when the gate times out.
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
