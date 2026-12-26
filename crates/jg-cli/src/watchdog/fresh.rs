//! fresh-after-task: restart a worker with a fresh session after each
//! accepted task, so one session does not carry task after task until its
//! context runs out.
//!
//! When a worker's task is accepted (`task.done`, or `task.approval` while
//! the team has a reviewer) the worker is marked due. Each round, before the
//! board nudges idle workers toward ready tasks ([`tick`] runs first), a due
//! worker that is idle is restarted (same id, name, harness, model, effort,
//! tab, like `agent restart --idle`, but quietly: no "left" / "is back"
//! broadcast, whose unread mail would refuse other agents' `task_done`). The
//! new session gets the normal kickoff; project memory and task notes carry
//! what matters. Event `agent.refreshed`.
//!
//! Never restarted: the lead; a worker that holds a task (it took the next
//! one in the same session: it is no longer due); a worker whose context is
//! under `fresh_after_task_min` % (default 20; tiny tasks do not pay for a
//! restart). An unknown context counts as above it. A reviewer is due after
//! `fresh_after_reviews` reviews (approved or rejected lanes; 0 = off) and is
//! restarted once it is idle with no review claimed and no task.
//!
//! Several boards restart an agent once: the ledger meta [`done_key`] holds
//! the newest event seq handled per agent (compare-and-set).
use super::by;
use crate::engine::Engine;
use crate::project::Project;
use crate::restale::Restarter;
use jg_proto::{AgentInfo, Event, Ledger, Role};
use jg_runtime::is_ready_status;
use serde_json::json;
use std::collections::HashMap;

/// How far back the first round of a (re)started board looks for accepted
/// tasks.
pub const LOOKBACK_SECS: i64 = 600;

/// The team-file settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cfg {
    pub after_task: bool,
    /// Percent.
    pub min: u8,
    /// Reviews before a reviewer restarts; 0 = off.
    pub reviews: u32,
}

impl Cfg {
    pub fn of(t: &crate::team::Team) -> Cfg {
        Cfg {
            after_task: t.fresh_after_task,
            min: t.fresh_after_task_min,
            reviews: t.fresh_after_reviews,
        }
    }

    fn off(&self) -> bool {
        !self.after_task && self.reviews == 0
    }
}

/// Why an agent is due, and the event that made it due.
#[derive(Debug, Clone)]
struct Due {
    why: String,
    seq: i64,
}

/// Kept across rounds (`Engine::fresh`).
#[derive(Default)]
pub struct State {
    /// Last event seq read; `None` before the first round.
    seen: Option<i64>,
    /// Agents due for a fresh session, by id.
    due: HashMap<String, Due>,
    /// Reviews done per reviewer since its session started.
    reviews: HashMap<String, u32>,
}

/// Ledger meta key: the newest event seq handled for agent `id`.
pub fn done_key(id: &str) -> String {
    format!("fresh:{id}")
}

/// Restarts in process with [`crate::agentcmd::restart_quiet`]: no
/// broadcast, and it re-parks a hidden agent itself.
struct Quiet<'a> {
    p: &'a Project,
}

impl Restarter for Quiet<'_> {
    fn restart(&self, id: &str) -> anyhow::Result<()> {
        crate::agentcmd::restart_quiet(self.p, id)
    }

    fn hide(&self, _id: &str) -> anyhow::Result<()> {
        Ok(()) // restart_quiet already parked it again
    }
}

/// One board round, run before the nudges. `live` is candi's status per
/// agent; a restarted agent is set to `starting` there, so this round's
/// nudge leaves it alone.
pub fn tick(
    p: &Project,
    agents: &[AgentInfo],
    live: &mut HashMap<String, String>,
    eng: &mut Engine,
) -> anyhow::Result<()> {
    let Ok(team) = crate::team::Team::load_or_default(&p.root) else {
        return Ok(()); // autoscale already reports a broken team file
    };
    let actor = Quiet { p };
    let mut st = std::mem::take(&mut eng.fresh);
    let r = round(
        p,
        agents,
        live,
        eng,
        &mut st,
        &actor,
        Cfg::of(&team),
        crate::style::now(),
    );
    eng.fresh = st;
    r
}

#[allow(clippy::too_many_arguments)]
pub(super) fn round(
    p: &Project,
    agents: &[AgentInfo],
    live: &mut HashMap<String, String>,
    eng: &mut Engine,
    st: &mut State,
    actor: &dyn Restarter,
    cfg: Cfg,
    now: i64,
) -> anyhow::Result<()> {
    if cfg.off() {
        *st = State::default();
        return Ok(());
    }
    let first = st.seen.is_none();
    let events = p.ledger.events_since(st.seen.unwrap_or(0))?;
    if let Some(last) = events.last() {
        st.seen = Some(last.seq);
    } else if first {
        st.seen = Some(0);
    }
    for e in events
        .iter()
        .filter(|e| !first || now - e.at <= LOOKBACK_SECS)
    {
        read_event(st, cfg, agents, e);
    }
    if st.due.is_empty() {
        return Ok(());
    }
    let claims = p.ledger.review_claims()?;
    let hidden = p.ledger.hidden_agents().unwrap_or_default();
    let ids: Vec<String> = st.due.keys().cloned().collect();
    for id in ids {
        let Some(a) = agents.iter().find(|a| a.id == id) else {
            st.due.remove(&id);
            continue;
        };
        let due = st.due[&id].clone();
        match check(p, cfg, a, live, &claims)? {
            Check::Wait => continue,
            Check::Drop(why) => {
                st.due.remove(&id);
                if let Some(why) = why {
                    eng.note(format!("{} keeps its session ({why})", a.name));
                }
                continue;
            }
            Check::Go => {}
        }
        st.due.remove(&id);
        if !claim(p, &id, due.seq)? {
            continue; // another board did it, or an older event
        }
        match actor.restart(&id) {
            Ok(()) => {
                if hidden.iter().any(|(h, _)| *h == id) {
                    let _ = actor.hide(&id);
                }
                st.reviews.remove(&id);
                live.insert(id.clone(), "starting".into());
                let _ = p.ledger.emit(
                    "agent.refreshed",
                    None,
                    Some(&id),
                    json!({"why": due.why, "context": a.context_used}),
                );
                eng.note(format!("{} restarted fresh ({})", a.name, due.why));
            }
            Err(e) => eng.note(format!(
                "fresh session for {} ({}) failed: {e:#}",
                a.name, due.why
            )),
        }
    }
    Ok(())
}

/// Read one event into the due list and the review counts.
fn read_event(st: &mut State, cfg: Cfg, agents: &[AgentInfo], e: &Event) {
    let who = |pick: &dyn Fn(&AgentInfo) -> bool| agents.iter().find(|a| pick(a)).cloned();
    match e.kind.as_str() {
        "task.done" | "task.approval" if cfg.after_task => {
            if let Some(a) = who(&|a| a.role == Role::Worker && by(e, a)) {
                let task = e.task_id.clone().unwrap_or_default();
                st.due.insert(
                    a.id,
                    Due {
                        why: format!("{task} accepted"),
                        seq: e.seq,
                    },
                );
            }
        }
        "review.approved" | "task.rejected" if cfg.reviews > 0 => {
            let reviewer = if e.kind == "task.rejected" {
                e.data["rejected_by"]
                    .as_str()
                    .and_then(|r| who(&|a| a.role == Role::Reviewer && (a.id == r || a.name == r)))
            } else {
                who(&|a| a.role == Role::Reviewer && by(e, a))
            };
            if let Some(a) = reviewer {
                let n = st.reviews.entry(a.id.clone()).or_default();
                *n += 1;
                if *n >= cfg.reviews {
                    let why = format!("{n} reviews");
                    st.due.insert(a.id, Due { why, seq: e.seq });
                }
            }
        }
        // A new session in the pane: nothing is due any more.
        "agent.restarted" | "agent.started" | "agent.refreshed" | "agent.stopped" => {
            if let Some(a) = who(&|a| by(e, a)) {
                st.due.remove(&a.id);
                st.reviews.remove(&a.id);
            }
        }
        _ => {}
    }
}

enum Check {
    /// Restart it now.
    Go,
    /// Not yet (working, or a reviewer still busy).
    Wait,
    /// No longer due; the reason, when the board log should say it.
    Drop(Option<String>),
}

/// May `a` be restarted now?
fn check(
    p: &Project,
    cfg: Cfg,
    a: &AgentInfo,
    live: &HashMap<String, String>,
    claims: &[jg_proto::ReviewClaim],
) -> anyhow::Result<Check> {
    if a.status == "gone" || !matches!(a.role, Role::Worker | Role::Reviewer) {
        return Ok(Check::Drop(None));
    }
    if p.ledger.current_task(&a.id)?.is_some() {
        // A worker that took its next task keeps going in this session.
        return Ok(if a.role == Role::Worker {
            Check::Drop(None)
        } else {
            Check::Wait
        });
    }
    if claims.iter().any(|c| c.reviewer == a.id) {
        return Ok(Check::Wait);
    }
    let idle = match live.get(&a.id) {
        Some(s) => is_ready_status(s),
        None => a.status != "working" && a.status != "starting",
    };
    if !idle {
        return Ok(Check::Wait);
    }
    if a.role == Role::Worker {
        if let Some(c) = a.context_used.filter(|c| *c * 100.0 < f32::from(cfg.min)) {
            return Ok(Check::Drop(Some(format!(
                "context {:.0}% is under fresh_after_task_min {}%",
                c * 100.0,
                cfg.min
            ))));
        }
    }
    Ok(Check::Go)
}

/// Record that the event `seq` for `id` is handled. False when it already
/// was (by this or another board).
fn claim(p: &Project, id: &str, seq: i64) -> anyhow::Result<bool> {
    let key = done_key(id);
    let old = p.ledger.get_meta(&key)?;
    if old
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .is_some_and(|o| o >= seq)
    {
        return Ok(false);
    }
    Ok(p.ledger.cas_meta(&key, old.as_deref(), &seq.to_string())?)
}

#[cfg(test)]
mod tests;
