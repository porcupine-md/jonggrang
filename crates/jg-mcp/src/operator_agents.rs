//! Operator tools for watching and steering one agent (docs/operator-mcp.md):
//! its transcript, its prompt queue, interrupting it, and which harnesses
//! the host has. Project-scoped like the board tools: the agent must belong
//! to a project in the operator's scope.
use crate::operator::{Operator, ToolSpec, OPERATOR};
use crate::operator_tools::{board, Board};
use crate::{fmt_err, opt_str, pretty, req_str, tool, ToolOut};
use jg_hook::transcript::{self, Cursor, Homes, TranscriptError};
use jg_proto::{AgentInfo, Ledger};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The harnesses `harness_status` reports.
pub const HARNESSES: &[&str] = &["claude", "codex", "pi", "opencode"];
/// `<bin> --version` gives up after this.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// A version is asked again after this.
const VERSION_TTL: Duration = Duration::from_secs(600);

fn spec(name: &'static str, read_only: bool, def: Value) -> ToolSpec {
    ToolSpec {
        name,
        read_only,
        def,
    }
}

fn with_project(props: Value) -> Value {
    let mut p = props;
    if let Value::Object(o) = &mut p {
        o.insert(
            "project".into(),
            json!({"type": "string", "description": "Project name (as projects_list shows it) or root path. Optional when only one project is in scope."}),
        );
    }
    p
}

pub fn defs() -> Vec<ToolSpec> {
    let s = |p: &str| json!({"type": "string", "description": p});
    vec![
        spec("agent_transcript", true, tool(
            "agent_transcript",
            "One page of an agent's transcript (its harness's session log) as events: user, assistant, tool_use, tool_result, permission_request, system. Pass the returned cursor back as `after` for what came next; events kind `agent.transcript` (events_wait, events/subscribe) say when there is more. A harness without a readable log (opencode, …) gives supported: false, not an error.",
            with_project(json!({
                "agent": s("Agent name or id."),
                "after": s("Cursor from an earlier call (`<offset>.<skip>`); omitted: from the start."),
                "limit": {"type": "integer", "description": "Most events to return (1..1000). Default 200."}
            })), &["agent"])),
        spec("agent_prompt_list", true, tool(
            "agent_prompt_list",
            "Prompts waiting in a project's prompt queue (agent_prompt to a busy agent), in delivery order: one agent's or every agent's.",
            with_project(json!({"agent": s("Only this agent (name or id).")})), &[])),
        spec("agent_prompt_cancel", false, tool(
            "agent_prompt_cancel",
            "Cancel a queued prompt (refused once its delivery started).",
            with_project(json!({"id": {"type": "integer", "description": "The queued prompt's id (agent_prompt's queued_id)."}})), &["id"])),
        spec("agent_prompt_send_now", false, tool(
            "agent_prompt_send_now",
            "Deliver a queued prompt at once: it goes first in its agent's queue and is typed on the board's next round whatever the agent's state; `interrupt: true` presses esc first (stops a running turn).",
            with_project(json!({
                "id": {"type": "integer", "description": "The queued prompt's id."},
                "interrupt": {"type": "boolean", "description": "Press esc before typing it. Default false."}
            })), &["id"])),
        spec("agent_interrupt", false, tool(
            "agent_interrupt",
            "Interrupt an agent: press esc in its pane (as pane_keys esc), which stops a running turn. Its task and session are kept.",
            with_project(json!({"agent": s("Agent name or id.")})), &["agent"])),
        spec("harness_status", true, tool(
            "harness_status",
            "The agent harnesses on the host (claude, codex, pi, opencode): installed, path, version and whether it is logged in, decided only from the presence of its credential file or keychain entry (never its contents).",
            json!({}), &[])),
    ]
}

pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "agent_transcript" => board(op, args, |b| agent_transcript(b, args)),
        "agent_prompt_list" => board(op, args, |b| prompt_list(b, args)),
        "agent_prompt_cancel" => board(op, args, |b| {
            let p = b.ledger.prompt_cancel(prompt_id(args)?).map_err(fmt_err)?;
            Ok(pretty(
                &json!({"cancelled": true, "prompt": prompt_view(b, &p)}),
            ))
        }),
        "agent_prompt_send_now" => board(op, args, |b| {
            let interrupt = opt_bool(args, "interrupt")?.unwrap_or(false);
            let p = b
                .ledger
                .prompt_send_now(prompt_id(args)?, interrupt)
                .map_err(fmt_err)?;
            Ok(pretty(
                &json!({"sent_now": true, "prompt": prompt_view(b, &p)}),
            ))
        }),
        "agent_interrupt" => interrupt(op, args),
        "harness_status" => Ok(pretty(&json!({"harnesses": harness_status(true)}))),
        _ => return None,
    })
}

pub(crate) fn opt_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("{key} must be true or false")),
    }
}

fn prompt_id(args: &Map<String, Value>) -> Result<i64, String> {
    match args.get("id") {
        None | Some(Value::Null) => Err("missing required argument `id`".into()),
        Some(Value::String(s)) => s
            .trim()
            .parse()
            .map_err(|_| "id must be a whole number".to_string()),
        Some(v) => v.as_i64().ok_or_else(|| "id must be a whole number".into()),
    }
}

fn agent_of(b: &Board, args: &Map<String, Value>) -> Result<AgentInfo, String> {
    let who = req_str(args, "agent")?;
    b.ledger
        .get_agent(who.trim())
        .map_err(|_| format!("no agent {who} in this project"))
}

/// Can jonggrang read this harness's transcript?
pub fn transcript_supported(harness: &str) -> bool {
    transcript::supported(harness)
}

fn agent_transcript(b: &Board, args: &Map<String, Value>) -> ToolOut {
    let a = agent_of(b, args)?;
    let after = match opt_str(args, "after")?.filter(|s| !s.trim().is_empty()) {
        Some(s) => Some(
            Cursor::parse(&s)
                .ok_or("after must be a cursor agent_transcript returned (`<offset>.<skip>`)")?,
        ),
        None => None,
    };
    let limit = match args.get("limit") {
        None | Some(Value::Null) => transcript::DEFAULT_LIMIT,
        Some(v) => v.as_u64().ok_or("limit must be a whole number")? as usize,
    };
    let session = b.ledger.agent_session(&a.id).map_err(fmt_err)?;
    let harness = session
        .as_ref()
        .map(|s| s.harness.clone())
        .unwrap_or_else(|| a.kind.clone());
    let out = |supported: bool, page: Option<transcript::Page>| {
        let (events, cursor, more, reset) = match page {
            Some(p) => (json!(p.events), p.cursor, p.more, p.reset),
            None => (json!([]), after.clone().unwrap_or_default(), false, false),
        };
        Ok(pretty(&json!({
            "agent": a.id, "name": a.name, "harness": harness, "supported": supported,
            "events": events, "cursor": cursor.token(), "last_id": cursor.id,
            "more": more, "reset": reset,
        })))
    };
    let Some(s) = session else {
        return out(transcript_supported(&harness), None);
    };
    let file = match transcript::locate(&s, &Homes::from_env()) {
        Ok(f) => f,
        Err(TranscriptError::Unsupported(_)) => return out(false, None),
        Err(TranscriptError::NotFound(_)) => return out(true, None),
        Err(e) => return Err(e.to_string()),
    };
    match transcript::read(&file, after.as_ref(), limit) {
        Ok(p) => out(true, Some(p)),
        Err(TranscriptError::NotFound(_)) => out(true, None),
        Err(e) => Err(e.to_string()),
    }
}

fn prompt_view(b: &Board, p: &jg_core::promptq::QueuedPrompt) -> Value {
    let mut v = json!(p);
    if let Ok(a) = b.ledger.get_agent(&p.agent) {
        v["name"] = json!(a.name);
    }
    v
}

fn prompt_list(b: &Board, args: &Map<String, Value>) -> ToolOut {
    let agent = match opt_str(args, "agent")?.filter(|s| !s.trim().is_empty()) {
        Some(_) => Some(agent_of(b, args)?.id),
        None => None,
    };
    let ps = b.ledger.prompt_list(agent.as_deref()).map_err(fmt_err)?;
    let prompts: Vec<Value> = ps.iter().map(|p| prompt_view(b, p)).collect();
    Ok(pretty(&json!({
        "project": b.root.display().to_string(),
        "prompts": prompts,
    })))
}

/// Is the agent busy (working, or waiting on a question)? Then agent_prompt
/// queues by default.
pub(crate) fn busy(root: &Path, agent: &str) -> bool {
    let Ok(b) = Board::open(root) else {
        return false;
    };
    let Ok(a) = b.ledger.get_agent(agent.trim()) else {
        return false;
    };
    matches!(
        b.ledger.agent_state(&a.id).ok().flatten().map(|r| r.state),
        Some(
            jg_core::agentstate::AgentState::Working | jg_core::agentstate::AgentState::NeedsInput
        )
    )
}

/// agent_prompt with queue: put it in the project's prompt queue.
pub(crate) fn enqueue(b: &Board, args: &Map<String, Value>) -> ToolOut {
    let a = agent_of(b, args)?;
    let text = req_str(args, "text")?;
    let answer = opt_bool(args, "answer")?.unwrap_or(false);
    let q = b
        .ledger
        .prompt_enqueue(&a.id, OPERATOR, &text, answer)
        .map_err(fmt_err)?;
    Ok(pretty(&json!({
        "queued": true, "queued_id": q.id, "position": q.position,
        "agent": q.agent, "name": a.name,
    })))
}

/// Press esc in the agent's pane, in the candi session its project runs
/// in (never the connection's own session by default).
fn interrupt(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = crate::operator_tools::resolve(op, args, false)?;
    let b = Board::open(&root)?;
    let a = agent_of(&b, args)?;
    let pane = a
        .pane_id
        .clone()
        .filter(|p| !p.is_empty() && a.status != "gone")
        .ok_or_else(|| format!("agent {} has no pane (gone or not started)", a.name))?;
    let target = crate::operator_candi::agent_pane(op, &root, &pane)?;
    let (session, own) = (target.0.session.clone(), target.0.own);
    let mut keys = Map::new();
    keys.insert("keys".into(), json!(["esc"]));
    crate::operator_candi::pane_action_on(op, "pane_keys", &keys, target)?;
    let mut out = json!({"interrupted": true, "agent": a.id, "name": a.name, "pane": pane,
                         "session": session});
    if !own {
        out["pane"] = json!(format!("{session}/{pane}"));
    }
    Ok(pretty(&out))
}

// ---- harness_status ------------------------------------------------------

/// `<bin>` on `$PATH`, first hit.
fn which(bin: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(bin))
        .find(|p| is_exe(p))
}

fn is_exe(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

type VersionCache = HashMap<PathBuf, (Instant, Option<String>)>;
static VERSIONS: Mutex<Option<VersionCache>> = Mutex::new(None);

/// `<bin> --version`'s first line (5 s timeout, cached 10 minutes).
fn version(bin: &Path) -> Option<String> {
    if let Some((at, v)) = VERSIONS
        .lock()
        .ok()
        .and_then(|c| c.as_ref().and_then(|m| m.get(bin).cloned()))
    {
        if at.elapsed() < VERSION_TTL {
            return v;
        }
    }
    let v = run_version(bin);
    if let Ok(mut c) = VERSIONS.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(bin.to_path_buf(), (Instant::now(), v.clone()));
    }
    v
}

fn run_version(bin: &Path) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let end = Instant::now() + VERSION_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(120).collect())
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Where a harness keeps its login: the credential files to look for (only
/// their presence is checked).
pub(crate) fn credential_files(harness: &str) -> Vec<PathBuf> {
    let h = home();
    match harness {
        "claude" => {
            let dir = env_dir("CLAUDE_CONFIG_DIR").unwrap_or_else(|| h.join(".claude"));
            vec![dir.join(".credentials.json")]
        }
        "codex" => {
            let dir = env_dir("CODEX_HOME").unwrap_or_else(|| h.join(".codex"));
            vec![dir.join("auth.json")]
        }
        "pi" => {
            let dir = env_dir("PI_CODING_AGENT_DIR").unwrap_or_else(|| h.join(".pi").join("agent"));
            vec![dir.join("auth.json")]
        }
        "opencode" => {
            let data = env_dir("XDG_DATA_HOME").unwrap_or_else(|| h.join(".local").join("share"));
            vec![data.join("opencode").join("auth.json")]
        }
        _ => vec![],
    }
}

/// macOS: is there a keychain entry named `service`? Asks `security`
/// without `-w`, so the secret is never printed; its output is dropped.
fn keychain_has(service: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    std::process::Command::new("security")
        .args(["find-generic-password", "-s", service])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// (logged_in, how) from presence only. Without a credential file: false
/// for claude and codex (their login lives there or in the keychain),
/// "unknown" for pi and opencode (they may use provider keys from the
/// environment, which is not inspected).
pub(crate) fn login(harness: &str) -> (Value, String) {
    if let Some(f) = credential_files(harness).into_iter().find(|f| f.is_file()) {
        return (json!(true), format!("credential file {}", f.display()));
    }
    if harness == "claude" && keychain_has("Claude Code-credentials") {
        return (
            json!(true),
            "keychain entry \"Claude Code-credentials\"".into(),
        );
    }
    let files: Vec<String> = credential_files(harness)
        .iter()
        .map(|f| f.display().to_string())
        .collect();
    match harness {
        "claude" | "codex" => (
            json!(false),
            format!("no credential file ({})", files.join(", ")),
        ),
        _ => (
            json!("unknown"),
            format!(
                "no credential file ({}); it may use API keys from the environment",
                files.join(", ")
            ),
        ),
    }
}

/// Every harness in [`HARNESSES`]; `full`: with path, version and how
/// (host_info's summary leaves them out and runs no command).
pub(crate) fn harness_status(full: bool) -> Vec<Value> {
    HARNESSES
        .iter()
        .map(|h| {
            let path = which(h);
            let (logged_in, how) = login(h);
            let mut v = json!({"harness": h, "installed": path.is_some(), "logged_in": logged_in});
            if full {
                v["path"] = json!(path.as_ref().map(|p| p.display().to_string()));
                v["version"] = json!(path.as_deref().and_then(version));
                v["how"] = json!(how);
                v["transcript"] = json!(transcript_supported(h));
            }
            v
        })
        .collect()
}
