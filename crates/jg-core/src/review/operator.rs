//! Approve or reject an `approval` task as the operator (`jonggrang mcp
//! --operator`, docs/operator-mcp.md): a person's authority over the
//! team, not a reviewer agent's. The task leaves `approval` at once, whatever
//! lanes it was waiting on.
use super::tx_clear;
use crate::{tx_emit, tx_get_task, tx_set, SqliteLedger};
use jg_proto::*;
use serde_json::json;

fn tx_awaiting(tx: &rusqlite::Transaction, id: &str) -> Result<Task> {
    let t = tx_get_task(tx, id)?;
    if t.status != TaskStatus::Approval {
        return Err(Error::Refused(format!(
            "task {id} is {}, not awaiting approval",
            t.status.as_str()
        )));
    }
    Ok(t)
}

impl SqliteLedger {
    /// Approve task `id` (in `approval`) for `by` (a label such as
    /// `operator`): it becomes `done`, every lane counted as approved.
    pub fn operator_approve(&self, id: &str, by: &str, note: Option<&str>) -> Result<Task> {
        self.write(|tx| {
            let t = tx_awaiting(tx, id)?;
            tx_clear(tx, id)?;
            tx_set(
                tx,
                id,
                TaskStatus::Done,
                t.assignee.as_deref(),
                t.note.as_deref(),
            )?;
            tx_emit(
                tx,
                "review.approved",
                Some(id),
                Some(by),
                &json!({ "lane": "all", "note": note, "operator": true }),
            )?;
            tx_emit(
                tx,
                "task.done",
                Some(id),
                t.assignee.as_deref(),
                &json!({ "commit": t.note, "approved_by": by, "note": note }),
            )?;
            tx_get_task(tx, id)
        })
    }

    /// Reject task `id` (in `approval`) for `by` with `reason`: it is
    /// queued again for its assignee, its commit kept.
    pub fn operator_reject(&self, id: &str, by: &str, reason: &str) -> Result<Task> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a rejection needs a reason".into()));
        }
        self.write(|tx| {
            let t = tx_awaiting(tx, id)?;
            tx_clear(tx, id)?;
            let note = format!("review rejected by {by}: {reason}");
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
                &json!({ "rejected_by": by, "lane": "all", "reason": reason, "commit": t.note }),
            )?;
            tx_get_task(tx, id)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteLedger;
    use jg_proto::*;

    fn approval_task(l: &SqliteLedger) -> Task {
        let t = l
            .add_task(NewTask {
                id: None,
                title: "x".into(),
                goal: String::new(),
                role: Role::Worker,
                paths: vec![],
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
            })
            .unwrap();
        l.write(|tx| crate::tx_set(tx, &t.id, TaskStatus::Approval, Some("a1"), Some("abc123")))
            .unwrap();
        l.get_task(&t.id).unwrap()
    }

    #[test]
    fn operator_approves_and_rejects_without_a_reviewer_agent() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        let t = approval_task(&l);
        let done = l.operator_approve(&t.id, "operator", Some("ok")).unwrap();
        assert_eq!(done.status, TaskStatus::Done);
        assert!(l.operator_approve(&t.id, "operator", None).is_err());

        let t2 = approval_task(&l);
        assert!(l.operator_reject(&t2.id, "operator", " ").is_err());
        let back = l.operator_reject(&t2.id, "operator", "redo it").unwrap();
        assert_eq!(back.status, TaskStatus::Queued);
        assert_eq!(back.assignee.as_deref(), Some("a1"));
        assert!(back.note.unwrap().contains("redo it"));
    }
}
