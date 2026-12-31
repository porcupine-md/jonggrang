//! Ledger event deltas: every `task.*`, `review.*`, `agent.*` and `lease.*`
//! event a write transaction appends gets `data.delta`, the state that
//! transaction leaves behind, so a watcher (the operator's `events_wait`)
//! need not re-read the board:
//!
//! - `task`: the event's task row (`id, title, status, assignee, role,
//!   paths, deps, updated_at`), `null` when it no longer exists;
//! - `leases`: that task's leases (`glob, holder, acquired_at`);
//! - `agent`: the event's agent row (`id, name, role, kind, status,
//!   pane_id, context_used, last_seen`), when one exists.
//!
//! Attached at commit time of the transaction that emitted the event (see
//! [`crate::SqliteLedger::write`]); best effort: a failure here never fails
//! the write.
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

/// Event kinds (prefixes) that carry a delta.
pub const DELTA_KINDS: &[&str] = &["task.", "review.", "agent.", "lease."];
/// The key in `data`.
pub const KEY: &str = "delta";

/// The last event seq, before a write runs.
pub(crate) fn last_seq(tx: &Transaction) -> Option<i64> {
    tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))
        .ok()
}

fn json_col(s: Option<String>) -> Value {
    s.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

fn task(tx: &Transaction, id: &str) -> rusqlite::Result<Value> {
    Ok(tx
        .query_row(
            "SELECT id, title, status, assignee, role, paths, deps, updated_at \
             FROM tasks WHERE id = ?1",
            [id],
            |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "status": r.get::<_, String>(2)?,
                    "assignee": r.get::<_, Option<String>>(3)?,
                    "role": r.get::<_, String>(4)?,
                    "paths": json_col(r.get(5)?),
                    "deps": json_col(r.get(6)?),
                    "updated_at": r.get::<_, i64>(7)?,
                }))
            },
        )
        .optional()?
        .unwrap_or(Value::Null))
}

fn leases(tx: &Transaction, id: &str) -> rusqlite::Result<Value> {
    let mut st = tx
        .prepare("SELECT glob, holder, acquired_at FROM leases WHERE task_id = ?1 ORDER BY glob")?;
    let rows = st.query_map([id], |r| {
        Ok(json!({
            "glob": r.get::<_, String>(0)?,
            "holder": r.get::<_, String>(1)?,
            "acquired_at": r.get::<_, i64>(2)?,
        }))
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<Vec<_>>>()?))
}

fn agent(tx: &Transaction, id: &str) -> rusqlite::Result<Option<Value>> {
    tx.query_row(
        "SELECT id, name, role, kind, status, pane_id, context_used, last_seen \
         FROM agents WHERE id = ?1 OR name = ?1 ORDER BY id = ?1 DESC LIMIT 1",
        [id],
        |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "role": r.get::<_, String>(2)?,
                "kind": r.get::<_, String>(3)?,
                "status": r.get::<_, String>(4)?,
                "pane_id": r.get::<_, Option<String>>(5)?,
                "context_used": r.get::<_, Option<f64>>(6)?,
                "last_seen": r.get::<_, i64>(7)?,
            }))
        },
    )
    .optional()
}

/// The delta of one event, or None when it carries none.
fn delta_of(
    tx: &Transaction,
    kind: &str,
    task_id: Option<&str>,
    agent_id: Option<&str>,
) -> rusqlite::Result<Option<Value>> {
    if !DELTA_KINDS.iter().any(|k| kind.starts_with(k)) {
        return Ok(None);
    }
    let mut d = Map::new();
    if let Some(t) = task_id {
        d.insert("task".into(), task(tx, t)?);
        d.insert("leases".into(), leases(tx, t)?);
    }
    if let Some(a) = agent_id {
        if let Some(v) = agent(tx, a)? {
            d.insert("agent".into(), v);
        }
    }
    Ok((!d.is_empty()).then_some(Value::Object(d)))
}

/// Attach deltas to the events appended after seq `after`.
pub(crate) fn attach(tx: &Transaction, after: i64) {
    let _ = try_attach(tx, after);
}

/// seq, kind, task_id, agent, data.
type EventRow = (i64, String, Option<String>, Option<String>, String);

fn try_attach(tx: &Transaction, after: i64) -> rusqlite::Result<()> {
    let rows: Vec<EventRow> = {
        let mut st =
            tx.prepare("SELECT seq, kind, task_id, agent, data FROM events WHERE seq > ?1")?;
        let rows = st.query_map([after], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (seq, kind, task_id, agent_id, data) in rows {
        let Some(delta) = delta_of(tx, &kind, task_id.as_deref(), agent_id.as_deref())? else {
            continue;
        };
        let mut v: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        match &mut v {
            Value::Object(o) => {
                o.insert(KEY.into(), delta);
            }
            Value::Null => v = json!({ KEY: delta }),
            _ => continue, // a scalar payload: left as it is
        }
        tx.execute(
            "UPDATE events SET data = ?2 WHERE seq = ?1",
            rusqlite::params![seq, v.to_string()],
        )?;
    }
    Ok(())
}
