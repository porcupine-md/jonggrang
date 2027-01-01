//! Operator MCP (`jonggrang mcp --operator`, docs/operator-mcp.md): an
//! outside agent (Hermes, OpenClaw, any MCP client) drives jonggrang and
//! candi the way the user does, not as a team member.
//!
//! - Scope: one candi session ([`OperatorConfig::session`]) and an optional
//!   project allowlist; projects outside it are invisible and refused.
//! - Authority: [`Mode`]. read-only lists only the read tools; control
//!   lists everything but risky actions wait for the user's confirm in candi
//!   ([`needs_confirm`], [`candi_confirm`], crate::operator_confirm);
//!   full needs none.
//! - Every call is logged as an operator action: in the project's event
//!   log, else in a session-level log ([`OperatorConfig::log_file`]).
//! - Secrets stay guarded in every mode: arguments naming a protected store
//!   are refused, and every result is passed through the secret redactor.
use crate::{
    error_reply, ok_reply, pretty, ToolOut, INVALID_PARAMS, METHOD_NOT_FOUND, PARSE_ERROR,
};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub use crate::operator_candi::{candi_confirm, CandiFn, PaneKind, SessionCandiFn, Target};
pub use crate::operator_confirm::{Ask, Broker, ConfirmFn, Verdict};
pub use crate::operator_events::{EventsState, Subs};

/// Every operator tool: the project and board tools, then the candi tools.
pub fn tool_defs_all() -> Vec<ToolSpec> {
    let mut v = crate::operator_tools::defs();
    v.push(host_info_def());
    v.push(ping_def());
    v.extend(crate::operator_plan::defs());
    v.extend(crate::operator_candi::defs());
    v.extend(crate::operator_files::defs());
    v.extend(crate::operator_host::defs());
    v.extend(crate::operator_agents::defs());
    v.extend(crate::operator_leases::defs());
    v
}

/// The pseudo-agent operator actions are recorded under.
pub const OPERATOR: &str = "operator";
/// Event kind of one operator tool call.
pub const CALL_EVENT: &str = "operator.call";
/// Argument strings longer than this are shortened in the log.
pub const LOG_TEXT_CHARS: usize = 200;

/// The notification an operator sends when a call starts waiting for the
/// user's confirm: `{id, request, tool, why, secs}` (docs/operator-mcp.md).
pub const CONFIRM_PENDING: &str = "notifications/jonggrang/confirm_pending";

/// The `host_info` tool: what the host is (read-only, every mode).
pub fn host_info_def() -> ToolSpec {
    ToolSpec {
        name: "host_info",
        read_only: true,
        def: crate::tool(
            "host_info",
            "The host this operator runs on: host name, jonggrang version and binary path, OS and architecture, \
             system uptime, the agent harnesses (installed, logged in; harness_status has more), \
             and (control and full mode) the names of the tunnel devices paired with it.",
            json!({}),
            &[],
        ),
    }
}

/// The `ping` tool: the server's clock and version, to measure latency
/// (read-only, every mode, not logged).
pub fn ping_def() -> ToolSpec {
    ToolSpec {
        name: "ping",
        read_only: true,
        def: crate::tool(
            "ping",
            "Answer at once with the server's clock (server_time_ms, Unix milliseconds) and jonggrang version: \
             time the round trip to measure latency. Runs nothing and is not logged.",
            json!({}),
            &[],
        ),
    }
}

/// The `ping` result: `{server_time_ms, version}`.
pub fn ping_result() -> Value {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    json!({"server_time_ms": ms, "version": env!("CARGO_PKG_VERSION")})
}

/// Machine-readable codes of tool refusals: the `jonggrang.code` of an
/// `isError: true` result ([`error_code`]), with what each means.
pub const ERROR_CODES: &[(&str, &str)] = &[
    ("unknown_tool", "No such tool (or not listed in this mode)."),
    (
        "mode",
        "The device's mode does not allow this tool (read-only, or candi_call off).",
    ),
    (
        "confirm_denied",
        "Control mode: the user denied the confirm.",
    ),
    (
        "confirm_timeout",
        "Control mode: nobody answered the confirm in time.",
    ),
    (
        "confirm_nobody",
        "Control mode: no candi client is attached to confirm.",
    ),
    (
        "project_not_found",
        "The project is outside the allowlist or unknown.",
    ),
    (
        "project_ambiguous",
        "`project` omitted while ambiguous, or two projects share the name.",
    ),
    ("no_board", "The project folder has no jonggrang board yet."),
    (
        "out_of_scope",
        "The target (pane, path, session) is outside this operator's scope.",
    ),
    (
        "refused",
        "An argument names a protected store, or the action is refused for safety.",
    ),
    (
        "bad_argument",
        "A missing, malformed or out-of-range argument.",
    ),
    (
        "not_found",
        "The named task, file, agent or other object does not exist.",
    ),
    (
        "rate_limited",
        "Too many calls or too much at once: retry later.",
    ),
    (
        "not_running",
        "The candi session the call needs (the agent's or the project's) is stopped or cannot be reached, or runs without the project's workspace: start it with session_create, team_up or `jonggrang up`.",
    ),
    (
        "unsupported",
        "The host's candi is older and lacks the candi API method the tool needs: upgrade jonggrang on the host.",
    ),
    (
        "failed",
        "Anything else: the underlying command failed (read the text).",
    ),
];

/// The [`ERROR_CODES`] code of a refusal text.
pub fn error_code(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    let has = |p: &str| t.contains(p);
    if t.starts_with("unknown tool:") {
        "unknown_tool"
    } else if t.starts_with("unsupported:") {
        "unsupported"
    } else if t.starts_with("not running:")
        || has("is not running in a candi session")
        || has("has no workspace in its candi session")
        || t.starts_with("cannot reach candi session")
    {
        "not_running"
    } else if has("need a unix host") {
        "unsupported"
    } else if has("runs in read-only mode")
        || has("read-only mode allows")
        || has("candi_call refused: it needs")
    {
        "mode"
    } else if has("denied by the user") {
        "confirm_denied"
    } else if has("timed out after") && has("confirm") {
        "confirm_timeout"
    } else if has("nobody attached to confirm") {
        "confirm_nobody"
    } else if t.starts_with("no project ") && has("scope") {
        "project_not_found"
    } else if has("pass project:") || has("more than one project is named") {
        "project_ambiguous"
    } else if has("has no jonggrang board yet") {
        "no_board"
    } else if has("in this operator's scope")
        || has("outside this operator's scope")
        || has("is not shared by this operator")
        || has("is outside the project")
        || has("not one of the allowed sessions")
        || has("outside the allowlist")
    {
        "out_of_scope"
    } else if t.starts_with("refused") || has(" refuses ") {
        "refused"
    } else if has("rate limit") || has("too many") {
        "rate_limited"
    } else if has("missing required argument")
        || has("must be")
        || has("argument `")
        || t.starts_with("invalid")
        || has("needs pane")
        || has("needs name")
        || has("must not")
        || has(" is empty")
        || t.starts_with("pass ")
        || has(": pass its id")
        || has(": not with ")
        || has(" takes no ")
        || has("is not a directory")
        || has("is a directory")
        || has("is not a file")
        || has("is not a text file")
        || has("not valid base64")
        || t.starts_with("not a branch name")
        || t.starts_with("nothing to change")
    {
        "bad_argument"
    } else if t.starts_with("no ")
        || has("not found")
        || has("unknown ")
        || has("does not exist")
        || has("has no pane (gone")
        || has("is not a git repository")
    {
        "not_found"
    } else if has("the default session cannot") {
        "refused"
    } else {
        "failed"
    }
}

/// The stable machine codes of every operator error: `data.code` of an
/// `isError: true` tool result and of a JSON-RPC error, with when each
/// occurs. Clients branch on these, never on the text (which stays as
/// before and is for people). [`ERROR_CODES`] is the finer
/// `jonggrang.code` kept for older clients; [`host_code`] maps it here.
pub const HOST_ERROR_CODES: &[(&str, &str)] = &[
    (
        "not_found",
        "The named tool, method, project, task, agent, pane, file, session or subscription does not exist (or is not in this mode's tool list), or the project has no board yet.",
    ),
    (
        "refused",
        "Refused for safety: a protected store (env files, credentials …), a target outside this operator's scope, or an action the host never does remotely. Nothing ran.",
    ),
    ("confirm_denied", "Control mode: the user denied the confirm. Nothing ran."),
    (
        "confirm_timeout",
        "Control mode: nobody answered the confirm within operator.confirm_timeout. Nothing ran.",
    ),
    (
        "confirm_nobody",
        "Control mode: no candi client is attached to ask for the confirm. Nothing ran.",
    ),
    (
        "not_running",
        "The candi session the call needs (the project's) is stopped or cannot be reached, or it runs but has no workspace for the project (its team is down): start it with session_create, team_up or `jonggrang up`. Nothing was sent.",
    ),
    (
        "unsupported",
        "The host's candi is older and lacks the candi API method the tool needs, or the method needs an opt-in the connection did not make (events/subscribe without the push capability).",
    ),
    (
        "mode",
        "The connection's mode is too low: a write tool in read-only mode, or candi_call while it is off.",
    ),
    (
        "invalid_args",
        "A missing, malformed or out-of-range argument, an ambiguous project, or a malformed JSON-RPC message.",
    ),
    (
        "conflict",
        "The target's state forbids it: the name already exists, the session is running, the lease is held or the task already touched the file.",
    ),
    (
        "busy",
        "Too many at once (subscriptions, pane streams, calls) or the server is closing: retry later.",
    ),
    (
        "internal",
        "Anything else: the underlying command ran and failed (its output is in the text).",
    ),
];

/// The [`HOST_ERROR_CODES`] code of a refusal text: `data.code`.
pub fn host_code(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    let has = |p: &str| t.contains(p);
    let fine = error_code(text);
    if matches!(fine, "failed" | "refused" | "not_found" | "bad_argument")
        && (has("already exists")
            || has("is running; stop it")
            || has("is leased by")
            || t.starts_with("not released:")
            || t.starts_with("nothing staged")
            || has("has no holder")
            || has("is not its holder's current task")
            || has("has no pane to split")
            || has("the default session always exists"))
    {
        return "conflict";
    }
    match fine {
        "unknown_tool" | "project_not_found" | "no_board" | "not_found" => "not_found",
        "out_of_scope" | "refused" => "refused",
        "project_ambiguous" | "bad_argument" => "invalid_args",
        "rate_limited" => "busy",
        "failed" => "internal",
        // mode, confirm_*, not_running, unsupported: the same name.
        other => other,
    }
}

/// The [`HOST_ERROR_CODES`] code of a JSON-RPC error: from its number,
/// refined by the message.
pub fn rpc_host_code(code: i64, message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    if m.contains("too many") || m.contains("server closing") {
        "busy"
    } else if m.contains("already exists") {
        "conflict"
    } else if m.starts_with("no ") || m.contains("not found") {
        "not_found"
    } else if code == METHOD_NOT_FOUND && m.contains("needs capabilities") {
        "unsupported"
    } else if code == METHOD_NOT_FOUND {
        "not_found"
    } else {
        "invalid_args"
    }
}

/// A JSON-RPC error reply with `data.code` ([`rpc_host_code`]).
pub(crate) fn op_error_reply(id: Value, code: i64, message: &str) -> Value {
    let mut r = error_reply(id, code, message);
    r["error"]["data"] = json!({"code": rpc_host_code(code, message)});
    r
}

/// System uptime in seconds, where the OS tells: Linux `/proc/uptime`,
/// macOS `sysctl -n kern.boottime`; None elsewhere (host_info's null).
fn uptime_secs() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "kern.boottime"])
            .output()
            .ok()?;
        let boot = boottime_secs(&String::from_utf8_lossy(&out.stdout))?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        return Some(now.saturating_sub(boot));
    }
    let s = std::fs::read_to_string("/proc/uptime").ok()?;
    let f: f64 = s.split_whitespace().next()?.parse().ok()?;
    Some(f as u64)
}

/// The boot time in `sysctl -n kern.boottime`'s output
/// (`{ sec = 1798000000, usec = 123 } Thu Dec 31 …`), in Unix seconds.
pub(crate) fn boottime_secs(s: &str) -> Option<u64> {
    let rest = &s[s.find("sec =")? + 5..];
    let num: String = rest
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    num.parse().ok()
}

fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "unknown".into())
}

/// The tunnel's paired-device allowlist, in the dir jg-tunnel's
/// `TunnelDir::default_dir` picks.
fn default_devices_file() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".config")))
        .map(|d| d.join("jonggrang").join("tunnel").join("devices.json"))
}

/// The names of the paired devices in `file` (names only: never ids or
/// keys). Missing or unreadable: none.
fn paired_device_names(file: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    v.get("devices")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|d| d.get("name").and_then(Value::as_str))
                .map(|n| n.chars().filter(|c| !c.is_control()).take(100).collect())
                .collect()
        })
        .unwrap_or_default()
}

/// How much the operator may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only the read/watch tools exist.
    ReadOnly,
    /// Everything; risky actions need a confirm in candi.
    Control,
    /// Everything, no confirm.
    Full,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s.trim() {
            "read-only" | "readonly" | "read" => Some(Mode::ReadOnly),
            "control" => Some(Mode::Control),
            "full" => Some(Mode::Full),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::ReadOnly => "read-only",
            Mode::Control => "control",
            Mode::Full => "full",
        }
    }
}

/// The operator server's settings: the global team file's `operator:`
/// block with the command-line flags on top.
#[derive(Debug, Clone, PartialEq)]
pub struct OperatorConfig {
    pub mode: Mode,
    /// The candi session in scope.
    pub session: String,
    /// Allowed project roots (canonical); empty = every project.
    pub projects: Vec<PathBuf>,
    /// Allowed candi sessions (`--allow-session`, `operator.sessions`);
    /// empty = no limit. Only projects whose space lives in one of these
    /// are in scope, and session_move targets only these.
    pub sessions: Vec<String>,
    /// Part 2: expose a raw `candi_call` tool (default false).
    pub candi_call: bool,
    /// Where project-less calls are logged (NDJSON).
    pub log_file: Option<PathBuf>,
    /// How long a confirm waits for the user (`operator.confirm_timeout`,
    /// seconds; default 120).
    pub confirm_timeout: std::time::Duration,
    /// The tunnel device this server serves (`name (id prefix)`, from
    /// [`DEVICE_ENV`], set by the tunnel daemon's operator stream): logged
    /// with every call and named in confirm prompts.
    pub device: Option<String>,
    /// The opt-in push webhook on needs-you events (`operator.webhook`):
    /// this server sends confirm.pending and program.blocked/error.
    pub webhook: Option<crate::webhook::WebhookConfig>,
}

/// Where the tunnel daemon puts the device of an operator stream.
pub const DEVICE_ENV: &str = "JG_TUNNEL_DEVICE";

/// The tunnel device in [`DEVICE_ENV`], cleaned for logs and prompts.
pub fn device_from_env() -> Option<String> {
    let v = std::env::var(DEVICE_ENV).ok()?;
    let v: String = v
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    (!v.is_empty()).then_some(v)
}

/// Command-line overrides for [`OperatorConfig::resolve`].
#[derive(Debug, Clone, Default)]
pub struct OperatorFlags {
    pub mode: Option<String>,
    pub session: Option<String>,
    pub projects: Vec<String>,
    /// `--allow-session` (repeatable).
    pub sessions: Vec<String>,
}

/// `~` and `~/…` expanded against `home`, then canonicalised when it exists.
fn expand(p: &str, home: Option<&Path>) -> PathBuf {
    let p = p.trim();
    let path = match (p.strip_prefix('~'), home) {
        (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
            h.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(p),
    };
    std::fs::canonicalize(&path).unwrap_or(path)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `$XDG_STATE_HOME/jonggrang/operator.ndjson`, else under `~/.local/state`.
pub fn default_log_file() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|h| h.join(".local").join("state")))
        .map(|d| d.join("jonggrang").join("operator.ndjson"))
}

impl OperatorConfig {
    /// `block`: the `operator:` block of the global team file (as JSON),
    /// if any. `default_session`: the session the CLI would attach to.
    /// Flags win over the block. Bad values are errors, not ignored.
    pub fn resolve(
        block: Option<&Value>,
        flags: &OperatorFlags,
        default_session: &str,
    ) -> Result<OperatorConfig, String> {
        let get = |k: &str| block.and_then(|b| b.get(k));
        let mode_text = match (&flags.mode, get("mode")) {
            (Some(m), _) => Some(m.clone()),
            (None, Some(Value::String(m))) => Some(m.clone()),
            (None, Some(Value::Null) | None) => None,
            (None, Some(_)) => return Err("operator.mode must be a string".into()),
        };
        let mode = match mode_text {
            Some(m) => Mode::parse(&m)
                .ok_or_else(|| format!("invalid mode `{m}`; use read-only, control or full"))?,
            None => Mode::Control,
        };
        let mut sessions: Vec<String> = flags
            .sessions
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if sessions.is_empty() {
            match get("sessions") {
                None | Some(Value::Null) => {}
                Some(Value::Array(a)) => {
                    for v in a {
                        let name = v
                            .as_str()
                            .ok_or("operator.sessions must be a list of session names")?
                            .trim();
                        if !name.is_empty() {
                            sessions.push(name.to_string());
                        }
                    }
                }
                Some(_) => return Err("operator.sessions must be a list of session names".into()),
            }
        }
        let mut seen = std::collections::HashSet::new();
        sessions.retain(|s| seen.insert(s.clone()));
        let explicit = flags.session.clone().filter(|s| !s.trim().is_empty());
        let mut session = explicit
            .clone()
            .or_else(|| get("session").and_then(Value::as_str).map(str::to_string))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_session.to_string());
        if !sessions.is_empty() && !sessions.contains(&session) {
            if explicit.is_some() {
                return Err(format!(
                    "--session {session} is not one of the allowed sessions ({})",
                    sessions.join(", ")
                ));
            }
            session = sessions[0].clone();
        }
        let mut listed: Vec<String> = flags.projects.clone();
        if listed.is_empty() {
            match get("projects") {
                None | Some(Value::Null) => {}
                Some(Value::Array(a)) => {
                    for v in a {
                        listed.push(
                            v.as_str()
                                .ok_or("operator.projects must be a list of paths")?
                                .to_string(),
                        );
                    }
                }
                Some(_) => return Err("operator.projects must be a list of paths".into()),
            }
        }
        let h = home();
        let projects = listed
            .iter()
            .filter(|p| !p.trim().is_empty())
            .map(|p| expand(p, h.as_deref()))
            .collect();
        let candi_call = match get("candi_call") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("operator.candi_call must be true or false".into()),
        };
        let confirm_timeout = match get("confirm_timeout") {
            None | Some(Value::Null) => crate::operator_confirm::DEFAULT_TIMEOUT,
            Some(v) => match v.as_u64() {
                Some(n) if n > 0 => std::time::Duration::from_secs(n),
                _ => {
                    return Err(
                        "operator.confirm_timeout must be a whole number of seconds > 0".into(),
                    )
                }
            },
        };
        let webhook = crate::webhook::WebhookConfig::from_value(get("webhook"))?;
        Ok(OperatorConfig {
            mode,
            session,
            projects,
            sessions,
            candi_call,
            log_file: default_log_file(),
            confirm_timeout,
            device: device_from_env(),
            webhook,
        })
    }

    /// Is project root `root` in scope?
    pub fn allows(&self, root: &Path) -> bool {
        if self.projects.is_empty() {
            return true;
        }
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        self.projects.contains(&root)
    }

    /// Is candi session `name` shared by this operator?
    pub fn allows_session(&self, name: &str) -> bool {
        self.sessions.is_empty() || self.sessions.iter().any(|s| s == name)
    }

    /// Does a `jonggrang projects --json` entry live in an allowed session
    /// (`session` when running, else `last_session`)? No limit: yes.
    pub fn allows_project_session(&self, p: &Value) -> bool {
        if self.sessions.is_empty() {
            return true;
        }
        let running = p.get("running").and_then(Value::as_bool) == Some(true);
        let s = if running {
            p.get("session")
        } else {
            p.get("last_session")
        };
        s.and_then(Value::as_str)
            .is_some_and(|s| self.allows_session(s))
    }
}

/// One operator tool: its schema and what it is.
pub struct ToolSpec {
    pub name: &'static str,
    /// Listed (and callable) in read-only mode.
    pub read_only: bool,
    pub def: Value,
}

/// Tools that always need a confirm in control mode, and why.
const CONFIRM_TOOLS: &[(&str, &str)] = &[
    ("team_down", "stops a project's team"),
    ("session_move", "moves a team to another candi session"),
    ("session_kill", "kills a candi session and every pane in it"),
];

/// Why `tool` always needs the user's confirm in control mode, if it does
/// (the candi tools decide per target: [`candi_confirm`]).
pub fn confirm_reason(tool: &str, args: &Map<String, Value>) -> Option<&'static str> {
    CONFIRM_TOOLS
        .iter()
        .find(|(t, _)| *t == tool)
        .map(|(_, why)| *why)
        .or_else(|| crate::operator_plan::confirm_reason(tool, args))
        .or_else(|| crate::operator_files::confirm_reason(tool, args))
        .or_else(|| crate::operator_leases::confirm_reason(tool, args))
}

/// Does this action always need the user's confirm in control mode?
pub fn needs_confirm(tool: &str, args: &Map<String, Value>) -> bool {
    confirm_reason(tool, args).is_some()
}

/// Whether `tool` may run in `mode` at all: Err is the refusal shown. The
/// confirm of a risky action comes later ([`Operator::confirm`]).
pub fn gate(mode: Mode, tool: &str, args: &Map<String, Value>) -> Result<(), String> {
    let Some(spec) = tool_defs_all().into_iter().find(|t| t.name == tool) else {
        return Err(format!("unknown tool: {tool}"));
    };
    if mode == Mode::ReadOnly && !spec.read_only {
        return Err(format!(
            "{tool} refused: this operator server runs in read-only mode"
        ));
    }
    if mode == Mode::ReadOnly {
        if let Some(why) = crate::operator_plan::read_only_refusal(tool, args) {
            return Err(why);
        }
    }
    Ok(())
}

/// [`gate`], plus `candi_call` exists only with `operator.candi_call: true`
/// in full mode.
pub fn gate_cfg(cfg: &OperatorConfig, tool: &str, args: &Map<String, Value>) -> Result<(), String> {
    if tool == "candi_call" && !candi_call_on(cfg) {
        return Err(
            "candi_call refused: it needs `candi_call: true` in the operator config and --mode full"
                .into(),
        );
    }
    gate(cfg.mode, tool, args)
}

fn candi_call_on(cfg: &OperatorConfig) -> bool {
    cfg.candi_call && cfg.mode == Mode::Full
}

/// The prompt's argument summary: one `key: value` line per argument,
/// redacted and shortened.
pub fn confirm_args(args: &Map<String, Value>) -> String {
    const MAX: usize = 120;
    let Value::Object(red) = redact_args(args) else {
        return String::new();
    };
    red.iter()
        .map(|(k, v)| {
            let v = match v {
                Value::String(s) => s.replace('\n', "⏎"),
                other => other.to_string(),
            };
            let n = v.chars().count();
            let v = if n > MAX {
                format!("{}…", v.chars().take(MAX).collect::<String>())
            } else {
                v
            };
            format!("{k}: {v}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tools/list reply for `mode` (without `candi_call`).
pub fn list_tools(mode: Mode) -> Vec<Value> {
    tool_defs_all()
        .into_iter()
        .filter(|t| t.name != "candi_call")
        .filter(|t| mode != Mode::ReadOnly || t.read_only)
        .map(|t| t.def)
        .collect()
}

/// The tools/list reply for `cfg`: [`list_tools`], plus `candi_call` when
/// the config turns it on and the mode is full.
pub fn list_tools_for(cfg: &OperatorConfig) -> Vec<Value> {
    let mut v = list_tools(cfg.mode);
    if candi_call_on(cfg) {
        v.extend(
            tool_defs_all()
                .into_iter()
                .filter(|t| t.name == "candi_call")
                .map(|t| t.def),
        );
    }
    v
}

/// Keys whose values are never logged.
fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    [
        "token",
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "credential",
    ]
    .iter()
    .any(|s| k.contains(s))
}

/// `args` as logged: secret-named keys hidden, known secret shapes
/// redacted, long text shortened.
pub fn redact_args(args: &Map<String, Value>) -> Value {
    fn walk(v: &Value) -> Value {
        match v {
            Value::String(s) => {
                let s = jg_hook::security::redact(s).into_owned();
                let n = s.chars().count();
                if n > LOG_TEXT_CHARS {
                    let head: String = s.chars().take(LOG_TEXT_CHARS).collect();
                    json!(format!("{head}… ({n} chars)"))
                } else {
                    json!(s)
                }
            }
            Value::Array(a) => Value::Array(a.iter().map(walk).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, v)| {
                        let v = if secret_key(k) {
                            json!("<redacted>")
                        } else {
                            walk(v)
                        };
                        (k.clone(), v)
                    })
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    walk(&Value::Object(args.clone()))
}

/// Refuse arguments that name a protected store (env files, the bot
/// credentials, the local MCP registry).
pub fn secret_guard(args: &Map<String, Value>) -> Result<(), String> {
    fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
            Value::Object(o) => o.values().for_each(|v| strings(v, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    for v in args.values() {
        strings(v, &mut all);
    }
    for s in all {
        if let Some(why) = jg_hook::botcreds::check_text(s) {
            return Err(format!("refused: {why}"));
        }
        let env_file = s
            .split(|c: char| c.is_whitespace() || c == '/')
            .any(|w| w == ".env" || (w.starts_with(".env.") && w != ".env.example"));
        if env_file {
            return Err("refused: env files are never read or passed by the operator".into());
        }
    }
    Ok(())
}

/// Runs the jonggrang CLI (tests replace it).
pub type Cli<'a> = &'a dyn Fn(&[String]) -> ToolOut;

/// State shared by the operator instances of one connection: a
/// `RefCell`-like API over `Arc<Mutex<T>>`.
#[derive(Debug, Default)]
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T> Shared<T> {
    pub fn new(v: T) -> Self {
        Shared(Arc::new(Mutex::new(v)))
    }
    /// The value, locked until the guard drops (never hold it across a
    /// second `borrow` of the same value).
    pub fn borrow(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn borrow_mut(&self) -> MutexGuard<'_, T> {
        self.borrow()
    }
    pub fn replace(&self, v: T) -> T {
        std::mem::replace(&mut *self.borrow(), v)
    }
}

/// What the instances of one connection share ([`Operator::with_conn`]):
/// `events_wait` cursors, the client's name, "this kind" grants, confirm
/// ids, the calls in flight, the per-project write locks and pane streams.
#[derive(Clone)]
pub struct ConnState {
    events: Shared<EventsState>,
    client: Shared<String>,
    granted: Shared<std::collections::HashSet<String>>,
    conn_tag: String,
    asks: Shared<u64>,
    inflight: Shared<std::collections::HashMap<String, bool>>,
    closing: Shared<bool>,
    writes: Shared<std::collections::HashMap<String, Arc<Mutex<()>>>>,
    streams: Shared<crate::operator_pane_stream::Streams>,
}

impl ConnState {
    pub fn new(cfg: &OperatorConfig) -> Self {
        let client = match &cfg.device {
            Some(d) => format!("tunnel device {d}"),
            None => "an MCP client".into(),
        };
        ConnState {
            events: Shared::new(EventsState::default()),
            client: Shared::new(client),
            granted: Shared::default(),
            conn_tag: crate::operator_confirm::random_hex(4)
                .map(|h| format!("op{}-{h}", std::process::id()))
                .unwrap_or_else(|_| format!("op{}", std::process::id())),
            asks: Shared::new(0),
            inflight: Shared::default(),
            closing: Shared::new(false),
            writes: Shared::default(),
            streams: Shared::default(),
        }
    }
}

/// One operator server.
pub struct Operator<'a> {
    pub cfg: OperatorConfig,
    pub cli: Cli<'a>,
    /// candi's socket API; `None`: the live session [`OperatorConfig::session`].
    pub candi: Option<CandiFn<'a>>,
    /// candi of any session by name (tests); `None`: the live sockets.
    pub candi_for: Option<SessionCandiFn<'a>>,
    /// Live candi handles of the sessions reached so far (connected on
    /// demand, dropped when a call fails).
    pub(crate) sockets: RefCell<std::collections::HashMap<String, jg_runtime::Candi>>,
    /// How often `events_wait` looks again.
    pub poll: std::time::Duration,
    /// The project the current call resolved, for the log.
    pub(crate) touched: RefCell<Option<PathBuf>>,
    /// `events_wait` cursors (shared by the connection's instances).
    pub(crate) events: Shared<EventsState>,
    /// `events/subscribe` subscriptions of this connection.
    pub(crate) subs: RefCell<Subs>,
    /// Asks the user in candi; `None`: nobody can answer (denied).
    pub confirmer: Option<ConfirmFn<'a>>,
    /// The MCP client's name (`initialize` clientInfo), shown in prompts.
    pub(crate) client: Shared<String>,
    /// Kinds the user allowed for this connection ("this kind").
    pub(crate) granted: Shared<std::collections::HashSet<String>>,
    /// The current call's arguments and confirm outcome, for the prompt
    /// and the log.
    pub(crate) current: RefCell<Map<String, Value>>,
    pub(crate) verdict: RefCell<Option<Verdict>>,
    /// Writes a JSON-RPC notification to the client at once (the confirm
    /// pending notice); `None`: no notifications.
    pub notifier: Option<&'a dyn Fn(&Value)>,
    /// The JSON-RPC id of the call being served (named in notifications).
    pub(crate) rpc_id: RefCell<Value>,
    /// This connection's confirm ids: `<tag>-<n>`.
    conn_tag: String,
    asks: Shared<u64>,
    /// Calls in flight on this connection (JSON-RPC id → cancelled), and
    /// whether the connection is closing.
    pub(crate) inflight: Shared<std::collections::HashMap<String, bool>>,
    pub(crate) closing: Shared<bool>,
    /// One lock per project: write tools of one project run one at a time.
    writes: Shared<std::collections::HashMap<String, Arc<Mutex<()>>>>,
    /// Pane streams of this connection (`pane/subscribe`): id → stop.
    pub(crate) streams: Shared<crate::operator_pane_stream::Streams>,
    /// Opens a candi pane subscription (tests); `None`: the live socket.
    pub pane_open: Option<crate::operator_pane_stream::PaneOpenFn<'a>>,
    /// Served by [`serve_pool`]: `pane/subscribe` is offered.
    pub(crate) pooled: bool,
    /// The current call's confirm: its id and verdict.
    pub(crate) last_confirm: RefCell<Option<(String, Verdict)>>,
    /// Where host_info finds the tunnel's paired devices (`devices.json`);
    /// `None`: the default tunnel dir.
    pub devices_file: Option<PathBuf>,
}

impl<'a> Operator<'a> {
    pub fn new(cfg: OperatorConfig, cli: Cli<'a>) -> Self {
        let conn = ConnState::new(&cfg);
        Self::with_conn(cfg, cli, conn)
    }

    /// An instance sharing `conn` (cursors, grants, confirm ids, calls in
    /// flight) with the connection's other instances: [`serve_pool`].
    pub fn with_conn(cfg: OperatorConfig, cli: Cli<'a>, conn: ConnState) -> Self {
        Operator {
            cfg,
            cli,
            candi: None,
            candi_for: None,
            sockets: RefCell::new(Default::default()),
            poll: std::time::Duration::from_millis(500),
            touched: RefCell::new(None),
            events: conn.events,
            subs: RefCell::new(Subs::default()),
            confirmer: None,
            client: conn.client,
            granted: conn.granted,
            current: RefCell::new(Map::new()),
            verdict: RefCell::new(None),
            notifier: None,
            rpc_id: RefCell::new(Value::Null),
            conn_tag: conn.conn_tag,
            asks: conn.asks,
            inflight: conn.inflight,
            closing: conn.closing,
            writes: conn.writes,
            streams: conn.streams,
            pane_open: None,
            pooled: false,
            last_confirm: RefCell::new(None),
            devices_file: None,
        }
    }

    /// The state this instance shares with its connection's others.
    pub fn conn_state(&self) -> ConnState {
        ConnState {
            events: self.events.clone(),
            client: self.client.clone(),
            granted: self.granted.clone(),
            conn_tag: self.conn_tag.clone(),
            asks: self.asks.clone(),
            inflight: self.inflight.clone(),
            closing: self.closing.clone(),
            writes: self.writes.clone(),
            streams: self.streams.clone(),
        }
    }

    /// Was the call being served cancelled (`notifications/cancelled`), or
    /// is the connection closing? Long waits (`events_wait`) give up then.
    pub(crate) fn cancelled(&self) -> bool {
        if *self.closing.borrow() {
            return true;
        }
        let key = self.rpc_id.borrow().to_string();
        self.inflight.borrow().get(&key).copied().unwrap_or(false)
    }

    /// The lock a write tool of `args`' project holds while it runs.
    fn write_lock(&self, args: &Map<String, Value>) -> Arc<Mutex<()>> {
        let key = args
            .get("project")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.writes.borrow_mut().entry(key).or_default().clone()
    }

    /// Send notifications (`notifications/jonggrang/confirm_pending`)
    /// through `f`, which must write them to the client at once.
    pub fn with_notifier(mut self, f: &'a dyn Fn(&Value)) -> Self {
        self.notifier = Some(f);
        self
    }

    /// Ask the user through `f` (the live broker, or a test's answers).
    pub fn with_confirmer(mut self, f: ConfirmFn<'a>) -> Self {
        self.confirmer = Some(f);
        self
    }

    /// The operator client's name, as `initialize` reported it.
    pub fn set_client(&self, name: &str) {
        let name: String = name.trim().chars().take(64).collect();
        if name.is_empty() {
            return;
        }
        // A tunnel device is named by the host, not by what the client
        // claims to be.
        self.client.replace(match &self.cfg.device {
            Some(d) => format!("{name} (tunnel device {d})"),
            None => name,
        });
    }

    /// Use `candi` instead of the live session (tests).
    pub fn with_candi(mut self, candi: CandiFn<'a>) -> Self {
        self.candi = Some(candi);
        self
    }

    /// Use `f` for every session's candi (tests): `f(session, method, params)`.
    /// The operator's own session still uses [`Operator::with_candi`] when set.
    pub fn with_session_candi(mut self, f: SessionCandiFn<'a>) -> Self {
        self.candi_for = Some(f);
        self
    }

    /// One candi socket API call in candi session `session` (the caller
    /// checked it is in scope). The own session is [`Operator::candi`].
    pub fn candi_in(&self, session: &str, method: &str, params: Value) -> Result<Value, String> {
        if session == self.cfg.session {
            return self.candi(method, params);
        }
        self.candi_session_raw(session, method, params)
            .map_err(|e| self.unsupported(session, method, e))
    }

    fn candi_session_raw(
        &self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if let Some(f) = self.candi_for {
            return f(session, method, params);
        }
        let cached = self.sockets.borrow().get(session).cloned();
        let c = match cached {
            Some(c) => c,
            None => {
                let c = jg_runtime::Candi::for_session(session).map_err(|e| e.to_string())?;
                self.sockets
                    .borrow_mut()
                    .insert(session.to_string(), c.clone());
                c
            }
        };
        c.call(method, params).map_err(|e| {
            self.sockets.borrow_mut().remove(session);
            e.to_string()
        })
    }

    fn unsupported(&self, session: &str, method: &str, e: String) -> String {
        if !unsupported_method(&e, method) {
            return e;
        }
        let version = self
            .candi_session_raw(session, "ping", serde_json::json!({}))
            .ok()
            .and_then(|v| v.get("version").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| "unknown version".to_string());
        format!(
            "unsupported: this host's candi ({version}) lacks {method}; upgrade jonggrang on the host"
        )
    }

    /// One candi socket API call, in the operator's session only.
    /// A method the host's (older) candi does not know comes back as
    /// `unsupported: …` ([`unsupported_method`]).
    pub fn candi(&self, method: &str, params: Value) -> Result<Value, String> {
        self.candi_raw(method, params).map_err(|e| {
            if !unsupported_method(&e, method) {
                return e;
            }
            let version = self
                .candi_raw("ping", serde_json::json!({}))
                .ok()
                .and_then(|v| v.get("version").and_then(Value::as_str).map(String::from))
                .unwrap_or_else(|| "unknown version".to_string());
            format!(
                "unsupported: this host's candi ({version}) lacks {method}; upgrade jonggrang on the host"
            )
        })
    }

    fn candi_raw(&self, method: &str, params: Value) -> Result<Value, String> {
        match (self.candi, self.candi_for) {
            (Some(f), _) => f(method, params),
            (None, Some(f)) => f(&self.cfg.session, method, params),
            (None, None) => {
                let own = self.cfg.session.clone();
                self.candi_session_raw(&own, method, params)
            }
        }
    }

    /// This connection's tag (confirm ids, pane ownership of a local
    /// connection).
    pub(crate) fn conn_tag(&self) -> &str {
        &self.conn_tag
    }

    /// The confirm hook: `why` is `Some` when the action needs the user's
    /// confirm ([`needs_confirm`], [`candi_confirm`]). full allows it;
    /// control asks the user in candi (unless they allowed this kind for
    /// this connection) and refuses on deny, timeout or nobody attached.
    pub fn confirm(&self, tool: &str, why: Option<&str>) -> Result<(), String> {
        self.confirm_with(tool, why, false)
    }

    /// [`Operator::confirm`] that always asks the user, in full mode too,
    /// and is never covered by an earlier "this kind" answer (nor grants
    /// one): killing the user's default or own session.
    pub fn confirm_always(&self, tool: &str, why: &str) -> Result<(), String> {
        self.confirm_with(tool, Some(why), true)
    }

    fn confirm_with(&self, tool: &str, why: Option<&str>, strict: bool) -> Result<(), String> {
        let Some(why) = why else {
            return Ok(());
        };
        if self.cfg.mode == Mode::Full && !strict {
            return Ok(());
        }
        let kind = format!("{tool}: {why}");
        if !strict && self.granted.borrow().contains(&kind) {
            self.verdict.replace(Some(Verdict::Kind));
            return Ok(());
        }
        let ask = Ask {
            client: self.client.borrow().clone(),
            tool: tool.to_string(),
            why: why.to_string(),
            args: confirm_args(&self.current.borrow()),
            scope: crate::operator_events::confirm_scope(self),
            pane: crate::opt_str(&self.current.borrow(), "pane")
                .ok()
                .flatten()
                .filter(|p| !p.trim().is_empty()),
            id: None,
        };
        let verdict = match self.confirmer {
            Some(f) if self.cfg.mode == Mode::Control || strict => {
                let n = {
                    let mut a = self.asks.borrow_mut();
                    *a += 1;
                    *a
                };
                let id = format!("{}-{n}", self.conn_tag);
                if let Some(notify) = self.notifier {
                    notify(&json!({
                        "jsonrpc": "2.0",
                        "method": CONFIRM_PENDING,
                        "params": {
                            "id": id,
                            "request": self.rpc_id.borrow().clone(),
                            "tool": tool,
                            "why": why,
                            "secs": self.cfg.confirm_timeout.as_secs(),
                        },
                    }));
                }
                if let Some(hook) = &self.cfg.webhook {
                    crate::webhook::notify_with(
                        hook,
                        "confirm.pending",
                        self.webhook_confirm(&id, tool, why),
                        None,
                    );
                }
                let ask = Ask {
                    id: Some(id.clone()),
                    ..ask
                };
                let v = f(&ask);
                self.last_confirm.replace(Some((id, v)));
                v
            }
            _ => Verdict::Nobody,
        };
        self.verdict.replace(Some(verdict));
        if verdict == Verdict::Kind && !strict {
            self.granted.borrow_mut().insert(kind);
        }
        if verdict.allows() {
            Ok(())
        } else {
            Err(verdict.refusal(tool, self.cfg.confirm_timeout))
        }
    }

    /// The confirm.pending payload: the confirm id, tool, its fixed reason,
    /// who asks and the project. Never the call's arguments.
    fn webhook_confirm(&self, id: &str, tool: &str, why: &str) -> Value {
        let mut d = json!({
            "confirm": {
                "id": id,
                "tool": tool,
                "why": why,
                "client": crate::webhook::safe_title(&self.client.borrow()),
                "secs": self.cfg.confirm_timeout.as_secs(),
            },
        });
        if let Some(dev) = &self.cfg.device {
            d["confirm"]["device"] = json!(crate::webhook::safe_title(dev));
        }
        if let Some(root) = self.touched.borrow().as_deref() {
            d["project"] = crate::webhook::project_of(root);
        }
        d
    }

    /// The `jonggrang` block of the `initialize` result: the granted mode
    /// and scope.
    pub fn grant(&self) -> Value {
        let mut g = json!({
            "mode": self.cfg.mode.as_str(),
            "session": self.cfg.session,
            "projects": self.cfg.projects.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "sessions": self.cfg.sessions,
            "candi_call": candi_call_on(&self.cfg),
            "confirm_timeout": self.cfg.confirm_timeout.as_secs(),
        });
        if let Some(d) = &self.cfg.device {
            g["device"] = json!(d);
        }
        g
    }

    /// The `host_info` result.
    pub fn host_info(&self) -> Value {
        let mut v = json!({
            "host": host_name(),
            "version": env!("CARGO_PKG_VERSION"),
            "path": exe_path(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "uptime_secs": uptime_secs(),
            "harnesses": crate::operator_agents::harness_status(false),
            "mode": self.cfg.mode.as_str(),
        });
        if self.cfg.mode != Mode::ReadOnly {
            let file = self.devices_file.clone().or_else(default_devices_file);
            let mut names = file.map(|f| paired_device_names(&f)).unwrap_or_default();
            // This device is named in `device` (`name (id…)`), not among the others.
            if let Some(me) = &self.cfg.device {
                v["device"] = json!(me);
                if let Some(i) = names.iter().position(|n| me.starts_with(&format!("{n} ("))) {
                    names.remove(i);
                }
            }
            v["paired_devices"] = json!(names);
        }
        v
    }

    pub fn instructions(&self) -> String {
        let scope = if self.cfg.projects.is_empty() {
            "every project".to_string()
        } else {
            format!(
                "only these projects: {}",
                self.cfg
                    .projects
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let scope = if self.cfg.sessions.is_empty() {
            scope
        } else {
            format!(
                "{scope} whose space lives in an allowed session ({}; session_move and \
                 session_list see only these)",
                self.cfg
                    .sessions
                    .iter()
                    .map(|s| format!("`{s}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        format!(
            "You are the operator of jonggrang: you drive it the way its user does (start, \
             stop and switch project teams; plan and steer their work), not as a team member. \
             Scope: candi session `{session}` and {scope}; other projects are invisible and \
             refused. Mode: {mode}. Modes: read-only lists only read tools; control allows \
             everything, but risky actions (team_down, session_move, the planning and candi ones below) \
             wait for the user's confirm in candi (up to {secs}s): the call returns only once \
             they answer, and a result saying denied, timed out or nobody attached to confirm \
             means it did not run (don't retry at once; ask the user); full needs no confirm. Tool groups: projects (projects_list, \
             project_open, project_clone, project_new, team_up, team_down), sessions \
             (session_list, session_move), the host (host_info, peer_list, peer_status, peer_log, link_list, tunnel_status, tunnel_devices, autostart_status, disk_status, settings_get: read-only views; link_send sends to an agent on a paired server, name@peer; pairing, revoke, peer mode and scope, forward, autostart enable and clean stay local), the board of one project (team_status, task_list, \
             task_get, task_add, task_cancel), its agents (agent_add, agent_stop, agent_restart, \
             agent_prompt), reviews (review_approve, review_reject), planning (task_retry, \
             task_revert, task_import, memory_search, memory_get, team_get, team_set, layout, \
             board_hide, board_show, compact, branch, report: each returns the matching \
             jonggrang command's --json document; task_revert, team_set and branch close need \
             the user's confirm in control mode), the candi session \
             (workspace_list, workspace_focus, workspace_close, tab_list, tab_create, tab_close, \
             tab_focus, pane_list, pane_read, pane_send, pane_keys, pane_split, pane_close, \
             pane_focus, pane_zoom, layout_apply, notify; an interactive terminal: pane_open_shell, \
             pane_write, pane_resize, on panes this connection owns with no confirm), watching (events_wait: pass the \
             cursor each call returns to the next), files (diff, files_read, files_list, grep) and \
             git (git_status, git_log, git_branches, git_diff, git_stage, git_unstage, git_commit, \
             git_branch_switch: git_commit and git_branch_switch need the user's confirm in control \
             mode). Typing into an \
             agent's pane is allowed; typing into a shell pane, closing a non-agent pane or a \
             tab holding one, and workspace_close need the user's confirm in control mode. \
             Team tools take \
             `project` (name or path), optional when only one project is in scope. You act \
             with the lead's authority over each team; let the team's lead plan the detail. \
             Every call is recorded in the project's event log. Secrets (env, tokens, the bot \
             credentials, the local MCP registry) are never returned.",
            session = self.cfg.session,
            mode = self.cfg.mode.as_str(),
            secs = self.cfg.confirm_timeout.as_secs(),
        )
    }

    /// Gate, run, redact and log one tool call.
    pub fn call(&self, name: &str, args: &Map<String, Value>) -> ToolOut {
        if name == "ping" {
            // Latency probe: no lock, no log, nothing to redact.
            return gate_cfg(&self.cfg, name, args).map(|()| pretty(&ping_result()));
        }
        self.touched.replace(None);
        self.verdict.replace(None);
        self.last_confirm.replace(None);
        self.current.replace(args.clone());
        // Calls run concurrently under serve_pool: a write tool holds its
        // project's lock, so writes to one project stay serialized.
        let write = tool_defs_all()
            .iter()
            .any(|t| t.name == name && !t.read_only);
        let lock = write.then(|| self.write_lock(args));
        let _guard = lock
            .as_ref()
            .map(|l| l.lock().unwrap_or_else(|e| e.into_inner()));
        let out = gate_cfg(&self.cfg, name, args)
            .and_then(|()| secret_guard(args))
            .and_then(|()| match name {
                "host_info" => Ok(pretty(&self.host_info())),
                _ => crate::operator_tools::call(self, name, args),
            });
        let out = match out {
            Ok(t) => Ok(jg_hook::security::redact(&t).into_owned()),
            Err(t) => Err(jg_hook::security::redact(&t).into_owned()),
        };
        self.record(name, args, &out);
        out
    }

    /// The log entry of one call.
    pub fn entry(&self, name: &str, args: &Map<String, Value>, out: &ToolOut) -> Value {
        let mut e = json!({
            "tool": name,
            "mode": self.cfg.mode.as_str(),
            "session": self.cfg.session,
            "client": self.client.borrow().clone(),
            "args": redact_args(args),
            "ok": out.is_ok(),
        });
        if let Some(d) = &self.cfg.device {
            e["device"] = json!(d);
        }
        let verdict = *self.verdict.borrow();
        e["outcome"] = json!(match (verdict, out.is_ok()) {
            (Some(v), _) if !v.allows() => v.as_str(),
            (Some(v), true) => v.as_str(),
            (_, true) => "ok",
            (_, false) => "error",
        });
        if let Err(why) = out {
            let short: String = why.chars().take(LOG_TEXT_CHARS).collect();
            e["error"] = json!(short);
        }
        e
    }

    /// Log the call: the project's event log when it resolved an
    /// initialised project, else the session-level log. Best effort.
    fn record(&self, name: &str, args: &Map<String, Value>, out: &ToolOut) {
        let entry = self.entry(name, args, out);
        let root = self.touched.borrow().clone();
        if let Some(root) = root.as_ref().filter(|r| r.join(".jonggrang").is_dir()) {
            if let Ok(l) = jg_core::SqliteLedger::open(root) {
                use jg_proto::Ledger;
                if l.emit(CALL_EVENT, None, Some(OPERATOR), entry.clone())
                    .is_ok()
                {
                    return;
                }
            }
        }
        if let Some(file) = &self.cfg.log_file {
            let mut line = entry;
            line["at"] = json!(std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0));
            if let Some(r) = root {
                line["project"] = json!(r.display().to_string());
            }
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)
            {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    fn handle(&self, msg: Value) -> Option<Value> {
        let Value::Object(obj) = msg else {
            return Some(op_error_reply(
                Value::Null,
                crate::INVALID_REQUEST,
                "invalid request: expected a JSON object",
            ));
        };
        let rpc_id = obj.get("id").cloned();
        let method = obj.get("method").and_then(Value::as_str)?;
        let rpc_id = rpc_id?;
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => {
                if let Some(n) = params
                    .get("clientInfo")
                    .and_then(|c| c.get("name"))
                    .and_then(Value::as_str)
                {
                    self.set_client(n);
                }
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = requested
                    .filter(|v| crate::PROTOCOL_VERSIONS.contains(v))
                    .unwrap_or(crate::PROTOCOL_VERSIONS[0]);
                let push = params
                    .pointer("/capabilities/experimental")
                    .and_then(|x| x.get(crate::operator_events::EVENTS_CAPABILITY))
                    .is_some_and(Value::is_object);
                self.subs.borrow_mut().push = push;
                let mut caps = json!({"tools": {}});
                if push {
                    caps["experimental"] =
                        json!({ crate::operator_events::EVENTS_CAPABILITY: {"push": true} });
                }
                if self.pooled {
                    caps["experimental"][crate::operator_pane_stream::PANE_CAPABILITY] =
                        json!({"stream": true});
                }
                ok_reply(
                    rpc_id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": caps,
                        "serverInfo": {"name": "jonggrang-operator", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": self.instructions(),
                        "jonggrang": self.grant(),
                    }),
                )
            }
            "ping" => ok_reply(rpc_id, json!({})),
            "events/subscribe" | "events/unsubscribe" => {
                let r = if method == "events/subscribe" {
                    crate::operator_events::subscribe(self, &params)
                } else {
                    crate::operator_events::unsubscribe(self, &params)
                };
                match r {
                    Ok(v) => ok_reply(rpc_id, v),
                    Err((code, msg)) => {
                        op_error_reply(rpc_id, code, &jg_hook::security::redact(&msg))
                    }
                }
            }
            "tools/list" => ok_reply(rpc_id, json!({ "tools": list_tools_for(&self.cfg) })),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(op_error_reply(
                        rpc_id,
                        INVALID_PARAMS,
                        "tools/call: missing tool name",
                    ));
                };
                let empty = Map::new();
                let args = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                self.rpc_id.replace(rpc_id.clone());
                let out = self.call(name, args);
                self.rpc_id.replace(Value::Null);
                let mut meta = Map::new();
                let data = out.as_ref().err().map(|t| json!({"code": host_code(t)}));
                if let Err(t) = &out {
                    meta.insert("code".into(), json!(error_code(t)));
                }
                if let Some((id, v)) = self.last_confirm.borrow().as_ref() {
                    meta.insert("confirm".into(), json!({"id": id, "outcome": v.as_str()}));
                }
                let (text, is_error) = match out {
                    Ok(t) => (t, false),
                    Err(t) => (t, true),
                };
                let mut r =
                    json!({"content": [{"type": "text", "text": text}], "isError": is_error});
                if let Some(d) = data {
                    r["data"] = d;
                }
                if !meta.is_empty() {
                    r["jonggrang"] = Value::Object(meta);
                }
                ok_reply(rpc_id, r)
            }
            _ => op_error_reply(
                rpc_id,
                METHOD_NOT_FOUND,
                &format!("method not found: {method}"),
            ),
        })
    }

    /// Serve JSON-RPC until EOF on `input`. Subscriptions are looked at
    /// once after each message (a blocking reader cannot wait for both);
    /// [`Operator::serve_channel`] pushes while the client is quiet.
    pub fn serve(&self, input: &mut dyn BufRead, output: &mut dyn Write) -> std::io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            self.serve_line(&line, output)?;
        }
    }

    /// Serve JSON-RPC lines from `input` (a reader thread's channel) until
    /// it closes. While subscriptions exist it waits at most
    /// [`Operator::poll`] for a message and pushes their events between
    /// messages.
    pub fn serve_channel(
        &self,
        input: &std::sync::mpsc::Receiver<String>,
        output: &mut dyn Write,
    ) -> std::io::Result<()> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            let line = if self.subs.borrow().active() {
                match input.recv_timeout(self.poll) {
                    Ok(l) => Some(l),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            } else {
                match input.recv() {
                    Ok(l) => Some(l),
                    Err(_) => return Ok(()),
                }
            };
            match line {
                Some(l) => self.serve_line(&l, output)?,
                None => self.push(output)?,
            }
        }
    }

    /// Handle one line, write its reply, then push subscription events.
    fn serve_line(&self, line: &str, output: &mut dyn Write) -> std::io::Result<()> {
        let text = line.trim();
        if text.is_empty() {
            return Ok(());
        }
        let reply = match serde_json::from_str::<Value>(text) {
            Ok(msg) => self.handle(msg),
            Err(e) => Some(op_error_reply(
                Value::Null,
                PARSE_ERROR,
                &format!("parse error: {e}"),
            )),
        };
        if let Some(reply) = reply {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
        self.push(output)
    }

    /// Write the subscriptions' pending notifications.
    fn push(&self, output: &mut dyn Write) -> std::io::Result<()> {
        if !self.subs.borrow().active() {
            return Ok(());
        }
        for n in crate::operator_events::pump(self) {
            writeln!(output, "{}", jg_hook::security::redact(&n.to_string()))?;
            output.flush()?;
        }
        Ok(())
    }
}

/// Run the jonggrang binary as the user: `JG_*` identity removed, stdin
/// closed, so it never acts as (or for) a team agent.
pub fn run_cli(args: &[String]) -> ToolOut {
    let exe = crate::jonggrang_exe();
    let out = std::process::Command::new(&exe)
        .args(args)
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_ROOT")
        .env_remove("JG_KIND")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if stdout.is_empty() {
            "(ok)".into()
        } else {
            stdout
        })
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

/// `jonggrang mcp --operator` on stdin/stdout.
///
/// In control mode a confirm broker runs in the session's data dir for the
/// candi clients attached to it; when it cannot start, every confirm is
/// denied as "nobody attached to confirm".
pub fn serve_stdio(cfg: OperatorConfig) -> std::io::Result<()> {
    let broker = (cfg.mode == Mode::Control)
        .then(|| crate::operator_confirm::session_dir(&cfg.session))
        .flatten()
        .and_then(|d| Broker::start(&d, cfg.confirm_timeout).ok());
    let ask = |a: &Ask| match &broker {
        Some(b) => b.ask(a),
        None => Verdict::Nobody,
    };
    let out: crate::operator_pane_stream::Out = Arc::new(Mutex::new(std::io::stdout()));
    // Notifications (confirm pending) go out at once, between replies.
    let notify = |v: &Value| crate::operator_pane_stream::write_line(&out, v);
    let op = Operator::new(cfg.clone(), &run_cli)
        .with_confirmer(&ask)
        .with_notifier(&notify);
    let make = |conn: ConnState| {
        Operator::with_conn(cfg.clone(), &run_cli, conn)
            .with_confirmer(&ask)
            .with_notifier(&notify)
    };
    // stdin is read on its own thread so the dispatcher can push
    // subscription events while the client is quiet.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        loop {
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            }
        }
    });
    serve_pool(op, &make, POOL_WORKERS, &rx, out.clone());
    Ok(())
}

/// Tool calls [`serve_pool`] runs at once; more wait for a free worker.
pub const POOL_WORKERS: usize = 8;

/// Serve one connection concurrently: lines from `input` until it closes,
/// replies and notifications to `out`.
///
/// `op` is the dispatcher: it answers `initialize`, `ping`, `tools/list`,
/// `events/*` and `pane/*` itself, and pushes subscription events while
/// the client is quiet. Each `tools/call` goes to one of `workers`
/// threads, each with its own instance from `make` sharing `op`'s
/// [`ConnState`], so a long `events_wait` or a pending confirm never holds
/// up other calls. Replies come in completion order (the client matches
/// them by id). `notifications/cancelled {requestId}` drops that call's
/// reply and ends a pending `events_wait`; write tools of one project run
/// one at a time ([`Operator::call`]).
pub fn serve_pool<'s, F>(
    mut op: Operator<'s>,
    make: &F,
    workers: usize,
    input: &std::sync::mpsc::Receiver<String>,
    out: crate::operator_pane_stream::Out,
) where
    F: Fn(ConnState) -> Operator<'s> + Sync,
{
    use crate::operator_pane_stream::{self as ps, write_line};
    use std::sync::mpsc::RecvTimeoutError;
    op.pooled = true;
    let conn = op.conn_state();
    let (jobs_tx, jobs_rx) = std::sync::mpsc::channel::<(String, Value)>();
    let jobs_rx = Mutex::new(jobs_rx);
    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            let (conn, jobs_rx, out) = (conn.clone(), &jobs_rx, out.clone());
            scope.spawn(move || {
                let w = make(conn);
                loop {
                    let job = jobs_rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((key, msg)) = job else {
                        return;
                    };
                    let before = w.inflight.borrow().get(&key).copied().unwrap_or(false);
                    let reply = if before { None } else { w.handle(msg) };
                    let cancelled = w.inflight.borrow_mut().remove(&key).unwrap_or(false);
                    if let Some(r) = reply.filter(|_| !cancelled) {
                        write_line(&out, &r);
                    }
                }
            });
        }
        loop {
            let line = if op.subs.borrow().active() {
                match input.recv_timeout(op.poll) {
                    Ok(l) => Some(l),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match input.recv() {
                    Ok(l) => Some(l),
                    Err(_) => break,
                }
            };
            if let Some(line) = line {
                op.dispatch(&line, &jobs_tx, &out);
            }
            if op.subs.borrow().active() {
                for n in crate::operator_events::pump(&op) {
                    let text = jg_hook::security::redact(&n.to_string()).into_owned();
                    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = writeln!(o, "{text}");
                    let _ = o.flush();
                }
            }
        }
        // EOF: pending waits give up, streams end, workers drain and stop.
        op.closing.replace(true);
        ps::stop_all(&op);
        drop(jobs_tx);
    });
}

impl Operator<'_> {
    /// One line of a [`serve_pool`] connection.
    fn dispatch(
        &self,
        line: &str,
        jobs: &std::sync::mpsc::Sender<(String, Value)>,
        out: &crate::operator_pane_stream::Out,
    ) {
        use crate::operator_pane_stream::{self as ps, write_line};
        let text = line.trim();
        if text.is_empty() {
            return;
        }
        let msg = match serde_json::from_str::<Value>(text) {
            Ok(m) => m,
            Err(e) => {
                let r = op_error_reply(Value::Null, PARSE_ERROR, &format!("parse error: {e}"));
                return write_line(out, &r);
            }
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = msg.get("id").cloned() else {
            if method == "notifications/cancelled" {
                if let Some(r) = params.get("requestId") {
                    if let Some(c) = self.inflight.borrow_mut().get_mut(&r.to_string()) {
                        *c = true;
                    }
                }
            }
            return;
        };
        match method {
            "tools/call" => {
                let key = id.to_string();
                self.inflight.borrow_mut().insert(key.clone(), false);
                if jobs.send((key, msg)).is_err() {
                    write_line(
                        out,
                        &op_error_reply(id, crate::INVALID_REQUEST, "server closing"),
                    );
                }
            }
            "pane/subscribe" => {
                if let Err((code, m)) = ps::subscribe(self, id.clone(), &params, out) {
                    let m = jg_hook::security::redact(&m).into_owned();
                    write_line(out, &op_error_reply(id, code, &m));
                }
            }
            "pane/unsubscribe" => {
                let r = match ps::unsubscribe(self, &params) {
                    Ok(v) => ok_reply(id, v),
                    Err((code, m)) => op_error_reply(id, code, &m),
                };
                write_line(out, &r);
            }
            _ => {
                if let Some(r) = self.handle(msg) {
                    write_line(out, &r);
                }
            }
        }
    }
}

/// Whether candi refused `method` because it does not know it: an older
/// candi fails to parse the request with serde's ``unknown variant
/// `<method>`, expected one of …``.
pub(crate) fn unsupported_method(err: &str, method: &str) -> bool {
    err.contains(&format!("unknown variant `{method}`"))
}

/// The running jonggrang binary, canonicalized (host_info's `path`);
/// `None` when the OS does not tell.
fn exe_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    Some(exe.display().to_string())
}
