//! Per-agent prompt queue (docs/agents.md "Prompt queue").
//!
//! A prompt for a busy agent is queued instead of typed mid-turn. The board
//! (the process that watches the agents) delivers the head of each agent's
//! queue once the agent's state ([`crate::agentstate`]) says it is `idle`,
//! or `needs_input` for a prompt flagged as an answer.
//!
//! Life of a prompt: `queued` → `delivering` (claimed by one board, before it
//! types) → `delivered`; or `queued` → `cancelled` / `dropped` (its agent was
//! removed). [`SqliteLedger::prompt_send_now`] moves a queued prompt to the
//! front and makes it due whatever the agent's state.
//!
//! Guarantees:
//! - FIFO per agent (send-now prompts first, in the order they were sent).
//! - One delivery per prompt: [`SqliteLedger::prompt_claim`] is an atomic
//!   `queued → delivering` step, and a prompt left `delivering` by a board
//!   that died mid-type is settled as delivered by
//!   [`SqliteLedger::prompt_recover`], never typed again.
//! - Bodies are redacted (and trimmed) in `agent.prompt` events only; the
//!   stored body is what gets typed.
use crate::agentstate::{AgentState, AgentStateRow};
use crate::{now, tx_emit, tx_find_agent, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::Serialize;
use serde_json::json;

/// The event emitted on every queue change (`data.status`: `queued`,
/// `delivered`, `cancelled`, `dropped`).
pub const EVENT: &str = "agent.prompt";

pub const QUEUED: &str = "queued";
pub const DELIVERING: &str = "delivering";
pub const DELIVERED: &str = "delivered";
pub const CANCELLED: &str = "cancelled";
pub const DROPPED: &str = "dropped";

/// Longest body preview kept in an event (chars).
pub const EVENT_BODY_MAX_CHARS: usize = 200;

/// After a delivery, the next prompt to the same agent waits until its state
/// changed after the delivery, or this many seconds passed (a hook that
/// never reported the turn must not stall the queue for good).
pub const SETTLE_SECS: i64 = 5;

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS prompt_queue (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             agent TEXT NOT NULL,
             sender TEXT NOT NULL,
             body TEXT NOT NULL,
             answer INTEGER NOT NULL DEFAULT 0,
             now INTEGER NOT NULL DEFAULT 0,
             interrupt INTEGER NOT NULL DEFAULT 0,
             status TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             delivered_at INTEGER,
             note TEXT
         );
         CREATE INDEX IF NOT EXISTS prompt_queue_agent ON prompt_queue(agent, status);",
    )
}

/// One queued (or settled) prompt. `agent` is an agent id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueuedPrompt {
    pub id: i64,
    pub agent: String,
    /// Who queued it (agent id or name, `operator`, `user`, …): told when
    /// the prompt is dropped.
    pub sender: String,
    pub body: String,
    /// An answer to a question: also due while the agent is `needs_input`.
    pub answer: bool,
    /// Sent now: first in line and due whatever the agent's state.
    pub now: bool,
    /// With `now`: press esc before typing (interrupts a running turn).
    pub interrupt: bool,
    pub status: String,
    /// 1-based place in its agent's queue (0 once it left the queue).
    pub position: usize,
    pub created_at: i64,
    pub updated_at: i64,
    pub delivered_at: Option<i64>,
    pub note: Option<String>,
}

const COLS: &str = "id, agent, sender, body, answer, now, interrupt, status, created_at, \
                    updated_at, delivered_at, note";
/// Delivery order within one agent's queue.
const ORDER: &str = "ORDER BY now DESC, CASE WHEN now = 1 THEN updated_at ELSE 0 END, id";

fn row(r: &Row) -> rusqlite::Result<QueuedPrompt> {
    Ok(QueuedPrompt {
        id: r.get(0)?,
        agent: r.get(1)?,
        sender: r.get(2)?,
        body: r.get(3)?,
        answer: r.get::<_, i64>(4)? != 0,
        now: r.get::<_, i64>(5)? != 0,
        interrupt: r.get::<_, i64>(6)? != 0,
        status: r.get(7)?,
        position: 0,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        delivered_at: r.get(10)?,
        note: r.get(11)?,
    })
}

fn tx_rows(
    tx: &Transaction,
    where_: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<QueuedPrompt>> {
    let mut st = tx
        .prepare(&format!("SELECT {COLS} FROM prompt_queue {where_}"))
        .ctx("prompt queue")?;
    let rows = st.query_map(p, row).ctx("prompt queue")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("prompt queue")
}

/// `agent`'s waiting prompts in delivery order, positions filled in.
fn tx_queue(tx: &Transaction, agent: &str) -> Result<Vec<QueuedPrompt>> {
    let mut q = tx_rows(
        tx,
        &format!("WHERE agent = ?1 AND status = ?2 {ORDER}"),
        &[&agent, &QUEUED],
    )?;
    for (i, p) in q.iter_mut().enumerate() {
        p.position = i + 1;
    }
    Ok(q)
}

fn tx_get(tx: &Transaction, id: i64) -> Result<QueuedPrompt> {
    let p = tx_rows(tx, "WHERE id = ?1", &[&id])?
        .into_iter()
        .next()
        .ok_or_else(|| Error::NotFound(format!("queued prompt {id}")))?;
    if p.status == QUEUED {
        let q = tx_queue(tx, &p.agent)?;
        return Ok(q.into_iter().find(|x| x.id == id).unwrap_or(p));
    }
    Ok(p)
}

fn tx_settle(tx: &Transaction, id: i64, status: &str, note: Option<&str>) -> Result<()> {
    let t = now();
    let delivered = (status == DELIVERED).then_some(t);
    tx.execute(
        "UPDATE prompt_queue SET status = ?2, updated_at = ?3, delivered_at = ?4, note = ?5 \
         WHERE id = ?1",
        params![id, status, t, delivered, note],
    )
    .ctx("settle prompt")?;
    Ok(())
}

/// The redacted, capped body shown in events.
pub fn preview(body: &str) -> String {
    let r = jg_hook::security::redact(body.trim());
    let mut s: String = r.chars().take(EVENT_BODY_MAX_CHARS).collect();
    if r.chars().count() > EVENT_BODY_MAX_CHARS {
        s.push('…');
    }
    s
}

fn tx_event(
    tx: &Transaction,
    p: &QueuedPrompt,
    status: &str,
    extra: serde_json::Value,
) -> Result<()> {
    let mut d = json!({
        "id": p.id,
        "status": status,
        "sender": p.sender,
        "answer": p.answer,
        "now": p.now,
        "body": preview(&p.body),
    });
    if let (Some(o), Some(x)) = (d.as_object_mut(), extra.as_object()) {
        o.extend(x.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    tx_emit(tx, EVENT, None, Some(&p.agent), &d)?;
    Ok(())
}

/// Is `head` due for delivery? `state`: the agent's effective state (None:
/// no hook reported yet, then `ready` decides); `ready`: the terminal says
/// the agent waits at its prompt; `last`: when the agent's previous prompt
/// from this queue was delivered.
pub fn due(
    head: &QueuedPrompt,
    state: Option<&AgentStateRow>,
    ready: bool,
    last: Option<i64>,
    at: i64,
) -> bool {
    if head.now {
        return true;
    }
    let ok = match state.map(|s| s.state) {
        // A blocked agent waits at its prompt like an idle one, and is
        // often waiting for exactly the prompt we hold.
        Some(AgentState::Idle | AgentState::Blocked) => ready,
        Some(AgentState::NeedsInput) => head.answer,
        Some(_) => false,
        None => ready,
    };
    // The state must be newer than our last delivery, else it is the stale
    // idle from before we typed (the hook has not reported the turn yet).
    let fresh = match (last, state) {
        (None, _) => true,
        (Some(l), Some(s)) => s.since > l || at - l >= SETTLE_SECS,
        (Some(l), None) => at - l >= SETTLE_SECS,
    };
    ok && fresh
}

/// What [`SqliteLedger::prompt_enqueue`] returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Enqueued {
    pub id: i64,
    /// Agent id.
    pub agent: String,
    /// 1-based place in the agent's queue.
    pub position: usize,
}

impl SqliteLedger {
    /// Queue `body` for `agent` (id, name or alias) from `sender`. `answer`:
    /// it answers a question, so it is also due while the agent is
    /// `needs_input`. Emits `agent.prompt` `queued`.
    pub fn prompt_enqueue(
        &self,
        agent: &str,
        sender: &str,
        body: &str,
        answer: bool,
    ) -> Result<Enqueued> {
        if body.trim().is_empty() {
            return Err(Error::Invalid("an empty prompt".into()));
        }
        self.write(|tx| {
            let a = tx_find_agent(tx, agent)?
                .ok_or_else(|| Error::NotFound(format!("agent {agent}")))?;
            let t = now();
            tx.execute(
                "INSERT INTO prompt_queue (agent, sender, body, answer, status, created_at, \
                 updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![a.id, sender, body, answer as i64, QUEUED, t],
            )
            .ctx("enqueue prompt")?;
            let id = tx.last_insert_rowid();
            let p = tx_get(tx, id)?;
            tx_event(tx, &p, QUEUED, json!({"position": p.position}))?;
            Ok(Enqueued {
                id,
                agent: a.id,
                position: p.position,
            })
        })
    }

    /// Waiting prompts (`queued`), in delivery order: one agent's (id, name
    /// or alias) or, with `None`, every agent's grouped by agent id.
    pub fn prompt_list(&self, agent: Option<&str>) -> Result<Vec<QueuedPrompt>> {
        self.read(|tx| {
            let ids: Vec<String> = match agent {
                Some(w) => vec![tx_find_agent(tx, w)?
                    .map(|a| a.id)
                    .unwrap_or_else(|| w.to_string())],
                None => {
                    let mut st = tx
                        .prepare(
                            "SELECT DISTINCT agent FROM prompt_queue WHERE status = ?1 \
                             ORDER BY agent",
                        )
                        .ctx("prompt queue")?;
                    let r = st
                        .query_map([QUEUED], |r| r.get::<_, String>(0))
                        .ctx("prompt queue")?;
                    r.collect::<rusqlite::Result<Vec<_>>>()
                        .ctx("prompt queue")?
                }
            };
            let mut out = Vec::new();
            for id in ids {
                out.extend(tx_queue(tx, &id)?);
            }
            Ok(out)
        })
    }

    /// One prompt, whatever its status.
    pub fn prompt_get(&self, id: i64) -> Result<QueuedPrompt> {
        self.read(|tx| tx_get(tx, id))
    }

    /// Cancel a queued prompt. Refused once delivery started. Emits
    /// `agent.prompt` `cancelled`.
    pub fn prompt_cancel(&self, id: i64) -> Result<QueuedPrompt> {
        self.write(|tx| {
            let p = tx_get(tx, id)?;
            if p.status != QUEUED {
                return Err(Error::Conflict(format!(
                    "prompt {id} is {}, not queued: nothing to cancel",
                    p.status
                )));
            }
            tx_settle(tx, id, CANCELLED, None)?;
            tx_event(tx, &p, CANCELLED, json!({}))?;
            tx_get(tx, id)
        })
    }

    /// Deliver a queued prompt at once: it goes first in its agent's queue
    /// and is due whatever the agent's state; `interrupt` presses esc first.
    /// The board types it on its next round. Refused once delivery started.
    pub fn prompt_send_now(&self, id: i64, interrupt: bool) -> Result<QueuedPrompt> {
        self.write(|tx| {
            let p = tx_get(tx, id)?;
            if p.status != QUEUED {
                return Err(Error::Conflict(format!(
                    "prompt {id} is {}, not queued",
                    p.status
                )));
            }
            tx.execute(
                "UPDATE prompt_queue SET now = 1, interrupt = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, interrupt as i64, now()],
            )
            .ctx("send prompt now")?;
            tx_get(tx, id)
        })
    }

    /// The next prompt to deliver to `agent` (an id), if any.
    pub fn prompt_head(&self, agent: &str) -> Result<Option<QueuedPrompt>> {
        self.read(|tx| Ok(tx_queue(tx, agent)?.into_iter().next()))
    }

    /// When `agent`'s (id) latest prompt was delivered.
    pub fn prompt_last_delivered(&self, agent: &str) -> Result<Option<i64>> {
        self.read(|tx| {
            tx.query_row(
                "SELECT MAX(delivered_at) FROM prompt_queue WHERE agent = ?1",
                [agent],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map(Option::flatten)
            .ctx("prompt queue")
        })
    }

    /// Claim `id` for delivery (`queued` → `delivering`). False when it is
    /// no longer queued (cancelled, or another board claimed it): then do
    /// not type it.
    pub fn prompt_claim(&self, id: i64) -> Result<bool> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE prompt_queue SET status = ?2, updated_at = ?3 \
                     WHERE id = ?1 AND status = ?4",
                    params![id, DELIVERING, now(), QUEUED],
                )
                .ctx("claim prompt")?;
            Ok(n == 1)
        })
    }

    /// The claimed prompt `id` was typed: `delivered`, emits `agent.prompt`
    /// `delivered` (`via`: how it was typed).
    pub fn prompt_delivered(&self, id: i64, via: &str) -> Result<QueuedPrompt> {
        self.write(|tx| {
            let p = tx_get(tx, id)?;
            if p.status != DELIVERING {
                return Err(Error::Conflict(format!(
                    "prompt {id} is {}, not being delivered",
                    p.status
                )));
            }
            tx_settle(tx, id, DELIVERED, None)?;
            tx_event(tx, &p, DELIVERED, json!({"via": via}))?;
            tx_get(tx, id)
        })
    }

    /// Typing the claimed prompt `id` failed before anything reached the
    /// pane: back to `queued`, in its old place.
    pub fn prompt_release(&self, id: i64, why: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE prompt_queue SET status = ?2, note = ?3 WHERE id = ?1 AND status = ?4",
                params![id, QUEUED, why, DELIVERING],
            )
            .ctx("release prompt")?;
            Ok(())
        })
    }

    /// Settle prompts left `delivering` for at least `older_than` seconds (a
    /// board died while typing them) as delivered, so they are never typed
    /// twice. Emits `agent.prompt` `delivered` with `uncertain: true`.
    pub fn prompt_recover(&self, older_than: i64) -> Result<Vec<QueuedPrompt>> {
        self.write(|tx| {
            let cut = now() - older_than;
            let stuck = tx_rows(
                tx,
                "WHERE status = ?1 AND updated_at <= ?2 ORDER BY id",
                &[&DELIVERING, &cut],
            )?;
            let mut out = Vec::new();
            for p in stuck {
                let note = "the board stopped while typing it; not sent again";
                tx_settle(tx, p.id, DELIVERED, Some(note))?;
                tx_event(tx, &p, DELIVERED, json!({"uncertain": true}))?;
                out.push(tx_get(tx, p.id)?);
            }
            Ok(out)
        })
    }

    /// Drop the queued prompts of agents no longer registered (forgotten or
    /// removed). Emits `agent.prompt` `dropped` for each; the caller tells
    /// the senders.
    pub fn prompt_drop_removed(&self) -> Result<Vec<QueuedPrompt>> {
        self.write(|tx| {
            let orphans = tx_rows(
                tx,
                "WHERE status = ?1 AND agent NOT IN (SELECT id FROM agents) ORDER BY id",
                &[&QUEUED],
            )?;
            let mut out = Vec::new();
            for p in orphans {
                tx_settle(tx, p.id, DROPPED, Some("the agent was removed"))?;
                tx_event(tx, &p, DROPPED, json!({}))?;
                out.push(tx_get(tx, p.id)?);
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests;
