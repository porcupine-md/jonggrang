//! Operator MCP (`jonggrang mcp --operator`, docs/operator-mcp.md): an
//! outside agent (Hermes, OpenClaw, any MCP client) drives jonggrang and
//! candi the way the user does, not as a team member.
//!
//! - Scope: one candi session ([`OperatorConfig::session`]) and an optional
//!   project allowlist; projects outside it are invisible and refused.
//! - Authority: [`Mode`]. read-only lists only the read tools; control
//!   lists everything but risky actions need a confirm ([`needs_confirm`]);
//!   full needs none.
//! - Every call is logged as an operator action: in the project's event
//!   log, else in a session-level log ([`OperatorConfig::log_file`]).
//! - Secrets stay guarded in every mode: arguments naming a protected store
//!   are refused, and every result is passed through the secret redactor.
use crate::{error_reply, ok_reply, ToolOut, INVALID_PARAMS, METHOD_NOT_FOUND, PARSE_ERROR};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub use crate::operator_candi::{candi_confirm, CandiFn, PaneKind, Target};
pub use crate::operator_events::EventsState;

/// Every operator tool: the project and board tools, then the candi tools.
pub fn tool_defs_all() -> Vec<ToolSpec> {
    let mut v = crate::operator_tools::defs();
    v.extend(crate::operator_candi::defs());
    v
}

/// The pseudo-agent operator actions are recorded under.
pub const OPERATOR: &str = "operator";
/// Event kind of one operator tool call.
pub const CALL_EVENT: &str = "operator.call";
/// Argument strings longer than this are shortened in the log.
pub const LOG_TEXT_CHARS: usize = 200;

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
    /// Part 2: expose a raw `candi_call` tool (default false).
    pub candi_call: bool,
    /// Where project-less calls are logged (NDJSON).
    pub log_file: Option<PathBuf>,
}

/// Command-line overrides for [`OperatorConfig::resolve`].
#[derive(Debug, Clone, Default)]
pub struct OperatorFlags {
    pub mode: Option<String>,
    pub session: Option<String>,
    pub projects: Vec<String>,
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
        let session = flags
            .session
            .clone()
            .or_else(|| get("session").and_then(Value::as_str).map(str::to_string))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_session.to_string());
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
        Ok(OperatorConfig {
            mode,
            session,
            projects,
            candi_call,
            log_file: default_log_file(),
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
}

/// One operator tool: its schema and what it is.
pub struct ToolSpec {
    pub name: &'static str,
    /// Listed (and callable) in read-only mode.
    pub read_only: bool,
    pub def: Value,
}

/// Tools that need a confirm in control mode.
const CONFIRM_TOOLS: &[&str] = &["team_down", "session_move"];

/// The single decision "does this action need the user's confirm?".
/// Part 3 adds the candi prompt; the arguments are passed so it can
/// decide per target later.
pub fn needs_confirm(tool: &str, _args: &Map<String, Value>) -> bool {
    CONFIRM_TOOLS.contains(&tool)
}

/// Whether `tool` may run in `mode` now: Err is the refusal shown.
pub fn gate(mode: Mode, tool: &str, args: &Map<String, Value>) -> Result<(), String> {
    let Some(spec) = tool_defs_all().into_iter().find(|t| t.name == tool) else {
        return Err(format!("unknown tool: {tool}"));
    };
    if mode == Mode::ReadOnly && !spec.read_only {
        return Err(format!(
            "{tool} refused: this operator server runs in read-only mode"
        ));
    }
    if mode == Mode::Control && needs_confirm(tool, args) {
        return Err(confirm_refusal(tool, None));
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

/// The refusal of a confirm action in control mode (until the candi prompt
/// ships).
pub fn confirm_refusal(tool: &str, why: Option<&str>) -> String {
    let why = why.map(|w| format!(" ({w})")).unwrap_or_default();
    format!(
        "{tool} needs confirm (coming){why}: in control mode this action waits for the user's \
         confirm in candi, which is not available yet. Ask the user to run it, or to start \
         the operator server with --mode full."
    )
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

/// One operator server.
pub struct Operator<'a> {
    pub cfg: OperatorConfig,
    pub cli: Cli<'a>,
    /// candi's socket API; `None`: the live session [`OperatorConfig::session`].
    pub candi: Option<CandiFn<'a>>,
    /// How often `events_wait` looks again.
    pub poll: std::time::Duration,
    /// The project the current call resolved, for the log.
    pub(crate) touched: RefCell<Option<PathBuf>>,
    /// `events_wait` cursors.
    pub(crate) events: RefCell<EventsState>,
}

impl<'a> Operator<'a> {
    pub fn new(cfg: OperatorConfig, cli: Cli<'a>) -> Self {
        Operator {
            cfg,
            cli,
            candi: None,
            poll: std::time::Duration::from_millis(500),
            touched: RefCell::new(None),
            events: RefCell::new(EventsState::default()),
        }
    }

    /// Use `candi` instead of the live session (tests).
    pub fn with_candi(mut self, candi: CandiFn<'a>) -> Self {
        self.candi = Some(candi);
        self
    }

    /// One candi socket API call, in the operator's session only.
    pub fn candi(&self, method: &str, params: Value) -> Result<Value, String> {
        match self.candi {
            Some(f) => f(method, params),
            None => crate::operator_candi::live(&self.cfg.session, method, params),
        }
    }

    /// The confirm hook: `why` is `Some` when the action needs the user's
    /// confirm ([`needs_confirm`], [`candi_confirm`]). control refuses it for
    /// now; full allows it.
    pub fn confirm(&self, tool: &str, why: Option<&str>) -> Result<(), String> {
        match (why, self.cfg.mode) {
            (Some(w), Mode::Control | Mode::ReadOnly) => Err(confirm_refusal(tool, Some(w))),
            _ => Ok(()),
        }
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
        format!(
            "You are the operator of jonggrang: you drive it the way its user does (start, \
             stop and switch project teams; plan and steer their work), not as a team member. \
             Scope: candi session `{session}` and {scope}; other projects are invisible and \
             refused. Mode: {mode}. Modes: read-only lists only read tools; control allows \
             everything, but risky actions (team_down, session_move and the candi ones below) need the user's confirm \
             in candi; full needs no confirm. Tool groups: projects (projects_list, \
             project_open, project_clone, project_new, team_up, team_down), sessions \
             (session_list, session_move), the board of one project (team_status, task_list, \
             task_get, task_add, task_cancel), its agents (agent_add, agent_stop, agent_restart, \
             agent_prompt), reviews (review_approve, review_reject), the candi session \
             (workspace_list, workspace_focus, workspace_close, tab_list, tab_create, tab_close, \
             tab_focus, pane_list, pane_read, pane_send, pane_keys, pane_split, pane_close, \
             pane_focus, pane_zoom, layout_apply, notify), watching (events_wait: pass the \
             cursor each call returns to the next) and files (diff, files_read). Typing into an \
             agent's pane is allowed; typing into a shell pane, closing a non-agent pane or a \
             tab holding one, and workspace_close need the user's confirm in control mode. \
             Team tools take \
             `project` (name or path), optional when only one project is in scope. You act \
             with the lead's authority over each team; let the team's lead plan the detail. \
             Every call is recorded in the project's event log. Secrets (env, tokens, the bot \
             credentials, the local MCP registry) are never returned.",
            session = self.cfg.session,
            mode = self.cfg.mode.as_str(),
        )
    }

    /// Gate, run, redact and log one tool call.
    pub fn call(&self, name: &str, args: &Map<String, Value>) -> ToolOut {
        self.touched.replace(None);
        let out = gate_cfg(&self.cfg, name, args)
            .and_then(|()| secret_guard(args))
            .and_then(|()| crate::operator_tools::call(self, name, args));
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
            "args": redact_args(args),
            "ok": out.is_ok(),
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
            return Some(error_reply(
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
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = requested
                    .filter(|v| crate::PROTOCOL_VERSIONS.contains(v))
                    .unwrap_or(crate::PROTOCOL_VERSIONS[0]);
                ok_reply(
                    rpc_id,
                    json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "jonggrang-operator", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": self.instructions(),
                    }),
                )
            }
            "ping" => ok_reply(rpc_id, json!({})),
            "tools/list" => ok_reply(rpc_id, json!({ "tools": list_tools_for(&self.cfg) })),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error_reply(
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
                let (text, is_error) = match self.call(name, args) {
                    Ok(t) => (t, false),
                    Err(t) => (t, true),
                };
                ok_reply(
                    rpc_id,
                    json!({"content": [{"type": "text", "text": text}], "isError": is_error}),
                )
            }
            _ => error_reply(
                rpc_id,
                METHOD_NOT_FOUND,
                &format!("method not found: {method}"),
            ),
        })
    }

    /// Serve JSON-RPC until EOF on `input`.
    pub fn serve(&self, input: &mut dyn BufRead, output: &mut dyn Write) -> std::io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            let text = line.trim();
            if text.is_empty() {
                continue;
            }
            let reply = match serde_json::from_str::<Value>(text) {
                Ok(msg) => self.handle(msg),
                Err(e) => Some(error_reply(
                    Value::Null,
                    PARSE_ERROR,
                    &format!("parse error: {e}"),
                )),
            };
            if let Some(reply) = reply {
                writeln!(output, "{reply}")?;
                output.flush()?;
            }
        }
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
pub fn serve_stdio(cfg: OperatorConfig) -> std::io::Result<()> {
    let op = Operator::new(cfg, &run_cli);
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut output = std::io::stdout();
    op.serve(&mut input, &mut output)
}
