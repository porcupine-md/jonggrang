//! Richer agent state (see docs/architecture.md "Agent state"): one row per agent,
//! folded from the harness hooks' [`Signal`]s in the hook path.
//!
//! - `working`: a prompt or tool call is in flight.
//! - `needs_input`: the harness waits for a human (a permission prompt, a
//!   question, Claude's "waiting for your input" after an interrupted turn);
//!   `detail` has the prompt text and, for permission prompts, the keys.
//! - `idle`: the turn ended with no pending question.
//! - `blocked`: the turn ended and the agent's task is blocked.
//! - `failed`: the agent's process is gone while it still holds a task
//!   (derived on read from the liveness data), or a caller saw it exit
//!   non-zero ([`SqliteLedger::mark_agent_failed`]).
//!
//! The hook path must stay fast and never fail the hook: an unchanged state
//! costs one read transaction and no write; a change writes the row and
//! emits `agent.state` in one transaction.
//!
//! The same row keeps the agent's activity line, `last_tool` (its latest
//! tool call: name, input summary, time, lines added/removed), written on
//! every PreToolUse and PostToolUse ([`SqliteLedger::record_last_tool`]).
//! Every `agent.state` event carries it; a tool call alone also emits one
//! (with `from == state`), at most one per agent per [`TOOL_PUSH_MS`].
use crate::{now, tx_emit, tx_find_agent, Ctx, SqliteLedger};
use jg_hook::harness::state::{
    keys_of, PromptKind, PromptOption, Signal, ToolActivity, ANON_CALL, OPTIONS_FALLBACK,
};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The event emitted on every state change.
pub const EVENT: &str = "agent.state";

/// Longest prompt text kept in `detail.text` (chars).
pub const DETAIL_MAX_CHARS: usize = 600;

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_state (
             agent TEXT PRIMARY KEY,
             state TEXT NOT NULL,
             since INTEGER NOT NULL,
             detail TEXT NOT NULL DEFAULT '{}'
         );
         CREATE TABLE IF NOT EXISTS agent_tool (
             agent TEXT PRIMARY KEY,
             tool TEXT NOT NULL,
             target TEXT,
             at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS agent_call (
             agent TEXT NOT NULL,
             call TEXT NOT NULL,
             tool TEXT,
             target TEXT,
             at INTEGER NOT NULL,
             prompt INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY (agent, call)
         );",
    )?;
    let cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('agent_state')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !cols.iter().any(|c| c == "last_tool") {
        conn.execute_batch(
            "ALTER TABLE agent_state ADD COLUMN last_tool TEXT;
             ALTER TABLE agent_state ADD COLUMN tool_pushed_ms INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !cols.iter().any(|c| c == "live_model") {
        conn.execute_batch(
            "ALTER TABLE agent_state ADD COLUMN live_model TEXT;
             ALTER TABLE agent_state ADD COLUMN permission_mode TEXT;",
        )?;
    }
    Ok(())
}

/// What an agent runs with now, as its hooks last reported it: the live
/// model (after a `/model`) and the harness's permission mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRuntime {
    /// The model it runs now (Claude: the newest assistant turn's model
    /// id); `None` before any report.
    pub live_model: Option<String>,
    /// The harness's permission mode (Claude Code: `default`,
    /// `acceptEdits`, `plan`, `bypassPermissions` …); `None` when the
    /// harness does not report one.
    pub permission_mode: Option<String>,
}

fn tx_runtime(tx: &Transaction, agent: &str) -> Result<AgentRuntime> {
    Ok(tx
        .query_row(
            "SELECT live_model, permission_mode FROM agent_state WHERE agent = ?1",
            [agent],
            |r| {
                Ok(AgentRuntime {
                    live_model: r.get(0)?,
                    permission_mode: r.get(1)?,
                })
            },
        )
        .optional()
        .ctx("agent runtime")?
        .unwrap_or_default())
}

/// The model fields every `agent.state` event carries: `model` (the live
/// one, else the launch one), `launch_model`, `permission_mode`.
fn tx_model_fields(tx: &Transaction, agent: &str) -> Result<serde_json::Value> {
    let rt = tx_runtime(tx, agent)?;
    let launch = crate::agents::tx_agent_model(tx, agent)?.and_then(|m| m.model);
    Ok(json!({
        "model": rt.live_model.clone().or_else(|| launch.clone()),
        "launch_model": launch,
        "permission_mode": rt.permission_mode,
    }))
}

/// `data` with the [`tx_model_fields`] merged in.
fn with_model_fields(
    tx: &Transaction,
    agent: &str,
    mut data: serde_json::Value,
) -> Result<serde_json::Value> {
    if let (Some(d), serde_json::Value::Object(m)) =
        (data.as_object_mut(), tx_model_fields(tx, agent)?)
    {
        d.extend(m);
    }
    Ok(data)
}

/// Least time between two `agent.state` events a tool call alone emits for
/// one agent (ms). The row always has the latest `last_tool`; the next
/// event carries it.
pub const TOOL_PUSH_MS: i64 = 1000;

/// An agent's activity line: its latest tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastTool {
    /// The harness's tool name (`Edit`, `Bash`, `apply_patch`, `edit` …).
    pub name: String,
    /// The tool's main argument (a path, the command's first line …),
    /// redacted and capped as the transcript reader makes it.
    pub input_summary: String,
    /// Unix seconds of the hook that reported it.
    pub at: i64,
    /// Lines added / removed by an edit-like tool; null for other tools.
    pub added: Option<u64>,
    pub removed: Option<u64>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn tx_last_tool(tx: &Transaction, agent: &str) -> Result<Option<LastTool>> {
    let raw: Option<Option<String>> = tx
        .query_row(
            "SELECT last_tool FROM agent_state WHERE agent = ?1",
            [agent],
            |r| r.get(0),
        )
        .optional()
        .ctx("agent last tool")?;
    Ok(raw.flatten().and_then(|s| serde_json::from_str(&s).ok()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Working,
    NeedsInput,
    Idle,
    Blocked,
    Failed,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentState::Working => "working",
            AgentState::NeedsInput => "needs_input",
            AgentState::Idle => "idle",
            AgentState::Blocked => "blocked",
            AgentState::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<AgentState> {
        Some(match s {
            "working" => AgentState::Working,
            "needs_input" => AgentState::NeedsInput,
            "idle" => AgentState::Idle,
            "blocked" => AgentState::Blocked,
            "failed" => AgentState::Failed,
            _ => return None,
        })
    }
}

/// What the state is about: the question (needs_input), the block reason
/// (blocked) or the failure (failed). Redacted with jg-hook's secrets filter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Deprecated: the keys of `options`, kept for older clients.
    #[serde(default)]
    pub answer_keys: Vec<String>,
    /// While needs_input: `permission`, `question` or `trust_folder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The tool a permission prompt is about (`Bash`, `Edit` …), from the
    /// agent's pending PreToolUse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// What the tool acts on: the command's first line or the file path
    /// (redacted, capped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The answers the prompt offers: the key to press and the row's text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<PromptOption>,
    /// `pane` (read from the agent's pane) or `fallback` (the harness's
    /// usual keys: the pane could not be read yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options_source: Option<String>,
    /// A startup dialog found on the pane (`trust`, `bypass`, `mcp`):
    /// the board sets and clears these, not the hooks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<String>,
    /// While needs_input with a permission prompt: how many tool calls wait
    /// on a permission answer (parallel tool calls stack their prompts;
    /// the harness shows them one at a time). `None` when the hooks name
    /// no tool call ids (see [`SqliteLedger::record_agent_signal`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<u32>,
}

impl StateDetail {
    pub fn text(text: impl AsRef<str>) -> StateDetail {
        StateDetail {
            text: Some(clean(text.as_ref())),
            ..StateDetail::default()
        }
    }

    /// A needs_input question of `kind` with its options.
    pub fn question(
        kind: &str,
        text: impl AsRef<str>,
        options: Vec<PromptOption>,
        source: Option<&str>,
    ) -> StateDetail {
        StateDetail {
            text: Some(clean(text.as_ref())),
            answer_keys: keys_of(&options),
            kind: Some(kind.to_string()),
            options_source: (!options.is_empty())
                .then(|| source.unwrap_or(OPTIONS_FALLBACK).to_string()),
            options,
            ..StateDetail::default()
        }
    }

    /// Replace the options (and the derived keys) with ones read from the pane.
    pub fn with_pane_options(mut self, options: Vec<PromptOption>) -> StateDetail {
        self.answer_keys = keys_of(&options);
        self.options = options;
        self.options_source = Some(jg_hook::harness::state::OPTIONS_PANE.to_string());
        self
    }
}

/// How recent the agent's last PreToolUse must be to name the tool a
/// permission prompt is about (seconds). Calls in flight longer are
/// forgotten.
pub const PENDING_TOOL_SECS: i64 = 600;

/// A tool call in flight keeps its agent `working` while its harness
/// reported any hook activity in the last this many seconds (30 min):
/// a long build or test run is still running. Quieter than that, the call
/// is forgotten and the board's pane check decides (a crashed or hung
/// harness must not stay `working` forever).
pub const IN_FLIGHT_MAX_SECS: i64 = 1800;

/// The `detail.text` of an agent the board moved to `idle` after
/// [`IN_FLIGHT_MAX_SECS`] with no hook activity and no busy pane
/// ([`SqliteLedger::set_quiet_idle`]).
pub const QUIET: &str = "no hook activity";

/// A permission prompt covers the calls in flight that started at most
/// this long before it (seconds): the harness asks right after the
/// PreToolUse. Older calls in flight are running, not asking.
pub const PROMPT_CALL_SECS: i64 = 10;

/// The `call` of an anonymous call in flight is this prefix and a number.
const ANON_PREFIX: &str = "#anon-";

/// A tool call in flight (PreToolUse without its PostToolUse yet).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    call: String,
    tool: Option<String>,
    target: Option<String>,
}

/// `agent`'s calls a permission prompt waits on, oldest first.
fn tx_prompted(tx: &Transaction, agent: &str) -> Result<Vec<Call>> {
    let mut st = tx
        .prepare(
            "SELECT call, tool, target FROM agent_call WHERE agent = ?1 AND prompt = 1 \
             ORDER BY at, rowid",
        )
        .ctx("prompted calls")?;
    let rows = st
        .query_map([agent], |r| {
            Ok(Call {
                call: r.get(0)?,
                tool: r.get(1)?,
                target: r.get(2)?,
            })
        })
        .ctx("prompted calls")?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.ctx("prompted calls")?);
    }
    Ok(out)
}

fn tx_forget_calls(tx: &Transaction, agent: &str) -> Result<()> {
    tx.execute("DELETE FROM agent_call WHERE agent = ?1", [agent])
        .ctx("forget calls")?;
    Ok(())
}

/// Whether `cur` is a permission prompt the hooks reported (not a
/// startup dialog or a free-form question).
fn asks_permission(cur: Option<&AgentStateRow>) -> bool {
    cur.is_some_and(|c| {
        c.state == AgentState::NeedsInput
            && c.detail.kind.as_deref() == Some("permission")
            && c.detail.dialog.is_none()
    })
}

/// `d` about the calls a prompt waits on: how many, and the tool and target
/// of the one it asks about: the oldest whose tool is `named` (the tool
/// the notification names), else the oldest when none is named.
fn about_calls(mut d: StateDetail, prompted: &[Call], named: Option<&str>) -> StateDetail {
    if prompted.is_empty() {
        return d;
    }
    d.pending = Some(prompted.len() as u32);
    let pick = match named {
        Some(n) => prompted.iter().find(|c| c.tool.as_deref() == Some(n)),
        None => prompted.first(),
    };
    if let Some(c) = pick.filter(|c| c.tool.is_some()) {
        d.tool = c.tool.clone();
        d.target = c.target.clone();
    }
    d
}

/// One agent's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStateRow {
    /// Agent id.
    pub agent: String,
    pub state: AgentState,
    /// Unix seconds the agent entered `state`.
    pub since: i64,
    pub detail: StateDetail,
}

/// Redacted, trimmed and capped prompt text.
fn clean(text: &str) -> String {
    let r = jg_hook::security::redact(text.trim());
    let mut s: String = r.chars().take(DETAIL_MAX_CHARS).collect();
    if r.chars().count() > DETAIL_MAX_CHARS {
        s.push('…');
    }
    s
}

/// The state `sig` moves an agent to from `cur`; `None` keeps `cur`.
/// `blocked`: the agent's latest task is blocked (its note, if any).
pub fn next_state(
    cur: Option<AgentState>,
    sig: &Signal,
    blocked: Option<Option<String>>,
) -> Option<(AgentState, StateDetail)> {
    match sig {
        // A prompt or tool call answers any pending question (a tool call
        // with an id is refined by the ledger: parallel calls' prompts).
        Signal::Working | Signal::Tool { .. } => {
            Some((AgentState::Working, StateDetail::default()))
        }
        Signal::Started => Some((AgentState::Idle, StateDetail::default())),
        Signal::Stopped { message } => Some(match (blocked, message) {
            (Some(note), _) => (
                AgentState::Blocked,
                note.map(StateDetail::text).unwrap_or_default(),
            ),
            (None, Some(m)) if asks(m) => (
                AgentState::NeedsInput,
                StateDetail {
                    kind: Some("question".into()),
                    ..StateDetail::text(m)
                },
            ),
            (None, _) => (AgentState::Idle, StateDetail::default()),
        }),
        Signal::Prompt {
            kind,
            text,
            tool,
            options,
        } => {
            // Claude's "waiting for your input" also fires after a turn that
            // ended normally: only a turn that never reached Stop (the user
            // interrupted it) is a question. Otherwise keep idle/blocked.
            if *kind == PromptKind::Idle && cur != Some(AgentState::Working) {
                return None;
            }
            let k = match kind {
                PromptKind::Permission => "permission",
                PromptKind::Idle | PromptKind::Elicitation => "question",
            };
            let mut d = StateDetail::question(k, text, options.clone(), None);
            d.tool = tool.clone();
            Some((AgentState::NeedsInput, d))
        }
    }
}

/// The turn ended on a question to the human: the last non-empty line of
/// the assistant's message ends with `?`.
fn asks(message: &str) -> bool {
    message
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .is_some_and(|l| l.trim_end_matches(['*', '_', '`', ')']).ends_with('?'))
}

fn tx_row(tx: &Transaction, agent: &str) -> Result<Option<AgentStateRow>> {
    tx.query_row(
        "SELECT agent, state, since, detail FROM agent_state WHERE agent = ?1",
        [agent],
        row,
    )
    .optional()
    .ctx("agent state")
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<AgentStateRow> {
    let state: String = r.get(1)?;
    let detail: String = r.get(3)?;
    Ok(AgentStateRow {
        agent: r.get(0)?,
        state: AgentState::parse(&state).unwrap_or(AgentState::Idle),
        since: r.get(2)?,
        detail: serde_json::from_str(&detail).unwrap_or_default(),
    })
}

/// `Some(note)` when `agent`'s most recently updated task is blocked.
fn tx_blocked(tx: &Transaction, agent: &str) -> Result<Option<Option<String>>> {
    let r: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT status, note FROM tasks WHERE assignee = ?1 \
             ORDER BY updated_at DESC, rowid DESC LIMIT 1",
            [agent],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ctx("agent task")?;
    Ok(r.and_then(|(s, n)| (s == TaskStatus::Blocked.as_str()).then_some(n)))
}

/// Write `state` for `agent` (an id) when it differs from `cur`; emits
/// `agent.state`. Returns the new row, `None` when nothing changed.
fn tx_put(
    tx: &Transaction,
    agent: &str,
    cur: Option<&AgentStateRow>,
    state: AgentState,
    detail: StateDetail,
) -> Result<Option<AgentStateRow>> {
    if cur.is_some_and(|c| c.state == state && c.detail == detail) {
        return Ok(None);
    }
    // `since` is when the state began: a new question in the same state
    // (needs_input → needs_input) keeps it.
    let since = match cur {
        Some(c) if c.state == state => c.since,
        _ => now(),
    };
    tx.execute(
        "INSERT INTO agent_state (agent, state, since, detail) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(agent) DO UPDATE SET state = ?2, since = ?3, detail = ?4",
        params![agent, state.as_str(), since, crate::to_json(&detail)],
    )
    .ctx("set agent state")?;
    tx_emit(
        tx,
        EVENT,
        None,
        Some(agent),
        &with_model_fields(
            tx,
            agent,
            json!({
                "state": state.as_str(),
                "from": cur.map(|c| c.state.as_str()),
                "since": since,
                "detail": detail,
                "last_tool": tx_last_tool(tx, agent)?,
            }),
        )?,
    )?;
    Ok(Some(AgentStateRow {
        agent: agent.to_string(),
        state,
        since,
        detail,
    }))
}

impl SqliteLedger {
    /// Fold one hook signal into `who`'s state (id, name or alias).
    /// Unchanged: one read, no write. Unknown agent: nothing (`Ok(None)`).
    pub fn record_agent_signal(&self, who: &str, sig: &Signal) -> Result<Option<AgentStateRow>> {
        if let Signal::Tool {
            start,
            call,
            tool,
            target,
        } = sig
        {
            return self.record_tool_call(who, *start, call, tool.as_deref(), target.as_deref());
        }
        // A prompt, a stop or a (re)start ends every call in flight.
        let ends_calls = matches!(
            sig,
            Signal::Working | Signal::Started | Signal::Stopped { .. }
        );
        let permission = matches!(
            sig,
            Signal::Prompt {
                kind: PromptKind::Permission,
                ..
            }
        );
        let named = match sig {
            Signal::Prompt { tool, .. } => tool.as_deref(),
            _ => None,
        };
        let needs_task = matches!(sig, Signal::Stopped { .. });
        let probe = self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let cur = tx_row(tx, &a.id)?;
            let blocked = if needs_task {
                tx_blocked(tx, &a.id)?
            } else {
                None
            };
            let calls: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM agent_call WHERE agent = ?1",
                    [&a.id],
                    |r| r.get(0),
                )
                .ctx("agent calls")?;
            Ok(Some((a.id, cur, blocked, calls > 0)))
        })?;
        let Some((id, cur, blocked, has_calls)) = probe else {
            return Ok(None);
        };
        let Some((state, mut detail)) = next_state(cur.as_ref().map(|c| c.state), sig, blocked)
        else {
            return Ok(None);
        };
        if permission {
            self.fill_pending_tool(&id, &mut detail)?;
        }
        let unchanged = cur
            .as_ref()
            .is_some_and(|c| c.state == state && c.detail == detail);
        if unchanged && !(has_calls && (ends_calls || permission)) {
            return Ok(None);
        }
        self.write(|tx| {
            let cur = tx_row(tx, &id)?;
            if ends_calls {
                tx_forget_calls(tx, &id)?;
            }
            if permission {
                // The prompt waits on the calls that just started (parallel
                // calls stack their prompts), and on those it already did.
                // Anonymous calls are not tracked per prompt: any tool hook
                // answers it, as before call ids.
                tx.execute(
                    "UPDATE agent_call SET prompt = 1 WHERE agent = ?1 AND at >= ?2 \
                     AND call NOT LIKE ?3",
                    params![id, now() - PROMPT_CALL_SECS, format!("{ANON_PREFIX}%")],
                )
                .ctx("prompted calls")?;
                detail = about_calls(detail, &tx_prompted(tx, &id)?, named);
                // The same question again (a repeated notification): keep
                // the options the board already read from the pane.
                if let Some(c) = cur.as_ref().filter(|c| {
                    c.state == AgentState::NeedsInput
                        && c.detail.options_source.as_deref()
                            == Some(jg_hook::harness::state::OPTIONS_PANE)
                        && c.detail.tool == detail.tool
                        && c.detail.target == detail.target
                        && c.detail.text == detail.text
                }) {
                    detail = detail.with_pane_options(c.detail.options.clone());
                }
            }
            tx_put(tx, &id, cur.as_ref(), state, detail)
        })
    }

    /// A tool hook (`Signal::Tool`). An anonymous call ([`ANON_CALL`]: the
    /// harness sends no call id) is matched by count: its PreToolUse adds
    /// one call in flight, its PostToolUse ends the oldest anonymous one,
    /// and either answers any pending question, as before call ids. A
    /// named call, without a pending
    /// permission prompt it means `working`, as any tool hook. While one
    /// waits on tracked calls, it does not answer it unless it is one of
    /// them: another call's PreToolUse (a parallel call) adds one more
    /// pending prompt; a waited-on call's PostToolUse (its prompt was
    /// answered) removes it, and the last one ends the prompt. A call's
    /// own PreToolUse again answers the prompt outright.
    fn record_tool_call(
        &self,
        who: &str,
        start: bool,
        call: &str,
        tool: Option<&str>,
        target: Option<&str>,
    ) -> Result<Option<AgentStateRow>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let id = a.id;
            let cur = tx_row(tx, &id)?;
            let t = now();
            tx.execute(
                "DELETE FROM agent_call WHERE agent = ?1 AND at < ?2",
                params![id, t - IN_FLIGHT_MAX_SECS],
            )
            .ctx("expire calls")?;
            if call == ANON_CALL {
                if start {
                    let n: i64 = tx
                        .query_row(
                            "SELECT COALESCE(MAX(rowid), 0) + 1 FROM agent_call",
                            [],
                            |r| r.get(0),
                        )
                        .ctx("anonymous call")?;
                    tx.execute(
                        "INSERT INTO agent_call (agent, call, tool, target, at, prompt) \
                         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                        params![id, format!("{ANON_PREFIX}{n}"), tool, target, t],
                    )
                    .ctx("record call")?;
                } else {
                    tx.execute(
                        "DELETE FROM agent_call WHERE rowid = (SELECT rowid FROM agent_call \
                         WHERE agent = ?1 AND call LIKE ?2 ORDER BY at, rowid LIMIT 1)",
                        params![id, format!("{ANON_PREFIX}%")],
                    )
                    .ctx("end call")?;
                }
                tx.execute("UPDATE agent_call SET prompt = 0 WHERE agent = ?1", [&id])
                    .ctx("answered calls")?;
                return tx_put(
                    tx,
                    &id,
                    cur.as_ref(),
                    AgentState::Working,
                    StateDetail::default(),
                );
            }
            let prompted = if asks_permission(cur.as_ref()) {
                tx_prompted(tx, &id)?
            } else {
                Vec::new()
            };
            let waited = prompted.iter().any(|c| c.call == call);
            let working = |tx: &Transaction| {
                if !prompted.is_empty() {
                    tx.execute("UPDATE agent_call SET prompt = 0 WHERE agent = ?1", [&id])
                        .ctx("answered calls")?;
                }
                tx_put(
                    tx,
                    &id,
                    cur.as_ref(),
                    AgentState::Working,
                    StateDetail::default(),
                )
            };
            if start {
                let stack = !prompted.is_empty() && !waited;
                tx.execute(
                    "INSERT INTO agent_call (agent, call, tool, target, at, prompt) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                     ON CONFLICT(agent, call) DO UPDATE SET tool = ?3, target = ?4, at = ?5",
                    params![id, call, tool, target, t, stack as i64],
                )
                .ctx("record call")?;
                if !stack {
                    return working(tx);
                }
                let Some(c) = cur.as_ref() else {
                    return Ok(None);
                };
                let detail = about_calls(
                    c.detail.clone(),
                    &tx_prompted(tx, &id)?,
                    c.detail.tool.as_deref(),
                );
                return tx_put(tx, &id, cur.as_ref(), AgentState::NeedsInput, detail);
            }
            tx.execute(
                "DELETE FROM agent_call WHERE agent = ?1 AND call = ?2",
                params![id, call],
            )
            .ctx("end call")?;
            if prompted.is_empty() {
                return working(tx);
            }
            if !waited {
                // Another call finished: the prompt still waits.
                return Ok(None);
            }
            let rest = tx_prompted(tx, &id)?;
            if rest.is_empty() {
                return working(tx);
            }
            let Some(c) = cur.as_ref() else {
                return Ok(None);
            };
            let mut detail = c.detail.clone();
            detail.tool = None;
            detail.target = None;
            let detail = about_calls(detail, &rest, None);
            tx_put(tx, &id, cur.as_ref(), AgentState::NeedsInput, detail)
        })
    }

    /// Remember the tool call `who` is about to make (its PreToolUse), so
    /// a permission prompt that follows can name it. One upsert.
    pub fn record_pending_tool(&self, who: &str, tool: &str, target: Option<&str>) -> Result<()> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(());
            };
            tx.execute(
                "INSERT INTO agent_tool (agent, tool, target, at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(agent) DO UPDATE SET tool = ?2, target = ?3, at = ?4",
                params![a.id, tool, target, now()],
            )
            .ctx("record pending tool")?;
            Ok(())
        })
    }

    /// Record `who`'s latest tool call (PreToolUse / PostToolUse) as its
    /// `last_tool`, in one write. Emits `agent.state` (state unchanged,
    /// `from == state`) unless one was emitted for it in the last
    /// [`TOOL_PUSH_MS`]. No state row yet: starts one as `working`.
    /// Unknown agent: nothing (`Ok(None)`).
    pub fn record_last_tool(&self, who: &str, act: &ToolActivity) -> Result<Option<LastTool>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let lt = LastTool {
                name: act.name.clone(),
                input_summary: act.input_summary.clone(),
                at: now(),
                added: act.added,
                removed: act.removed,
            };
            let cur = tx_row(tx, &a.id)?;
            let pushed: i64 = tx
                .query_row(
                    "SELECT tool_pushed_ms FROM agent_state WHERE agent = ?1",
                    [&a.id],
                    |r| r.get(0),
                )
                .optional()
                .ctx("agent tool push")?
                .unwrap_or(0);
            let ms = now_ms();
            let push = ms - pushed >= TOOL_PUSH_MS || ms < pushed;
            let (state, since, detail) = match &cur {
                Some(c) => (c.state, c.since, c.detail.clone()),
                None => (AgentState::Working, lt.at, StateDetail::default()),
            };
            tx.execute(
                "INSERT INTO agent_state (agent, state, since, detail, last_tool, tool_pushed_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(agent) DO UPDATE SET last_tool = ?5, tool_pushed_ms = ?6",
                params![
                    a.id,
                    state.as_str(),
                    since,
                    crate::to_json(&detail),
                    crate::to_json(&lt),
                    if push { ms } else { pushed }
                ],
            )
            .ctx("record last tool")?;
            if push {
                tx_emit(
                    tx,
                    EVENT,
                    None,
                    Some(&a.id),
                    &with_model_fields(
                        tx,
                        &a.id,
                        json!({
                            "state": state.as_str(),
                            "from": cur.as_ref().map(|c| c.state.as_str()),
                            "since": since,
                            "detail": detail,
                            "last_tool": lt,
                        }),
                    )?,
                )?;
            }
            Ok(Some(lt))
        })
    }

    /// Record what `who` runs with now (its hook's report): `live_model`
    /// when known (`None` keeps the stored one) and `permission_mode`
    /// when the harness sends one (`None` keeps the stored one). A change
    /// writes the row and emits `agent.state` (state unchanged, `from ==
    /// state`) carrying the new `model`, `launch_model` and
    /// `permission_mode`; unchanged costs one read. No state row yet:
    /// starts one as `idle`. Unknown agent: nothing (`Ok(false)`).
    /// Returns whether it changed.
    pub fn record_agent_runtime(
        &self,
        who: &str,
        live_model: Option<&str>,
        permission_mode: Option<&str>,
    ) -> Result<bool> {
        if live_model.is_none() && permission_mode.is_none() {
            return Ok(false);
        }
        let differs = |rt: &AgentRuntime| {
            live_model.is_some_and(|m| rt.live_model.as_deref() != Some(m))
                || permission_mode.is_some_and(|p| rt.permission_mode.as_deref() != Some(p))
        };
        let probe = self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let rt = tx_runtime(tx, &a.id)?;
            Ok(Some(differs(&rt)))
        })?;
        if probe != Some(true) {
            return Ok(false);
        }
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(false);
            };
            let rt = tx_runtime(tx, &a.id)?;
            if !differs(&rt) {
                return Ok(false);
            }
            let cur = tx_row(tx, &a.id)?;
            let (state, since, detail) = match &cur {
                Some(c) => (c.state, c.since, c.detail.clone()),
                None => (AgentState::Idle, now(), StateDetail::default()),
            };
            let model = live_model.map(str::to_string).or(rt.live_model);
            let mode = permission_mode.map(str::to_string).or(rt.permission_mode);
            tx.execute(
                "INSERT INTO agent_state (agent, state, since, detail, live_model, permission_mode) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(agent) DO UPDATE SET live_model = ?5, permission_mode = ?6",
                params![
                    a.id,
                    state.as_str(),
                    since,
                    crate::to_json(&detail),
                    model,
                    mode
                ],
            )
            .ctx("record agent runtime")?;
            let data = json!({
                "state": state.as_str(),
                "from": cur.as_ref().map(|c| c.state.as_str()),
                "since": since,
                "detail": detail,
                "last_tool": tx_last_tool(tx, &a.id)?,
            });
            tx_emit(
                tx,
                EVENT,
                None,
                Some(&a.id),
                &with_model_fields(tx, &a.id, data)?,
            )?;
            Ok(true)
        })
    }

    /// A (re)launch of `who`: its permission mode is what this launch
    /// asked for (`Some`, when the harness's launch args fix it) or unknown
    /// (`None`) until its first hook reports it, never the previous
    /// session's. A change writes the row and emits `agent.state`, like
    /// [`Self::record_agent_runtime`]. Returns whether it changed.
    pub fn reset_agent_permission_mode(&self, who: &str, mode: Option<&str>) -> Result<bool> {
        if mode.is_some() {
            return self.record_agent_runtime(who, None, mode);
        }
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(false);
            };
            if tx_runtime(tx, &a.id)?.permission_mode.is_none() {
                return Ok(false);
            }
            tx.execute(
                "UPDATE agent_state SET permission_mode = NULL WHERE agent = ?1",
                params![a.id],
            )
            .ctx("reset permission mode")?;
            let Some(cur) = tx_row(tx, &a.id)? else {
                return Ok(true);
            };
            let data = json!({
                "state": cur.state.as_str(),
                "from": cur.state.as_str(),
                "since": cur.since,
                "detail": cur.detail,
                "last_tool": tx_last_tool(tx, &a.id)?,
            });
            tx_emit(
                tx,
                EVENT,
                None,
                Some(&a.id),
                &with_model_fields(tx, &a.id, data)?,
            )?;
            Ok(true)
        })
    }

    /// `who`'s [`AgentRuntime`] (default when nothing was reported).
    pub fn agent_runtime(&self, who: &str) -> Result<AgentRuntime> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(AgentRuntime::default());
            };
            tx_runtime(tx, &a.id)
        })
    }

    /// Every agent's [`AgentRuntime`], by agent id (agents with a state row).
    pub fn agent_runtimes(&self) -> Result<std::collections::HashMap<String, AgentRuntime>> {
        self.read(|tx| {
            let mut st = tx
                .prepare("SELECT agent, live_model, permission_mode FROM agent_state")
                .ctx("agent runtimes")?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        AgentRuntime {
                            live_model: r.get(1)?,
                            permission_mode: r.get(2)?,
                        },
                    ))
                })
                .ctx("agent runtimes")?;
            let mut out = std::collections::HashMap::new();
            for r in rows {
                let (id, rt) = r.ctx("agent runtimes")?;
                out.insert(id, rt);
            }
            Ok(out)
        })
    }

    /// `who`'s `last_tool`, if any hook reported one.
    pub fn last_tool(&self, who: &str) -> Result<Option<LastTool>> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            tx_last_tool(tx, &a.id)
        })
    }

    /// Every agent's `last_tool`, by agent id (agents without one left out).
    pub fn last_tools(&self) -> Result<std::collections::HashMap<String, LastTool>> {
        self.read(|tx| {
            let mut st = tx
                .prepare("SELECT agent, last_tool FROM agent_state WHERE last_tool IS NOT NULL")
                .ctx("last tools")?;
            let rows = st
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .ctx("last tools")?;
            let mut out = std::collections::HashMap::new();
            for r in rows {
                let (a, s) = r.ctx("last tools")?;
                if let Ok(lt) = serde_json::from_str(&s) {
                    out.insert(a, lt);
                }
            }
            Ok(out)
        })
    }

    /// `who`'s last PreToolUse `(tool, target)`, when at most
    /// [`PENDING_TOOL_SECS`] old.
    pub fn pending_tool(&self, who: &str) -> Result<Option<(String, Option<String>)>> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            tx.query_row(
                "SELECT tool, target FROM agent_tool WHERE agent = ?1 AND at >= ?2",
                params![a.id, now() - PENDING_TOOL_SECS],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ctx("pending tool")
        })
    }

    /// Fill a permission prompt's tool/target from the agent's pending
    /// tool call. A tool named by the notification that differs from the
    /// pending one wins, without a target.
    fn fill_pending_tool(&self, id: &str, d: &mut StateDetail) -> Result<()> {
        let Some((tool, target)) = self.pending_tool(id)? else {
            return Ok(());
        };
        if d.tool.as_deref().is_none_or(|t| t == tool) {
            d.tool = Some(tool);
            d.target = target;
        }
        Ok(())
    }

    /// The board read `who`'s pane while it is needs_input: replace the
    /// question's options with the ones on screen. Nothing unless the agent
    /// is needs_input with a permission prompt or question (not a startup
    /// dialog) and the options differ.
    pub fn set_pane_options(
        &self,
        who: &str,
        options: Vec<PromptOption>,
    ) -> Result<Option<AgentStateRow>> {
        if options.is_empty() {
            return Ok(None);
        }
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let Some(cur) = tx_row(tx, &a.id)? else {
                return Ok(None);
            };
            if cur.state != AgentState::NeedsInput
                || cur.detail.dialog.is_some()
                || cur.detail.options == options
            {
                return Ok(None);
            }
            let detail = cur.detail.clone().with_pane_options(options);
            tx_put(tx, &a.id, Some(&cur), AgentState::NeedsInput, detail)
        })
    }

    /// The board found a startup dialog on `who`'s pane (`Some`), or no
    /// longer finds the one it reported (`None`: back to idle). A dialog
    /// does not replace a state the hooks reported after it (working, a
    /// permission prompt …) unless that state is older than `fresh_secs`.
    pub fn set_screen_dialog(
        &self,
        who: &str,
        found: Option<StateDetail>,
        fresh_secs: i64,
    ) -> Result<Option<AgentStateRow>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let cur = tx_row(tx, &a.id)?;
            let shown = cur
                .as_ref()
                .is_some_and(|c| c.state == AgentState::NeedsInput && c.detail.dialog.is_some());
            match found {
                Some(d) => {
                    let recent = cur.as_ref().is_some_and(|c| {
                        !shown && c.state != AgentState::Idle && now() - c.since < fresh_secs
                    });
                    // A tool call in flight: the harness is past its
                    // startup dialogs (the text is the tool's output).
                    let running = cur.as_ref().is_some_and(|c| c.state == AgentState::Working)
                        && tx_in_flight(tx, &a.id, now())?;
                    if recent || running {
                        return Ok(None);
                    }
                    tx_put(tx, &a.id, cur.as_ref(), AgentState::NeedsInput, d)
                }
                None if shown => tx_put(
                    tx,
                    &a.id,
                    cur.as_ref(),
                    AgentState::Idle,
                    StateDetail::default(),
                ),
                None => Ok(None),
            }
        })
    }

    /// Unix seconds of `who`'s latest hook activity the ledger saw: the
    /// start of its state, its latest tool call (`last_tool`, the calls in
    /// flight, the pending PreToolUse). `None` for an unknown agent or
    /// one no hook reported.
    pub fn agent_hook_at(&self, who: &str) -> Result<Option<i64>> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            tx_hook_at(tx, &a.id)
        })
    }

    /// The board found the harness's interrupt marker (Claude Code's
    /// `[Request interrupted by user]`, Codex's `turn_aborted`, Pi's
    /// aborted assistant turn) as the newest entry of `who`'s transcript,
    /// written at unix second `at`. Claude Code fires no Stop hook on an
    /// interrupt, so this is what ends the turn: an agent that is
    /// `working`, or `needs_input` on a hook's prompt (not a startup
    /// dialog), goes `idle` with the text `interrupted`, and its calls in
    /// flight are forgotten. Nothing changes when any hook reported
    /// activity after `at` (a new prompt already answered the marker: no
    /// false idle), or the agent is in another state.
    pub fn set_interrupted(&self, who: &str, at: i64) -> Result<Option<AgentStateRow>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let Some(cur) = tx_row(tx, &a.id)? else {
                return Ok(None);
            };
            let open = match cur.state {
                AgentState::Working => true,
                AgentState::NeedsInput => cur.detail.dialog.is_none(),
                _ => false,
            };
            if !open || tx_hook_at(tx, &a.id)?.is_some_and(|h| h > at) {
                return Ok(None);
            }
            tx_forget_calls(tx, &a.id)?;
            tx_put(
                tx,
                &a.id,
                Some(&cur),
                AgentState::Idle,
                StateDetail::text(INTERRUPTED),
            )
        })
    }

    /// The board's stalled-agent fallback read `who`'s pane. `Some`: a
    /// permission prompt or question is on screen while the agent is
    /// `working` and no hook reported anything for `quiet_secs`: it is
    /// `needs_input` with that detail. `None`: no prompt is on screen while
    /// the agent waits on a permission prompt whose calls the hooks track
    /// (`pending`), reported at least `quiet_secs` ago: it was answered
    /// (or it ran without asking), back to `working`. Anything else: nothing.
    pub fn set_screen_prompt(
        &self,
        who: &str,
        found: Option<StateDetail>,
        quiet_secs: i64,
    ) -> Result<Option<AgentStateRow>> {
        let hook_at = self.agent_hook_at(who)?;
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let Some(cur) = tx_row(tx, &a.id)? else {
                return Ok(None);
            };
            let t = now();
            match found {
                Some(d) => {
                    let quiet = hook_at.is_none_or(|h| t - h >= quiet_secs);
                    if cur.state != AgentState::Working || !quiet {
                        return Ok(None);
                    }
                    tx_put(tx, &a.id, Some(&cur), AgentState::NeedsInput, d)
                }
                None => {
                    if !asks_permission(Some(&cur))
                        || cur.detail.pending.is_none()
                        || t - cur.since < quiet_secs
                    {
                        return Ok(None);
                    }
                    tx.execute("UPDATE agent_call SET prompt = 0 WHERE agent = ?1", [&a.id])
                        .ctx("answered calls")?;
                    tx_put(
                        tx,
                        &a.id,
                        Some(&cur),
                        AgentState::Working,
                        StateDetail::default(),
                    )
                }
            }
        })
    }

    /// Whether `who` has a tool call in flight that keeps it `working`: a
    /// PreToolUse without its PostToolUse, while the harness reported
    /// hook activity in the last [`IN_FLIGHT_MAX_SECS`].
    pub fn calls_in_flight(&self, who: &str) -> Result<bool> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(false);
            };
            tx_in_flight(tx, &a.id, now())
        })
    }

    /// The board's safety cap: `who` is `working` but its harness reported
    /// no hook activity since unix second `before` (the board passes
    /// [`IN_FLIGHT_MAX_SECS`] ago) and its pane neither looks busy nor
    /// shows a prompt. It goes `idle` with the text [`QUIET`] and its calls
    /// in flight are forgotten. Anything else: nothing.
    pub fn set_quiet_idle(&self, who: &str, before: i64) -> Result<Option<AgentStateRow>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            let Some(cur) = tx_row(tx, &a.id)? else {
                return Ok(None);
            };
            if cur.state != AgentState::Working
                || tx_hook_at(tx, &a.id)?.is_none_or(|h| h >= before)
            {
                return Ok(None);
            }
            tx_forget_calls(tx, &a.id)?;
            tx_put(
                tx,
                &a.id,
                Some(&cur),
                AgentState::Idle,
                StateDetail::text(QUIET),
            )
        })
    }

    /// Set `who`'s state directly (e.g. `blocked` from `task_block`).
    pub fn set_agent_state(
        &self,
        who: &str,
        state: AgentState,
        detail: StateDetail,
    ) -> Result<Option<AgentStateRow>> {
        self.write(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Err(Error::NotFound(format!("agent {who}")));
            };
            let cur = tx_row(tx, &a.id)?;
            tx_put(tx, &a.id, cur.as_ref(), state, detail)
        })
    }

    /// Record that `who`'s process exited non-zero or crashed.
    pub fn mark_agent_failed(&self, who: &str, why: &str) -> Result<Option<AgentStateRow>> {
        self.set_agent_state(who, AgentState::Failed, StateDetail::text(why))
    }

    /// `who`'s effective state (see [`SqliteLedger::agent_states`]).
    pub fn agent_state(&self, who: &str) -> Result<Option<AgentStateRow>> {
        self.read(|tx| {
            let Some(a) = tx_find_agent(tx, who)? else {
                return Ok(None);
            };
            tx_effective(tx, &a)
        })
    }

    /// Every registered agent's effective state, by agent id. The stored
    /// state, except: an agent whose process is gone (`status == "gone"`)
    /// while it still holds a task is `failed`. Agents no hook has reported
    /// yet are left out.
    pub fn agent_states(&self) -> Result<Vec<AgentStateRow>> {
        self.read(|tx| {
            let mut out = Vec::new();
            for a in crate::tx_agents(tx)? {
                if let Some(r) = tx_effective(tx, &a)? {
                    out.push(r);
                }
            }
            Ok(out)
        })
    }
}

/// The `detail.text` of an agent that went idle on an interrupt
/// ([`SqliteLedger::set_interrupted`]).
pub const INTERRUPTED: &str = "interrupted";

/// Unix seconds of `agent`'s latest hook activity (see
/// [`SqliteLedger::agent_hook_at`]).
fn tx_hook_at(tx: &Transaction, agent: &str) -> Result<Option<i64>> {
    let Some(row) = tx_row(tx, agent)? else {
        return Ok(None);
    };
    let calls: Option<i64> = tx
        .query_row(
            "SELECT MAX(at) FROM (SELECT at FROM agent_call WHERE agent = ?1 \
             UNION ALL SELECT at FROM agent_tool WHERE agent = ?1)",
            [agent],
            |r| r.get(0),
        )
        .ctx("agent hook time")?;
    let tool = tx_last_tool(tx, agent)?.map(|t| t.at);
    Ok([Some(row.since), calls, tool].into_iter().flatten().max())
}

/// Whether `agent` has a call in flight and hook activity in the last
/// [`IN_FLIGHT_MAX_SECS`] before `t`.
fn tx_in_flight(tx: &Transaction, agent: &str, t: i64) -> Result<bool> {
    let calls: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM agent_call WHERE agent = ?1",
            [agent],
            |r| r.get(0),
        )
        .ctx("agent calls")?;
    Ok(calls > 0 && tx_hook_at(tx, agent)?.is_some_and(|h| t - h < IN_FLIGHT_MAX_SECS))
}

fn tx_effective(tx: &Transaction, a: &AgentInfo) -> Result<Option<AgentStateRow>> {
    let stored = tx_row(tx, &a.id)?;
    if a.status == "gone"
        && stored
            .as_ref()
            .is_none_or(|r| r.state != AgentState::Failed)
    {
        if let Some(t) = crate::tx_current(tx, &a.id)? {
            return Ok(Some(AgentStateRow {
                agent: a.id.clone(),
                state: AgentState::Failed,
                since: a.last_seen,
                detail: StateDetail::text(format!(
                    "the agent's process is gone while it holds task {}",
                    t.id
                )),
            }));
        }
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(kind: PromptKind, keys: &[&str]) -> Signal {
        Signal::Prompt {
            kind,
            text: "Claude needs your permission to use Bash".into(),
            tool: None,
            options: keys.iter().map(|k| PromptOption::new(*k, *k)).collect(),
        }
    }

    #[test]
    fn agent_state_next_state_transitions() {
        use AgentState::*;
        let st = |cur, sig: &Signal, b| next_state(cur, sig, b).map(|(s, _)| s);
        assert_eq!(st(None, &Signal::Working, None), Some(Working));
        assert_eq!(st(Some(NeedsInput), &Signal::Working, None), Some(Working));
        assert_eq!(st(Some(Working), &Signal::Started, None), Some(Idle));
        let stop = Signal::Stopped { message: None };
        assert_eq!(st(Some(Working), &stop, None), Some(Idle));
        assert_eq!(
            st(Some(Working), &stop, Some(Some("needs creds".into()))),
            Some(Blocked)
        );
        let ask = Signal::Stopped {
            message: Some("Done the refactor.\n\nShall I also update the docs?".into()),
        };
        assert_eq!(st(Some(Working), &ask, None), Some(NeedsInput));
        let perm = prompt(PromptKind::Permission, &["1", "2", "3"]);
        assert_eq!(st(Some(Working), &perm, None), Some(NeedsInput));
        assert_eq!(st(Some(Idle), &perm, None), Some(NeedsInput));
        // idle_prompt: only an interrupted turn (still working) asks.
        let idle = prompt(PromptKind::Idle, &[]);
        assert_eq!(st(Some(Working), &idle, None), Some(NeedsInput));
        assert_eq!(st(Some(Idle), &idle, None), None);
        assert_eq!(st(Some(Blocked), &idle, None), None);
    }

    #[test]
    fn agent_state_detail_is_redacted_and_capped() {
        let secret = ["postgres:", "//u:", "hunter2pw", "@db/x"].concat();
        let (_, d) = next_state(
            None,
            &Signal::Prompt {
                kind: PromptKind::Elicitation,
                text: format!("connect to {secret}?"),
                tool: None,
                options: vec![],
            },
            None,
        )
        .unwrap();
        let t = d.text.unwrap();
        assert!(!t.contains("hunter2pw"), "{t}");
        let long = "x".repeat(DETAIL_MAX_CHARS * 2);
        assert_eq!(
            StateDetail::text(&long).text.unwrap().chars().count(),
            DETAIL_MAX_CHARS + 1
        );
    }

    fn ledger(agent: &str) -> (tempfile::TempDir, SqliteLedger) {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(AgentInfo {
            id: agent.into(),
            name: agent.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
        (d, l)
    }

    fn tool_events(l: &SqliteLedger) -> Vec<serde_json::Value> {
        l.events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EVENT)
            .map(|e| e.data)
            .collect()
    }

    fn edit_payload(path: &str) -> serde_json::Value {
        json!({"tool_name": "Edit", "tool_input": {"file_path": path,
               "old_string": "a", "new_string": "b\nc"}})
    }

    fn pre(call: &str, cmd: &str) -> Signal {
        jg_hook::harness::state::from_event(
            HookEvent::PreTool,
            &json!({"tool_name": "Bash", "tool_use_id": call, "tool_input": {"command": cmd}}),
        )
    }

    fn post(call: &str) -> Signal {
        jg_hook::harness::state::from_event(
            HookEvent::PostTool,
            &json!({"tool_name": "Bash", "tool_use_id": call}),
        )
    }

    fn notification() -> Signal {
        jg_hook::harness::state::from_notification(
            "claude",
            &json!({"message": "Claude needs your permission to use Bash",
                    "notification_type": "permission_prompt"}),
        )
        .unwrap()
    }

    fn cur(l: &SqliteLedger) -> AgentStateRow {
        l.agent_state("w1").unwrap().unwrap()
    }

    #[test]
    fn agent_parallel_calls_stack_their_permission_prompts() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        // Two parallel tool calls, then the permission notification.
        l.record_agent_signal("w1", &pre("toolu_a", "cargo clean"))
            .unwrap();
        l.record_agent_signal("w1", &pre("toolu_b", "rm -rf dist"))
            .unwrap();
        l.record_agent_signal("w1", &notification()).unwrap();
        let s = cur(&l);
        assert_eq!(s.state, AgentState::NeedsInput);
        assert_eq!(s.detail.pending, Some(2));
        assert_eq!(s.detail.tool.as_deref(), Some("Bash"));
        assert_eq!(
            s.detail.target.as_deref(),
            Some("cargo clean"),
            "oldest call"
        );
        // A third parallel call's PreToolUse after the notification (the
        // bug: it used to clear needs_input) stacks one more.
        l.record_agent_signal("w1", &pre("toolu_c", "git push"))
            .unwrap();
        let s = cur(&l);
        assert_eq!(s.state, AgentState::NeedsInput);
        assert_eq!(s.detail.pending, Some(3));
        // The first prompt answered: its call runs and ends.
        l.record_agent_signal("w1", &post("toolu_a")).unwrap();
        let s = cur(&l);
        assert_eq!(s.state, AgentState::NeedsInput);
        assert_eq!(s.detail.pending, Some(2));
        assert_eq!(s.detail.target.as_deref(), Some("rm -rf dist"));
        // A PostToolUse of a call nobody asked about changes nothing.
        let before = cur(&l);
        l.record_agent_signal("w1", &post("toolu_zz")).unwrap();
        assert_eq!(cur(&l), before);
        l.record_agent_signal("w1", &post("toolu_b")).unwrap();
        assert_eq!(cur(&l).detail.pending, Some(1));
        l.record_agent_signal("w1", &post("toolu_c")).unwrap();
        let s = cur(&l);
        assert_eq!(s.state, AgentState::Working);
        assert_eq!(s.detail, StateDetail::default());
        // The next calls run without a prompt: plain working.
        l.record_agent_signal("w1", &pre("toolu_d", "ls")).unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
    }

    #[test]
    fn agent_prompt_answered_by_its_own_call_or_a_new_turn() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &pre("toolu_a", "cargo clean"))
            .unwrap();
        l.record_agent_signal("w1", &notification()).unwrap();
        assert_eq!(cur(&l).detail.pending, Some(1));
        // The answered call's own PreToolUse again answers it.
        l.record_agent_signal("w1", &pre("toolu_a", "cargo clean"))
            .unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
        // A prompt, then the user types instead (denied): a new turn ends
        // every call, so a later call is plain working.
        l.record_agent_signal("w1", &pre("toolu_b", "rm x"))
            .unwrap();
        l.record_agent_signal("w1", &notification()).unwrap();
        assert_eq!(cur(&l).state, AgentState::NeedsInput);
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
        l.record_agent_signal("w1", &pre("toolu_c", "ls")).unwrap();
        l.record_agent_signal("w1", &post("toolu_b")).unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
        // A prompt submitted while a tracked prompt waits answers it.
        l.record_agent_signal("w1", &notification()).unwrap();
        let s = cur(&l);
        assert_eq!(s.state, AgentState::NeedsInput);
        assert_eq!(s.detail.pending, Some(1), "toolu_c is still in flight");
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
    }

    #[test]
    fn agent_screen_prompt_for_a_stalled_agent_and_its_resume() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &pre("toolu_a", "cargo clean"))
            .unwrap();
        let d = StateDetail::question(
            "permission",
            "Do you want to proceed?",
            vec![PromptOption::new("1", "Yes"), PromptOption::new("2", "No")],
            Some(jg_hook::harness::state::OPTIONS_PANE),
        );
        // Hooks reported just now: the screen does not override them.
        assert!(l
            .set_screen_prompt("w1", Some(d.clone()), 20)
            .unwrap()
            .is_none());
        // Quiet long enough (quiet_secs 0 here): needs_input from the pane.
        let r = l
            .set_screen_prompt("w1", Some(d.clone()), 0)
            .unwrap()
            .unwrap();
        assert_eq!(r.state, AgentState::NeedsInput);
        assert_eq!(r.detail.options_source.as_deref(), Some("pane"));
        assert!(l.agent_hook_at("w1").unwrap().is_some());
        // Only a tracked prompt (pending) resumes when it leaves the screen.
        assert!(l.set_screen_prompt("w1", None, 0).unwrap().is_none());
        l.record_agent_signal("w1", &notification()).unwrap();
        assert_eq!(cur(&l).detail.pending, Some(1));
        assert!(l.set_screen_prompt("w1", None, 3600).unwrap().is_none());
        let r = l.set_screen_prompt("w1", None, 0).unwrap().unwrap();
        assert_eq!(r.state, AgentState::Working);
    }

    #[test]
    fn agent_interrupt_marker_ends_the_turn_but_never_a_newer_one() {
        let (_d, l) = ledger("w1");
        // Idle (or unknown) agents are left alone.
        assert!(l.set_interrupted("w1", now()).unwrap().is_none());
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        l.record_agent_signal("w1", &pre("toolu_a", "cargo build"))
            .unwrap();
        // A marker older than the latest hook activity: a new prompt came
        // after it, the agent still works.
        assert!(l.set_interrupted("w1", now() - 5).unwrap().is_none());
        assert_eq!(cur(&l).state, AgentState::Working);
        // The marker at or after the latest hook: idle, reason interrupted.
        let r = l.set_interrupted("w1", now()).unwrap().unwrap();
        assert_eq!(r.state, AgentState::Idle);
        assert_eq!(r.detail.text.as_deref(), Some(INTERRUPTED));
        let ev = tool_events(&l).pop().unwrap();
        assert_eq!(ev["state"], "idle");
        assert_eq!(ev["from"], "working");
        assert_eq!(ev["detail"]["text"], INTERRUPTED);
        // Seen again: nothing new. Claude's later idle_prompt keeps idle.
        assert!(l.set_interrupted("w1", now()).unwrap().is_none());
        l.record_agent_signal("w1", &prompt(PromptKind::Idle, &[]))
            .unwrap();
        assert_eq!(cur(&l).state, AgentState::Idle);
        // A permission prompt dismissed with esc ends the same way.
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        l.record_agent_signal("w1", &notification()).unwrap();
        assert_eq!(cur(&l).state, AgentState::NeedsInput);
        let r = l.set_interrupted("w1", now()).unwrap().unwrap();
        assert_eq!(r.state, AgentState::Idle);
        // A startup dialog is not a turn: kept.
        let mut d = StateDetail::question("trust_folder", "Trust?", vec![], None);
        d.dialog = Some("trust".into());
        l.set_agent_state("w1", AgentState::NeedsInput, d).unwrap();
        assert!(l.set_interrupted("w1", now()).unwrap().is_none());
    }

    /// Every hook time of `agent` moved `secs` into the past.
    fn age(l: &SqliteLedger, agent: &str, secs: i64) {
        l.write(|tx| {
            for sql in [
                "UPDATE agent_state SET since = since - ?2, last_tool = NULL WHERE agent = ?1",
                "UPDATE agent_call SET at = at - ?2 WHERE agent = ?1",
                "UPDATE agent_tool SET at = at - ?2 WHERE agent = ?1",
            ] {
                tx.execute(sql, params![agent, secs]).ctx("age")?;
            }
            Ok(())
        })
        .unwrap();
    }

    fn trust_dialog() -> StateDetail {
        let mut d = StateDetail::question("trust_folder", "Trust?", vec![], None);
        d.dialog = Some("trust".into());
        d
    }

    #[test]
    fn agent_long_tool_call_in_flight_stays_working() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        l.record_agent_signal("w1", &pre("toolu_a", "python3 -c 'sleep 40'"))
            .unwrap();
        // 40 s … 25 min later, no hook since the PreToolUse.
        age(&l, "w1", 25 * 60);
        assert!(l.calls_in_flight("w1").unwrap());
        // No screen guess moves it: not a dialog, not the quiet cap.
        assert!(l
            .set_screen_dialog("w1", Some(trust_dialog()), 20)
            .unwrap()
            .is_none());
        assert!(l
            .set_quiet_idle("w1", now() - IN_FLIGHT_MAX_SECS)
            .unwrap()
            .is_none());
        assert_eq!(cur(&l).state, AgentState::Working);
        // Its PostToolUse ends the call; still working until Stop.
        l.record_agent_signal("w1", &post("toolu_a")).unwrap();
        assert!(!l.calls_in_flight("w1").unwrap());
        assert_eq!(cur(&l).state, AgentState::Working);
        l.record_agent_signal("w1", &Signal::Stopped { message: None })
            .unwrap();
        assert_eq!(cur(&l).state, AgentState::Idle);
    }

    #[test]
    fn agent_interrupt_during_a_tool_call_goes_idle() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &pre("toolu_a", "sleep 40"))
            .unwrap();
        assert!(l.calls_in_flight("w1").unwrap());
        // esc: no PostToolUse, no Stop; the transcript marker ends it.
        let r = l.set_interrupted("w1", now()).unwrap().unwrap();
        assert_eq!(r.state, AgentState::Idle);
        assert!(!l.calls_in_flight("w1").unwrap());
    }

    #[test]
    fn agent_unmatched_pre_after_a_crash_times_out() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &pre("toolu_a", "cargo test"))
            .unwrap();
        // Hook activity within the cap: nothing.
        assert!(l
            .set_quiet_idle("w1", now() - IN_FLIGHT_MAX_SECS)
            .unwrap()
            .is_none());
        // The harness died mid-call: quiet past the cap.
        age(&l, "w1", IN_FLIGHT_MAX_SECS + 60);
        assert!(!l.calls_in_flight("w1").unwrap());
        let r = l
            .set_quiet_idle("w1", now() - IN_FLIGHT_MAX_SECS)
            .unwrap()
            .unwrap();
        assert_eq!(r.state, AgentState::Idle);
        assert_eq!(r.detail.text.as_deref(), Some(QUIET));
        // Not working any more: nothing again.
        assert!(l.set_quiet_idle("w1", now()).unwrap().is_none());
    }

    #[test]
    fn agent_anonymous_tool_calls_are_matched_by_count() {
        let (_d, l) = ledger("w1");
        let anon = |ev| jg_hook::harness::state::from_event(ev, &json!({"tool_name": "Bash"}));
        l.record_agent_signal("w1", &anon(HookEvent::PreTool))
            .unwrap();
        l.record_agent_signal("w1", &anon(HookEvent::PreTool))
            .unwrap();
        l.record_agent_signal("w1", &anon(HookEvent::PostTool))
            .unwrap();
        assert!(l.calls_in_flight("w1").unwrap());
        assert_eq!(cur(&l).state, AgentState::Working);
        l.record_agent_signal("w1", &anon(HookEvent::PostTool))
            .unwrap();
        assert!(!l.calls_in_flight("w1").unwrap());
        // An id-less tool hook still answers a question, as before.
        l.record_agent_signal("w1", &anon(HookEvent::PreTool))
            .unwrap();
        l.record_agent_signal("w1", &notification()).unwrap();
        assert_eq!(cur(&l).state, AgentState::NeedsInput);
        l.record_agent_signal("w1", &anon(HookEvent::PostTool))
            .unwrap();
        assert_eq!(cur(&l).state, AgentState::Working);
        // A new prompt ends the calls of the turn before.
        l.record_agent_signal("w1", &anon(HookEvent::PreTool))
            .unwrap();
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        assert!(!l.calls_in_flight("w1").unwrap());
    }

    #[test]
    fn agent_last_tool_recorded_pushed_and_throttled() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        let act = jg_hook::harness::state::tool_activity(&edit_payload("/r/a.rs")).unwrap();
        let lt = l.record_last_tool("w1", &act).unwrap().unwrap();
        assert_eq!(
            (
                lt.name.as_str(),
                lt.input_summary.as_str(),
                lt.added,
                lt.removed
            ),
            ("Edit", "/r/a.rs", Some(2), Some(1))
        );
        // The state row is untouched; the event carries last_tool.
        assert_eq!(
            l.agent_state("w1").unwrap().unwrap().state,
            AgentState::Working
        );
        let evs = tool_events(&l);
        assert_eq!(evs.len(), 2, "{evs:?}");
        assert_eq!(evs[1]["from"], "working");
        assert_eq!(evs[1]["state"], "working");
        assert_eq!(evs[1]["last_tool"]["input_summary"], "/r/a.rs");
        assert_eq!(evs[1]["last_tool"]["added"], 2);
        // A second call within TOOL_PUSH_MS: stored, not pushed.
        let bash = jg_hook::harness::state::tool_activity(
            &json!({"tool_name": "Bash", "tool_input": {"command": "cargo test"}}),
        )
        .unwrap();
        l.record_last_tool("w1", &bash).unwrap();
        assert_eq!(tool_events(&l).len(), 2);
        let now = l.last_tool("w1").unwrap().unwrap();
        assert_eq!((now.name.as_str(), now.added), ("Bash", None));
        assert_eq!(l.last_tools().unwrap()["w1"], now);
        // A state change carries the latest last_tool.
        l.record_agent_signal("w1", &Signal::Stopped { message: None })
            .unwrap();
        let evs = tool_events(&l);
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[2]["state"], "idle");
        assert_eq!(evs[2]["last_tool"]["name"], "Bash");
        assert!(evs[2]["last_tool"]["added"].is_null());
        // Past the throttle window: pushed again.
        std::thread::sleep(std::time::Duration::from_millis(TOOL_PUSH_MS as u64 + 50));
        l.record_last_tool("w1", &act).unwrap();
        let evs = tool_events(&l);
        assert_eq!(evs.len(), 4);
        assert_eq!(evs[3]["from"], "idle");
    }

    #[test]
    fn agent_last_tool_starts_a_row_and_ignores_unknown_agents() {
        let (_d, l) = ledger("w1");
        let act = jg_hook::harness::state::tool_activity(&edit_payload("x")).unwrap();
        assert_eq!(l.record_last_tool("nobody", &act).unwrap(), None);
        assert!(l.record_last_tool("w1", &act).unwrap().is_some());
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::Working);
        assert!(tool_events(&l)[0]["from"].is_null());
        // A later state write keeps last_tool.
        l.set_agent_state("w1", AgentState::Blocked, StateDetail::text("x"))
            .unwrap();
        assert_eq!(l.last_tool("w1").unwrap().unwrap().input_summary, "x");
    }

    #[test]
    fn agent_runtime_live_model_and_permission_mode_push_on_change() {
        let (_d, l) = ledger("w1");
        l.set_agent_model(
            "w1",
            &crate::AgentModel {
                model: Some("haiku".into()),
                ..Default::default()
            },
        )
        .unwrap();
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        let n = tool_events(&l).len();
        // Nothing reported: nothing written.
        assert!(!l.record_agent_runtime("w1", None, None).unwrap());
        assert_eq!(l.agent_runtime("w1").unwrap(), AgentRuntime::default());
        // The first report pushes an event with the model fields.
        assert!(l
            .record_agent_runtime("w1", Some("claude-haiku-5-5"), Some("default"))
            .unwrap());
        let evs = tool_events(&l);
        assert_eq!(evs.len(), n + 1);
        let e = &evs[n];
        assert_eq!(e["state"], "working");
        assert_eq!(e["from"], "working");
        assert_eq!(e["model"], "claude-haiku-5-5");
        assert_eq!(e["launch_model"], "haiku");
        assert_eq!(e["permission_mode"], "default");
        // Unchanged: no event.
        assert!(!l
            .record_agent_runtime("w1", Some("claude-haiku-5-5"), Some("default"))
            .unwrap());
        // `None` keeps the stored value.
        assert!(!l.record_agent_runtime("w1", None, Some("default")).unwrap());
        assert_eq!(tool_events(&l).len(), n + 1);
        // /model opus, then shift+tab to plan: each change pushes.
        assert!(l
            .record_agent_runtime("w1", Some("claude-opus-5-5"), None)
            .unwrap());
        assert!(l.record_agent_runtime("w1", None, Some("plan")).unwrap());
        let evs = tool_events(&l);
        assert_eq!(evs.len(), n + 3);
        assert_eq!(evs[n + 2]["model"], "claude-opus-5-5");
        assert_eq!(evs[n + 2]["permission_mode"], "plan");
        let rt = l.agent_runtimes().unwrap();
        assert_eq!(rt["w1"].live_model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(rt["w1"].permission_mode.as_deref(), Some("plan"));
        // A state change carries them too.
        l.record_agent_signal("w1", &Signal::Stopped { message: None })
            .unwrap();
        let last = tool_events(&l).pop().unwrap();
        assert_eq!(last["state"], "idle");
        assert_eq!(last["model"], "claude-opus-5-5");
        assert_eq!(last["permission_mode"], "plan");
        // Unknown agent: nothing.
        assert!(!l.record_agent_runtime("ghost", Some("x"), None).unwrap());
    }

    #[test]
    fn agent_permission_mode_is_reset_on_relaunch() {
        let (_d, l) = ledger("w1");
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        l.record_agent_runtime("w1", None, Some("bypassPermissions"))
            .unwrap();
        let n = tool_events(&l).len();
        // A relaunch with --ask: the launch's mode, pushed.
        assert!(l
            .reset_agent_permission_mode("w1", Some("default"))
            .unwrap());
        assert_eq!(
            l.agent_runtime("w1").unwrap().permission_mode.as_deref(),
            Some("default")
        );
        // Unknown for this harness: cleared, pushed, once.
        assert!(l.reset_agent_permission_mode("w1", None).unwrap());
        assert!(!l.reset_agent_permission_mode("w1", None).unwrap());
        assert_eq!(l.agent_runtime("w1").unwrap().permission_mode, None);
        let evs = tool_events(&l);
        assert_eq!(evs.len(), n + 2);
        assert!(evs[n + 1]["permission_mode"].is_null());
        assert!(!l.reset_agent_permission_mode("ghost", None).unwrap());
    }

    #[test]
    fn agent_permission_mode_is_read_from_the_payload() {
        use jg_hook::harness::state::permission_mode;
        assert_eq!(
            permission_mode(&json!({"permission_mode": "acceptEdits"})).as_deref(),
            Some("acceptEdits")
        );
        assert_eq!(permission_mode(&json!({"permission_mode": ""})), None);
        assert_eq!(permission_mode(&json!({"tool_name": "Bash"})), None);
    }
}
