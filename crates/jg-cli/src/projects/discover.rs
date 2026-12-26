//! Discovery of projects that exist already, for `jonggrang projects`:
//! the projects behind every candi session's spaces (running ones through
//! the API, stopped ones from their saved `session.json`), the branch
//! clones `<repo>.clones/*` of known projects, and the project of the
//! current directory. A project is a directory holding an initialised
//! `.jonggrang/` (its `state.db`). Never starts a server; a session whose
//! server does not answer within [`PROBE_TIMEOUT`] counts by its saved
//! state only.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long all running sessions together may take to answer.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(800);

/// One candi session on disk: its name, API socket and saved state file.
#[derive(Debug, Clone)]
pub struct SessionSrc {
    pub name: String,
    pub socket: PathBuf,
    pub state: PathBuf,
}

/// A project found, with the best known time it was used and the
/// session it was seen in (none: found by clone or current directory).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub root: PathBuf,
    pub at: u64,
    pub session: Option<String>,
}

/// Every candi session under candi's config dir `cfg`: `default` (the
/// config dir itself, when its socket or state exists) and each valid
/// name under `sessions/`.
pub fn sessions_in(cfg: &Path) -> Vec<SessionSrc> {
    let mut out = Vec::new();
    let (sock, state) = (cfg.join("candi.sock"), cfg.join("session.json"));
    if sock.exists() || state.is_file() {
        out.push(SessionSrc {
            name: crate::runtime::SHARED_SESSION.to_string(),
            socket: sock,
            state,
        });
    }
    if let Ok(rd) = std::fs::read_dir(cfg.join("sessions")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let dir = e.path();
            if dir.is_dir() && jg_runtime::valid_session_name(&name) {
                out.push(SessionSrc {
                    name,
                    socket: dir.join("candi.sock"),
                    state: dir.join("session.json"),
                });
            }
        }
    }
    out
}

/// The real candi sessions (none without HOME).
pub fn real_sessions() -> Vec<SessionSrc> {
    jg_runtime::sessions_dir()
        .and_then(|d| d.parent().map(Path::to_path_buf))
        .map(|cfg| sessions_in(&cfg))
        .unwrap_or_default()
}

/// The directories a saved `session.json` names: each space's identity
/// cwd and every pane's cwd.
fn saved_dirs(state: &Path) -> Vec<PathBuf> {
    let Some(v) = std::fs::read_to_string(state)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    else {
        return vec![];
    };
    let mut out = Vec::new();
    for w in v["workspaces"].as_array().into_iter().flatten() {
        if let Some(c) = w["identity_cwd"].as_str() {
            out.push(PathBuf::from(c));
        }
        for t in w["tabs"].as_array().into_iter().flatten() {
            for p in t["panes"].as_object().into_iter().flat_map(|m| m.values()) {
                if let Some(c) = p["cwd"].as_str() {
                    out.push(PathBuf::from(c));
                }
            }
        }
    }
    out
}

/// The directories a running server's panes are in (`cwd` and the
/// foreground process's), plus nothing when it does not answer.
fn live_dirs(socket: &Path) -> Vec<PathBuf> {
    let h = jg_runtime::Candi::with_socket(socket);
    let Ok(v) = h.call("pane.list", json!({})) else {
        return vec![];
    };
    let panes = v
        .get("panes")
        .or_else(|| v.pointer("/result/panes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    panes
        .iter()
        .flat_map(|p| ["cwd", "foreground_cwd"].map(|k| p[k].as_str().map(PathBuf::from)))
        .flatten()
        .collect()
}

/// The project holding `dir` (it or an ancestor with an initialised
/// `.jonggrang/`), canonical.
fn project_of(dir: &Path) -> Option<PathBuf> {
    let root = crate::project::find_marker(dir)?;
    crate::project::is_initialised(&root).then(|| super::canon(&root))
}

/// When `root` was last used, as best known: its ledger's mtime.
fn used_at(root: &Path) -> u64 {
    std::fs::metadata(jg_core::db_path(root))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Add `root` to `found`, keeping the first session it was seen in.
fn note(found: &mut BTreeMap<PathBuf, Found>, root: PathBuf, session: Option<&str>) {
    let e = found.entry(root.clone()).or_insert_with(|| Found {
        at: used_at(&root),
        root,
        session: None,
    });
    if e.session.is_none() {
        e.session = session.map(str::to_string);
    }
}

/// Every project found from `sessions`, the clones of `known` and of
/// those, and `cwd`. Running sessions are asked in parallel; one that
/// has not answered by `timeout` counts by its saved state only.
pub fn discover(
    sessions: &[SessionSrc],
    known: &[PathBuf],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Vec<Found> {
    let mut found = BTreeMap::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut asked = 0;
    for s in sessions.iter().filter(|s| s.socket.exists()) {
        let (tx, name, socket) = (tx.clone(), s.name.clone(), s.socket.clone());
        asked += 1;
        // A thread that never answers is left behind: it dies with us.
        std::thread::spawn(move || {
            let _ = tx.send((name, live_dirs(&socket)));
        });
    }
    drop(tx);
    for s in sessions {
        for d in saved_dirs(&s.state) {
            if let Some(r) = project_of(&d) {
                note(&mut found, r, Some(&s.name));
            }
        }
    }
    let deadline = std::time::Instant::now() + timeout;
    for _ in 0..asked {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok((name, dirs)) = rx.recv_timeout(left) else {
            break;
        };
        for d in dirs {
            if let Some(r) = project_of(&d) {
                note(&mut found, r, Some(&name));
            }
        }
    }
    if let Some(r) = cwd.and_then(project_of) {
        note(&mut found, r, None);
    }
    let mut bases: Vec<PathBuf> = known.iter().map(|p| super::canon(p)).collect();
    bases.extend(found.keys().cloned());
    for base in bases {
        let Ok(rd) = std::fs::read_dir(crate::clone::clones_dir(&base)) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && crate::project::is_initialised(&p) {
                note(&mut found, super::canon(&p), None);
            }
        }
    }
    found.into_values().collect()
}
