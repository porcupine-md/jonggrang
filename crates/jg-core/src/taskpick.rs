//! Which ready tasks an agent may claim right now: the one predicate that
//! `task_next` claims by and that the board's "ready task" nudge offers by,
//! so a nudge never points at a task `task_next` would then refuse.
//!
//! A task is claimable by an agent when its deps are done (`tx_ready`), its
//! role, agent kind and profile match the agent, no other task's lease
//! overlaps its paths (its own lease rows never block it: parked files, or
//! stale rows an old ledger left on a handed-off task), and it is not
//! reserved for another agent still on the team (handoff, rejected review).
//! A task the agent itself handed off comes last while another free agent
//! could take it, but it is never withheld: a freshly restarted agent with
//! nothing else to do takes its own task back. An agent that must be
//! restarted fresh may claim nothing.

use crate::SqliteLedger;
use crate::{fresh, handoff, review, tx_agent_model, tx_get_agent, tx_leases, tx_ready};
use jg_proto::{AgentInfo, Result, Task};
use rusqlite::Transaction;

/// Whether `t` is for an agent of this role, kind and profile.
pub fn fits(t: &Task, info: &AgentInfo, profile: Option<&str>) -> bool {
    t.role == info.role
        && t.agent.as_deref().is_none_or(|k| k == info.kind)
        && t.profile.as_deref().is_none_or(|p| profile == Some(p))
}

/// The ready tasks `info` may claim now, best first: tasks reserved for it
/// (a handoff, a rejected review) before the rest, tasks it handed off
/// itself (while another free agent could take them) after the rest,
/// otherwise in ready order.
pub(crate) fn tx_claimable_for(tx: &Transaction, info: &AgentInfo) -> Result<Vec<Task>> {
    if fresh::tx_refusal(tx, info)?.is_some() {
        return Ok(Vec::new());
    }
    let leases = tx_leases(tx, "", &[])?;
    let profile = tx_agent_model(tx, &info.id)?.and_then(|m| m.profile);
    let mut out = Vec::new();
    for t in tx_ready(tx)? {
        if !fits(&t, info, profile.as_deref())
            || handoff::claim_blocked(&t.id, &t.paths, &leases)
            || review::reserved_for_other(tx, &t, &info.id)?
        {
            continue;
        }
        let avoid = fresh::tx_avoid(tx, &t, info)?;
        out.push((avoid, t));
    }
    // Stable: reserved-for-me first, then the rest, my own handed-off tasks
    // last; ready order within each.
    out.sort_by_key(|(avoid, t)| (t.assignee.as_deref() != Some(info.id.as_str()), *avoid));
    Ok(out.into_iter().map(|(_, t)| t).collect())
}

impl SqliteLedger {
    /// The ready tasks agent `agent` (id or name) may claim right now, best
    /// first: `task_next` claims the first one. Empty when it may claim
    /// nothing. Does not prune parked leases (`next_task` does), so it never
    /// offers more than `task_next` would give.
    pub fn claimable_for(&self, agent: &str) -> Result<Vec<Task>> {
        self.read(|tx| {
            let info = tx_get_agent(tx, agent)?;
            tx_claimable_for(tx, &info)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteLedger;
    use jg_proto::{AgentInfo, Ledger, NewTask, Role, TaskStatus};

    fn agent(l: &SqliteLedger, id: &str, role: Role, kind: &str) {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: kind.into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }

    fn task(l: &SqliteLedger, id: &str, path: &str, role: Role, kind: Option<&str>) {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: "x".into(),
            goal: String::new(),
            role,
            paths: vec![path.into()],
            deps: vec![],
            agent: kind.map(str::to_string),
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    }

    fn ids(l: &SqliteLedger, a: &str) -> Vec<String> {
        l.claimable_for(a)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
    }

    /// claimable_for is what task_next claims from: a task blocked by
    /// another task's lease, or for another role or agent kind, is in
    /// neither; once the lease is freed it is in both.
    #[test]
    fn claimable_for_task_matches_next_task() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        agent(&l, "w1", Role::Worker, "claude");
        agent(&l, "w9", Role::Worker, "claude");
        task(&l, "t1", "src/**", Role::Worker, None);
        assert_eq!(l.next_task("w9").unwrap().unwrap().id, "t1");
        task(&l, "t2", "src/a.rs", Role::Worker, None);
        task(&l, "pi-only", "pi/**", Role::Worker, Some("pi"));
        task(&l, "review", "rev/**", Role::Reviewer, None);
        assert!(ids(&l, "w1").is_empty());
        assert!(l.next_task("w1").unwrap().is_none());

        l.set_status("t1", TaskStatus::Done, None).unwrap();
        assert_eq!(ids(&l, "w1"), vec!["t2"]);
        assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t2");
        // w1 has a task now, but claimable_for only asks what is free.
        assert!(ids(&l, "w9").is_empty());
    }
}
