//! `session.list` / `session.stop` / `session.delete` / `session.job.result`:
//! the server manages the candi sessions of its own machine for its clients
//! (the client's "Sessions…" overlay).
//!
//! Listing connects to every session's socket and runs `jonggrang status` per
//! project, and stopping waits for the other server to exit, so each request
//! starts a job on its own thread and the client polls, like `jonggrang.exec`.
//! Under `jonggrang attach --remote` this is the remote machine's session list.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::api::schema::{
    EmptyParams, Method, Request, ResponseResult, SessionEntryInfo, SessionJobOutcome,
    SessionJobParams, SessionProjectInfo,
};
use crate::app::App;

use super::responses::{encode_error, encode_success};

/// Jobs running at once; more are refused with `session_busy`.
const MAX_RUNNING_JOBS: usize = 4;
/// A finished job nobody polled is dropped after this.
const UNCLAIMED_TTL: Duration = Duration::from_secs(600);
/// How long a session's server may take to answer `session.snapshot`.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_millis(1500);
/// How long `jonggrang status` may take for one project.
const STATUS_TIMEOUT: Duration = Duration::from_secs(3);
/// Delay between handing out "stopping the current session" and stopping it,
/// so the client polls the outcome and detaches before the server goes away.
const SELF_STOP_DELAY: Duration = Duration::from_millis(1200);
/// Most projects asked about per session.
const MAX_PROJECTS_PER_SESSION: usize = 16;

/// jonggrang identity variables of the server process (see `jonggrang.rs`).
const SCRUBBED_VARS: [&str; 4] = ["JG_ROOT", "JG_AGENT", "JG_ROLE", "JG_KIND"];

type JobError = (&'static str, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionAction {
    List,
    Stop(String),
    Delete(String),
}

#[derive(Default)]
struct Jobs {
    next: u64,
    running: HashSet<String>,
    finished: HashMap<String, (Instant, SessionJobOutcome)>,
}

static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(Mutex::default);

fn lock_jobs() -> std::sync::MutexGuard<'static, Jobs> {
    JOBS.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Validate and start a job; returns its id.
pub(crate) fn start_job(action: SessionAction) -> Result<String, JobError> {
    if let SessionAction::Stop(name) | SessionAction::Delete(name) = &action {
        crate::session::parse_target_name(name).map_err(|err| ("invalid_request", err))?;
    }
    let job = {
        let mut jobs = lock_jobs();
        let now = Instant::now();
        jobs.finished.retain(|_, (finished_at, _)| {
            now.saturating_duration_since(*finished_at) < UNCLAIMED_TTL
        });
        if jobs.running.len() >= MAX_RUNNING_JOBS {
            return Err((
                "session_busy",
                "too many session requests are running; retry shortly".to_owned(),
            ));
        }
        jobs.next = jobs.next.wrapping_add(1);
        let job = format!("session-{}-{}", std::process::id(), jobs.next);
        jobs.running.insert(job.clone());
        job
    };
    let thread_job = job.clone();
    let spawned = std::thread::Builder::new()
        .name("session-job".into())
        .spawn(move || {
            let outcome = run(&action);
            let stop_self = outcome.stopping_current;
            {
                let mut jobs = lock_jobs();
                jobs.running.remove(&thread_job);
                jobs.finished.insert(thread_job, (Instant::now(), outcome));
            }
            if stop_self {
                std::thread::sleep(SELF_STOP_DELAY);
                if let Err(error) = crate::session::stop_active_server() {
                    tracing::warn!(%error, "session.stop of the current session failed");
                }
            }
        });
    if let Err(err) = spawned {
        lock_jobs().running.remove(&job);
        return Err((
            "session_unavailable",
            format!("could not start the session job: {err}"),
        ));
    }
    Ok(job)
}

/// `Ok(None)` while the job runs; a finished job is handed out once.
pub(crate) fn poll_job(job: &str) -> Result<Option<SessionJobOutcome>, JobError> {
    let mut jobs = lock_jobs();
    if let Some((_, outcome)) = jobs.finished.remove(job) {
        return Ok(Some(outcome));
    }
    if jobs.running.contains(job) {
        return Ok(None);
    }
    Err(("not_found", format!("no session job {job:?}")))
}

/// Whether `info` is the session of this server process.
fn is_current(info: &crate::session::SessionInfo, current_socket: &Path) -> bool {
    Path::new(&info.socket_path) == current_socket
}

fn run(action: &SessionAction) -> SessionJobOutcome {
    let current_socket = crate::session::active_api_socket_path();
    let result = match action {
        SessionAction::List => Ok(false),
        SessionAction::Stop(name) => stop(name, &current_socket),
        SessionAction::Delete(name) => delete(name),
    };
    let sessions = list(&current_socket);
    match result {
        Ok(stopping_current) => SessionJobOutcome {
            success: true,
            error: None,
            sessions,
            stopping_current,
        },
        Err(error) => SessionJobOutcome {
            success: false,
            error: Some(error),
            sessions,
            stopping_current: false,
        },
    }
}

/// Stop session `name`. `Ok(true)`: it is this server's own session, which
/// the job stops after its outcome was handed out.
fn stop(name: &str, current_socket: &Path) -> Result<bool, String> {
    let target = crate::session::parse_target_name(name)?;
    let info = crate::session::session_info(target.as_deref());
    if is_current(&info, current_socket) {
        return Ok(true);
    }
    if !info.running {
        return Err(format!("session {name} is not running"));
    }
    crate::session::stop_session(target.as_deref()).map(|_| false)
}

/// Delete stopped session `name`; a running one is refused.
pub(crate) fn delete(name: &str) -> Result<bool, String> {
    let Some(target) = crate::session::parse_target_name(name)? else {
        return Err("the default session cannot be deleted".to_owned());
    };
    if crate::session::session_info(Some(&target)).running {
        return Err(format!(
            "session {name} is running; stop it before deleting"
        ));
    }
    crate::session::delete_session(&target).map(|_| false)
}

fn list(current_socket: &Path) -> Vec<SessionEntryInfo> {
    let sessions = match crate::session::list_sessions() {
        Ok(sessions) => sessions,
        Err(error) => {
            tracing::warn!(%error, "listing sessions failed");
            vec![crate::session::session_info(
                crate::session::active_name().as_deref(),
            )]
        }
    };
    let exe = jonggrang_exe();
    sessions
        .into_iter()
        .map(|info| {
            let current = is_current(&info, current_socket);
            let snapshot = info
                .running
                .then(|| snapshot_of(Path::new(&info.socket_path)))
                .flatten();
            let projects = snapshot
                .as_ref()
                .map(|snapshot| {
                    let dirs = snapshot
                        .panes
                        .iter()
                        .flat_map(|pane| [pane.foreground_cwd.as_deref(), pane.cwd.as_deref()])
                        .flatten();
                    session_projects(dirs, &info.name, &info.socket_path)
                        .into_iter()
                        .map(|root| team_of(exe.as_deref(), root))
                        .collect()
                })
                .unwrap_or_default();
            SessionEntryInfo {
                current,
                running: info.running,
                workspaces: snapshot.as_ref().map(|s| count(s.workspaces.len())),
                panes: snapshot.as_ref().map(|s| count(s.panes.len())),
                projects,
                teams: snapshot
                    .as_ref()
                    .map(|s| team_names(s.workspaces.iter().map(|w| w.label.as_str())))
                    .unwrap_or_default(),
                default: info.default,
                name: info.name,
            }
        })
        .collect()
}

/// Team names from workspace labels: `jonggrang:<name>` gives `<name>`,
/// other labels are not teams. `jonggrang attach`'s picker reads the same
/// labels (`gather_sessions` in jg-cli), so both lists name the same teams.
pub(crate) fn team_names<'a>(labels: impl Iterator<Item = &'a str>) -> Vec<String> {
    labels
        .filter_map(|label| label.strip_prefix("jonggrang:"))
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// `session.snapshot` of the server at `socket`, if it answers in time.
fn snapshot_of(socket: &Path) -> Option<crate::api::schema::SessionSnapshot> {
    let client = crate::api::client::ApiClient::for_target(
        crate::api::client::ConnectionTarget::SocketPath(socket.to_path_buf()),
    );
    let request = Request {
        id: "session-job:snapshot".into(),
        method: Method::SessionSnapshot(EmptyParams::default()),
    };
    let value = client
        .request_value_with_timeout(&request, SNAPSHOT_TIMEOUT)
        .ok()?;
    match crate::api::client::parse_response_value(value).ok()?.result {
        ResponseResult::SessionSnapshot { snapshot } => Some(*snapshot),
        _ => None,
    }
}

/// Roots of the jonggrang projects under `dirs` whose `.jonggrang/runtime.json`
/// names session `name` (or its socket), sorted.
pub(crate) fn session_projects<'a>(
    dirs: impl Iterator<Item = &'a str>,
    name: &str,
    socket: &str,
) -> Vec<String> {
    let roots: BTreeSet<String> = dirs.filter_map(super::jonggrang::project_root).collect();
    roots
        .into_iter()
        .filter(|root| {
            let path = Path::new(root).join(".jonggrang").join("runtime.json");
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .is_some_and(|runtime| runtime_names_session(&runtime, name, socket))
        })
        .take(MAX_PROJECTS_PER_SESSION)
        .collect()
}

/// A project's runtime.json names a session by name or by socket path.
pub(crate) fn runtime_names_session(runtime: &serde_json::Value, name: &str, socket: &str) -> bool {
    runtime["session"].as_str() == Some(name) || runtime["socket"].as_str() == Some(socket)
}

/// Team summary from `jonggrang --json status` output.
pub(crate) fn team_summary(root: String, status: Option<&serde_json::Value>) -> SessionProjectInfo {
    let Some(status) = status else {
        return SessionProjectInfo {
            root,
            agents_live: None,
            tasks_done: None,
            tasks_total: None,
        };
    };
    let agents_live = status["agents"].as_array().map(|agents| {
        count(
            agents
                .iter()
                .filter(|agent| agent["status"].as_str() != Some("gone"))
                .count(),
        )
    });
    let counts = status["counts"].as_object();
    let tasks_done = counts
        .and_then(|counts| counts.get("done"))
        .and_then(serde_json::Value::as_u64)
        .map(|done| u32::try_from(done).unwrap_or(u32::MAX));
    let tasks_total = counts.map(|counts| {
        let total: u64 = counts
            .iter()
            .filter(|(state, _)| state.as_str() != "cancelled")
            .filter_map(|(_, n)| n.as_u64())
            .sum();
        u32::try_from(total).unwrap_or(u32::MAX)
    });
    SessionProjectInfo {
        root,
        agents_live,
        tasks_done,
        tasks_total,
    }
}

fn team_of(exe: Option<&Path>, root: String) -> SessionProjectInfo {
    let status = exe.and_then(|exe| jonggrang_status(exe, &root));
    team_summary(root, status.as_ref())
}

/// The jonggrang binary this server runs inside, if it does.
fn jonggrang_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("jonggrang"))
        .then_some(exe)
}

/// `jonggrang --root <root> --json status`, bounded by [`STATUS_TIMEOUT`].
fn jonggrang_status(exe: &Path, root: &str) -> Option<serde_json::Value> {
    let mut command = std::process::Command::new(exe);
    command
        .arg("--root")
        .arg(root)
        .args(["--json", "status"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    for name in SCRUBBED_VARS {
        command.env_remove(name);
    }
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut text).ok()?;
        Some(text)
    });
    let deadline = Instant::now() + STATUS_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let text = reader.join().ok()??;
    serde_json::from_str(&text).ok()
}

impl App {
    pub(super) fn handle_session_job_start(&mut self, id: String, action: SessionAction) -> String {
        match start_job(action) {
            Ok(job) => encode_success(id, ResponseResult::SessionJobStarted { job }),
            Err((code, message)) => encode_error(id, code, message),
        }
    }

    pub(super) fn handle_session_job_result(
        &mut self,
        id: String,
        params: SessionJobParams,
    ) -> String {
        match poll_job(&params.job) {
            Ok(outcome) => encode_success(
                id,
                ResponseResult::SessionJobResult {
                    job: params.job,
                    outcome,
                },
            ),
            Err((code, message)) => encode_error(id, code, message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_names_come_from_jonggrang_workspace_labels() {
        let labels = [
            "jonggrang:docs-site",
            "scratch",
            "jonggrang:demo-app",
            "jonggrang:",
        ];
        assert_eq!(
            team_names(labels.into_iter()),
            vec!["docs-site".to_owned(), "demo-app".to_owned()]
        );
    }

    #[test]
    fn team_summary_counts_live_agents_and_open_tasks() {
        let status = serde_json::json!({
            "agents": [
                {"name": "lead", "status": "working"},
                {"name": "worker-1", "status": "idle"},
                {"name": "worker-2", "status": "gone"},
            ],
            "counts": {"done": 4, "queued": 2, "running": 1, "cancelled": 3},
        });
        let info = team_summary("/p".into(), Some(&status));
        assert_eq!(info.agents_live, Some(2));
        assert_eq!(info.tasks_done, Some(4));
        assert_eq!(info.tasks_total, Some(7));
        let unknown = team_summary("/p".into(), None);
        assert_eq!(unknown.agents_live, None);
        assert_eq!(unknown.tasks_total, None);
    }

    #[test]
    fn projects_are_those_whose_runtime_names_the_session() {
        let dir = std::env::temp_dir().join(format!("candi-session-jobs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ours = dir.join("ours");
        let other = dir.join("other");
        let plain = dir.join("plain");
        for (project, runtime) in [
            (&ours, Some(r#"{"session":"team","socket":"/s/team.sock"}"#)),
            (&other, Some(r#"{"session":"elsewhere"}"#)),
            (&plain, None),
        ] {
            std::fs::create_dir_all(project.join(".jonggrang")).unwrap();
            std::fs::create_dir_all(project.join("src")).unwrap();
            if let Some(runtime) = runtime {
                std::fs::write(project.join(".jonggrang/runtime.json"), runtime).unwrap();
            }
        }
        let dirs = [
            ours.join("src").display().to_string(),
            ours.display().to_string(),
            other.display().to_string(),
            plain.display().to_string(),
            "/".to_owned(),
        ];
        let found = session_projects(dirs.iter().map(String::as_str), "team", "/nope");
        assert_eq!(found, vec![ours.display().to_string()]);
        // Matched by socket path too (a default session has no recorded name).
        let by_socket = session_projects(dirs.iter().map(String::as_str), "x", "/s/team.sock");
        assert_eq!(by_socket, vec![ours.display().to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_refuses_the_default_session_and_bad_names() {
        assert!(delete("default").unwrap_err().contains("default"));
        assert!(start_job(SessionAction::Delete("../x".into())).is_err());
        assert!(start_job(SessionAction::Stop(String::new())).is_err());
    }
}
