//! Recent projects: every successful `jonggrang up` (and `branch`, which
//! runs `up` for the clone) records its project root in a global list,
//! `$XDG_CONFIG_HOME/jonggrang/projects.json` (else
//! `~/.config/jonggrang/projects.json`), so candi can offer them when a new
//! workspace opens. `jonggrang projects [--json]` lists them newest first
//! with live status, after merging in the projects that exist already
//! (candi sessions' spaces, branch clones, the current directory:
//! [`discover`]); `jonggrang projects add <path>` records one by hand and
//! `jonggrang projects forget <path>` drops one. `projects ls <dir>` and
//! `projects new [parent] <name>` ([`browse`]) are the picker's Browse
//! folder… and New project… (`projects dir` names the projects folder New
//! project and clone default to), and `projects clone <url>` ([`clone`]) its
//! git import, run on the server. The JSON
//! shape is a contract (candi's picker reads it): docs/sessions.md
//! "Recent projects".
use anyhow::Context;
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

pub mod browse;
pub mod clone;
pub mod discover;

/// Most entries kept: the newest win.
pub const CAP: usize = 50;

/// The list's file name under the jonggrang config dir.
const FILE: &str = "projects.json";

#[derive(Subcommand, Debug, Clone)]
pub enum ProjectsCmd {
    /// List recent projects, newest first (the default).
    List,
    /// Record a project by hand (a directory holding `.jonggrang/`).
    Add {
        /// The project root.
        path: PathBuf,
    },
    /// Drop a project from the list (its files are not touched); discovery
    /// leaves it out until `up` or `projects add` records it again.
    Forget {
        /// The project root, as listed.
        path: PathBuf,
    },
    /// List the sub-folders of a directory on this machine (`~` is $HOME;
    /// hidden ones only when --prefix starts with `.`; at most 200): the
    /// picker's Browse folder… completion.
    Ls {
        /// An absolute directory, or `~`/`~/…`.
        dir: String,
        /// Only folders whose name starts with this.
        #[arg(long)]
        prefix: Option<String>,
    },
    /// Create a project folder `<parent>/<name>` and run `git init` in it;
    /// prints its path. Without a parent, in the projects folder (see
    /// `projects dir`; created when missing). An existing non-empty folder
    /// is refused.
    #[command(override_usage = "jonggrang projects new [PARENT] <NAME>")]
    New {
        /// An absolute directory, or `~`/`~/…` (with NAME); alone: NAME.
        #[arg(value_name = "PARENT")]
        first: String,
        /// The folder name (one path component).
        #[arg(value_name = "NAME")]
        second: Option<String>,
    },
    /// Print the projects folder on this machine, where `projects clone`
    /// and `projects new` (without a parent) put projects:
    /// `projects.dir` in the global team file, else `projects.clone_dir`,
    /// else ~/workspaces (with --json also `home`, `host` and `exists`).
    Dir,
    /// Clone a git repository into the projects folder on this machine
    /// (`--dir`, else `projects.dir` / `projects.clone_dir` in the global
    /// team file, else ~/workspaces) as `<folder>/<repo name>`, and print its path. A clone
    /// of the same remote already there is reused. Takes https://, http://,
    /// ssh://, git@host:owner/repo, file://, an absolute path or owner/repo
    /// (GitHub). git never prompts for a password.
    Clone {
        /// The repository: a URL, an absolute path or owner/repo.
        url: String,
        /// Clone into this folder instead (absolute, or `~`/`~/…`).
        #[arg(long)]
        dir: Option<String>,
        /// Clone nothing: print where it would go (with --json also
        /// `existing`, `clone_dir` and this machine's `host`).
        #[arg(long)]
        dry_run: bool,
    },
}

/// One recorded project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The project root (canonical).
    pub path: PathBuf,
    /// Display name: the root's directory name.
    pub name: String,
    /// When `up` last ran there, in Unix seconds.
    pub last_used: u64,
    /// The candi session that `up` last used (`default`: the shared one).
    #[serde(default)]
    pub last_session: Option<String>,
}

/// The file on disk: `{"projects": [Entry…], "forgotten": [path…]}`,
/// newest first. `forgotten`: roots `forget` dropped, which discovery
/// must not bring back.
#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    projects: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    forgotten: Vec<PathBuf>,
}

/// The list's path from `$XDG_CONFIG_HOME` / `$HOME` values (empty ones ignored).
pub fn path_from(xdg: Option<String>, home: Option<String>) -> Option<PathBuf> {
    let base = xdg
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang").join(FILE))
}

/// The real list file.
pub fn global_path() -> Option<PathBuf> {
    path_from(
        std::env::var("XDG_CONFIG_HOME").ok(),
        std::env::var("HOME").ok(),
    )
}

/// The list in `file`, as stored (a missing or unreadable file: empty).
fn load_list(file: &Path) -> List {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|s| serde_json::from_str::<List>(&s).ok())
        .unwrap_or_default()
}

/// Every entry in `file`, as stored.
#[cfg(test)]
fn load(file: &Path) -> Vec<Entry> {
    load_list(file).projects
}

/// Write `list` to `file` atomically (temp file, then rename).
fn save(file: &Path, list: &List) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let tmp = file.with_extension(format!("json.tmp{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(list)?)
        .with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, file).with_context(|| format!("write {}", file.display()))
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Upsert `root` in `file` as used at `at` in `session`: it moves to the
/// front, older duplicates go, the list keeps the [`CAP`] newest.
pub fn record_in(file: &Path, root: &Path, session: Option<String>, at: u64) -> anyhow::Result<()> {
    let path = canon(root);
    let name = crate::project::project_name(&path);
    let mut list = load_list(file);
    list.forgotten.retain(|f| canon(f) != path);
    let projects = &mut list.projects;
    projects.retain(|e| canon(&e.path) != path);
    projects.insert(
        0,
        Entry {
            path,
            name,
            last_used: at,
            last_session: session,
        },
    );
    projects.sort_by_key(|e| std::cmp::Reverse(e.last_used));
    projects.truncate(CAP);
    save(file, &list)
}

/// Merge discovered projects into `file`: a new one is added with its
/// best known time and session, a listed one moves up when `found` knows
/// a later use; a forgotten one stays out. Written only when it changed.
pub fn merge_in(file: &Path, found: &[discover::Found]) -> anyhow::Result<()> {
    let mut list = load_list(file);
    let forgotten: Vec<PathBuf> = list.forgotten.iter().map(|f| canon(f)).collect();
    let mut changed = false;
    for f in found {
        let path = canon(&f.root);
        if forgotten.contains(&path) {
            continue;
        }
        match list.projects.iter_mut().find(|e| canon(&e.path) == path) {
            Some(e) => {
                if f.at > e.last_used {
                    e.last_used = f.at;
                    changed = true;
                }
                if e.last_session.is_none() && f.session.is_some() {
                    e.last_session = f.session.clone();
                    changed = true;
                }
            }
            None => {
                list.projects.push(Entry {
                    name: crate::project::project_name(&path),
                    path,
                    last_used: f.at,
                    last_session: f.session.clone(),
                });
                changed = true;
            }
        }
    }
    if !changed {
        return Ok(());
    }
    list.projects
        .sort_by_key(|e| std::cmp::Reverse(e.last_used));
    list.projects.truncate(CAP);
    save(file, &list)
}

/// Discover the projects that exist already ([`discover::discover`]) and
/// merge them into `file`. Best effort: a write failure is a warning.
fn backfill(file: &Path, sessions: &[discover::SessionSrc], cwd: Option<&Path>) {
    let known: Vec<PathBuf> = load_list(file)
        .projects
        .into_iter()
        .map(|e| e.path)
        .collect();
    let found = discover::discover(sessions, &known, cwd, discover::PROBE_TIMEOUT);
    if let Err(e) = merge_in(file, &found) {
        eprintln!("warning: recent projects: {e:#}");
    }
}

/// Record `root` after a successful `up`, with the session it recorded in
/// runtime.json. Best effort: a failure is a warning, never an error.
pub fn record(root: &Path) {
    let Some(file) = global_path() else { return };
    if let Err(e) = record_up_in(&file, root, now()) {
        eprintln!("warning: recent projects: {e:#}");
    }
}

/// [`record_in`] with the session `up` recorded for `root` in runtime.json
/// (no name there: the shared `default`).
fn record_up_in(file: &Path, root: &Path, at: u64) -> anyhow::Result<()> {
    let session = crate::runtime::recorded_session(root)
        .map(|s| s.unwrap_or_else(|| crate::runtime::SHARED_SESSION.to_string()));
    record_in(file, root, session, at)
}

/// The entries in `file` whose directory still exists, newest first.
pub fn list_in(file: &Path) -> Vec<Entry> {
    let mut v: Vec<Entry> = load_list(file)
        .projects
        .into_iter()
        .filter(|e| e.path.is_dir())
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.last_used));
    v
}

/// Drop `root` from `file`. `false`: it was not listed.
pub fn forget_in(file: &Path, root: &Path) -> anyhow::Result<bool> {
    let want = canon(root);
    let mut list = load_list(file);
    let before = list.projects.len();
    list.projects
        .retain(|e| e.path != root && canon(&e.path) != want);
    if list.projects.len() == before {
        return Ok(false);
    }
    if !list.forgotten.iter().any(|f| canon(f) == want) {
        list.forgotten.push(want);
    }
    save(file, &list)?;
    Ok(true)
}

/// A project's team while it is live: the candi session and workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub session: String,
    pub workspace: String,
}

/// `root`'s live team: the session and workspace `up` recorded in
/// `.jonggrang/runtime.json`, when the server answers (at the recorded
/// socket, else the session's own) and still has that workspace.
pub fn live(root: &Path) -> Option<Live> {
    use jg_runtime::Candi;
    let text = std::fs::read_to_string(crate::link::runtime_file(root)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let workspace = v.get("workspace")?.as_str()?.to_string();
    let session = v
        .get("session")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::runtime::SHARED_SESSION)
        .to_string();
    let has = |h: &Candi| {
        h.call("workspace.get", json!({ "workspace_id": workspace }))
            .is_ok()
    };
    let by_socket = v
        .get("socket")
        .and_then(|s| s.as_str())
        .map(Candi::with_socket)
        .filter(|h| h.ping().is_ok());
    let live = match by_socket {
        Some(h) => has(&h),
        None => Candi::for_session(&session).is_ok_and(|h| has(&h)),
    };
    live.then_some(Live { session, workspace })
}

/// One row of `jonggrang projects --json` (docs/sessions.md "Recent projects").
fn row(e: &Entry, live: Option<Live>) -> serde_json::Value {
    json!({
        "path": e.path,
        "name": e.name,
        "last_used": e.last_used,
        "last_session": e.last_session,
        "status": if live.is_some() { "running" } else { "stopped" },
        "running": live.is_some(),
        "session": live.as_ref().map(|l| &l.session),
        "workspace": live.as_ref().map(|l| &l.workspace),
    })
}

/// The `--json` document for `file`, with `live` asked per project, all
/// in parallel: a project whose server has not answered within
/// [`discover::PROBE_TIMEOUT`] is listed as stopped (a hung session never
/// stalls the picker).
fn report<F>(file: &Path, live: F) -> serde_json::Value
where
    F: Fn(&Path) -> Option<Live> + Send + Sync + 'static,
{
    let entries = list_in(file);
    let live = std::sync::Arc::new(live);
    let (tx, rx) = std::sync::mpsc::channel();
    for (i, e) in entries.iter().enumerate() {
        let (tx, live, path) = (tx.clone(), live.clone(), e.path.clone());
        // A thread that never answers is left behind: it dies with us.
        std::thread::spawn(move || {
            let _ = tx.send((i, live(&path)));
        });
    }
    drop(tx);
    let mut lives: Vec<Option<Live>> = vec![None; entries.len()];
    let deadline = std::time::Instant::now() + discover::PROBE_TIMEOUT;
    for _ in 0..entries.len() {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok((i, l)) = rx.recv_timeout(left) else {
            break;
        };
        lives[i] = l;
    }
    let rows: Vec<_> = entries.iter().zip(lives).map(|(e, l)| row(e, l)).collect();
    json!({ "projects": rows })
}

/// `jonggrang projects [list|add <path>|forget <path>|ls <dir>|new [parent] <name>|dir|clone <url>]`.
pub fn run(cmd: Option<ProjectsCmd>, json: bool) -> anyhow::Result<i32> {
    let cmd = cmd.unwrap_or(ProjectsCmd::List);
    match &cmd {
        ProjectsCmd::Ls { dir, prefix } => return browse::run_ls(dir, prefix.as_deref(), json),
        ProjectsCmd::New { first, second } => {
            return match second {
                Some(name) => browse::run_new(Some(first), name, json),
                None => browse::run_new(None, first, json),
            }
        }
        ProjectsCmd::Dir => return browse::run_dir(json),
        ProjectsCmd::Clone { url, dir, dry_run } => {
            return clone::run(url, dir.as_deref(), *dry_run, json)
        }
        _ => {}
    }
    let file = global_path().context("neither $XDG_CONFIG_HOME nor $HOME is set")?;
    match cmd {
        ProjectsCmd::List => {
            let cwd = std::env::current_dir().ok();
            backfill(&file, &discover::real_sessions(), cwd.as_deref());
            let doc = report(&file, live);
            if json {
                crate::task::print_json(&doc);
                return Ok(0);
            }
            let rows = doc["projects"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!(
                    "no recent projects (each `jonggrang up` adds its project; \
                     `jonggrang projects add <path>` adds one by hand)"
                );
            }
            for r in rows {
                let status = match r["session"].as_str() {
                    Some(s) => format!("running  {s}"),
                    None => "stopped".to_string(),
                };
                println!(
                    "{:<24} {:<24} {}",
                    r["name"].as_str().unwrap_or(""),
                    status,
                    r["path"].as_str().unwrap_or("")
                );
            }
            Ok(0)
        }
        ProjectsCmd::Add { path } => {
            let root = canon(&path);
            if !root.join(".jonggrang").is_dir() {
                anyhow::bail!(
                    "{} is not a jonggrang project (no .jonggrang/): run `jonggrang up` there first",
                    path.display()
                );
            }
            record_up_in(&file, &root, now())?;
            if json {
                crate::task::print_json(&json!({ "added": true, "path": root }));
            } else {
                println!("added {}", root.display());
            }
            Ok(0)
        }
        ProjectsCmd::Forget { path } => {
            let gone = forget_in(&file, &path)?;
            if json {
                crate::task::print_json(&json!({ "forgotten": gone, "path": path }));
            } else if gone {
                println!("forgot {}", path.display());
            } else {
                println!("{} is not in the recent projects", path.display());
            }
            Ok(if gone { 0 } else { 1 })
        }
        ProjectsCmd::Ls { .. }
        | ProjectsCmd::New { .. }
        | ProjectsCmd::Dir
        | ProjectsCmd::Clone { .. } => {
            unreachable!("handled above")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::FakeCandi;
    use std::time::Duration;

    fn dir(base: &Path, name: &str) -> PathBuf {
        let d = base.join(name);
        std::fs::create_dir_all(&d).unwrap();
        canon(&d)
    }

    #[test]
    fn path_follows_xdg_then_home() {
        assert_eq!(
            path_from(Some("/x".into()), Some("/h".into())),
            Some(PathBuf::from("/x/jonggrang/projects.json"))
        );
        assert_eq!(
            path_from(Some(String::new()), Some("/h".into())),
            Some(PathBuf::from("/h/.config/jonggrang/projects.json"))
        );
        assert_eq!(path_from(None, None), None);
    }

    #[test]
    fn record_upserts_newest_first() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("cfg/jonggrang/projects.json");
        let a = dir(t.path(), "alpha");
        let b = dir(t.path(), "beta");
        record_in(&file, &a, Some("default".into()), 10).unwrap();
        record_in(&file, &b, None, 20).unwrap();
        record_in(&file, &a, Some("mine".into()), 30).unwrap();
        let l = list_in(&file);
        assert_eq!(l.len(), 2, "{l:?}");
        assert_eq!(l[0].path, a);
        assert_eq!(l[0].name, "alpha");
        assert_eq!(l[0].last_used, 30);
        assert_eq!(l[0].last_session.as_deref(), Some("mine"));
        assert_eq!(l[1].path, b);
    }

    #[test]
    fn up_records_the_session_from_runtime_json() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        let a = dir(t.path(), "alpha");
        std::fs::create_dir_all(a.join(".jonggrang")).unwrap();
        std::fs::write(
            crate::link::runtime_file(&a),
            json!({"session": null, "workspace": "w1"}).to_string(),
        )
        .unwrap();
        record_up_in(&file, &a, 5).unwrap();
        let l = list_in(&file);
        assert_eq!(l[0].last_session.as_deref(), Some("default"));
        std::fs::write(
            crate::link::runtime_file(&a),
            json!({"session": "own", "workspace": "w1"}).to_string(),
        )
        .unwrap();
        record_up_in(&file, &a, 6).unwrap();
        let l = list_in(&file);
        assert_eq!((l.len(), l[0].last_session.as_deref()), (1, Some("own")));
    }

    #[test]
    fn record_keeps_the_cap_newest() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        for i in 0..(CAP + 5) {
            record_in(&file, &dir(t.path(), &format!("p{i}")), None, i as u64).unwrap();
        }
        let l = list_in(&file);
        assert_eq!(l.len(), CAP);
        assert_eq!(l[0].name, format!("p{}", CAP + 4));
        assert!(l.iter().all(|e| e.name != "p0" && e.name != "p4"));
    }

    #[test]
    fn listing_skips_missing_dirs_and_forget_drops() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        let a = dir(t.path(), "alpha");
        let b = dir(t.path(), "beta");
        record_in(&file, &a, None, 1).unwrap();
        record_in(&file, &b, None, 2).unwrap();
        std::fs::remove_dir_all(&b).unwrap();
        let l = list_in(&file);
        assert_eq!(l.iter().map(|e| &e.path).collect::<Vec<_>>(), vec![&a]);
        assert!(forget_in(&file, &a).unwrap());
        assert!(!forget_in(&file, &a).unwrap());
        // A gone directory can still be forgotten by its listed path.
        assert!(forget_in(&file, &b).unwrap());
        assert!(load(&file).is_empty());
    }

    #[test]
    fn running_needs_a_live_server_with_the_workspace() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        let a = dir(t.path(), "alpha");
        let b = dir(t.path(), "beta");
        let c = dir(t.path(), "gamma");
        let fake = FakeCandi::start(t.path(), |m, p| match m {
            "ping" => Ok(json!({})),
            "workspace.get" if p["workspace_id"] == "w1" => Ok(json!({"workspace": {}})),
            _ => Err(("not_found", "no such workspace".into())),
        });
        let rt = |root: &Path, ws: &str| {
            std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
            std::fs::write(
                crate::link::runtime_file(root),
                json!({"socket": fake.socket, "session": "team", "workspace": ws}).to_string(),
            )
            .unwrap();
        };
        rt(&a, "w1"); // live
        rt(&b, "w9"); // workspace closed
        for (i, r) in [&a, &b, &c].iter().enumerate() {
            record_in(&file, r, Some("team".into()), i as u64).unwrap();
        }
        let doc = report(&file, live);
        let rows = doc["projects"].as_array().unwrap();
        let by = |n: &str| rows.iter().find(|r| r["name"] == n).unwrap().clone();
        assert_eq!(by("alpha")["status"], "running");
        assert_eq!(by("alpha")["running"], true);
        assert_eq!(by("alpha")["session"], "team");
        assert_eq!(by("alpha")["workspace"], "w1");
        assert_eq!(by("beta")["status"], "stopped");
        assert!(by("beta")["session"].is_null());
        assert_eq!(by("gamma")["status"], "stopped");
        assert_eq!(by("gamma")["last_session"], "team");
        assert_eq!(rows[0]["name"], "gamma", "newest first");
    }

    /// An initialised project at `base/name` (its `.jonggrang/state.db`).
    fn project(base: &Path, name: &str) -> PathBuf {
        let d = dir(base, name);
        std::fs::create_dir_all(d.join(".jonggrang")).unwrap();
        std::fs::write(jg_core::db_path(&d), "").unwrap();
        d
    }

    fn found_roots(f: &[discover::Found]) -> Vec<PathBuf> {
        let mut v: Vec<_> = f.iter().map(|f| f.root.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn discovers_stopped_sessions_clones_and_cwd() {
        let t = tempfile::tempdir().unwrap();
        let a = project(t.path(), "alpha");
        let sub = dir(&a, "src/deep");
        let clone = project(t.path(), "alpha.clones/fix-1");
        let _plain = dir(t.path(), "alpha.clones/not-a-project");
        let b = project(t.path(), "beta");
        let c = project(t.path(), "gamma");
        let other = dir(t.path(), "elsewhere");
        let cfg = t.path().join("candi");
        std::fs::create_dir_all(cfg.join("sessions/team")).unwrap();
        std::fs::create_dir_all(cfg.join("sessions/bad name")).unwrap();
        std::fs::write(
            cfg.join("sessions/team/session.json"),
            json!({"version": 3, "workspaces": [
                {"custom_name": "jonggrang:alpha", "identity_cwd": other,
                 "tabs": [{"panes": {"1": {"cwd": sub}, "2": {"cwd": other}}}]},
                {"identity_cwd": b, "tabs": []},
            ]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            cfg.join("session.json"),
            json!({"workspaces": [{"identity_cwd": other}]}).to_string(),
        )
        .unwrap();
        let sessions = discover::sessions_in(&cfg);
        let mut names: Vec<_> = sessions.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["default", "team"]);
        let found = discover::discover(&sessions, &[], Some(&c), discover::PROBE_TIMEOUT);
        let mut want = vec![a.clone(), clone.clone(), b.clone(), c.clone()];
        want.sort();
        assert_eq!(found_roots(&found), want);
        let by = |r: &Path| found.iter().find(|f| f.root == r).unwrap().clone();
        assert_eq!(by(&a).session.as_deref(), Some("team"));
        assert_eq!(by(&b).session.as_deref(), Some("team"));
        assert_eq!(by(&clone).session, None);
        assert_eq!(by(&c).session, None);
        assert!(by(&a).at > 0, "best known time: the ledger's mtime");

        // Merged and persisted, then listed.
        let file = t.path().join("cfg/jonggrang/projects.json");
        record_in(&file, &b, Some("own".into()), 1).unwrap();
        merge_in(&file, &found).unwrap();
        let l = list_in(&file);
        assert_eq!(l.len(), 4, "{l:?}");
        let e = l.iter().find(|e| e.path == b).unwrap();
        assert_eq!(e.last_session.as_deref(), Some("own"), "kept");
        assert!(e.last_used > 1, "moved up to the later known use");
        assert_eq!(l.iter().find(|e| e.path == a).unwrap().name, "alpha");
    }

    #[test]
    fn discovers_running_sessions_and_skips_a_silent_one() {
        let t = tempfile::tempdir().unwrap();
        let d = project(t.path(), "delta");
        let pane_dir = dir(&d, "crates");
        let fake = FakeCandi::start(t.path(), move |m, _| match m {
            "pane.list" => Ok(json!({"panes": [
                {"pane_id": "p1", "workspace_id": "w1", "cwd": pane_dir, "foreground_cwd": null},
                {"pane_id": "p2", "workspace_id": "w1", "cwd": "/"},
            ]})),
            _ => Err(("not_found", "no".into())),
        });
        // A server that accepts but never answers.
        let silent_dir = tempfile::Builder::new()
            .prefix("jgsil")
            .tempdir_in("/tmp")
            .unwrap();
        let silent = silent_dir.path().join("candi.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&silent).unwrap();
        let src = |name: &str, socket: &Path| discover::SessionSrc {
            name: name.into(),
            socket: socket.to_path_buf(),
            state: t.path().join("none.json"),
        };
        let sessions = [src("live", &fake.socket), src("hung", &silent)];
        let start = std::time::Instant::now();
        let found = discover::discover(&sessions, &[], None, Duration::from_millis(300));
        assert!(start.elapsed() < Duration::from_secs(3), "bounded");
        assert_eq!(found_roots(&found), vec![d.clone()]);
        assert_eq!(found[0].session.as_deref(), Some("live"));
    }

    #[test]
    fn forgotten_projects_stay_out_until_recorded_again() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        let a = project(t.path(), "alpha");
        let found = vec![discover::Found {
            root: a.clone(),
            at: 7,
            session: None,
        }];
        merge_in(&file, &found).unwrap();
        assert_eq!(list_in(&file).len(), 1);
        assert!(forget_in(&file, &a).unwrap());
        merge_in(&file, &found).unwrap();
        assert!(list_in(&file).is_empty(), "forget sticks");
        record_in(&file, &a, None, 9).unwrap();
        assert_eq!(list_in(&file)[0].path, a);
        assert!(forget_in(&file, &a).unwrap());
        record_up_in(&file, &a, 10).unwrap();
        merge_in(&file, &found).unwrap();
        assert_eq!(list_in(&file)[0].last_used, 10, "a newer use is kept");
    }
}
