//! The stdio transport: an operator server in a child process
//! (`jonggrang mcp --operator …`) spoken to over its stdin and stdout, on
//! the same machine. No pairing, no network: the child runs as this user.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::error::{Error, Result};
use crate::operator::Operator;
use crate::Mode;

/// Lines of the child's stderr kept for error messages.
const STDERR_TAIL: usize = 20;

/// How to start a local operator server: `jonggrang mcp --operator` with
/// its mode, projects and session, or any command that speaks the operator
/// protocol on stdio ([`OperatorCommand::binary`], [`OperatorCommand::args`]).
///
/// ```no_run
/// use jonggrang_sdk::{Mode, OperatorCommand};
///
/// # async fn demo() -> jonggrang_sdk::Result<()> {
/// let op = OperatorCommand::new()
///     .mode(Mode::ReadOnly)
///     .project("/home/me/code/app")
///     .spawn()
///     .await?;
/// println!("{:#}", op.team_status().await?);
/// op.close().await;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct OperatorCommand {
    binary: OsString,
    args: Option<Vec<OsString>>,
    mode: Option<Mode>,
    projects: Vec<String>,
    session: Option<String>,
    extra: Vec<OsString>,
    envs: Vec<(OsString, OsString)>,
    dir: Option<PathBuf>,
    client_name: String,
}

impl Default for OperatorCommand {
    fn default() -> Self {
        OperatorCommand::new()
    }
}

impl OperatorCommand {
    /// `jonggrang mcp --operator`, `jonggrang` found on `PATH`, in the
    /// server's default mode (control) and scope.
    pub fn new() -> Self {
        OperatorCommand {
            binary: "jonggrang".into(),
            args: None,
            mode: None,
            projects: Vec::new(),
            session: None,
            extra: Vec::new(),
            envs: Vec::new(),
            dir: None,
            client_name: "jonggrang-sdk".into(),
        }
    }

    /// The program to run (default `jonggrang` on `PATH`).
    pub fn binary(mut self, path: impl Into<OsString>) -> Self {
        self.binary = path.into();
        self
    }

    /// Replaces the whole argument list (`mcp --operator`, the mode, the
    /// projects and the session are then not added): for a wrapper such
    /// as `ssh host jonggrang mcp --operator`.
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args = Some(args.into_iter().map(Into::into).collect());
        self
    }

    /// `--mode`: `read-only`, `control` (the server's default) or `full`.
    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = Some(mode);
        self
    }

    /// `--project`: allow this project root (repeatable).
    pub fn project(mut self, root: impl Into<String>) -> Self {
        self.projects.push(root.into());
        self
    }

    /// `--session`: the candi session in scope.
    pub fn session(mut self, session: impl Into<String>) -> Self {
        self.session = Some(session.into());
        self
    }

    /// One more argument after the generated ones (e.g. `--allow-session`).
    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.extra.push(arg.into());
        self
    }

    /// An environment variable for the child.
    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.envs.push((key.into(), value.into()));
        self
    }

    /// The child's working directory.
    pub fn current_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.dir = Some(dir.into());
        self
    }

    /// The `clientInfo.name` sent in `initialize` (default `jonggrang-sdk`).
    pub fn client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = name.into();
        self
    }

    /// The argument list the child gets.
    pub fn argv(&self) -> Vec<OsString> {
        let mut v: Vec<OsString> = match &self.args {
            Some(a) => a.clone(),
            None => {
                let mut v: Vec<OsString> = vec!["mcp".into(), "--operator".into()];
                if let Some(m) = self.mode {
                    v.push("--mode".into());
                    v.push(m.as_str().into());
                }
                for p in &self.projects {
                    v.push("--project".into());
                    v.push(p.into());
                }
                if let Some(s) = &self.session {
                    v.push("--session".into());
                    v.push(s.into());
                }
                v
            }
        };
        v.extend(self.extra.iter().cloned());
        v
    }

    /// The command as a [`std::process::Command`] (stdio not set up).
    pub fn command(&self) -> std::process::Command {
        let mut c = std::process::Command::new(&self.binary);
        c.args(self.argv());
        for (k, v) in &self.envs {
            c.env(k, v);
        }
        if let Some(d) = &self.dir {
            c.current_dir(d);
        }
        c
    }

    /// Starts the child and opens the operator on it
    /// ([`Operator::stdio_named`]).
    pub async fn spawn(&self) -> Result<Operator> {
        Operator::stdio_named(self.command(), &self.client_name).await
    }
}

/// The child behind a stdio operator (cheap to clone): closing kills it,
/// and its exit status and stderr explain why the stream ended.
#[derive(Debug, Clone)]
pub(crate) struct StdioConn {
    child: Arc<Mutex<Child>>,
    closed: Arc<AtomicBool>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    /// Set when the child's stderr reached its end.
    stderr_done: Arc<AtomicBool>,
    program: String,
}

impl StdioConn {
    /// Kills the child (it has nothing to flush: every reply is a line).
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = self.child.lock().unwrap().start_kill();
    }

    /// The error for how the child ended (waiting up to 500 ms for it to
    /// exit), else `fallback`.
    pub(crate) async fn error(&self, fallback: Error) -> Error {
        if self.closed.load(Ordering::Relaxed) {
            return Error::Closed("closed by this client".into());
        }
        let mut status = None;
        for _ in 0..50 {
            if let Ok(Some(s)) = self.child.lock().unwrap().try_wait() {
                status = Some(s);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let Some(status) = status else {
            return fallback;
        };
        // Let the stderr reader catch up with the last lines.
        for _ in 0..50 {
            if self.stderr_done.load(Ordering::Relaxed) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let startup = self
            .stderr
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|l| crate::error::startup_error(l, status.code()));
        if let Some(e) = startup {
            return e;
        }
        let tail = self
            .stderr
            .lock()
            .unwrap()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let mut msg = format!("the operator process {:?} exited ({status})", self.program);
        if !tail.is_empty() {
            msg.push_str(": ");
            msg.push_str(tail.trim());
        }
        Error::Closed(msg)
    }
}

/// Spawns `cmd` with piped stdio: the connection and its stdin and stdout.
pub(crate) fn spawn(
    cmd: std::process::Command,
) -> Result<(
    StdioConn,
    tokio::process::ChildStdin,
    tokio::process::ChildStdout,
)> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut cmd = Command::from(cmd);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| Error::Unreachable(format!("starting {program:?}: {e}")))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::Unreachable(format!("{program:?}: no stdio pipes")));
    };
    let stderr: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let stderr_done = Arc::new(AtomicBool::new(false));
    if let Some(err) = child.stderr.take() {
        let tail = stderr.clone();
        let done = stderr_done.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let mut t = tail.lock().unwrap();
                if t.len() == STDERR_TAIL {
                    t.pop_front();
                }
                t.push_back(l);
            }
            done.store(true, Ordering::Relaxed);
        });
    } else {
        stderr_done.store(true, Ordering::Relaxed);
    }
    let conn = StdioConn {
        child: Arc::new(Mutex::new(child)),
        closed: Arc::new(AtomicBool::new(false)),
        stderr,
        stderr_done,
        program,
    };
    Ok((conn, stdin, stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_is_built_from_the_options() {
        let c = OperatorCommand::new()
            .mode(Mode::ReadOnly)
            .project("/a")
            .project("/b")
            .session("s")
            .arg("--allow-session")
            .arg("s");
        let argv: Vec<String> = c
            .argv()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(
            argv,
            [
                "mcp",
                "--operator",
                "--mode",
                "read-only",
                "--project",
                "/a",
                "--project",
                "/b",
                "--session",
                "s",
                "--allow-session",
                "s"
            ]
        );
        let raw = OperatorCommand::new()
            .binary("ssh")
            .args(["box", "jonggrang", "mcp", "--operator"])
            .mode(Mode::Full);
        assert_eq!(raw.argv().len(), 4);
        assert_eq!(raw.command().get_program(), "ssh");
    }
}
