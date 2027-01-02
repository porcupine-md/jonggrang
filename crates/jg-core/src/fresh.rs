//! Restart-fresh guard: an agent that handed its task off, or whose context
//! is at the watchdog's `context_handoff` limit, may not claim another task
//! until it has been restarted with a fresh session.
//!
//! Without it a worker at 92-100 % context calls `task_handoff`, then
//! `task_next` at once, claims the very task it just gave up and sits stuck
//! again. Now:
//!
//! - `task_handoff` marks its agent ([`mark_key`]) and, when no recipient
//!   is named, records who handed the task off ([`handed_key`]).
//! - `next_task` refuses a marked agent, and a worker whose context is at
//!   the limit, with a "restart first" reason ([`tx_refusal`]).
//! - A fresh launch (`register_agent` with status `starting`) clears the
//!   mark. The board's watchdog restarts such an agent as soon as it holds
//!   no task.
//! - A handed-off task is offered to the agent that handed it off only
//!   after its other claimable tasks while another free agent could take it
//!   ([`tx_avoid`]); with nothing else to claim, the fresh session takes it
//!   back rather than leave it queued.
//!
//! The limit is kept in meta under [`LIMIT_KEY`] by the watchdog each round
//! (`0` = watchdog off: no refusal at all, since nothing would restart the
//! agent); absent, [`DEFAULT_LIMIT`] applies. No tables: everything lives in
//! `meta`.
use crate::{tx_agents, tx_current, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, OptionalExtension, Transaction};

/// Meta key: the context limit (percent) the watchdog uses; `0` = off.
pub const LIMIT_KEY: &str = "watchdog.context_handoff";
/// The limit when no watchdog has stored one yet.
pub const DEFAULT_LIMIT: u8 = 90;

/// Meta key: why agent `id` must restart fresh before its next claim.
pub fn mark_key(id: &str) -> String {
    format!("agent.needs_fresh.{id}")
}

/// Meta key: the agent that last handed queued task `id` off.
pub fn handed_key(id: &str) -> String {
    format!("task.handed_by.{id}")
}

fn tx_get(tx: &Transaction, key: &str) -> Result<Option<String>> {
    tx.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ctx("get meta")
}

fn tx_put(tx: &Transaction, key: &str, value: &str) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .ctx("set meta")?;
    Ok(())
}

fn tx_del(tx: &Transaction, key: &str) -> Result<()> {
    tx.execute("DELETE FROM meta WHERE key = ?1", [key])
        .ctx("delete meta")?;
    Ok(())
}

/// The context limit as a fraction, or `None` when the guard is off.
pub(crate) fn tx_limit(tx: &Transaction) -> Result<Option<f32>> {
    let pct = match tx_get(tx, LIMIT_KEY)? {
        Some(v) => v.trim().parse::<u8>().unwrap_or(DEFAULT_LIMIT),
        None => DEFAULT_LIMIT,
    };
    Ok((pct > 0).then(|| f32::from(pct) / 100.0))
}

/// Mark `agent` as needing a fresh session before it claims again.
pub(crate) fn tx_mark(tx: &Transaction, agent: &str, why: &str) -> Result<()> {
    tx_put(tx, &mark_key(agent), why)
}

/// A fresh launch: the agent may claim again.
pub(crate) fn tx_clear(tx: &Transaction, agent: &str) -> Result<()> {
    tx_del(tx, &mark_key(agent))
}

/// Record that `agent` handed `task` off (`None`: handed to someone named,
/// so no preference is needed).
pub(crate) fn tx_handed(tx: &Transaction, task: &str, agent: Option<&str>) -> Result<()> {
    match agent {
        Some(a) => tx_put(tx, &handed_key(task), a),
        None => tx_del(tx, &handed_key(task)),
    }
}

/// Claimed: the handed-off record is spent.
pub(crate) fn tx_claimed(tx: &Transaction, task: &str) -> Result<()> {
    tx_del(tx, &handed_key(task))
}

/// Context use as a whole percent.
fn pct(c: f32) -> u8 {
    (c * 100.0).round().clamp(0.0, 100.0) as u8
}

/// Why `info` may not claim a task now, if it may not.
pub(crate) fn tx_refusal(tx: &Transaction, info: &AgentInfo) -> Result<Option<String>> {
    let Some(limit) = tx_limit(tx)? else {
        return Ok(None);
    };
    if let Some(why) = tx_get(tx, &mark_key(&info.id))? {
        return Ok(Some(why));
    }
    if info.role != Role::Lead {
        if let Some(c) = info.context_used.filter(|c| *c >= limit) {
            return Ok(Some(format!(
                "{}'s context is at {}% (limit {}%)",
                info.name,
                pct(c),
                pct(limit)
            )));
        }
    }
    Ok(None)
}

/// Can `a` claim a task now (as far as this guard and its load go)?
fn free(tx: &Transaction, a: &AgentInfo, limit: Option<f32>) -> Result<bool> {
    if a.status == "gone" || tx_current(tx, &a.id)?.is_some() {
        return Ok(false);
    }
    let Some(limit) = limit else {
        return Ok(true);
    };
    Ok(tx_get(tx, &mark_key(&a.id))?.is_none() && a.context_used.is_none_or(|c| c < limit))
}

/// Should `me` rank queued task `t` last: `me` handed it off and another
/// free agent of its role (and harness, when routed) could take it. Only an
/// ordering hint for `taskpick`: it never keeps `me` from claiming `t`.
pub(crate) fn tx_avoid(tx: &Transaction, t: &Task, me: &AgentInfo) -> Result<bool> {
    if tx_get(tx, &handed_key(&t.id))?.as_deref() != Some(me.id.as_str()) {
        return Ok(false);
    }
    let limit = tx_limit(tx)?;
    for a in tx_agents(tx)? {
        if a.id == me.id || a.role != t.role || t.agent.as_deref().is_some_and(|k| k != a.kind) {
            continue;
        }
        if free(tx, &a, limit)? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl SqliteLedger {
    /// Why `agent` must be restarted fresh before it claims again (set by a
    /// handoff), if it must.
    pub fn fresh_mark(&self, agent: &str) -> Result<Option<String>> {
        self.read(|tx| tx_get(tx, &mark_key(agent)))
    }

    /// Mark `agent` as needing a fresh session before its next claim.
    pub fn mark_needs_fresh(&self, agent: &str, why: &str) -> Result<()> {
        self.write(|tx| tx_mark(tx, agent, why))
    }

    /// Drop `agent`'s mark (it was restarted fresh).
    pub fn clear_needs_fresh(&self, agent: &str) -> Result<()> {
        self.write(|tx| tx_clear(tx, agent))
    }

    /// Store the context limit (percent; 0 = guard off) when it changed.
    pub fn set_context_limit(&self, pct: u8) -> Result<()> {
        self.write(|tx| {
            let v = pct.to_string();
            if tx_get(tx, LIMIT_KEY)?.as_deref() != Some(v.as_str()) {
                tx_put(tx, LIMIT_KEY, &v)?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests;
