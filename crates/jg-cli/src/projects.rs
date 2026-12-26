//! Recent projects: every successful `jonggrang up` (and `branch`, which
//! runs `up` for the clone) records its project root in a global list,
//! `$XDG_CONFIG_HOME/jonggrang/projects.json` (else
//! `~/.config/jonggrang/projects.json`), so candi can offer them when a new
//! workspace opens. `jonggrang projects [--json]` lists them newest first
//! with live status; `jonggrang projects forget <path>` drops one. The JSON
//! shape is a contract (candi's picker reads it): docs/sessions.md
//! "Recent projects".
use anyhow::Context;
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Most entries kept: the newest win.
pub const CAP: usize = 50;

/// The list's file name under the jonggrang config dir.
const FILE: &str = "projects.json";

#[derive(Subcommand, Debug, Clone)]
pub enum ProjectsCmd {
    /// List recent projects, newest first (the default).
    List,
    /// Drop a project from the list (its files are not touched).
    Forget {
        /// The project root, as listed.
        path: PathBuf,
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

/// The file on disk: `{"projects": [Entry…]}`, newest first.
#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    projects: Vec<Entry>,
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

/// Every entry in `file`, as stored (a missing or unreadable file: none).
fn load(file: &Path) -> Vec<Entry> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|s| serde_json::from_str::<List>(&s).ok())
        .map(|l| l.projects)
        .unwrap_or_default()
}

/// Write `projects` to `file` atomically (temp file, then rename).
fn save(file: &Path, projects: Vec<Entry>) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let tmp = file.with_extension(format!("json.tmp{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(&List { projects })?)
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
    let mut projects = load(file);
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
    save(file, projects)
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
    let mut v: Vec<Entry> = load(file).into_iter().filter(|e| e.path.is_dir()).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.last_used));
    v
}

/// Drop `root` from `file`. `false`: it was not listed.
pub fn forget_in(file: &Path, root: &Path) -> anyhow::Result<bool> {
    let want = canon(root);
    let mut projects = load(file);
    let before = projects.len();
    projects.retain(|e| e.path != root && canon(&e.path) != want);
    if projects.len() == before {
        return Ok(false);
    }
    save(file, projects)?;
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

/// The `--json` document for `file`, with `live` asked per project.
fn report(file: &Path, live: impl Fn(&Path) -> Option<Live>) -> serde_json::Value {
    let rows: Vec<_> = list_in(file)
        .iter()
        .map(|e| row(e, live(&e.path)))
        .collect();
    json!({ "projects": rows })
}

/// `jonggrang projects [list|forget <path>]`.
pub fn run(cmd: Option<ProjectsCmd>, json: bool) -> anyhow::Result<i32> {
    let file = global_path().context("neither $XDG_CONFIG_HOME nor $HOME is set")?;
    match cmd.unwrap_or(ProjectsCmd::List) {
        ProjectsCmd::List => {
            let doc = report(&file, live);
            if json {
                crate::task::print_json(&doc);
                return Ok(0);
            }
            let rows = doc["projects"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                println!("no recent projects (each `jonggrang up` adds its project)");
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::FakeCandi;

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
}
