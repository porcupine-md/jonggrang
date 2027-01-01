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
use crate::{now, tx_emit, tx_find_agent, Ctx, SqliteLedger};
use jg_hook::harness::state::{keys_of, PromptKind, PromptOption, Signal, OPTIONS_FALLBACK};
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
         );",
    )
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
/// permission prompt is about (seconds).
pub const PENDING_TOOL_SECS: i64 = 600;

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
        // A prompt or tool call answers any pending question.
        Signal::Working => Some((AgentState::Working, StateDetail::default())),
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
        &json!({
            "state": state.as_str(),
            "from": cur.map(|c| c.state.as_str()),
            "since": since,
            "detail": detail,
        }),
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
            Ok(Some((a.id, cur, blocked)))
        })?;
        let Some((id, cur, blocked)) = probe else {
            return Ok(None);
        };
        let Some((state, mut detail)) = next_state(cur.as_ref().map(|c| c.state), sig, blocked)
        else {
            return Ok(None);
        };
        if let Signal::Prompt {
            kind: PromptKind::Permission,
            ..
        } = sig
        {
            self.fill_pending_tool(&id, &mut detail)?;
            // The same question again (a repeated notification): keep the
            // options the board already read from the pane.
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
        if cur
            .as_ref()
            .is_some_and(|c| c.state == state && c.detail == detail)
        {
            return Ok(None);
        }
        self.write(|tx| {
            let cur = tx_row(tx, &id)?;
            tx_put(tx, &id, cur.as_ref(), state, detail)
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
                    if recent {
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
}
