//! bash-guard support: `git status` snapshots around a Bash command.
//!
//! pre_tool stores, per agent and tool call, every path `git status` reports
//! (dirty, deleted or untracked, including files in untracked directories)
//! with its size and mtime, in `.jonggrang/bash/<agent>.<key>.json`.
//! post_tool takes a second snapshot; a path changed during the command when
//! it is new in the list or its status/size/mtime differ.
//!
//! Limits: only git-visible changes (ignored files are invisible), paths that
//! became clean (equal to HEAD again) are not reported, and a change made by
//! another process during the command is indistinguishable from one the
//! command made (see `decide::bash_guard` for how that is handled).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

type Snap = BTreeMap<String, (String, u64, i64)>;

/// Snapshot files older than this are removed (their post_tool never came).
const STALE: Duration = Duration::from_secs(3600);

fn dir(root: &Path) -> PathBuf {
    root.join(".jonggrang").join("bash")
}

fn safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn file(root: &Path, agent: &str, key: &str) -> PathBuf {
    dir(root).join(format!("{}.{}.json", safe(agent), safe(key)))
}

/// `git status` of `root` as path -> (XY, size, mtime ns). None when `root`
/// is not a git work tree.
pub fn snapshot(root: &Path) -> Option<Snap> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--ignore-submodules",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    let mut out = Snap::new();
    for e in o.stdout.split(|b| *b == 0) {
        if e.len() < 4 {
            continue;
        }
        let xy = String::from_utf8_lossy(&e[..2]).into_owned();
        let path = String::from_utf8_lossy(&e[3..]).into_owned();
        if path == ".jonggrang" || path.starts_with(".jonggrang/") {
            continue;
        }
        let (len, mtime) = match std::fs::symlink_metadata(root.join(&path)) {
            Ok(m) => (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as i64)
                    .unwrap_or(0),
            ),
            Err(_) => (0, -1),
        };
        out.insert(path, (xy, len, mtime));
    }
    Some(out)
}

/// pre_tool: store the snapshot for (agent, key). No-op outside git.
pub fn save_pre(root: &Path, agent: &str, key: &str) -> std::io::Result<()> {
    let Some(snap) = snapshot(root) else {
        return Ok(());
    };
    let d = dir(root);
    std::fs::create_dir_all(&d)?;
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > STALE);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let body = serde_json::to_vec(&snap).map_err(std::io::Error::other)?;
    std::fs::write(file(root, agent, key), body)
}

/// post_tool: paths that changed since the pre snapshot for (agent, key),
/// sorted. None when there is no pre snapshot (or no git). The snapshot file
/// is consumed.
pub fn changed_since_pre(
    root: &Path,
    agent: &str,
    key: &str,
) -> std::io::Result<Option<Vec<String>>> {
    let f = file(root, agent, key);
    let pre: Snap = match std::fs::read(&f) {
        Ok(b) => serde_json::from_slice(&b).map_err(std::io::Error::other)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let _ = std::fs::remove_file(&f);
    let Some(post) = snapshot(root) else {
        return Ok(None);
    };
    Ok(Some(
        post.into_iter()
            .filter(|(p, v)| pre.get(p) != Some(v))
            .map(|(p, _)| p)
            .collect(),
    ))
}

/// Content of `path` at HEAD; None when not in HEAD (new/untracked file).
pub fn head_content(root: &Path, path: &str) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &format!("HEAD:{path}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Does `command` name `path`: the path itself, its file name, or one of its
/// parent directories (as `a/b`, at least two components)?
pub fn mentions(command: &str, path: &str) -> bool {
    if command.contains(path) {
        return true;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(name) = parts.last() {
        if name.len() >= 3 && command.contains(name) {
            return true;
        }
    }
    (2..parts.len()).any(|n| command.contains(&parts[..n].join("/")))
}

/// Paths that are build or tool output, never source: skipped by the Bash
/// guard even when they are not git-ignored.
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

#[cfg(test)]
mod artifact_tests {
    use super::is_build_artifact;

    #[test]
    fn build_output_is_skipped_but_sources_are_not() {
        for p in [
            "todo/__pycache__/cli.cpython-314.pyc",
            "node_modules/x/index.js",
            "target/debug/a",
            "app.log",
        ] {
            assert!(is_build_artifact(p), "{p}");
        }
        for p in ["todo/cli.py", "src/build.rs", "docs/targets.md", "dist.md"] {
            assert!(!is_build_artifact(p), "{p}");
        }
    }
}
