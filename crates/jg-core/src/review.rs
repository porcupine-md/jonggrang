//! Review flow in the ledger: while the team has a live reviewer
//! ([`is_live_reviewer`]), a task whose gate passed ends in `approval`
//! (committed, not final) instead of `done`. A reviewer claims one
//! (`review_next`), then approves it (-> done) or rejects it (-> queued,
//! kept for its previous assignee). Claims live in `review_claims`.
use crate::{
    now, tx_agents, tx_emit, tx_find_agent, tx_get_task, tx_set, tx_shown, tx_tasks, Ctx,
    SqliteLedger,
};
use jg_proto::*;
use rusqlite::{params, Connection, Transaction};
use serde_json::json;

/// Bring this feature's schema up to date (idempotent).
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_claims (
            task_id TEXT PRIMARY KEY,
            reviewer TEXT NOT NULL,
            since INTEGER NOT NULL
        );",
    )
}

/// Status a task gets when its gate passes: `approval` while the team has a
/// live reviewer, else `done` (the review flow is off).
pub(crate) fn passed_status(tx: &Transaction) -> Result<TaskStatus> {
    Ok(if tx_agents(tx)?.iter().any(is_live_reviewer) {
        TaskStatus::Approval
    } else {
        TaskStatus::Done
    })
}

/// Is queued task `t` kept for an agent other than `agent` (a rejected
/// review)? Only while that agent is registered and not gone; otherwise
/// anyone may take it.
pub(crate) fn reserved_for_other(tx: &Transaction, t: &Task, agent: &str) -> Result<bool> {
    let Some(owner) = t.assignee.as_deref().filter(|a| *a != agent) else {
        return Ok(false);
    };
    if t.status != TaskStatus::Queued {
        return Ok(false);
    }
    Ok(tx_find_agent(tx, owner)?.is_some_and(|a| a.status != "gone"))
}

/// Claims on tasks still awaiting approval, oldest first (claims on tasks
/// that left `approval` some other way are ignored).
fn tx_claims(tx: &Transaction) -> Result<Vec<ReviewClaim>> {
    let mut st = tx
        .prepare(
            "SELECT c.task_id, c.reviewer, c.since FROM review_claims c \
             JOIN tasks t ON t.id = c.task_id WHERE t.status = 'approval' \
             ORDER BY c.since, c.rowid",
        )
        .ctx("review claims")?;
    let rows = st
        .query_map([], |r| {
            Ok(ReviewClaim {
                task_id: r.get(0)?,
                reviewer: r.get(1)?,
                since: r.get(2)?,
            })
        })
        .ctx("review claims")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("review claims")
}

/// The agent `who` names, which must have role reviewer.
fn tx_reviewer(tx: &Transaction, who: &str) -> Result<AgentInfo> {
    let a = tx_find_agent(tx, who)?.ok_or_else(|| Error::NotFound(format!("agent {who}")))?;
    if a.role != Role::Reviewer {
        return Err(Error::Refused(format!(
            "{} is a {}: only reviewers review tasks",
            a.name,
            a.role.as_str()
        )));
    }
    Ok(a)
}

/// Task `id`, which must await approval and not be claimed by another
/// reviewer than `reviewer` (an agent id).
fn tx_reviewable(tx: &Transaction, id: &str, reviewer: &str) -> Result<Task> {
    let t = tx_get_task(tx, id)?;
    if t.status != TaskStatus::Approval {
        return Err(Error::Refused(format!(
            "task {id} is {}, not awaiting approval",
            t.status.as_str()
        )));
    }
    if let Some(c) = tx_claims(tx)?.into_iter().find(|c| c.task_id == id) {
        if c.reviewer != reviewer {
            return Err(Error::Refused(format!(
                "task {id} is being reviewed by {}",
                tx_shown(tx, &c.reviewer)
            )));
        }
    }
    Ok(t)
}

fn tx_unclaim(tx: &Transaction, id: &str) -> Result<()> {
    tx.execute("DELETE FROM review_claims WHERE task_id = ?1", [id])
        .ctx("unclaim review")?;
    Ok(())
}

impl SqliteLedger {
    pub(crate) fn review_claims_tx(&self) -> Result<Vec<ReviewClaim>> {
        self.read(tx_claims)
    }

    pub(crate) fn review_next_tx(&self, reviewer: &str) -> Result<Option<Task>> {
        self.write(|tx| {
            let me = tx_reviewer(tx, reviewer)?.id;
            let claims = tx_claims(tx)?;
            if let Some(c) = claims.iter().find(|c| c.reviewer == me) {
                return tx_get_task(tx, &c.task_id).map(Some);
            }
            let pick = tx_tasks(tx, "WHERE status = 'approval'", &[])?
                .into_iter()
                .find(|t| !claims.iter().any(|c| c.task_id == t.id));
            let Some(t) = pick else { return Ok(None) };
            tx.execute(
                "INSERT OR REPLACE INTO review_claims (task_id, reviewer, since) \
                 VALUES (?1, ?2, ?3)",
                params![t.id, me, now()],
            )
            .ctx("claim review")?;
            tx_emit(tx, "review.claimed", Some(&t.id), Some(&me), &json!({}))?;
            Ok(Some(t))
        })
    }

    pub(crate) fn review_approve_tx(
        &self,
        id: &str,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<Task> {
        self.write(|tx| {
            let me = tx_reviewer(tx, reviewer)?.id;
            let t = tx_reviewable(tx, id, &me)?;
            tx_unclaim(tx, id)?;
            tx_set(
                tx,
                id,
                TaskStatus::Done,
                t.assignee.as_deref(),
                t.note.as_deref(),
            )?;
            tx_emit(
                tx,
                "task.done",
                Some(id),
                t.assignee.as_deref(),
                &json!({ "commit": t.note, "approved_by": me, "note": note }),
            )?;
            tx_get_task(tx, id)
        })
    }

    pub(crate) fn review_reject_tx(&self, id: &str, reviewer: &str, reason: &str) -> Result<Task> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a rejection needs a reason".into()));
        }
        self.write(|tx| {
            let r = tx_reviewer(tx, reviewer)?;
            let t = tx_reviewable(tx, id, &r.id)?;
            tx_unclaim(tx, id)?;
            let note = format!("review rejected by {}: {reason}", r.name);
            tx_set(
                tx,
                id,
                TaskStatus::Queued,
                t.assignee.as_deref(),
                Some(&note),
            )?;
            tx_emit(
                tx,
                "task.rejected",
                Some(id),
                t.assignee.as_deref(),
                &json!({ "rejected_by": r.id, "reason": reason, "commit": t.note }),
            )?;
            tx_get_task(tx, id)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteLedger;
    use jg_proto::*;

    fn setup() -> (tempfile::TempDir, SqliteLedger) {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        (d, l)
    }

    fn agent(l: &SqliteLedger, id: &str, role: Role, status: &str) {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: status.into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }

    fn task(l: &SqliteLedger, id: &str, deps: &[&str]) {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: format!("title {id}"),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![format!("src/{id}/**")],
            deps: deps.iter().map(|d| d.to_string()).collect(),
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
        })
        .unwrap();
    }

    /// A team with worker `w1` and reviewer `r1`; `w1` finished `t1` (no
    /// gate), so it awaits approval. `t2` depends on `t1`.
    fn awaiting() -> (tempfile::TempDir, SqliteLedger) {
        let (d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        task(&l, "t1", &[]);
        task(&l, "t2", &["t1"]);
        assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
        let (t, gate) = l.finish("t1", "w1").unwrap();
        assert!(gate.passed);
        assert_eq!(t.status, TaskStatus::Approval);
        (d, l)
    }

    #[test]
    fn without_a_reviewer_a_passed_gate_is_done() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "gone");
        task(&l, "t1", &[]);
        l.next_task("w1").unwrap();
        let (t, _) = l.finish("t1", "w1").unwrap();
        assert_eq!(t.status, TaskStatus::Done, "a gone reviewer does not count");
    }

    #[test]
    fn approval_holds_dependents_and_releases_leases() {
        let (_d, l) = awaiting();
        assert!(l.leases().unwrap().is_empty());
        assert!(l.current_task("w1").unwrap().is_none());
        assert!(
            l.ready_tasks().unwrap().is_empty(),
            "t2 waits until t1 is approved"
        );
        let kinds: Vec<String> = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert!(kinds.iter().any(|k| k == "task.approval"), "{kinds:?}");
        assert!(!kinds.iter().any(|k| k == "task.done"), "{kinds:?}");
    }

    #[test]
    fn approve_makes_it_done_and_frees_dependents() {
        let (_d, l) = awaiting();
        let t = l.review_next("r1").unwrap().unwrap();
        assert_eq!(t.id, "t1");
        assert_eq!(l.review_claims().unwrap().len(), 1);
        // Asking again returns the same claim.
        assert_eq!(l.review_next("r1").unwrap().unwrap().id, "t1");
        let t = l.review_approve("t1", "r1", Some("good")).unwrap();
        assert_eq!(t.status, TaskStatus::Done);
        assert_eq!(t.assignee.as_deref(), Some("w1"));
        assert!(l.review_claims().unwrap().is_empty());
        assert_eq!(l.ready_tasks().unwrap()[0].id, "t2");
        assert!(l.review_next("r1").unwrap().is_none());
    }

    #[test]
    fn reject_keeps_the_task_for_its_previous_assignee() {
        let (_d, l) = awaiting();
        agent(&l, "w2", Role::Worker, "idle");
        let t = l.review_reject("t1", "r1", "missing tests").unwrap();
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.assignee.as_deref(), Some("w1"));
        assert!(t.note.as_deref().unwrap().contains("missing tests"));
        assert!(l.next_task("w2").unwrap().is_none(), "kept for w1");
        let t = l.next_task("w1").unwrap().unwrap();
        assert_eq!((t.id.as_str(), t.status), ("t1", TaskStatus::Claimed));
    }

    #[test]
    fn a_rejected_task_is_free_once_its_assignee_is_gone() {
        let (_d, l) = awaiting();
        agent(&l, "w2", Role::Worker, "idle");
        l.review_reject("t1", "r1", "redo").unwrap();
        l.heartbeat("w1", Some("gone"), None).unwrap();
        assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    }

    #[test]
    fn refusals() {
        let (_d, l) = awaiting();
        agent(&l, "r2", Role::Reviewer, "idle");
        // Only reviewers.
        assert!(matches!(l.review_next("w1"), Err(Error::Refused(_))));
        assert!(matches!(
            l.review_approve("t1", "w1", None),
            Err(Error::Refused(_))
        ));
        // Not awaiting approval.
        assert!(matches!(
            l.review_approve("t2", "r1", None),
            Err(Error::Refused(_))
        ));
        // A reason is required.
        assert!(matches!(
            l.review_reject("t1", "r1", "  "),
            Err(Error::Invalid(_))
        ));
        // Claimed by another reviewer.
        l.review_next("r2").unwrap();
        let e = l.review_approve("t1", "r1", None).unwrap_err();
        assert!(e.to_string().contains("being reviewed by r2"), "{e}");
        assert!(l.review_next("r1").unwrap().is_none());
        assert_eq!(
            l.get_task("t1").unwrap().status,
            TaskStatus::Approval,
            "refusals change nothing"
        );
    }
}
