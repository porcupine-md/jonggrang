//! `jonggrang clone`: an isolated team on a fresh branch worktree.
//!
//! `clone [name]` fetches, then adds a git worktree outside the repository at
//! `<repo-parent>/<repo>.clones/<name>` on a new branch `clone/<name>` based
//! on the latest main branch (origin's HEAD branch after the fetch; without
//! a remote, local `main` / `master`). The clone is its own project: a fresh
//! `.jonggrang/` ledger (the committed memory comes with the checkout). Its
//! team is a new workspace `<repo>:<name>` in the session the user is in
//! (`$CANDI_SESSION`, else the parent project's live session, else the
//! parent's default session), started by [`crate::orchestrate::up`] with the
//! same team config resolution as `up` (see [`crate::runtime::up_place`]).
//! The clone's runtime.json records that session and workspace. `--session`
//! opts into another session.
//!
//! `clone list` shows the clones and their workspaces; `clone close [name]`
//! pushes the branch or (after a warning) drops the worktree, then closes
//! the clone's workspace, and only that one. The branch always stays in the
//! repository.
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::{Args, Subcommand};
use serde_json::json;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Branch prefix of every clone.
pub const BRANCH_PREFIX: &str = "clone/";

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct CloneArgs {
    #[command(subcommand)]
    pub cmd: Option<CloneCmd>,
    /// Clone name: branch `clone/<name>`, folder `<repo>.clones/<name>`,
    /// workspace `<repo>:<name>`. Default: a short generated name.
    pub name: Option<String>,
    /// Create the worktree (and its .jonggrang/) but start no team.
    #[arg(long)]
    pub no_team: bool,
    #[command(flatten)]
    pub up: crate::orchestrate::UpArgs,
}

#[derive(Subcommand)]
pub enum CloneCmd {
    /// Clones of this repository: name, branch, path, workspace (live?)
    List,
    /// Push the clone's branch or drop its changes, then close its
    /// workspace (stopping its team) and remove the worktree (the branch
    /// stays). No name: the clone you are in.
    Close(CloseArgs),
}

#[derive(Args)]
pub struct CloseArgs {
    /// Clone name (default: the clone the current project is).
    pub name: Option<String>,
    /// Push `clone/<name>` to origin first (no question).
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
    pub name: String,
    pub branch: String,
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

/// The main worktree of the repository holding `dir` (also from inside a
/// clone): the parent of the common git dir.
pub fn main_repo(dir: &Path) -> anyhow::Result<PathBuf> {
    let common = git(
        dir,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .with_context(|| format!("{} is not in a git repository", dir.display()))?;
    let common = PathBuf::from(common);
    let common = common.canonicalize().unwrap_or(common);
    if common.file_name().is_some_and(|n| n == ".git") {
        if let Some(p) = common.parent() {
            return Ok(p.to_path_buf());
        }
    }
    bail!(
        "{}: a bare repository has no main worktree to clone from",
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

/// The clone `(repo, name)` whose worktree is `root` (on branch
/// `clone/<name>`, not the main worktree); `None` for any other project.
pub fn clone_of(root: &Path) -> Option<(PathBuf, String)> {
    let repo = main_repo(root).ok()?;
    let here = root.canonicalize().ok()?;
    if here == repo {
        return None;
    }
    let branch = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()?;
    let name = branch.strip_prefix(BRANCH_PREFIX)?;
    let top = git(root, &["rev-parse", "--show-toplevel"]).ok()?;
    let top = PathBuf::from(top);
    (top.canonicalize().unwrap_or(top) == here && !name.is_empty())
        .then(|| (repo, name.to_string()))
}

/// The dedicated session older clones ran in (and `clone --no-team`
/// suggested): `<repo>-<name>`, as a session slug.
pub fn session_name(repo: &Path, name: &str) -> String {
    crate::runtime::session_slug(&format!("{}-{name}", repo_name(repo)))
}

/// A clone name: lowercase letters, digits and `-`, starting with a
/// letter or digit, at most 40 characters (it is a branch, folder and
/// part of a session name).
pub fn check_name(name: &str) -> anyhow::Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        bail!("bad clone name {name:?}: use lowercase letters, digits and '-' (at most 40)");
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

fn branch_exists(repo: &Path, branch: &str) -> bool {
    git_ok(
        repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
}

/// The ref a new clone starts from. With an `origin` remote: fetch it, then
/// `origin/<its HEAD branch>` (asked from the remote, so a missing local
/// `origin/HEAD` does not matter). Without one: local `main`, else `master`.
pub fn fetch_base(repo: &Path) -> anyhow::Result<String> {
    let remotes = git(repo, &["remote"])?;
    if remotes.lines().any(|r| r.trim() == "origin") {
        git(repo, &["fetch", "--quiet", "origin"]).context("git fetch")?;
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
            if git_ok(
                repo,
                &[
                    "show-ref",
                    "--verify",
                    "--quiet",
                    &format!("refs/remotes/origin/{b}"),
                ],
            ) {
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
    bail!("no origin remote and no local main or master branch to start the clone from")
}

/// Fetch and add the worktree for clone `name` (generated when `None`).
pub fn create(repo: &Path, name: Option<&str>) -> anyhow::Result<(Clone, String)> {
    let base = fetch_base(repo)?;
    let dir = clones_dir(repo);
    let name = match name {
        Some(n) => {
            check_name(n)?;
            n.to_string()
        }
        None => {
            let s = seed();
            (0..64u64)
                .map(|i| generated_name(s.wrapping_add(i.wrapping_mul(7919))))
                .find(|n| {
                    !dir.join(n).exists() && !branch_exists(repo, &format!("{BRANCH_PREFIX}{n}"))
                })
                .context("no free generated clone name: pass one")?
        }
    };
    let branch = format!("{BRANCH_PREFIX}{name}");
    let path = dir.join(&name);
    if path.exists() {
        bail!("{} already exists", path.display());
    }
    if branch_exists(repo, &branch) {
        bail!("branch {branch} already exists: pick another name (or delete the branch)");
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let p = path.to_string_lossy().into_owned();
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
            &base,
        ],
    )?;
    Ok((
        Clone {
            name,
            branch,
            path,
            session: None,
            workspace: None,
        },
        base,
    ))
}

/// Every worktree of `repo` on a `clone/*` branch.
pub fn list(repo: &Path) -> anyhow::Result<Vec<Clone>> {
    let out = git(repo, &["worktree", "list", "--porcelain"])?;
    let mut clones = Vec::new();
    let mut path: Option<PathBuf> = None;
    for line in out.lines().chain(std::iter::once("")) {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(PathBuf::from(p));
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            if let (Some(p), Some(name)) = (&path, b.strip_prefix(BRANCH_PREFIX)) {
                clones.push(Clone {
                    name: name.to_string(),
                    branch: b.to_string(),
                    path: p.clone(),
                    session: crate::runtime::recorded_session(p).flatten(),
                    workspace: crate::runtime::recorded_workspace(p),
                });
            }
        } else if line.is_empty() {
            path = None;
        }
    }
    Ok(clones)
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

/// `jonggrang clone [name]`: create the worktree, then (unless `--no-team`)
/// start its team with `up`.
pub fn run(root: &Path, a: CloneArgs, json: bool) -> anyhow::Result<i32> {
    match a.cmd {
        Some(CloneCmd::List) => return list_cmd(root, json),
        Some(CloneCmd::Close(c)) => return close_cmd(root, c, json),
        None => {}
    }
    let repo = main_repo(root)?;
    let (c, base) = create(&repo, a.name.as_deref())?;
    if !json {
        eprintln!(
            "{} clone {} at {} (branch {} from {})",
            green("✔"),
            bold(&c.name),
            c.path.display(),
            c.branch,
            base
        );
    }
    crate::setup::auto_init(&c.path)?;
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
    let code = crate::orchestrate::up(&p, a.up, json)?;
    if !json && code == 0 {
        if let (Some(ws), Some(Some(s))) = (
            crate::runtime::recorded_workspace(&c.path),
            crate::runtime::recorded_session(&c.path),
        ) {
            // The candi menu focuses the workspace named on this line.
            println!("clone {}: workspace {ws} in session {s}", c.name);
        }
    }
    Ok(code)
}

fn clone_json(c: &Clone, alive: bool) -> serde_json::Value {
    json!({"name": c.name, "branch": c.branch, "path": c.path, "session": c.session,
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
            "no clones of {} (start one: jonggrang clone [name])",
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

/// The clone `name`, or the one whose worktree holds `root`.
fn find(repo: &Path, root: &Path, name: Option<&str>) -> anyhow::Result<Clone> {
    let clones = list(repo)?;
    match name {
        Some(n) => clones
            .into_iter()
            .find(|c| c.name == n)
            .with_context(|| format!("no clone named {n:?} (see `jonggrang clone list`)")),
        None => {
            let here = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            clones
                .into_iter()
                .find(|c| {
                    let p = c.path.canonicalize().unwrap_or_else(|_| c.path.clone());
                    here.starts_with(&p)
                })
                .context("not inside a clone: name the clone to close (see `jonggrang clone list`)")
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
            "{} closed clone {}: worktree removed, branch {} kept{}",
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
    let p = c.path.to_string_lossy().into_owned();
    if c.path.exists() {
        git(repo, &["worktree", "remove", "--force", &p])?;
    }
    git(repo, &["worktree", "prune"])?;
    let _ = std::fs::remove_dir(clones_dir(repo)); // only when empty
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
    fn names() {
        assert!(check_name("brisk-otter").is_ok());
        assert!(check_name("a1").is_ok());
        for bad in ["", "-a", "a-", "A", "a b", "a/b", "a.b", &"x".repeat(41)] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        for s in 0..500 {
            check_name(&generated_name(s)).unwrap();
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

    /// A clone's team is a workspace `<repo>:<name>` in the parent's
    /// session: never a session of its own, and two clones share it.
    #[test]
    fn a_clone_is_a_workspace_in_the_parent_session() {
        let (_t, repo) = repo();
        assert_eq!(clone_of(&repo), None);
        let (a, _) = create(&repo, Some("feat")).unwrap();
        let (b, _) = create(&repo, Some("two")).unwrap();
        assert_eq!(clone_of(&a.path), Some((repo.clone(), "feat".into())));
        // The parent's team runs in session `main`.
        record(&repo, json!({"session": "main", "workspace": "w1"}));
        let pa = place(&a.path, None, None, &["main"]);
        let pb = place(&b.path, None, None, &["main"]);
        assert_eq!(pa.session, "main");
        assert_eq!(pb.session, "main");
        assert_eq!(pa.label, "app:feat");
        assert_eq!(pb.label, "app:two");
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
        let (a, _) = create(&repo, Some("feat")).unwrap();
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
}
