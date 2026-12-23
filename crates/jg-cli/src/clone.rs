//! `jonggrang clone`: an isolated team on a fresh branch worktree.
//!
//! `clone [name]` fetches, then adds a git worktree outside the repository at
//! `<repo-parent>/<repo>.clones/<name>` on a new branch `clone/<name>` based
//! on the latest main branch (origin's HEAD branch after the fetch; without
//! a remote, local `main` / `master`). The clone is its own project: a fresh
//! `.jonggrang/` ledger (the committed memory comes with the checkout) and
//! its own candi session `<repo>-<name>`, started by [`crate::orchestrate::up`]
//! with the same team config resolution as `up`.
//!
//! `clone list` shows the clones; `clone close [name]` pushes the branch or
//! (after a warning) drops the worktree, then stops the clone's session. The
//! branch always stays in the repository.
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
    /// session `<repo>-<name>`. Default: a short generated name.
    pub name: Option<String>,
    /// Create the worktree (and its .jonggrang/) but start no team.
    #[arg(long)]
    pub no_team: bool,
    #[command(flatten)]
    pub up: crate::orchestrate::UpArgs,
}

#[derive(Subcommand)]
pub enum CloneCmd {
    /// Clones of this repository: name, branch, path, session alive?
    List,
    /// Push the clone's branch or drop its changes, then stop its session
    /// and remove the worktree (the branch stays). No name: the clone you
    /// are in.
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
    pub session: String,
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

/// The candi session of clone `name`: `<repo>-<name>`, as a session slug.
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
    let session = session_name(repo, &name);
    Ok((
        Clone {
            name,
            branch,
            path,
            session,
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
                    session: crate::runtime::recorded_session(p)
                        .flatten()
                        .unwrap_or_else(|| session_name(repo, name)),
                });
            }
        } else if line.is_empty() {
            path = None;
        }
    }
    Ok(clones)
}

/// Whether the session's server answers.
pub fn session_alive(session: &str) -> bool {
    jg_runtime::Candi::for_session(session).is_ok_and(|h| h.ping().is_ok())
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
            println!(
                "  start its team: cd {} && jonggrang up --session {}",
                c.path.display(),
                c.session
            );
        }
        return Ok(0);
    }
    let mut up = a.up;
    if up.session.is_none() {
        up.session = Some(c.session.clone());
    }
    let p = crate::project::open(&c.path)?;
    crate::orchestrate::up(&p, up, json)
}

fn clone_json(c: &Clone, alive: bool) -> serde_json::Value {
    json!({"name": c.name, "branch": c.branch, "path": c.path, "session": c.session, "alive": alive})
}

fn list_cmd(root: &Path, json: bool) -> anyhow::Result<i32> {
    let repo = main_repo(root)?;
    let clones = list(&repo)?;
    if json {
        let v: Vec<_> = clones
            .iter()
            .map(|c| clone_json(c, session_alive(&c.session)))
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
        let alive = session_alive(&c.session);
        println!(
            "{} {}  {}  {}  {}",
            if alive { green("●") } else { dim("○") },
            bold(&pad(&c.name, 16)),
            pad(&c.branch, 24),
            c.path.display(),
            if alive {
                format!("session {}", c.session)
            } else {
                dim(&format!("session {} (stopped)", c.session))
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
            "session": c.session, "pushed": choice == CloseChoice::Push,
            "session_stopped": stopped}),
        );
    } else {
        println!(
            "{} closed clone {}: worktree removed, branch {} kept{}",
            green("✔"),
            bold(&c.name),
            c.branch,
            if stopped {
                format!(", session {} stopped", c.session)
            } else {
                String::new()
            }
        );
    }
    Ok(0)
}

/// Stop the clone's session and remove its worktree (forced: the caller
/// confirmed), prune, and drop an empty `<repo>.clones/`. When this process
/// runs inside that session, the worktree goes first: stopping the server
/// ends this process too. Returns whether a session was stopped.
pub fn close(repo: &Path, c: &Clone) -> anyhow::Result<bool> {
    let inside = std::env::var("CANDI_SESSION").is_ok_and(|s| s == c.session);
    let stop = || -> bool {
        match jg_runtime::Candi::for_session(&c.session) {
            Ok(h) => h.call("server.stop", json!({})).is_ok(),
            Err(_) => false,
        }
    };
    let mut stopped = false;
    if !inside {
        stopped = stop();
    }
    let p = c.path.to_string_lossy().into_owned();
    if c.path.exists() {
        git(repo, &["worktree", "remove", "--force", &p])?;
    }
    git(repo, &["worktree", "prune"])?;
    let _ = std::fs::remove_dir(clones_dir(repo)); // only when empty
    if inside {
        eprintln!(
            "{} stopping session {} (this pane closes)",
            dim("·"),
            c.session
        );
        stopped = stop();
    }
    Ok(stopped)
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

    #[test]
    fn layout_beside_the_repo() {
        let repo = Path::new("/w/My Repo");
        assert_eq!(clones_dir(repo), Path::new("/w/My Repo.clones"));
        assert_eq!(session_name(repo, "brisk-otter"), "my-repo-brisk-otter");
    }
}
