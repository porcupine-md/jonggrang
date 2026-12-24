//! Root resolution, identity and the opened project (ledger + inbox).
use anyhow::{bail, Context};
use jg_core::SqliteLedger;
use jg_link::SqliteInbox;
use std::path::{Path, PathBuf};

pub struct Project {
    pub root: PathBuf,
    pub ledger: SqliteLedger,
    pub inbox: SqliteInbox,
}

impl Project {
    /// Directory name of the project, for labels.
    pub fn name(&self) -> String {
        project_name(&self.root)
    }
}

pub fn project_name(root: &Path) -> String {
    let r = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    r.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into())
}

fn env_nonempty(k: &str) -> Option<String> {
    std::env::var(k)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// --root, else $JG_ROOT, else [`pick_root`] for the cwd.
pub fn resolve_root(flag: Option<&Path>) -> PathBuf {
    if let Some(r) = flag {
        return absolute(r);
    }
    if let Some(r) = env_nonempty("JG_ROOT") {
        return absolute(Path::new(&r));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    pick_root(&cwd, git_toplevel(&cwd).as_deref())
}

/// `up` without `--root`: refuse when `$JG_ROOT` names a different project
/// than the one found from the cwd. A command typed in an agent pane of
/// project A (which exports `JG_ROOT=A`) while `cd`'d into project B would
/// otherwise start A's team. A cwd outside any project (no `.jonggrang/`, no
/// git repository) is fine: `$JG_ROOT` is then the only hint.
pub fn check_env_root_matches_cwd() -> anyhow::Result<()> {
    let Some(env_root) = env_nonempty("JG_ROOT") else {
        return Ok(());
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    env_root_conflict(
        &absolute(Path::new(&env_root)),
        &cwd,
        git_toplevel(&cwd).as_deref(),
    )
}

/// The check behind [`check_env_root_matches_cwd`], without the process env.
pub fn env_root_conflict(
    env_root: &Path,
    cwd: &Path,
    toplevel: Option<&Path>,
) -> anyhow::Result<()> {
    if find_marker(cwd).is_none() && toplevel.is_none() {
        return Ok(());
    }
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let here = canon(&pick_root(cwd, toplevel));
    let env_root = canon(env_root);
    if here != env_root {
        bail!(
            "$JG_ROOT is {} but the current directory belongs to project {}: \
             pass --root {} (or --root {}) to say which one to start",
            env_root.display(),
            here.display(),
            here.display(),
            env_root.display()
        );
    }
    Ok(())
}

/// The project root for `cwd`: the nearest ancestor containing
/// `.jonggrang/` that is not above the git toplevel of `cwd` (a parent
/// folder's project must not swallow a repository nested in it), else the
/// git toplevel, else `cwd`.
pub fn pick_root(cwd: &Path, toplevel: Option<&Path>) -> PathBuf {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let top = toplevel.map(canon);
    let marker = find_marker(cwd).filter(|m| match &top {
        Some(t) => canon(m).starts_with(t),
        None => true,
    });
    marker
        .or_else(|| toplevel.map(Path::to_path_buf))
        .unwrap_or_else(|| cwd.to_path_buf())
}

/// Nearest ancestor (including `dir`) containing `.jonggrang/`.
pub fn find_marker(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join(".jonggrang").is_dir())
        .map(Path::to_path_buf)
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|c| c.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

pub fn git_toplevel(dir: &Path) -> Option<PathBuf> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then(|| PathBuf::from(s))
}

pub fn is_initialised(root: &Path) -> bool {
    jg_core::db_path(root).is_file()
}

/// Open the project's ledger and inbox. Refuses before `jonggrang up` set it up.
pub fn open(root: &Path) -> anyhow::Result<Project> {
    if !is_initialised(root) {
        bail!(
            "no jonggrang project at {} (missing .jonggrang/state.db): run `jonggrang up` first",
            root.display()
        );
    }
    open_unchecked(root)
}

/// Open (creating the database if needed).
pub fn open_unchecked(root: &Path) -> anyhow::Result<Project> {
    let ledger = SqliteLedger::open(root).context("open ledger")?;
    let inbox = SqliteInbox::open(root).context("open inbox")?;
    Ok(Project {
        root: root.to_path_buf(),
        ledger,
        inbox,
    })
}

/// --agent, else $JG_AGENT.
pub fn agent_opt(flag: Option<String>) -> Option<String> {
    flag.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| env_nonempty("JG_AGENT"))
}

pub fn agent_required(flag: Option<String>) -> anyhow::Result<String> {
    agent_opt(flag).context("no agent: pass --agent <name> or set JG_AGENT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_is_never_above_the_git_toplevel() {
        let t = tempfile::tempdir().unwrap();
        let outer = t.path().canonicalize().unwrap();
        // outer/.jonggrang (an unrelated project) / repo (git, no marker).
        std::fs::create_dir_all(outer.join(".jonggrang")).unwrap();
        let repo = outer.join("repo");
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        let sub = repo.join("src/deep");
        assert_eq!(pick_root(&sub, Some(&repo)), repo);
        assert_eq!(pick_root(&repo, Some(&repo)), repo);
        // A marker inside the repository wins (nearest first).
        std::fs::create_dir_all(repo.join(".jonggrang")).unwrap();
        assert_eq!(pick_root(&sub, Some(&repo)), repo);
        std::fs::create_dir_all(repo.join("src/.jonggrang")).unwrap();
        assert_eq!(pick_root(&sub, Some(&repo)), repo.join("src"));
        // No git: the nearest marker anywhere, else the cwd.
        let plain = outer.join("plain/x");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(pick_root(&plain, None), outer);
        let lone = tempfile::tempdir().unwrap();
        assert_eq!(pick_root(lone.path(), None), lone.path());
    }

    #[test]
    fn env_root_must_match_the_cwd_project() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let a = base.join("a");
        let b = base.join("b");
        let none = base.join("none");
        for d in [&a, &b] {
            std::fs::create_dir_all(d.join(".jonggrang")).unwrap();
            std::fs::create_dir_all(d.join("src")).unwrap();
        }
        std::fs::create_dir_all(&none).unwrap();
        // Same project, from its root or below it.
        assert!(env_root_conflict(&a, &a, None).is_ok());
        assert!(env_root_conflict(&a, &a.join("src"), None).is_ok());
        // Another project: refused, naming both paths and --root.
        let e = env_root_conflict(&a, &b.join("src"), None)
            .unwrap_err()
            .to_string();
        assert!(e.contains(&a.display().to_string()), "{e}");
        assert!(e.contains(&b.display().to_string()), "{e}");
        assert!(e.contains("--root"), "{e}");
        // A git repository counts as a project too.
        assert!(env_root_conflict(&a, &none, Some(&none)).is_err());
        // No project at the cwd: $JG_ROOT decides.
        assert!(env_root_conflict(&a, &none, None).is_ok());
    }

    #[test]
    fn real_git_toplevel() {
        let t = tempfile::tempdir().unwrap();
        let outer = t.path().canonicalize().unwrap();
        std::fs::create_dir_all(outer.join(".jonggrang")).unwrap();
        let repo = outer.join("repo");
        std::fs::create_dir_all(repo.join("a")).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let cwd = repo.join("a");
        assert_eq!(pick_root(&cwd, git_toplevel(&cwd).as_deref()), repo);
    }
}
