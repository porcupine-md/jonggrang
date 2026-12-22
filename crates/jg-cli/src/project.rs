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

/// --root, else $JG_ROOT, else the nearest ancestor containing `.jonggrang/`,
/// else the git toplevel, else the cwd.
pub fn resolve_root(flag: Option<&Path>) -> PathBuf {
    if let Some(r) = flag {
        return absolute(r);
    }
    if let Some(r) = env_nonempty("JG_ROOT") {
        return absolute(Path::new(&r));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Some(found) = find_marker(&cwd) {
        return found;
    }
    git_toplevel(&cwd).unwrap_or(cwd)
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

/// Open the project's ledger and inbox. Refuses before `jonggrang init`.
pub fn open(root: &Path) -> anyhow::Result<Project> {
    if !is_initialised(root) {
        bail!(
            "no jonggrang project at {} (missing .jonggrang/state.db): run `jonggrang init` first",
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
