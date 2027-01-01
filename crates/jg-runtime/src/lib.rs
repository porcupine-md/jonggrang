//! candi socket client. See docs/architecture.md and `jonggrang runtime api schema --json`.
//!
//! candi is Jonggrang's fork of herdr (`herdr/` in this repository). The wire
//! protocol is herdr's, unchanged; only names and paths differ. This client
//! never reads `HERDR_*` variables and never resolves herdr's socket, so an
//! inherited `HERDR_SOCKET_PATH` (e.g. when running inside a herdr pane) can
//! not make it talk to herdr.
//!
//! Protocol: newline-delimited JSON over a Unix socket. One connection per
//! call: write `{"id","method","params"}\n`, read lines until the response with
//! the same id (`{"id","result"}` or `{"id","error":{"code","message"}}`).
//!
//! Live test (needs a running named session; never the default one):
//! ```text
//! setsid nohup jonggrang runtime --session jgtest-rt server >/dev/null 2>&1 &   # headless server
//! CANDI_SOCKET_PATH=~/.config/candi/sessions/jgtest-rt/candi.sock \
//!   cargo test -p jg-runtime -- --ignored --nocapture live_candi
//! jonggrang runtime --session jgtest-rt server stop && jonggrang runtime session delete jgtest-rt
//! ```
pub mod fixtures;
pub mod layout;
mod live;
pub use live::{live_view, shown_status, PaneLive, PaneProbe};

use jg_proto::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Read timeout for calls that do not block server-side.
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Added to a call's own `timeout_ms` before giving up on the socket.
const TIMEOUT_MARGIN: Duration = Duration::from_secs(15);
/// Startup timeout passed to `agent.start` (candi accepts 3001..=300000).
const AGENT_START_TIMEOUT_MS: u64 = 60_000;

const STATUSES: [&str; 5] = ["idle", "working", "blocked", "done", "unknown"];

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct Candi {
    pub socket: PathBuf,
}

/// Old name from when Jonggrang drove an installed herdr. Use [`Candi`].
#[deprecated(
    note = "renamed to `Candi`: jg-runtime now targets candi, the Jonggrang fork of herdr"
)]
pub type Herdr = Candi;

/// Failure of one call, before it is flattened into `jg_proto::Error`.
#[derive(Debug)]
enum CallError {
    /// The server answered with an error body.
    Api { code: String, message: String },
    /// Socket / protocol failure.
    Transport(String),
}

impl CallError {
    fn code(&self) -> Option<&str> {
        match self {
            CallError::Api { code, .. } => Some(code),
            CallError::Transport(_) => None,
        }
    }
    fn into_error(self, method: &str) -> Error {
        match self {
            CallError::Api { code, message } => {
                Error::Other(format!("candi {method}: {code}: {message}"))
            }
            CallError::Transport(m) => Error::Other(format!("candi {method}: {m}")),
        }
    }
}

/// candi's config dir: `$XDG_CONFIG_HOME/candi`, else `$HOME/.config/candi`
/// (candi/src/config/io.rs `config_dir`).
fn config_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(x) = env("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(x).join("candi"));
    }
    env("HOME")
        .filter(|s| !s.is_empty())
        .map(|h| PathBuf::from(h).join(".config/candi"))
}

/// Where candi keeps named sessions: `<config>/sessions` (each session is
/// a directory holding its `candi.sock`). `None` without HOME.
pub fn sessions_dir() -> Option<PathBuf> {
    config_dir(&|k: &str| std::env::var(k).ok()).map(|d| d.join("sessions"))
}

/// Same rules as candi/src/session.rs `validate_name`.
pub fn valid_session_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Socket resolution, mirroring candi's `active_api_socket_path`:
/// CANDI_SOCKET_PATH, else CANDI_SESSION (`<config>/sessions/<name>/candi.sock`;
/// "default" means the default session), else `<config>/candi.sock`.
fn resolve_socket(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(p) = env("CANDI_SOCKET_PATH").filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let dir = config_dir(env)?;
    match env("CANDI_SESSION") {
        Some(name) if name != "default" && valid_session_name(&name) => {
            Some(dir.join("sessions").join(name).join("candi.sock"))
        }
        _ => Some(dir.join("candi.sock")),
    }
}

fn get_str<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for k in path {
        cur = cur.get(*k)?;
    }
    cur.as_str()
}

fn require_str(v: &Value, path: &[&str], method: &str) -> Result<String> {
    get_str(v, path).map(str::to_string).ok_or_else(|| {
        Error::Other(format!(
            "candi {method}: response missing {}: {v}",
            path.join(".")
        ))
    })
}

/// Map candi's AgentStatus to the contract's strings.
fn normalize_status(s: Option<&str>) -> String {
    match s {
        Some(s) if STATUSES.contains(&s) => s.to_string(),
        _ => "unknown".to_string(),
    }
}

fn env_json(p: &PaneSpec) -> Value {
    json!(p.env)
}

/// Inherited variables to remove from an agent's pane, as name globs
/// (`*TOKEN*`, `AWS_*`; letters, digits, `_`, `*`), minus `keep` globs.
/// candi applies them twice: at pane creation ([`EnvScrub::pane_env`], the
/// reserved `=remove` / `=keep` keys of the pane's variables: the server's
/// own environment) and at `agent.start` ([`Candi::start_agent_scrubbed`]: a
/// `sh` wrapper unsets them right before exec, which also catches what shell
/// rc files export).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvScrub {
    pub remove: Vec<String>,
    pub keep: Vec<String>,
}

/// candi's reserved pane variable key for [`EnvScrub::remove`].
pub const ENV_REMOVE_KEY: &str = "=remove";
/// candi's reserved pane variable key for [`EnvScrub::keep`].
pub const ENV_KEEP_KEY: &str = "=keep";

/// `name` matches glob `pattern` (`*` matches any run), as candi matches.
fn glob_match(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

/// For a candi that predates removal patterns: `params` with the reserved
/// `=remove` / `=keep` keys taken out of `env` and every name of `names()`
/// (this process's variables) that they would remove set to "" instead.
/// `None` when `params` carries no reserved keys (the error is a real one).
fn blank_instead_of_remove(params: &Value, names: &dyn Fn() -> Vec<String>) -> Option<Value> {
    let env = params.get("env")?.as_object()?;
    let words = |k: &str| -> Vec<String> {
        env.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    if !env.contains_key(ENV_REMOVE_KEY) && !env.contains_key(ENV_KEEP_KEY) {
        return None;
    }
    let (remove, keep) = (words(ENV_REMOVE_KEY), words(ENV_KEEP_KEY));
    let mut out = env.clone();
    out.remove(ENV_REMOVE_KEY);
    out.remove(ENV_KEEP_KEY);
    for n in names() {
        if !out.contains_key(&n)
            && remove.iter().any(|p| glob_match(p, &n))
            && !keep.iter().any(|p| glob_match(p, &n))
        {
            out.insert(n, Value::String(String::new()));
        }
    }
    let mut params = params.clone();
    params["env"] = Value::Object(out);
    Some(params)
}

impl EnvScrub {
    /// Entries for a [`PaneSpec`]'s variables (none when nothing is removed).
    pub fn pane_env(&self) -> Vec<(String, String)> {
        if self.remove.is_empty() {
            return Vec::new();
        }
        let mut out = vec![(ENV_REMOVE_KEY.to_string(), self.remove.join(" "))];
        if !self.keep.is_empty() {
            out.push((ENV_KEEP_KEY.to_string(), self.keep.join(" ")));
        }
        out
    }
}

impl Candi {
    /// Resolve the socket: CANDI_SOCKET_PATH, else CANDI_SESSION
    /// (~/.config/candi/sessions/<name>/candi.sock), else ~/.config/candi/candi.sock.
    /// Fails when no server is listening there.
    pub fn connect() -> Result<Self> {
        let env = |k: &str| std::env::var(k).ok();
        let socket = resolve_socket(&env)
            .ok_or_else(|| Error::Other("cannot locate candi socket: HOME is not set".into()))?;
        let h = Candi::with_socket(socket);
        h.check_running()?;
        Ok(h)
    }

    /// Connect to a named session, ignoring an inherited CANDI_SOCKET_PATH
    /// (set when this process itself runs inside some candi pane).
    pub fn for_session(name: &str) -> Result<Self> {
        let env = |k: &str| match k {
            "CANDI_SOCKET_PATH" => None,
            "CANDI_SESSION" => Some(name.to_string()),
            _ => std::env::var(k).ok(),
        };
        let socket = resolve_socket(&env)
            .ok_or_else(|| Error::Other("cannot locate candi socket: HOME is not set".into()))?;
        let h = Candi::with_socket(socket);
        h.check_running()?;
        Ok(h)
    }

    /// Use an explicit socket path. Does not connect.
    pub fn with_socket(path: impl Into<PathBuf>) -> Self {
        Candi {
            socket: path.into(),
        }
    }

    fn check_running(&self) -> Result<()> {
        UnixStream::connect(&self.socket).map(|_| ()).map_err(|e| {
            Error::Other(format!(
                "candi is not running: start it with `jonggrang up` or `jonggrang runtime --session <name> server` (socket {}: {e})",
                self.socket.display()
            ))
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    /// Raw request: returns `result` or maps `error` to Error::Other.
    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        match self.request(method, params.clone()) {
            // A server from an older build refuses the reserved `=remove` /
            // `=keep` keys (`=` in a variable name): fall back to blanking.
            Err(e) if e.code() == Some("invalid_env") => {
                match blank_instead_of_remove(&params, &|| {
                    std::env::vars_os()
                        .filter_map(|(k, _)| k.into_string().ok())
                        .collect()
                }) {
                    Some(older) => self.request(method, older),
                    None => Err(e),
                }
            }
            r => r,
        }
        .map_err(|e| e.into_error(method))
    }

    fn request(&self, method: &str, params: Value) -> std::result::Result<Value, CallError> {
        let id = format!(
            "jg_{}_{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let read_timeout = read_timeout_for(&params);
        let mut stream = UnixStream::connect(&self.socket).map_err(|e| {
            CallError::Transport(format!(
                "candi is not running: start it with `jonggrang up` or `jonggrang runtime --session <name> server` (socket {}: {e})",
                self.socket.display()
            ))
        })?;
        let tx = |e: std::io::Error| CallError::Transport(e.to_string());
        stream.set_read_timeout(read_timeout).map_err(tx)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(tx)?;
        let mut line = serde_json::to_string(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| CallError::Transport(e.to_string()))?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(tx)?;
        stream.flush().map_err(tx)?;

        let mut reader = BufReader::new(stream);
        let mut buf = String::new();
        loop {
            buf.clear();
            let n = reader.read_line(&mut buf).map_err(|e| {
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) {
                    CallError::Transport(format!(
                        "no response within {}s",
                        read_timeout.map(|d| d.as_secs()).unwrap_or(0)
                    ))
                } else {
                    tx(e)
                }
            })?;
            if n == 0 {
                return Err(CallError::Transport(
                    "connection closed before response".into(),
                ));
            }
            let Ok(v) = serde_json::from_str::<Value>(buf.trim()) else {
                continue; // not JSON: ignore
            };
            if v.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                continue; // unrelated line (event, other id)
            }
            if let Some(err) = v.get("error") {
                return Err(CallError::Api {
                    code: get_str(err, &["code"]).unwrap_or("error").to_string(),
                    message: get_str(err, &["message"]).unwrap_or("").to_string(),
                });
            }
            return match v.get("result") {
                Some(r) => Ok(r.clone()),
                None => Err(CallError::Transport(format!(
                    "response has neither result nor error: {v}"
                ))),
            };
        }
    }

    pub fn ping(&self) -> Result<()> {
        self.call("ping", json!({})).map(|_| ())
    }

    /// `agent.list` result: `{"type":"agent_list","agents":[AgentInfo..]}`.
    pub fn list_agents(&self) -> Result<Value> {
        self.call("agent.list", json!({}))
    }

    fn pane_status(&self, pane_id: &str) -> std::result::Result<String, CallError> {
        let r = self.request("pane.get", json!({ "pane_id": pane_id }))?;
        Ok(normalize_status(get_str(&r, &["pane", "agent_status"])))
    }
}

/// What `agent.get <target>` says about a managed agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    /// Interactive and waiting for input: prompts will be accepted.
    Ready,
    /// Not there yet: no agent in the pane / `agent_not_ready`, the managed
    /// launch is pending, or it is busy. Carries a short status.
    Starting(String),
}

/// Error codes that mean "the agent is still coming up": retry.
pub const NOT_READY_CODES: [&str; 2] = ["agent_not_ready", "agent_not_found"];

/// `agent.rename` refusals that pass once the agent finished starting.
pub const RENAME_LATER_CODES: [&str; 2] = ["agent_launch_pending", "agent_not_ready"];

/// Agent statuses that mean "waiting for input". Pi reports `done` (not
/// `idle`) once it has finished a turn, and right after it starts.
pub const READY_STATUSES: [&str; 2] = ["idle", "done"];

/// Is `status` one of [`READY_STATUSES`]?
pub fn is_ready_status(status: &str) -> bool {
    READY_STATUSES.contains(&status)
}

/// Readiness from one `AgentInfo` object (`agent.get` result's `agent`).
///
/// Ready when the status is idle/done, the managed launch is not pending,
/// and either candi says `interactive_ready`, or candi detects a known agent
/// (`agent` label) in the pane with no managed launch at all. candi drops the
/// launch state when it clears a launch (deadline, the agent re-identifying
/// itself after Claude's trust dialog), and a name bound again afterwards by
/// `agent.rename` (the kickoff re-asserts it) carries no launch state either:
/// such an agent never reports `interactive_ready`, named or not. A pane
/// with no detected agent (the shell still at its prompt) is starting.
pub fn readiness_of(agent: &Value) -> Readiness {
    let st = normalize_status(agent["agent_status"].as_str());
    let interactive = agent["interactive_ready"].as_bool().unwrap_or(false);
    let pending = agent["launch_pending"].as_bool().unwrap_or(false);
    let detected = agent["agent"].as_str().is_some_and(|s| !s.is_empty());
    if !is_ready_status(&st) {
        Readiness::Starting(st)
    } else if !pending && (interactive || detected) {
        Readiness::Ready
    } else {
        Readiness::Starting("starting".into())
    }
}

/// A launch candi keeps pending although the agent already waits at its
/// prompt: status idle/done, `launch_pending`, and a detected agent in the
/// pane. Only then may a kickoff be typed into the pane: a blocked pane (a
/// dialog), a working one, or a bare shell (no detected agent) would get the
/// text and Enter as an answer or a shell command.
pub fn stuck_launch(agent: &Value) -> bool {
    is_ready_status(&normalize_status(agent["agent_status"].as_str()))
        && agent["launch_pending"].as_bool().unwrap_or(false)
        && agent["agent"].as_str().is_some_and(|s| !s.is_empty())
}

impl Candi {
    /// [`stuck_launch`] for the agent at `target` (a pane id). Any error is
    /// `false`: never type into a pane we cannot see.
    pub fn launch_stuck(&self, target: &str) -> bool {
        self.request("agent.get", json!({ "target": target }))
            .is_ok_and(|r| stuck_launch(&r["agent"]))
    }

    /// `agent.start` with `scrub`: candi unsets the matching variables in the
    /// pane's shell right before it execs the agent. Same as
    /// [`Runtime::start_agent`] when `scrub` removes nothing.
    pub fn start_agent_scrubbed(
        &self,
        pane_id: &str,
        name: &str,
        kind: &str,
        args: &[String],
        scrub: &EnvScrub,
    ) -> Result<()> {
        let mut params = json!({
            "pane_id": pane_id,
            "name": name,
            "kind": kind,
            "args": args,
            "timeout_ms": AGENT_START_TIMEOUT_MS,
        });
        if !scrub.remove.is_empty() {
            params["env_remove"] = json!(scrub.remove);
            if !scrub.keep.is_empty() {
                params["env_keep"] = json!(scrub.keep);
            }
        }
        self.call("agent.start", params).map(|_| ())
    }

    /// One `agent.get`. `target` is best a pane id (stable: candi may drop
    /// an agent's name), but a name works too. See [`readiness_of`].
    /// `agent_not_ready` / `agent_not_found` are `Starting`, other errors fail.
    pub fn readiness(&self, target: &str) -> Result<Readiness> {
        const M: &str = "agent.get";
        match self.request(M, json!({ "target": target })) {
            Ok(r) => Ok(readiness_of(&r["agent"])),
            Err(e) if e.code().is_some_and(|c| NOT_READY_CODES.contains(&c)) => {
                Ok(Readiness::Starting("starting".into()))
            }
            Err(e) => Err(e.into_error(M)),
        }
    }

    /// Poll [`Candi::readiness`] every `poll` until `Ready` or `timeout`.
    pub fn wait_ready(&self, target: &str, timeout: Duration, poll: Duration) -> Result<()> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let last = match self.readiness(target)? {
                Readiness::Ready => return Ok(()),
                Readiness::Starting(s) => s,
            };
            if std::time::Instant::now() >= deadline {
                return Err(Error::Other(format!(
                    "candi agent {target} not ready after {}s (last status: {last})",
                    timeout.as_secs()
                )));
            }
            std::thread::sleep(poll);
        }
    }

    /// Wait until the agent at `target` (a pane id, preferably) is ready,
    /// then `agent.prompt` it. A prompt refused with `agent_not_ready` /
    /// `agent_not_found` (the race right after `agent.start`, or after a
    /// dialog) waits and retries, all within `timeout`.
    pub fn prompt_when_ready(
        &self,
        target: &str,
        text: &str,
        timeout: Duration,
        poll: Duration,
    ) -> Result<()> {
        const M: &str = "agent.prompt";
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            self.wait_ready(target, left, poll)?;
            match self.request(M, json!({ "target": target, "text": text })) {
                Ok(_) => return Ok(()),
                Err(e)
                    if e.code().is_some_and(|c| NOT_READY_CODES.contains(&c))
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(poll);
                }
                Err(e) => return Err(e.into_error(M)),
            }
        }
    }

    /// `agent.rename`: (re)bind candi agent name `name` to `target`.
    pub fn rename_agent(&self, target: &str, name: &str) -> Result<()> {
        self.call("agent.rename", json!({ "target": target, "name": name }))
            .map(|_| ())
    }

    /// Give the agent in `pane` the name `name` in candi: the pane label
    /// right away, then `agent.rename`. Right after `agent.start` candi
    /// refuses a rename (`agent_launch_pending`, or `agent_not_ready`), so
    /// that waits for the agent ([`Candi::wait_ready`]) and retries until
    /// `timeout`. Any other error, or still refused at the deadline, is
    /// returned (callers treat it as a warning: the ledger is the source of
    /// truth for names).
    pub fn relabel_agent(
        &self,
        pane: &str,
        name: &str,
        timeout: Duration,
        poll: Duration,
    ) -> Result<()> {
        const M: &str = "agent.rename";
        self.rename_pane(pane, name)?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match self.request(M, json!({ "target": pane, "name": name })) {
                Ok(_) => return Ok(()),
                Err(e)
                    if e.code().is_some_and(|c| RENAME_LATER_CODES.contains(&c))
                        && std::time::Instant::now() < deadline =>
                {
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    // A timeout here is fine: the retry below reports it.
                    let _ = self.wait_ready(pane, left, poll);
                    std::thread::sleep(poll.min(left));
                }
                Err(e) => return Err(e.into_error(M)),
            }
        }
    }

    /// `pane.split` with the target keeping `ratio` (0.1..0.9) of the space.
    pub fn split_ratio(
        &self,
        target: &str,
        direction: &str,
        pane: &PaneSpec,
        ratio: f32,
    ) -> Result<String> {
        let r = self.call(
            "pane.split",
            json!({
                "target_pane_id": target,
                "direction": direction,
                "ratio": ratio.clamp(0.1, 0.9),
                "cwd": pane.cwd.to_string_lossy(),
                "env": env_json(pane),
                "focus": false,
            }),
        )?;
        require_str(&r, &["pane", "pane_id"], "pane.split")
    }

    /// Set the pane's title (`pane.report_metadata`, source `jonggrang`).
    pub fn set_title(&self, pane_id: &str, title: &str) -> Result<()> {
        self.call(
            "pane.report_metadata",
            json!({ "pane_id": pane_id, "source": "jonggrang", "title": title }),
        )
        .map(|_| ())
    }

    /// `pane.focus`.
    pub fn focus_pane(&self, pane_id: &str) -> Result<()> {
        self.call("pane.focus", json!({ "pane_id": pane_id }))
            .map(|_| ())
    }

    /// Type `text` into the pane and press Enter (`pane.send_input`).
    pub fn run_in_pane(&self, pane_id: &str, text: &str) -> Result<()> {
        self.call(
            "pane.send_input",
            json!({ "pane_id": pane_id, "text": text, "keys": ["Enter"] }),
        )
        .map(|_| ())
    }

    /// Does the pane still exist? `Ok(false)` only on `pane_not_found`;
    /// transport errors stay errors (unknown, not gone).
    pub fn pane_exists(&self, pane_id: &str) -> Result<bool> {
        match self.request("pane.get", json!({ "pane_id": pane_id })) {
            Ok(_) => Ok(true),
            Err(e) if e.code() == Some("pane_not_found") => Ok(false),
            Err(e) => Err(e.into_error("pane.get")),
        }
    }

    /// `pane.move` into `tab_id`, splitting `target_pane_id` so it keeps
    /// `ratio` and `pane_id` takes the `direction` side (`right` or `down`).
    pub fn move_pane(
        &self,
        pane_id: &str,
        tab_id: &str,
        direction: &str,
        target_pane_id: &str,
        ratio: f32,
    ) -> Result<()> {
        if direction != "right" && direction != "down" {
            return Err(Error::Invalid(format!(
                "split direction must be right|down, got {direction:?}"
            )));
        }
        self.call(
            "pane.move",
            json!({
                "pane_id": pane_id,
                "focus": false,
                "destination": {
                    "type": "tab",
                    "tab_id": tab_id,
                    "target_pane_id": target_pane_id,
                    "split": direction,
                    "ratio": ratio.clamp(0.1, 0.9),
                },
            }),
        )
        .map(|_| ())
    }

    /// `pane.move` with destination `new_tab`. Returns the created tab id.
    pub fn new_tab(
        &self,
        pane_id: &str,
        workspace_id: Option<&str>,
        label: Option<&str>,
    ) -> Result<String> {
        let mut destination = serde_json::Map::new();
        destination.insert("type".into(), json!("new_tab"));
        if let Some(id) = workspace_id {
            destination.insert("workspace_id".into(), json!(id));
        }
        if let Some(label) = label {
            destination.insert("label".into(), json!(label));
        }
        let r = self.call(
            "pane.move",
            json!({
                "pane_id": pane_id,
                "focus": false,
                "destination": Value::Object(destination),
            }),
        )?;
        require_str(&r, &["move_result", "created_tab", "tab_id"], "pane.move")
    }

    /// `pane.close`.
    pub fn close_pane(&self, pane_id: &str) -> Result<()> {
        self.call("pane.close", json!({ "pane_id": pane_id }))
            .map(|_| ())
    }

    /// `tab.create`. Returns `(tab_id, root_pane_id)`.
    pub fn tab_create(
        &self,
        workspace_id: Option<&str>,
        label: Option<&str>,
        cwd: Option<&str>,
    ) -> Result<(String, String)> {
        const M: &str = "tab.create";
        let mut params = serde_json::Map::new();
        params.insert("focus".into(), json!(false));
        if let Some(id) = workspace_id {
            params.insert("workspace_id".into(), json!(id));
        }
        if let Some(label) = label {
            params.insert("label".into(), json!(label));
        }
        if let Some(cwd) = cwd {
            params.insert("cwd".into(), json!(cwd));
        }
        let r = self.call(M, Value::Object(params))?;
        Ok((
            require_str(&r, &["tab", "tab_id"], M)?,
            require_str(&r, &["root_pane", "pane_id"], M)?,
        ))
    }

    /// `tab.list`, optionally limited to one workspace.
    pub fn tab_list(&self, workspace_id: Option<&str>) -> Result<Vec<TabSummary>> {
        let params = match workspace_id {
            Some(id) => json!({ "workspace_id": id }),
            None => json!({}),
        };
        let r = self.call("tab.list", params)?;
        let tabs = r
            .get("tabs")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Other(format!("candi tab.list: response missing tabs: {r}")))?;
        tabs.iter()
            .map(|t| {
                Ok(TabSummary {
                    tab_id: require_str(t, &["tab_id"], "tab.list")?,
                    workspace_id: require_str(t, &["workspace_id"], "tab.list")?,
                    label: get_str(t, &["label"]).unwrap_or("").to_string(),
                })
            })
            .collect()
    }

    /// `pane.rename`.
    pub fn rename_pane(&self, pane_id: &str, label: &str) -> Result<()> {
        self.call("pane.rename", json!({ "pane_id": pane_id, "label": label }))
            .map(|_| ())
    }
}

/// One row of `tab.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabSummary {
    pub tab_id: String,
    pub workspace_id: String,
    pub label: String,
}

/// Whether `cwd` is a `jonggrang branch` checkout: a folder directly inside
/// `<repo>.clones/` (jg-cli's `clone::clones_dir`). candi still checks that
/// it is a linked Git worktree before it marks the space.
pub fn in_branch_clone(cwd: &Path) -> bool {
    cwd.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() > ".clones".len() && name.ends_with(".clones"))
}

/// Socket read timeout: the call's own `timeout_ms` (top level or under
/// `wait`) plus a margin; `agent.wait` without a timeout blocks indefinitely.
fn read_timeout_for(params: &Value) -> Option<Duration> {
    let ms = params
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .or_else(|| {
            params
                .get("wait")
                .and_then(|w| w.get("timeout_ms"))
                .and_then(Value::as_u64)
        });
    match ms {
        Some(ms) => Some(Duration::from_millis(ms) + TIMEOUT_MARGIN),
        None if params.get("until").is_some() || params.get("wait").is_some() => None,
        None => Some(DEFAULT_READ_TIMEOUT),
    }
}

impl Runtime for Candi {
    fn create_workspace(&self, label: &str, pane: &PaneSpec) -> Result<(String, String)> {
        const M: &str = "workspace.create";
        let mut params = json!({
            "cwd": pane.cwd.to_string_lossy(),
            "env": env_json(pane),
            "label": label,
            "focus": false,
        });
        if in_branch_clone(&pane.cwd) {
            // candi marks it a linked worktree space (as its own
            // worktree.open does), so the space menu offers "Close branch…"
            // and the mark survives a restore. Older servers ignore it.
            params["worktree"] = json!(true);
        }
        let r = self.call(M, params)?;
        let ws = require_str(&r, &["workspace", "workspace_id"], M)?;
        if let Some(p) = get_str(&r, &["root_pane", "pane_id"]) {
            return Ok((ws, p.to_string()));
        }
        // Older servers: find the workspace's first pane.
        let l = self.call("pane.list", json!({ "workspace_id": ws }))?;
        let pane_id = l
            .get("panes")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|p| get_str(p, &["pane_id"]))
            .ok_or_else(|| Error::Other(format!("candi {M}: workspace {ws} has no panes")))?;
        Ok((ws, pane_id.to_string()))
    }

    fn split(&self, target: &str, direction: &str, pane: &PaneSpec) -> Result<String> {
        if direction != "right" && direction != "down" {
            return Err(Error::Invalid(format!(
                "split direction must be right|down, got {direction:?}"
            )));
        }
        let r = self.call(
            "pane.split",
            json!({
                "target_pane_id": target,
                "direction": direction,
                "cwd": pane.cwd.to_string_lossy(),
                "env": env_json(pane),
                "focus": false,
            }),
        )?;
        require_str(&r, &["pane", "pane_id"], "pane.split")
    }

    fn start_agent(&self, pane_id: &str, name: &str, kind: &str, args: &[String]) -> Result<()> {
        self.call(
            "agent.start",
            json!({
                "pane_id": pane_id,
                "name": name,
                "kind": kind,
                "args": args,
                "timeout_ms": AGENT_START_TIMEOUT_MS,
            }),
        )
        .map(|_| ())
    }

    fn prompt(&self, target: &str, text: &str) -> Result<()> {
        self.call("agent.prompt", json!({ "target": target, "text": text }))
            .map(|_| ())
    }

    /// `agent.get`; a plain (non-agent) pane falls back to `pane.get`, whose
    /// status is normally "unknown".
    fn agent_status(&self, target: &str) -> Result<String> {
        const M: &str = "agent.get";
        match self.request(M, json!({ "target": target })) {
            Ok(r) => Ok(normalize_status(get_str(&r, &["agent", "agent_status"]))),
            Err(e) if e.code() == Some("agent_not_found") => match self.pane_status(target) {
                Ok(s) => Ok(s),
                Err(_) => Err(e.into_error(M)),
            },
            Err(e) => Err(e.into_error(M)),
        }
    }

    /// `agent.wait`. On candi's `timeout` error, returns the current status
    /// instead of failing; callers compare it against `until`.
    fn wait(&self, target: &str, until: &[&str], timeout_ms: u64) -> Result<String> {
        const M: &str = "agent.wait";
        if let Some(bad) = until.iter().find(|u| !STATUSES.contains(u)) {
            return Err(Error::Invalid(format!("unknown agent status {bad:?}")));
        }
        match self.request(
            M,
            json!({ "target": target, "until": until, "timeout_ms": timeout_ms }),
        ) {
            Ok(r) => Ok(normalize_status(get_str(&r, &["agent", "agent_status"]))),
            Err(e) if e.code() == Some("timeout") => self.agent_status(target),
            Err(e) => Err(e.into_error(M)),
        }
    }

    /// `pane.read` (source "recent") when `target` is a pane id; otherwise
    /// `agent.read`, which also resolves agent names.
    fn read(&self, target: &str, lines: usize) -> Result<String> {
        let lines = lines.min(u32::MAX as usize);
        match self.request(
            "pane.read",
            json!({
                "pane_id": target,
                "source": "recent",
                "lines": lines,
                "format": "text",
                "strip_ansi": true,
            }),
        ) {
            Ok(r) => require_str(&r, &["read", "text"], "pane.read"),
            Err(e) if e.code() == Some("pane_not_found") => {
                let r = self.call(
                    "agent.read",
                    json!({
                        "target": target,
                        "source": "recent",
                        "lines": lines,
                        "format": "text",
                        "strip_ansi": true,
                    }),
                )?;
                require_str(&r, &["read", "text"], "agent.read")
            }
            Err(e) => Err(e.into_error("pane.read")),
        }
    }

    fn notify(&self, title: &str, body: &str) -> Result<()> {
        self.call("notification.show", json!({ "title": title, "body": body }))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests;
