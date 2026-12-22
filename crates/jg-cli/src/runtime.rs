//! The embedded runtime: candi (our herdr fork) is linked into `jonggrang` as
//! a library. One binary, no separate `candi`:
//!
//! - `jonggrang runtime <candi args…>` is the old `candi` command (hidden
//!   alias `jonggrang candi …`). candi re-executes itself the same way: it
//!   is told its launch prefix is `runtime` (server daemon, live handoff,
//!   client) and exports `CANDI_BIN_PATH=<jonggrang>` plus
//!   `CANDI_BIN_ARGS=runtime` to panes, hooks and plugins.
//! - `jonggrang attach [--session S]`.
//!
//! Nothing of candi (logging, terminal setup, tokio) runs unless one of those
//! paths is taken: [`route`] only looks at argv.
use anyhow::{bail, Context};
use jg_runtime::Candi;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

/// Session `up` and `attach` use when none is given.
pub const DEFAULT_SESSION: &str = "jonggrang";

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

pub fn version_line() -> String {
    format!(
        "jonggrang {} (candi {})",
        env!("CARGO_PKG_VERSION"),
        candi::version()
    )
}

/// Run candi in this process with `args` (argv[0] first).
pub fn run_candi(args: Vec<OsString>) -> i32 {
    candi::set_launch_prefix(vec![RUNTIME.to_string()]);
    match candi::run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("jonggrang runtime: {e}");
            1
        }
    }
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

/// `jonggrang attach`: `--session`, else the project's recorded session,
/// else `jonggrang`.
pub fn attach(root: &Path, session: Option<String>) -> anyhow::Result<i32> {
    let session = match session {
        Some(s) => Some(s),
        None => recorded_session(root).unwrap_or(Some(DEFAULT_SESSION.into())),
    };
    let args = match &session {
        Some(s) => candi_args(&["session", "attach", s]),
        None => candi_args(&[]),
    };
    Ok(run_candi(args))
}

/// Connect to `session`, starting its server first when none is listening:
/// `jonggrang runtime --session <s> server`, detached, then wait for the
/// socket. Returns the handle and whether it started the server.
pub fn ensure_server(session: &str, cwd: &Path) -> anyhow::Result<(Candi, bool)> {
    if let Ok(h) = Candi::for_session(session) {
        return Ok((h, false));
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

    fn v(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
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
        assert!(l.starts_with("jonggrang ") && l.contains("(candi "), "{l}");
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
