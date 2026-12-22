//! Review flow tools for reviewers: `review_next` (claim a task awaiting
//! approval), `review_approve` (-> done) and `review_reject` (-> back to its
//! previous assignee, with a link message). Only agents with role reviewer
//! may call them. A task awaits approval only while the team has a live
//! reviewer; otherwise a passed gate makes it done at once.
use crate::{fmt_err, opt_str, req_str, tool, Server, ToolOut};
use jg_proto::{AgentNames, Role, Task};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![
        tool(
            "review_next",
            "Reviewers only: claim the next task awaiting approval (its gate passed and its commit is made). Returns the task (your existing claim if you have one) and the command to see its change. Then call review_approve or review_reject.",
            json!({}),
            &[],
        ),
        tool(
            "review_approve",
            "Reviewers only: approve a task awaiting approval; it becomes done (dependents may start).",
            json!({
                "task": {"type": "string", "description": "Task id, e.g. \"t3\"."},
                "note": {"type": "string", "description": "Optional remark, recorded with the approval."},
            }),
            &["task"],
        ),
        tool(
            "review_reject",
            "Reviewers only: reject a task awaiting approval. It goes back to the queue for its previous assignee with your reason as its note, and that agent gets a link message.",
            json!({
                "task": {"type": "string", "description": "Task id, e.g. \"t3\"."},
                "reason": {"type": "string", "description": "What is wrong and what must change. Be concrete: the assignee works from this."},
            }),
            &["task", "reason"],
        ),
    ]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "review_next" => review_next(srv),
        "review_approve" => review_approve(srv, args),
        "review_reject" => review_reject(srv, args),
        _ => return None,
    })
}

fn reviewer_only(srv: &Server, tool: &str) -> std::result::Result<String, String> {
    if srv.id.role != Some(Role::Reviewer) {
        return Err(format!("{tool} refused: only reviewers may review tasks"));
    }
    srv.me_id()
}

/// How a reviewer sees a task's change.
pub(crate) fn diff_cmd(id: &str) -> String {
    format!("jonggrang diff {id}")
}

fn review_next(srv: &Server) -> ToolOut {
    let me = reviewer_only(srv, "review_next")?;
    let Some(t) = srv.ledger.review_next(&me).map_err(fmt_err)? else {
        return Ok(
            "No task is awaiting approval. End your turn: you are prompted when one is.".into(),
        );
    };
    Ok(format!(
        "Claimed review of task {id}.\n{task}\nSee its change: `{diff}` (bash). Check it against the goal, then call review_approve {{task: \"{id}\"}} or review_reject {{task: \"{id}\", reason}}.",
        id = t.id,
        task = crate::pretty(&srv.task_json(&t)),
        diff = diff_cmd(&t.id),
    ))
}

fn review_approve(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = reviewer_only(srv, "review_approve")?;
    let id = req_str(args, "task")?;
    let note = opt_str(args, "note")?;
    let t = srv
        .ledger
        .review_approve(&id, &me, note.as_deref().filter(|n| !n.trim().is_empty()))
        .map_err(fmt_err)?;
    Ok(format!(
        "approved: task {} is now {}. Call review_next for more.",
        t.id,
        t.status.as_str()
    ))
}

fn review_reject(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = reviewer_only(srv, "review_reject")?;
    let id = req_str(args, "task")?;
    let reason = req_str(args, "reason")?;
    let t = srv
        .ledger
        .review_reject(&id, &me, &reason)
        .map_err(fmt_err)?;
    let told = match &t.assignee {
        Some(a) => match srv.inbox.send(&me, a, &reject_message(&t, &reason)) {
            Ok(_) => format!(" {} was told.", AgentNames::of(srv.ledger).name(a)),
            Err(e) => format!(" Telling its assignee failed ({e}): link_send them yourself."),
        },
        None => String::new(),
    };
    Ok(format!(
        "rejected: task {} is {} again.{told} Call review_next for more.",
        t.id,
        t.status.as_str()
    ))
}

/// The link message a rejected task's previous assignee gets.
pub(crate) fn reject_message(t: &Task, reason: &str) -> String {
    format!(
        "Review rejected task {id} ({title}): {reason}\nIt is queued for you again (its commit stays). Call task_next to take it back, fix it, and task_done.",
        id = t.id,
        title = t.title,
        reason = reason.trim()
    )
}
