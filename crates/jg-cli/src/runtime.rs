//! The embedded runtime: candi (our herdr fork) is linked into `jonggrang` as
//! a library. One binary, no separate `candi`:
//!
//! - `jonggrang runtime <candi args…>` is the old `candi` command (hidden
//!   alias `jonggrang candi …`). candi re-executes itself the same way: it
//!   is told its launch prefix is `runtime` (server daemon, live handoff,
//!   client) and exports `CANDI_BIN_PATH=<jonggrang>` plus
//!   `CANDI_BIN_ARGS=runtime` to panes, hooks and plugins.
//! - `jonggrang attach [--session S] [--follow-size]`.
//!
//! Nothing of candi (logging, terminal setup, tokio) runs unless one of those
//! paths is taken: [`route`] only looks at argv.
use anyhow::{bail, Context};
use jg_runtime::Candi;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

/// Session name when a project's directory name leaves nothing usable.
const FALLBACK_SESSION: &str = "jonggrang";

/// File in a candi session directory naming the project root that owns the
/// session name, so two projects with the same directory name never share one.
const CLAIM_FILE: &str = "jonggrang-root";

/// `name` as a candi session name: lowercase, runs of anything outside
/// `[a-z0-9._-]` become one `-`, at most 48 bytes (room for a hash suffix).
pub fn session_slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            s.push(c);
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let mut s = s.trim_matches(|c| c == '-' || c == '.').to_string();
    s.truncate(48);
    let s = s.trim_end_matches(['-', '.']).to_string();
    if jg_runtime::valid_session_name(&s) {
        s
    } else {
        FALLBACK_SESSION.to_string()
    }
}

/// Stable short hash of a root path (FNV-1a, 6 hex digits).
fn root_hash(root: &str) -> String {
    let h = root.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{:06x}", h & 0xff_ffff)
}

/// The candi session a project uses by default: the slug of its directory
/// name, or `<slug>-<hash>` when that name is already owned by another root.
/// Ownership is a claim file in the session's directory under `sessions`
/// (candi's `<config>/sessions`); a directory without one (a session the
/// user made) counts as taken. With `claim`, the chosen name is written.
pub fn project_session(root: &Path, sessions: Option<&Path>, claim: bool) -> String {
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let base = session_slug(&crate::project::project_name(&canon));
    let Some(sessions) = sessions else {
        return base;
    };
    let me = canon.to_string_lossy().into_owned();
    let hashed = format!("{base}-{}", root_hash(&me));
    for name in [&base, &hashed] {
        let dir = sessions.join(name);
        match std::fs::read_to_string(dir.join(CLAIM_FILE)) {
            Ok(owner) if owner.trim() == me => return name.clone(),
            Ok(_) => continue,
            Err(_) if dir.exists() => continue,
            Err(_) => {
                if claim {
                    let _ = std::fs::create_dir_all(&dir)
                        .and_then(|()| std::fs::write(dir.join(CLAIM_FILE), &me));
                }
                return name.clone();
            }
        }
    }
    hashed
}

/// The session `up` uses: `--session`, else `$CANDI_SESSION`, else the
/// session recorded in runtime.json while it is usable (its server answers,
/// or it is stopped with its state saved: a project that recorded its own
/// session keeps it, and `up` never starts a second team beside it), else
/// `default` (the shared session, see [`up_default`]). `usable` asks about
/// a recorded session; `default` is only called when needed.
pub fn up_session(
    flag: Option<String>,
    env: Option<String>,
    recorded: Option<Option<String>>,
    usable: impl Fn(&str) -> bool,
    default: impl FnOnce() -> String,
) -> String {
    flag.filter(|s| !s.is_empty())
        .or_else(|| env.filter(|s| !s.is_empty()))
        .or_else(|| known_session(recorded, usable))
        .unwrap_or_else(default)
}

/// The session this project already has: the one recorded in runtime.json
/// (`recorded`, see [`recorded_session`]) while it is usable (its server
/// answers, or it is stopped with its state saved). `None`: the project has
/// no session yet, or its recorded one was deleted; on a terminal `up` then
/// asks where to run.
pub fn known_session(
    recorded: Option<Option<String>>,
    usable: impl Fn(&str) -> bool,
) -> Option<String> {
    recorded.flatten().filter(|s| !s.is_empty() && usable(s))
}

/// [`known_session`] for `root`, with the real candi sessions.
pub fn project_known_session(root: &Path) -> Option<String> {
    known_session(recorded_session(root), |s| {
        jg_runtime::Candi::for_session(s).is_ok() || session_exists(s)
    })
}

/// The shared candi session every team joins unless told otherwise: candi's
/// own default session (`<config>/candi.sock`). Each project's team is a
/// space (`jonggrang:<project>`) in it.
pub const SHARED_SESSION: &str = "default";

/// [`project_session`] in candi's real sessions directory: the per-project
/// name (the wizard's New session row, `[session] per_project = true`).
pub fn default_session(root: &Path, claim: bool) -> String {
    project_session(root, jg_runtime::sessions_dir().as_deref(), claim)
}

/// `[session] per_project` in candi's config.toml (`src`): `true` keeps
/// one session per project instead of the shared one. Anything else
/// (missing, not a bool, not TOML) is `false`.
pub fn per_project_in(src: &str) -> bool {
    src.parse::<toml_edit::DocumentMut>()
        .ok()
        .and_then(|d| d.get("session")?.get("per_project")?.as_bool())
        .unwrap_or(false)
}

/// [`per_project_in`] for the real candi config.toml.
pub fn per_project() -> bool {
    crate::onboard::candi_cfg::path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|s| per_project_in(&s))
}

/// The session `up` falls back to when nothing names one: the shared
/// `default`, or with `per_project` the project's own name ([`default_session`],
/// claimed when `claim`).
pub fn fallback_session(root: &Path, claim: bool, per_project: bool) -> String {
    if per_project {
        default_session(root, claim)
    } else {
        SHARED_SESSION.to_string()
    }
}

/// [`fallback_session`] with the real config.
pub fn up_default(root: &Path, claim: bool) -> String {
    fallback_session(root, claim, per_project())
}

/// The subcommand that selects candi.
pub const RUNTIME: &str = "runtime";

/// How long `up` waits for a server it started.
const SERVER_START_TIMEOUT: Duration = Duration::from_secs(15);

/// What argv asks for, decided before clap runs.
#[derive(Debug, PartialEq)]
pub enum Route {
    /// Run candi with this full argument vector (argv[0] first).
    Candi(Vec<OsString>),
    /// `jonggrang --version` / `-V`.
    Version,
    /// Everything else: jonggrang's own CLI.
    Jonggrang,
}

pub fn route(args: &[OsString]) -> Route {
    match args.get(1).and_then(|a| a.to_str()) {
        Some(RUNTIME | "candi") => {
            let mut v = vec![args[0].clone()];
            v.extend(args[2..].iter().cloned());
            Route::Candi(v)
        }
        Some("--version" | "-V") if args.len() == 2 => Route::Version,
        _ => Route::Jonggrang,
    }
}

/// `jonggrang X.Y.Z (<commit>[-dirty], candi …)`; the commit part only for a
/// build from a git checkout. A stale MCP server parses this line of the
/// installed binary (jg_mcp stale.rs `Build::parse`).
pub fn version_line() -> String {
    format!(
        "jonggrang {} ({}candi {})",
        env!("CARGO_PKG_VERSION"),
        jg_mcp::build_commit_label(),
        candi::version()
    )
}

/// Run candi in this process with `args` (argv[0] first).
pub fn run_candi(args: Vec<OsString>) -> i32 {
    candi::set_launch_prefix(vec![RUNTIME.to_string()]);
    candi::set_host_version(env!("CARGO_PKG_VERSION"));
    let bridge = is_remote_bridge(&args);
    match candi::run(args) {
        Ok(()) => 0,
        // `attach --remote` runs this on the host over ssh: a detach closes
        // the connection, which is its normal end. Printed, the error would
        // reach the user's terminal through ssh's stderr.
        Err(e) if bridge && closed_connection(&e) => 0,
        Err(e) => {
            eprintln!("jonggrang runtime: {e}");
            1
        }
    }
}

/// `args` run candi's remote client bridge (the host side of
/// `attach --remote`: `[--session NAME] remote-client-bridge …`).
fn is_remote_bridge(args: &[OsString]) -> bool {
    let mut words = args.iter().skip(1);
    while let Some(w) = words.next() {
        if w == "--session" {
            words.next();
            continue;
        }
        if w.to_str().is_some_and(|s| s.starts_with("--session=")) {
            continue;
        }
        return w == "remote-client-bridge";
    }
    false
}

/// `e` says a side of the connection hung up.
fn closed_connection(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        e.kind(),
        ConnectionReset | ConnectionAborted | BrokenPipe | NotConnected | UnexpectedEof
    )
}

fn candi_args(words: &[&str]) -> Vec<OsString> {
    std::iter::once(
        std::env::args_os()
            .next()
            .unwrap_or_else(|| "jonggrang".into()),
    )
    .chain(words.iter().map(OsString::from))
    .collect()
}

/// The session `up` recorded for this project in `.jonggrang/runtime.json`.
/// `Some(None)`: recorded, but on candi's default session.
pub fn recorded_session(root: &Path) -> Option<Option<String>> {
    let text = std::fs::read_to_string(crate::link::runtime_file(root)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(v.get("session")?.as_str().map(str::to_string))
}

/// The workspace `up` recorded for this project in `.jonggrang/runtime.json`.
pub fn recorded_workspace(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(crate::link::runtime_file(root)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(v.get("workspace")?.as_str()?.to_string())
}

/// Where `up` starts a team: a session, the label of the workspace it
/// creates, or a live workspace it reuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub session: String,
    pub label: String,
    /// The clone's own workspace, still live in `session`: the team's tabs
    /// go there instead of a new workspace.
    pub reuse: Option<String>,
}

/// Where `up` in `root` starts the team. A project: [`up_session`] with its
/// own recorded session and default, in a new workspace `jonggrang:<project>`.
/// A clone `(repo, slug)` is a workspace labelled `<slug>` in its parent's
/// session, never a session of its own: its recorded session while alive,
/// else `$CANDI_SESSION` (the session the caller is in), else the parent's
/// recorded live session, else the parent's default (`default(repo)`). Its
/// recorded workspace is reused while it is live in that session.
/// `--session` (`flag`) always wins. `alive(session)` asks whether a server
/// answers; `ws_live(session, ws)` whether it still has the workspace.
#[allow(clippy::too_many_arguments)]
pub fn up_place(
    root: &Path,
    project: &str,
    clone: Option<(&Path, &str)>,
    flag: Option<String>,
    env: Option<String>,
    alive: impl Fn(&str) -> bool,
    ws_live: impl Fn(&str, &str) -> bool,
    default: impl FnOnce(&Path) -> String,
) -> Place {
    let Some((repo, name)) = clone else {
        return Place {
            session: up_session(flag, env, recorded_session(root), alive, || default(root)),
            label: format!("jonggrang:{project}"),
            reuse: None,
        };
    };
    let own = recorded_session(root)
        .flatten()
        .filter(|s| !s.is_empty() && alive(s));
    let session = flag
        .filter(|s| !s.is_empty())
        .or_else(|| own.clone())
        .or_else(|| env.filter(|s| !s.is_empty()))
        .or_else(|| {
            recorded_session(repo)
                .flatten()
                .filter(|s| !s.is_empty() && alive(s))
        })
        .unwrap_or_else(|| default(repo));
    let reuse = recorded_workspace(root)
        .filter(|w| own.as_deref() == Some(session.as_str()) && ws_live(&session, w));
    Place {
        label: name.to_string(),
        session,
        reuse,
    }
}

/// This project's team as `up` finds it before starting one, from the
/// session and workspace recorded in `.jonggrang/runtime.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamState {
    /// The recorded session's server answers and still has the team's workspace.
    Running { session: String, workspace: String },
    /// The recorded session exists but its server is stopped (restorable).
    Stopped { session: String, workspace: String },
    /// No team for this project: `up` starts one.
    Absent,
}

/// [`TeamState`] from the recorded `session` / `workspace`: `alive(s)` asks
/// whether a server answers, `ws_live(s, w)` whether it still has the
/// workspace, `exists(s)` whether a stopped session is on disk. A recorded
/// default session (no name) never counts: `up` only joins named sessions.
pub fn team_state(
    session: Option<Option<String>>,
    workspace: Option<String>,
    alive: impl Fn(&str) -> bool,
    ws_live: impl Fn(&str, &str) -> bool,
    exists: impl Fn(&str) -> bool,
) -> TeamState {
    let (Some(session), Some(workspace)) = (session.flatten().filter(|s| !s.is_empty()), workspace)
    else {
        return TeamState::Absent;
    };
    if alive(&session) {
        if ws_live(&session, &workspace) {
            TeamState::Running { session, workspace }
        } else {
            // The team's workspace was closed: a new team goes there.
            TeamState::Absent
        }
    } else if exists(&session) {
        TeamState::Stopped { session, workspace }
    } else {
        TeamState::Absent
    }
}

/// What `up` does about [`TeamState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpAction {
    /// Start a team (no team yet, or the user asked for a second one).
    Start,
    /// Join the team: start (restore) the session first when `restore`.
    Attach {
        session: String,
        workspace: String,
        restore: bool,
    },
}

/// The `up` decision. A running or stopped team in the recorded session is
/// joined, never started again. `--session` (`flag`) naming another session
/// while the team runs asks on a terminal (`ask(running, flag)`: true =
/// attach to the running team, false = start a second team there) and is an
/// error off one. A stopped team with another `--session` starts there.
pub fn up_action(
    state: &TeamState,
    flag: Option<&str>,
    tty: bool,
    ask: impl FnOnce(&str, &str) -> anyhow::Result<bool>,
) -> anyhow::Result<UpAction> {
    let flag = flag.filter(|s| !s.is_empty());
    match state {
        TeamState::Absent => Ok(UpAction::Start),
        TeamState::Running { session, workspace } => {
            let attach = UpAction::Attach {
                session: session.clone(),
                workspace: workspace.clone(),
                restore: false,
            };
            match flag {
                None => Ok(attach),
                Some(f) if f == session => Ok(attach),
                Some(f) if tty => Ok(if ask(session, f)? {
                    attach
                } else {
                    UpAction::Start
                }),
                Some(f) => bail!(
                    "this project's team already runs in session `{session}`; `--session {f}` would start a second team.\n\
                     hint: attach to it with `jonggrang attach`, or stop it first \
                     (`jonggrang runtime session stop {session}`), then run `up --session {f}` again \
                     (on a terminal `up` asks instead)"
                ),
            }
        }
        TeamState::Stopped { session, workspace } => match flag {
            Some(f) if f != session => Ok(UpAction::Start),
            _ => Ok(UpAction::Attach {
                session: session.clone(),
                workspace: workspace.clone(),
                restore: true,
            }),
        },
    }
}

/// A candi session on disk (running or stopped). `default` lives in the
/// config directory itself: it exists once its state was saved there.
pub fn session_exists(name: &str) -> bool {
    jg_runtime::sessions_dir().is_some_and(|d| {
        if name == SHARED_SESSION {
            d.parent()
                .is_some_and(|c| c.join("session.json").is_file() || c.join("candi.sock").exists())
        } else {
            d.join(name).is_dir()
        }
    })
}

/// `jonggrang attach`: `--session`; else, on a terminal with more than one
/// candi session, the session picker (the project's session preselected);
/// exactly one session is attached to directly; else (or off a terminal)
/// the project's recorded session, else the session `up` would use (the
/// shared `default`, or the per-project one). The project's space is
/// focused first when the chosen session runs it.
pub fn attach(root: &Path, session: Option<String>) -> anyhow::Result<i32> {
    use crate::remote::picker::{self, Choice};
    let recorded = || recorded_session(root).unwrap_or_else(|| Some(up_default(root, false)));
    let choice = if session.is_some() || !picker::is_tty() {
        Choice::Default
    } else {
        let mark = recorded().unwrap_or_else(|| "default".to_string());
        picker::decide(
            crate::onboard::up::gather_sessions(),
            Some(mark),
            false,
            true,
            |mut p| {
                p.team_detail = team_detail(root);
                picker::run(p)
            },
        )?
    };
    let session = match choice {
        Choice::Quit => return Ok(0),
        Choice::Session(s) => Some(s),
        Choice::Default => match session {
            Some(s) => Some(s),
            None => recorded(),
        },
    };
    focus_team(root, session.as_deref().unwrap_or(SHARED_SESSION));
    // candi's default session is the one `attach` reaches without a name.
    let session = session.filter(|s| s != SHARED_SESSION);
    let args = match &session {
        Some(s) => candi_args(&["session", "attach", s]),
        None => candi_args(&[]),
    };
    Ok(run_candi(args))
}

/// Focus this project's recorded workspace in `session`, when that is the
/// session it was recorded in and its server answers: in a shared session
/// `attach` then lands on the project's space, not on another team's.
fn focus_team(root: &Path, session: &str) {
    let rec = recorded_session(root)
        .flatten()
        .unwrap_or_else(|| SHARED_SESSION.to_string());
    let (true, Some(ws)) = (rec == session, recorded_workspace(root)) else {
        return;
    };
    if let Ok(h) = Candi::for_session(session) {
        let _ = h.call("workspace.focus", serde_json::json!({ "workspace_id": ws }));
    }
}

/// This project's team for the picker's team column: its name and
/// `3 ag 5/9` (agents not gone, tasks done of all but cancelled).
fn team_detail(root: &Path) -> Option<(String, String)> {
    let p = crate::project::open(root).ok()?;
    let s = crate::board::snapshot(&p, 0).ok()?;
    let agents = s.agents.iter().filter(|a| a.status != "gone").count();
    let live: Vec<_> = s
        .tasks
        .iter()
        .filter(|t| t.status != jg_proto::TaskStatus::Cancelled)
        .collect();
    let done = live
        .iter()
        .filter(|t| t.status == jg_proto::TaskStatus::Done)
        .count();
    Some((
        crate::project::project_name(root),
        format!("{agents} ag {done}/{}", live.len()),
    ))
}

/// Longest Unix socket path the OS accepts: `sun_path` holds 104 bytes on
/// macOS and the BSDs, 108 on Linux, NUL included.
const MAX_SOCKET_PATH: usize = if cfg!(target_os = "linux") { 107 } else { 103 };

/// Where candi's server for `session` binds its socket:
/// `<config>/sessions/<session>/candi.sock` (`default`: `<config>/candi.sock`).
fn session_socket(session: &str) -> Option<std::path::PathBuf> {
    let sessions = jg_runtime::sessions_dir()?;
    Some(if session == "default" {
        sessions.parent()?.join("candi.sock")
    } else {
        sessions.join(session).join("candi.sock")
    })
}

/// A socket path that cannot be bound fails here with the path, not as a
/// silent server exit (the detached server's stderr is discarded). The server
/// also binds `<stem>-client.sock` next to `sock`, 7 bytes longer: that one
/// is checked too (it is what failed on macOS CI).
fn check_socket_len(sock: &Path) -> anyhow::Result<()> {
    check_one_socket_len(sock)?;
    check_one_socket_len(&client_socket_for(sock))
}

/// candi's client socket for the API socket `sock`: `<stem>-client.sock`
/// in the same directory (candi's `derive_client_socket_from_api_socket`).
fn client_socket_for(sock: &Path) -> std::path::PathBuf {
    let stem = sock.file_stem().and_then(|s| s.to_str()).unwrap_or("candi");
    sock.with_file_name(format!("{stem}-client.sock"))
}

fn check_one_socket_len(sock: &Path) -> anyhow::Result<()> {
    let len = sock.as_os_str().len();
    if len > MAX_SOCKET_PATH {
        bail!(
            "candi socket path is too long for a Unix socket ({len} bytes, the limit is \
             {MAX_SOCKET_PATH}): {}\nUse a shorter HOME or XDG_CONFIG_HOME, or a shorter \
             session name (--session).",
            sock.display()
        );
    }
    Ok(())
}

/// Connect to `session`, starting its server first when none is listening:
/// `jonggrang runtime --session <s> server`, detached, then wait for the
/// socket. Returns the handle and whether it started the server.
pub fn ensure_server(session: &str, cwd: &Path) -> anyhow::Result<(Candi, bool)> {
    if let Ok(h) = Candi::for_session(session) {
        return Ok((h, false));
    }
    if let Some(sock) = session_socket(session) {
        check_socket_len(&sock)?;
    }
    let exe = std::env::current_exe().context("locate the jonggrang binary")?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args([RUNTIME, "--session", session, "server"])
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        // The explicit --session wins; never inherit another server's socket.
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("CANDI_CLIENT_SOCKET_PATH")
        .env_remove("CANDI_SESSION");
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe; detaches the server from our
        // terminal and process group so it outlives `up`.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("start candi server for session `{session}`"))?;
    let deadline = Instant::now() + SERVER_START_TIMEOUT;
    loop {
        if let Ok(h) = Candi::for_session(session) {
            if h.ping().is_ok() {
                // Reaped by init after we exit; never waited on here.
                drop(child);
                return Ok((h, true));
            }
        }
        if let Ok(Some(status)) = child.try_wait() {
            bail!("candi server for session `{session}` exited at start ({status})");
        }
        if Instant::now() >= deadline {
            bail!(
                "candi server for session `{session}` did not answer within {}s",
                SERVER_START_TIMEOUT.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(
        session: Option<Option<&str>>,
        ws: Option<&str>,
        alive: bool,
        live: bool,
        exists: bool,
    ) -> TeamState {
        team_state(
            session.map(|s| s.map(str::to_string)),
            ws.map(str::to_string),
            |_| alive,
            |_, _| live,
            |_| exists,
        )
    }

    fn running() -> TeamState {
        TeamState::Running {
            session: "proj".into(),
            workspace: "w1".into(),
        }
    }

    fn never_ask(_: &str, _: &str) -> anyhow::Result<bool> {
        panic!("must not ask")
    }

    #[test]
    fn up_team_state_from_the_recorded_session() {
        assert_eq!(
            st(Some(Some("proj")), Some("w1"), true, true, true),
            running()
        );
        assert_eq!(
            st(Some(Some("proj")), Some("w1"), false, false, true),
            TeamState::Stopped {
                session: "proj".into(),
                workspace: "w1".into()
            }
        );
        // Running server whose team workspace was closed: start a team.
        assert_eq!(
            st(Some(Some("proj")), Some("w1"), true, false, true),
            TeamState::Absent
        );
        // Session gone from disk, nothing recorded, default session, no workspace.
        assert_eq!(
            st(Some(Some("proj")), Some("w1"), false, false, false),
            TeamState::Absent
        );
        assert_eq!(st(None, None, true, true, true), TeamState::Absent);
        assert_eq!(
            st(Some(None), Some("w1"), true, true, true),
            TeamState::Absent
        );
        assert_eq!(
            st(Some(Some("proj")), None, true, true, true),
            TeamState::Absent
        );
    }

    #[test]
    fn up_attaches_to_a_running_team() {
        let want = UpAction::Attach {
            session: "proj".into(),
            workspace: "w1".into(),
            restore: false,
        };
        assert_eq!(up_action(&running(), None, false, never_ask).unwrap(), want);
        assert_eq!(
            up_action(&running(), Some("proj"), false, never_ask).unwrap(),
            want
        );
        assert_eq!(
            up_action(&running(), Some(""), true, never_ask).unwrap(),
            want
        );
    }

    #[test]
    fn up_restores_a_stopped_team() {
        let stopped = TeamState::Stopped {
            session: "proj".into(),
            workspace: "w1".into(),
        };
        assert_eq!(
            up_action(&stopped, None, false, never_ask).unwrap(),
            UpAction::Attach {
                session: "proj".into(),
                workspace: "w1".into(),
                restore: true
            }
        );
        // Another session asked for: the stopped team is not in the way.
        assert_eq!(
            up_action(&stopped, Some("other"), false, never_ask).unwrap(),
            UpAction::Start
        );
    }

    #[test]
    fn up_starts_when_no_team_exists() {
        assert_eq!(
            up_action(&TeamState::Absent, None, true, never_ask).unwrap(),
            UpAction::Start
        );
        assert_eq!(
            up_action(&TeamState::Absent, Some("x"), false, never_ask).unwrap(),
            UpAction::Start
        );
    }

    #[test]
    fn up_other_session_asks_on_a_tty_and_errors_off_one() {
        let mut asked = None;
        let a = up_action(&running(), Some("other"), true, |r, f| {
            asked = Some((r.to_string(), f.to_string()));
            Ok(true)
        })
        .unwrap();
        assert_eq!(asked, Some(("proj".into(), "other".into())));
        assert!(matches!(a, UpAction::Attach { restore: false, .. }));
        assert_eq!(
            up_action(&running(), Some("other"), true, |_, _| Ok(false)).unwrap(),
            UpAction::Start
        );
        let e = up_action(&running(), Some("other"), false, never_ask)
            .unwrap_err()
            .to_string();
        assert!(e.contains("already runs in session `proj`"), "{e}");
        assert!(e.contains("jonggrang attach") && e.contains("hint:"), "{e}");
    }

    fn v(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn up_keeps_a_live_recorded_session() {
        let s = |x: &str| Some(x.to_string());
        let live = |n: &str| n == "jonggrang";
        let pick = |flag, env, rec| up_session(flag, env, rec, live, || "proj".into());
        // A live recorded session wins over the project default.
        assert_eq!(pick(None, None, Some(s("jonggrang"))), "jonggrang");
        // Its server is gone, or nothing (or candi's default) is recorded.
        assert_eq!(pick(None, None, Some(s("old"))), "proj");
        assert_eq!(pick(None, None, None), "proj");
        assert_eq!(pick(None, None, Some(None)), "proj");
        // --session, then $CANDI_SESSION, always win.
        assert_eq!(pick(s("x"), s("y"), Some(s("jonggrang"))), "x");
        assert_eq!(pick(None, s("y"), Some(s("jonggrang"))), "y");
        assert_eq!(pick(s(""), s(""), Some(s("jonggrang"))), "jonggrang");
        // The default (which claims a name) is not computed when unused.
        let n = up_session(None, None, Some(s("jonggrang")), live, || {
            panic!("default computed")
        });
        assert_eq!(n, "jonggrang");
    }

    /// The shared session: --session > $CANDI_SESSION > a recorded session
    /// (running or stopped with saved state) > `default`, or the
    /// per-project name with `[session] per_project = true`.
    #[test]
    fn up_falls_back_to_the_shared_default_session() {
        let s = |x: &str| Some(x.to_string());
        // `usable`: "mine" runs, "saved" is stopped with its state on disk.
        let usable = |n: &str| n == "mine" || n == "saved";
        let shared = || SHARED_SESSION.to_string();
        let pick = |flag, env, rec| up_session(flag, env, rec, usable, shared);
        assert_eq!(pick(None, None, None), "default");
        assert_eq!(pick(None, None, Some(None)), "default");
        assert_eq!(pick(None, None, Some(s("gone"))), "default");
        // A project that recorded its own session keeps it.
        assert_eq!(pick(None, None, Some(s("mine"))), "mine");
        assert_eq!(pick(None, None, Some(s("saved"))), "saved");
        assert_eq!(pick(None, s("env"), Some(s("mine"))), "env");
        assert_eq!(pick(s("flag"), s("env"), Some(s("mine"))), "flag");
        // The fallback: shared, or the project's own with per_project.
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("My App");
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(fallback_session(&root, false, false), "default");
        assert_eq!(
            fallback_session(&root, false, true),
            default_session(&root, false)
        );
    }

    /// A project knows its session while the recorded one runs or is
    /// stopped with its state saved; a deleted one (or none) is unknown.
    #[test]
    fn known_session_is_a_usable_recorded_one() {
        let s = |x: &str| Some(x.to_string());
        let usable = |n: &str| n == "alive" || n == "saved";
        assert_eq!(known_session(Some(s("alive")), usable), s("alive"));
        assert_eq!(known_session(Some(s("saved")), usable), s("saved"));
        assert_eq!(known_session(Some(s("gone")), usable), None);
        assert_eq!(known_session(Some(s("")), usable), None);
        assert_eq!(known_session(Some(None), usable), None);
        assert_eq!(known_session(None, usable), None);
    }

    #[test]
    fn per_project_is_read_from_the_session_table() {
        assert!(!per_project_in(""));
        assert!(!per_project_in("[session]\nauto_upgrade = false\n"));
        assert!(per_project_in("[session]\nper_project = true\n"));
        assert!(!per_project_in("[session]\nper_project = false\n"));
        assert!(!per_project_in("[session]\nper_project = \"yes\"\n"));
        assert!(!per_project_in("not toml ["));
        assert!(!per_project_in("per_project = true\n"));
    }

    #[test]
    fn an_overlong_socket_path_is_named_in_the_error() {
        assert!(check_socket_len(Path::new("/h/.config/candi/sessions/s/candi.sock")).is_ok());
        let long = format!("/{}/candi.sock", "a".repeat(120));
        let e = check_socket_len(Path::new(&long)).unwrap_err().to_string();
        assert!(e.contains("too long for a Unix socket"), "{e}");
        assert!(e.contains(&long), "{e}");
        // The client socket is 7 bytes longer than the API socket: a path
        // that fits only for the API socket is refused, naming the client one.
        let dir = "a".repeat(MAX_SOCKET_PATH - "/candi.sock".len() - 1);
        let edge = format!("/{dir}/candi.sock");
        assert_eq!(edge.len(), MAX_SOCKET_PATH);
        let e = check_socket_len(Path::new(&edge)).unwrap_err().to_string();
        assert!(e.contains("candi-client.sock"), "{e}");
    }

    #[test]
    fn session_slug_is_a_valid_candi_name() {
        assert_eq!(session_slug("jonggrang2"), "jonggrang2");
        assert_eq!(session_slug("My Project (v2)"), "my-project-v2");
        assert_eq!(session_slug("..hidden"), "hidden");
        assert_eq!(session_slug("kopi_ö.rs"), "kopi_-.rs");
        assert_eq!(session_slug("..."), FALLBACK_SESSION);
        assert_eq!(session_slug("日本"), FALLBACK_SESSION);
        let long = session_slug(&"a".repeat(200));
        assert_eq!(long.len(), 48);
        for n in ["My Project (v2)", "x y", &"b-".repeat(40)] {
            assert!(jg_runtime::valid_session_name(&session_slug(n)), "{n}");
        }
    }

    #[test]
    fn one_session_per_project_with_a_hash_on_collision() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let sessions = base.join("sessions");
        let a = base.join("one/app");
        let b = base.join("two/app");
        let c = base.join("Other Thing");
        for d in [&a, &b, &c] {
            std::fs::create_dir_all(d).unwrap();
        }
        // Without a sessions dir: just the slug.
        assert_eq!(project_session(&a, None, true), "app");
        // A lookup does not claim.
        assert_eq!(project_session(&a, Some(&sessions), false), "app");
        assert!(!sessions.join("app").exists());
        // First project claims the plain name, and keeps it.
        assert_eq!(project_session(&a, Some(&sessions), true), "app");
        assert_eq!(project_session(&a, Some(&sessions), true), "app");
        // Same dir name, different root: a stable hashed name.
        let hb = project_session(&b, Some(&sessions), true);
        assert!(
            hb.starts_with("app-") && hb.len() == "app-".len() + 6,
            "{hb}"
        );
        assert_eq!(project_session(&b, Some(&sessions), false), hb);
        assert!(jg_runtime::valid_session_name(&hb));
        // The first project still gets the plain name.
        assert_eq!(project_session(&a, Some(&sessions), false), "app");
        assert_eq!(project_session(&c, Some(&sessions), true), "other-thing");
        // A session the user made (dir, no claim) is not taken over.
        std::fs::create_dir_all(sessions.join("mine")).unwrap();
        let m = base.join("mine");
        std::fs::create_dir_all(&m).unwrap();
        assert_ne!(project_session(&m, Some(&sessions), true), "mine");
    }

    #[test]
    fn runtime_and_candi_subcommands_strip_one_word() {
        assert_eq!(
            route(&v(&["jonggrang", "runtime", "session", "list"])),
            Route::Candi(v(&["jonggrang", "session", "list"]))
        );
        assert_eq!(
            route(&v(&["/x/jonggrang", "candi", "--version"])),
            Route::Candi(v(&["/x/jonggrang", "--version"]))
        );
        assert_eq!(
            route(&v(&["jonggrang", "runtime"])),
            Route::Candi(v(&["jonggrang"]))
        );
    }

    #[test]
    fn the_remote_bridge_ends_quietly_when_a_side_hangs_up() {
        assert!(is_remote_bridge(&v(&["jonggrang", "remote-client-bridge"])));
        assert!(is_remote_bridge(&v(&[
            "jonggrang",
            "--session",
            "api",
            "remote-client-bridge",
            "--idle-timeout-v1"
        ])));
        assert!(is_remote_bridge(&v(&[
            "j",
            "--session=api",
            "remote-client-bridge"
        ])));
        assert!(!is_remote_bridge(&v(&["jonggrang", "session", "list"])));
        assert!(!is_remote_bridge(&v(&[
            "jonggrang",
            "--session",
            "remote-client-bridge"
        ])));
        assert!(!is_remote_bridge(&v(&["jonggrang"])));
        use std::io::{Error, ErrorKind};
        assert!(closed_connection(&Error::from(ErrorKind::ConnectionReset)));
        assert!(closed_connection(&Error::from(ErrorKind::BrokenPipe)));
        assert!(!closed_connection(&Error::other("no server")));
    }

    #[test]
    fn everything_else_is_jonggrang() {
        assert_eq!(route(&v(&["jonggrang", "--version"])), Route::Version);
        assert_eq!(route(&v(&["jonggrang", "-V"])), Route::Version);
        assert_eq!(
            route(&v(&["jonggrang", "hook", "pre_tool", "--agent", "claude"])),
            Route::Jonggrang
        );
        assert_eq!(
            route(&v(&["jonggrang", "task", "runtime"])),
            Route::Jonggrang
        );
        // No argv[0] dispatch: a binary named `candi` is still jonggrang.
        assert_eq!(
            route(&v(&["/bin/candi", "session", "list"])),
            Route::Jonggrang
        );
        assert_eq!(route(&v(&[])), Route::Jonggrang);
    }

    #[test]
    fn version_names_both() {
        let l = version_line();
        assert!(l.starts_with("jonggrang ") && l.contains("candi "), "{l}");
        // A stale MCP server can read it back.
        assert!(
            jg_mcp::build_commit_label().is_empty() || l.contains(", candi "),
            "{l}"
        );
    }

    #[test]
    fn recorded_session_reads_runtime_json() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(recorded_session(d.path()), None);
        std::fs::create_dir_all(d.path().join(".jonggrang")).unwrap();
        let f = crate::link::runtime_file(d.path());
        std::fs::write(&f, r#"{"session":"jgx","socket":"/s"}"#).unwrap();
        assert_eq!(recorded_session(d.path()), Some(Some("jgx".into())));
        std::fs::write(&f, r#"{"session":null,"socket":"/s"}"#).unwrap();
        assert_eq!(recorded_session(d.path()), Some(None));
    }
}
