//! Agent transcripts: an agent's recorded harness session log read into
//! structured, redacted events with a resumable cursor. Format and rules:
//! docs/transcript.md.
//!
//! | harness | recorded session ([`AgentSession`]) | log file |
//! |---|---|---|
//! | claude | `id` + project root | `<claude home>/projects/<root, non-alphanumerics as '-'>/<id>.jsonl` |
//! | codex | `id` | `<codex home>/sessions/YYYY/MM/DD/rollout-…-<id>.jsonl` |
//! | claude/codex | `path` | that file (absolute `.jsonl`) |
//! | pi | `path` (the extension's `session_file`) | that file (absolute `.jsonl`) |
//! | opencode, others | | [`TranscriptError::Unsupported`] |
//!
//! opencode keeps its sessions in a SQLite database whose schema is still
//! changing fast (docs/transcript.md, "Why not opencode"), so it has no reader.
//!
//! Only the file named by the agent's own recorded session is ever opened:
//! the Codex lookup matches a rollout file name ending in exactly that id,
//! and nothing scans for other sessions.
//!
//! [`read`] parses complete lines from the cursor's byte offset onwards, so a
//! long log is never re-read: a partial last line (the harness is writing it)
//! is left for the next call. Every text is redacted with
//! [`crate::security::redact`] and capped at [`TEXT_CAP`] bytes.
use jg_proto::AgentSession;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Longest event text in bytes; longer texts are cut at a char boundary and
/// flagged `truncated`.
pub const TEXT_CAP: usize = 4096;
/// Longest tool input / result summary in bytes.
pub const SUMMARY_CAP: usize = 200;
/// Default and largest page size for [`read`].
pub const DEFAULT_LIMIT: usize = 200;
pub const MAX_LIMIT: usize = 1000;

/// Which log format a transcript file has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Claude,
    Codex,
    Pi,
}

/// A located transcript: the file and its format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFile {
    pub path: PathBuf,
    pub format: Format,
}

/// Why a transcript cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptError {
    /// The harness keeps no log jonggrang can read (opencode, …).
    Unsupported(String),
    /// The recorded session is malformed (unsafe id or path).
    Invalid(String),
    /// The log file does not exist (yet).
    NotFound(String),
    /// Reading the file failed.
    Io(String),
}

impl std::fmt::Display for TranscriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(h) => write!(f, "no transcript support for harness '{h}'"),
            Self::Invalid(m) => write!(f, "invalid recorded session: {m}"),
            Self::NotFound(m) => write!(f, "transcript not found: {m}"),
            Self::Io(m) => write!(f, "reading transcript: {m}"),
        }
    }
}

impl std::error::Error for TranscriptError {}

/// Where the harnesses keep their logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Homes {
    /// Claude Code's config dir (`$CLAUDE_CONFIG_DIR`, else `~/.claude`).
    pub claude: PathBuf,
    /// Codex's home (`$CODEX_HOME`, else `~/.codex`).
    pub codex: PathBuf,
}

impl Homes {
    /// From the environment of this process.
    pub fn from_env() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Homes {
            claude: var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")),
            codex: var("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
        }
    }
}

/// Claude Code's project folder name for `root`: every character that is not
/// an ASCII letter or digit becomes `-`.
pub fn claude_project_dir(root: &str) -> String {
    root.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Whether jonggrang can read `harness`'s session log.
pub fn supported(harness: &str) -> bool {
    format_of(harness).is_some()
}

fn format_of(harness: &str) -> Option<Format> {
    match harness {
        "claude" => Some(Format::Claude),
        "codex" => Some(Format::Codex),
        "pi" => Some(Format::Pi),
        _ => None,
    }
}

/// The log file of `session`, in `homes`.
pub fn locate(session: &AgentSession, homes: &Homes) -> Result<TranscriptFile, TranscriptError> {
    let Some(format) = format_of(&session.harness) else {
        return Err(TranscriptError::Unsupported(session.harness.clone()));
    };
    let path = match session.kind.as_str() {
        "path" => {
            if !crate::resume::valid_path(&session.value) {
                return Err(TranscriptError::Invalid(
                    "not an absolute .jsonl path".into(),
                ));
            }
            PathBuf::from(&session.value)
        }
        "id" => {
            let id = &session.value;
            if !crate::resume::valid_id(id) {
                return Err(TranscriptError::Invalid(format!("session id {id:?}")));
            }
            match format {
                Format::Claude => homes
                    .claude
                    .join("projects")
                    .join(claude_project_dir(&session.root))
                    .join(format!("{id}.jsonl")),
                Format::Codex => find_codex_rollout(&homes.codex.join("sessions"), id)
                    .ok_or_else(|| TranscriptError::NotFound(format!("codex rollout for {id}")))?,
                // Pi's file name carries its start time: only a recorded
                // path names it.
                Format::Pi => {
                    return Err(TranscriptError::Invalid(
                        "a pi session must be recorded as a path".into(),
                    ))
                }
            }
        }
        k => return Err(TranscriptError::Invalid(format!("session kind {k:?}"))),
    };
    if !path.is_file() {
        return Err(TranscriptError::NotFound(path.display().to_string()));
    }
    Ok(TranscriptFile { path, format })
}

/// `sessions/YYYY/MM/DD/rollout-<ts>-<id>.jsonl`, newest day first. Only a
/// file whose name ends in exactly `-<id>.jsonl` matches.
fn find_codex_rollout(sessions: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("-{id}.jsonl");
    let dirs = |p: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        v.sort();
        v.reverse();
        v
    };
    for y in dirs(sessions) {
        for m in dirs(&y) {
            for d in dirs(&m) {
                let hit = std::fs::read_dir(&d)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .find(|e| {
                        let n = e.file_name();
                        let n = n.to_string_lossy();
                        n.starts_with("rollout-") && n.ends_with(&suffix)
                    });
                if let Some(e) = hit {
                    return Some(e.path());
                }
            }
        }
    }
    None
}

/// What an event is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    User,
    Assistant,
    ToolUse { name: String, input_summary: String },
    ToolResult { ok: bool, summary: String },
    PermissionRequest { text: String },
    System,
}

/// One transcript event. `id` is stable across reads: the log's uuid (Claude),
/// entry id (Pi) or `@<line byte offset>` (Codex), plus `#<n>` for the n-th
/// event of a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub ts: Option<String>,
    #[serde(flatten)]
    pub kind: EventKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// Where the next [`read`] starts: the byte offset of a line, how many of that
/// line's events were already returned, and the id of the last event (a
/// hint for clients). Its string form is `<offset>.<skip>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub offset: u64,
    #[serde(default)]
    pub skip: usize,
    #[serde(default)]
    pub id: Option<String>,
}

impl Cursor {
    /// `<offset>.<skip>`.
    pub fn token(&self) -> String {
        format!("{}.{}", self.offset, self.skip)
    }

    /// Parse [`Cursor::token`] (`<offset>` alone means skip 0).
    pub fn parse(s: &str) -> Option<Cursor> {
        let (o, k) = s.split_once('.').unwrap_or((s, "0"));
        Some(Cursor {
            offset: o.trim().parse().ok()?,
            skip: k.trim().parse().ok()?,
            id: None,
        })
    }
}

/// One page of events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub events: Vec<Event>,
    /// Pass it back as `after` for the next page.
    pub cursor: Cursor,
    /// More complete lines remain after this page (the limit was reached).
    pub more: bool,
    /// The file was shorter than the cursor (rotated or rewritten): this page
    /// restarted from the beginning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
}

/// Read at most `limit` events (clamped to 1..=[`MAX_LIMIT`]) after `after`
/// (`None`: from the start). Only complete lines are parsed; a partial last
/// line is left for the next call.
pub fn read(
    file: &TranscriptFile,
    after: Option<&Cursor>,
    limit: usize,
) -> Result<Page, TranscriptError> {
    let io = |e: std::io::Error| TranscriptError::Io(e.to_string());
    let limit = limit.clamp(1, MAX_LIMIT);
    let mut f = File::open(&file.path).map_err(io)?;
    let len = f.metadata().map_err(io)?.len();
    let mut cur = after.cloned().unwrap_or_default();
    let reset = cur.offset > len;
    if reset {
        cur = Cursor::default();
    }
    f.seek(SeekFrom::Start(cur.offset)).map_err(io)?;
    let mut r = BufReader::new(f);
    let mut events = Vec::new();
    let mut offset = cur.offset;
    let mut skip = cur.skip;
    let mut last_id = cur.id.clone();
    let mut line = Vec::new();
    let mut more = false;
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line).map_err(io)?;
        if n == 0 || line.last() != Some(&b'\n') {
            break; // end of file, or a partial line still being written
        }
        let evs = parse_line(file.format, &line, offset);
        let room = limit - events.len();
        let rest = evs.len().saturating_sub(skip);
        if rest > room {
            events.extend(evs.into_iter().skip(skip).take(room));
            skip += room;
            more = true;
            break;
        }
        events.extend(evs.into_iter().skip(skip));
        skip = 0;
        offset += n as u64;
        if events.len() == limit {
            more = offset < len;
            break;
        }
    }
    if let Some(e) = events.last() {
        last_id = Some(e.id.clone());
    }
    Ok(Page {
        events,
        cursor: Cursor {
            offset,
            skip,
            id: last_id,
        },
        more,
        reset,
    })
}

/// The events of one log line (`offset`: its byte offset). Unparseable,
/// meta and thinking content yields nothing.
pub fn parse_line(format: Format, line: &[u8], offset: u64) -> Vec<Event> {
    let Ok(v) = serde_json::from_slice::<Value>(line) else {
        return Vec::new();
    };
    let raw = match format {
        Format::Claude => claude_line(&v, offset),
        Format::Codex => codex_line(&v, offset),
        Format::Pi => pi_line(&v, offset),
    };
    raw.into_iter()
        .filter(|(_, _, _, text)| !text.trim().is_empty())
        .enumerate()
        .map(|(i, (id, ts, kind, text))| finish(format!("{id}#{i}"), ts, kind, &text))
        .collect()
}

type Raw = (String, Option<String>, EventKind, String);

/// Redact and cap the text and the kind's own strings.
fn finish(id: String, ts: Option<String>, kind: EventKind, text: &str) -> Event {
    let (text, truncated) = cap(&crate::security::redact(text), TEXT_CAP);
    let short = |s: &str| cap(&crate::security::redact(s), SUMMARY_CAP).0;
    let kind = match kind {
        EventKind::ToolUse {
            name,
            input_summary,
        } => EventKind::ToolUse {
            name: short(&name),
            input_summary: short(&input_summary),
        },
        EventKind::ToolResult { ok, summary } => EventKind::ToolResult {
            ok,
            summary: short(&summary),
        },
        EventKind::PermissionRequest { text } => {
            EventKind::PermissionRequest { text: short(&text) }
        }
        k => k,
    };
    Event {
        id,
        ts,
        kind,
        text,
        truncated,
    }
}

/// `s` cut to at most `max` bytes at a char boundary (`…` appended when cut),
/// and whether it was cut.
fn cap(s: &str, max: usize) -> (String, bool) {
    if s.len() <= max {
        return (s.to_string(), false);
    }
    let mut end = max.saturating_sub('…'.len_utf8());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}…", &s[..end]), true)
}

fn first_line(s: &str) -> &str {
    s.trim().lines().next().unwrap_or("")
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// The main argument of a tool call: a path, the first line of a command, a
/// pattern, a URL …, else the first string value.
pub fn input_summary(input: &Value) -> String {
    const KEYS: &[&str] = &[
        "file_path",
        "notebook_path",
        "path",
        "command",
        "cmd",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
        "skill",
    ];
    let render = |v: &Value| match v {
        Value::String(s) => Some(first_line(s).to_string()),
        // codex shell: ["bash", "-lc", "cargo test"] → the script
        Value::Array(a) => {
            let parts: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            match parts.as_slice() {
                [] => None,
                [sh, flag, script] if flag.starts_with('-') && sh.contains("sh") => {
                    Some(first_line(script).to_string())
                }
                p => Some(first_line(&p.join(" ")).to_string()),
            }
        }
        _ => None,
    };
    if let Some(obj) = input.as_object() {
        for k in KEYS {
            if let Some(s) = obj.get(*k).and_then(render) {
                return s;
            }
        }
        if let Some(s) = obj.values().find_map(|v| v.as_str().map(first_line)) {
            return s.to_string();
        }
    }
    if let Some(s) = input.as_str() {
        return patch_summary(s).unwrap_or_else(|| first_line(s).to_string());
    }
    String::new()
}

/// `*** Update File: src/x.rs` of an apply_patch body → the file(s).
fn patch_summary(s: &str) -> Option<String> {
    let files: Vec<&str> = s
        .lines()
        .filter_map(|l| {
            l.strip_prefix("*** Update File: ")
                .or_else(|| l.strip_prefix("*** Add File: "))
                .or_else(|| l.strip_prefix("*** Delete File: "))
        })
        .collect();
    (!files.is_empty()).then(|| files.join(", "))
}

/// The text of a message content: a string, or the `text` of its text blocks.
fn content_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter(|b| {
                matches!(
                    str_of(b, "type"),
                    Some("text" | "input_text" | "output_text")
                )
            })
            .filter_map(|b| str_of(b, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

// ---- Claude Code --------------------------------------------------------

fn claude_line(v: &Value, offset: u64) -> Vec<Raw> {
    let ty = str_of(v, "type").unwrap_or("");
    if !matches!(ty, "user" | "assistant" | "system")
        || v.get("isMeta").and_then(Value::as_bool) == Some(true)
        || v.get("isSidechain").and_then(Value::as_bool) == Some(true)
        || v.get("isCompactSummary").and_then(Value::as_bool) == Some(true)
    {
        return Vec::new();
    }
    let id = str_of(v, "uuid")
        .map(str::to_string)
        .unwrap_or_else(|| format!("@{offset}"));
    let ts = str_of(v, "timestamp").map(str::to_string);
    let mut out = Vec::new();
    let mut push = |kind: EventKind, text: String| out.push((id.clone(), ts.clone(), kind, text));
    if ty == "system" {
        let text = str_of(v, "content").unwrap_or("").to_string();
        let sub = str_of(v, "subtype").unwrap_or("");
        if sub.contains("permission") || text.contains("needs your permission") {
            push(
                EventKind::PermissionRequest {
                    text: first_line(&text).to_string(),
                },
                text,
            );
        } else {
            push(EventKind::System, text);
        }
        return out;
    }
    let Some(content) = v.get("message").and_then(|m| m.get("content")) else {
        return out;
    };
    let blocks: Vec<Value> = match content {
        Value::String(s) => vec![serde_json::json!({"type": "text", "text": s})],
        Value::Array(a) => a.clone(),
        _ => Vec::new(),
    };
    for b in &blocks {
        match str_of(b, "type") {
            Some("text") => {
                let text = str_of(b, "text").unwrap_or("").to_string();
                let kind = if ty == "assistant" {
                    EventKind::Assistant
                } else if claude_internal_user_text(&text) {
                    EventKind::System
                } else {
                    EventKind::User
                };
                push(kind, text);
            }
            Some("tool_use") => {
                let name = str_of(b, "name").unwrap_or("tool").to_string();
                let input = b.get("input").cloned().unwrap_or(Value::Null);
                let summary = input_summary(&input);
                let text = if summary.is_empty() {
                    name.clone()
                } else {
                    format!("{name}: {summary}")
                };
                push(
                    EventKind::ToolUse {
                        name,
                        input_summary: summary,
                    },
                    text,
                );
            }
            Some("tool_result") => {
                let ok = b.get("is_error").and_then(Value::as_bool) != Some(true);
                let text = b.get("content").map(content_text).unwrap_or_default();
                let text = if text.trim().is_empty() {
                    if ok { "(no output)" } else { "(error)" }.to_string()
                } else {
                    text
                };
                push(
                    EventKind::ToolResult {
                        ok,
                        summary: first_line(&text).to_string(),
                    },
                    text,
                );
            }
            // thinking, redacted_thinking, images: skipped
            _ => {}
        }
    }
    out
}

/// Slash-command echoes and local command output Claude Code stores as user
/// text: shown as `system`, not as something the user typed.
fn claude_internal_user_text(t: &str) -> bool {
    let t = t.trim_start();
    t.starts_with("<command-name>")
        || t.starts_with("<command-message>")
        || t.starts_with("<local-command-")
        || t.starts_with("[Request interrupted")
}

// ---- Codex --------------------------------------------------------------

fn codex_line(v: &Value, offset: u64) -> Vec<Raw> {
    let id = format!("@{offset}");
    let ts = str_of(v, "timestamp").map(str::to_string);
    let Some(p) = v.get("payload") else {
        return Vec::new();
    };
    let pty = str_of(p, "type").unwrap_or("");
    let one = |kind: EventKind, text: String| vec![(id.clone(), ts.clone(), kind, text)];
    match (str_of(v, "type").unwrap_or(""), pty) {
        ("response_item", "message") => {
            let text = p.get("content").map(content_text).unwrap_or_default();
            match str_of(p, "role") {
                Some("assistant") => one(EventKind::Assistant, text),
                Some("user") if !codex_injected(&text) => one(EventKind::User, text),
                _ => Vec::new(), // developer/system prompts, injected context
            }
        }
        ("response_item", "function_call" | "custom_tool_call" | "local_shell_call") => {
            let name = str_of(p, "name").unwrap_or("shell").to_string();
            let input = match (p.get("arguments"), p.get("input"), p.get("action")) {
                (Some(Value::String(a)), _, _) => {
                    serde_json::from_str(a).unwrap_or_else(|_| Value::String(a.clone()))
                }
                (Some(a), _, _) => a.clone(),
                (_, Some(i), _) => i.clone(),
                (_, _, Some(a)) => a.clone(),
                _ => Value::Null,
            };
            let summary = input_summary(&input);
            let text = if summary.is_empty() {
                name.clone()
            } else {
                format!("{name}: {summary}")
            };
            one(
                EventKind::ToolUse {
                    name,
                    input_summary: summary,
                },
                text,
            )
        }
        ("response_item", "function_call_output" | "custom_tool_call_output") => {
            let (ok, text) = codex_output(p.get("output").unwrap_or(&Value::Null));
            one(
                EventKind::ToolResult {
                    ok,
                    summary: first_line(&text).to_string(),
                },
                text,
            )
        }
        ("event_msg", "exec_approval_request" | "apply_patch_approval_request") => {
            let what = match p.get("command") {
                Some(c) => input_summary(&serde_json::json!({ "command": c })),
                None => p
                    .get("changes")
                    .and_then(Value::as_object)
                    .map(|c| c.keys().cloned().collect::<Vec<_>>().join(", "))
                    .unwrap_or_default(),
            };
            let reason = str_of(p, "reason").unwrap_or("");
            let text = match (what.is_empty(), reason.is_empty()) {
                (false, false) => format!("{what} ({reason})"),
                (false, true) => what,
                _ => reason.to_string(),
            };
            let text = if text.is_empty() {
                "approval requested".into()
            } else {
                text
            };
            one(
                EventKind::PermissionRequest {
                    text: first_line(&text).to_string(),
                },
                text,
            )
        }
        ("event_msg", "error" | "stream_error") => one(
            EventKind::System,
            str_of(p, "message").unwrap_or("error").into(),
        ),
        // session_meta, turn_context, reasoning, token counts and the
        // event_msg echoes of messages above: skipped
        _ => Vec::new(),
    }
}

/// Context Codex injects as user messages.
fn codex_injected(t: &str) -> bool {
    let t = t.trim_start();
    t.starts_with("<environment_context>")
        || t.starts_with("<user_instructions>")
        || t.starts_with("# AGENTS.md instructions")
        || t.starts_with("<turn_aborted>")
}

/// A Codex tool output: plain text, or a JSON string
/// `{"output": …, "metadata": {"exit_code": n}}`.
fn codex_output(o: &Value) -> (bool, String) {
    let parsed;
    let o = match o {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v) if v.is_object() => {
                parsed = v;
                &parsed
            }
            _ => return (true, s.clone()),
        },
        v => v,
    };
    let text = match o.get("output") {
        Some(Value::String(s)) => s.clone(),
        Some(v) => content_text(v),
        None => o.to_string(),
    };
    let code = o
        .get("metadata")
        .and_then(|m| m.get("exit_code"))
        .and_then(Value::as_i64);
    let ok =
        code.is_none_or(|c| c == 0) && o.get("success").and_then(Value::as_bool) != Some(false);
    (ok, text)
}

// ---- Pi -----------------------------------------------------------------

fn pi_line(v: &Value, offset: u64) -> Vec<Raw> {
    let id = str_of(v, "id")
        .map(str::to_string)
        .unwrap_or_else(|| format!("@{offset}"));
    let ts = str_of(v, "timestamp").map(str::to_string);
    let mut out = Vec::new();
    let mut push = |kind: EventKind, text: String| out.push((id.clone(), ts.clone(), kind, text));
    match str_of(v, "type").unwrap_or("") {
        // Context an extension (jonggrang's included) shows the model.
        "custom_message" => {
            let text = v.get("content").map(content_text).unwrap_or_default();
            push(EventKind::System, text);
        }
        "message" => {
            let Some(m) = v.get("message") else {
                return out;
            };
            let content = m.get("content").unwrap_or(&Value::Null);
            match str_of(m, "role").unwrap_or("") {
                "user" => push(EventKind::User, content_text(content)),
                "assistant" => {
                    for b in content.as_array().into_iter().flatten() {
                        match str_of(b, "type") {
                            Some("text") => {
                                push(EventKind::Assistant, str_of(b, "text").unwrap_or("").into())
                            }
                            Some("toolCall") => {
                                let name = str_of(b, "name").unwrap_or("tool").to_string();
                                let input = b.get("arguments").cloned().unwrap_or(Value::Null);
                                push_tool_use(&mut push, name, &input);
                            }
                            // thinking, images: skipped
                            _ => {}
                        }
                    }
                    if let Some(e) = str_of(m, "errorMessage") {
                        push(EventKind::System, e.to_string());
                    }
                }
                "toolResult" => {
                    let ok = m.get("isError").and_then(Value::as_bool) != Some(true);
                    push_tool_result(&mut push, ok, content_text(content));
                }
                // `!cmd` typed by the user: the command and its output.
                "bashExecution" => {
                    let cmd = str_of(m, "command").unwrap_or("");
                    push_tool_use(
                        &mut push,
                        "bash".into(),
                        &serde_json::json!({ "command": cmd }),
                    );
                    let code = m.get("exitCode").and_then(Value::as_i64);
                    let cancelled = m.get("cancelled").and_then(Value::as_bool) == Some(true);
                    let ok = code.is_none_or(|c| c == 0) && !cancelled;
                    push_tool_result(&mut push, ok, str_of(m, "output").unwrap_or("").into());
                }
                "custom" => push(EventKind::System, content_text(content)),
                // system prompt, branch and compaction summaries: skipped
                _ => {}
            }
        }
        // session header, model / thinking-level changes, compaction,
        // context edits, extension state: skipped
        _ => {}
    }
    out
}

fn push_tool_use(push: &mut impl FnMut(EventKind, String), name: String, input: &Value) {
    let summary = input_summary(input);
    let text = if summary.is_empty() {
        name.clone()
    } else {
        format!("{name}: {summary}")
    };
    push(
        EventKind::ToolUse {
            name,
            input_summary: summary,
        },
        text,
    );
}

fn push_tool_result(push: &mut impl FnMut(EventKind, String), ok: bool, text: String) {
    let text = if text.trim().is_empty() {
        if ok { "(no output)" } else { "(error)" }.to_string()
    } else {
        text
    };
    push(
        EventKind::ToolResult {
            ok,
            summary: first_line(&text).to_string(),
        },
        text,
    );
}

// ---- watch ---------------------------------------------------------------

/// What changed in a watched file since the last look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    /// It grew from `from` to `to` bytes: read the new events with the cursor.
    Grew {
        from: u64,
        to: u64,
    },
    /// It got shorter or was replaced: restart from a fresh cursor.
    Reset,
    /// It is gone.
    Missing,
}

/// A cheap stat poll on a transcript file: [`Watch::poll`] reports growth,
/// for pushing new events without re-reading the log.
#[derive(Debug, Clone)]
pub struct Watch {
    path: PathBuf,
    len: Option<u64>,
    mtime: Option<SystemTime>,
}

impl Watch {
    /// Start watching `path` at its current size.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let (len, mtime) = Self::stat(&path);
        Watch { path, len, mtime }
    }

    fn stat(p: &Path) -> (Option<u64>, Option<SystemTime>) {
        match std::fs::metadata(p) {
            Ok(m) => (Some(m.len()), m.modified().ok()),
            Err(_) => (None, None),
        }
    }

    /// The size seen at the last poll.
    pub fn size(&self) -> Option<u64> {
        self.len
    }

    /// Stat the file once and report what changed.
    pub fn poll(&mut self) -> Change {
        let (len, mtime) = Self::stat(&self.path);
        let before = (self.len, self.mtime);
        self.len = len;
        self.mtime = mtime;
        match (before.0, len) {
            (_, None) => {
                if before.0.is_some() {
                    Change::Missing
                } else {
                    Change::None
                }
            }
            (None, Some(to)) => Change::Grew { from: 0, to },
            (Some(from), Some(to)) if to > from => Change::Grew { from, to },
            (Some(from), Some(to)) if to < from => Change::Reset,
            _ => Change::None,
        }
    }

    /// Poll every `interval` until something changes or `timeout` passes
    /// (then [`Change::None`]).
    pub fn wait(&mut self, timeout: Duration, interval: Duration) -> Change {
        let end = Instant::now() + timeout;
        loop {
            let c = self.poll();
            if c != Change::None {
                return c;
            }
            let now = Instant::now();
            if now >= end {
                return Change::None;
            }
            std::thread::sleep(interval.min(end - now));
        }
    }
}

#[cfg(test)]
#[path = "transcript/tests.rs"]
mod tests;
