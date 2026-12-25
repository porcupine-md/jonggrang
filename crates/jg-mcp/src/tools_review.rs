//! Review flow tools for reviewers: `review_next` (claim one review lane of
//! a task awaiting approval: the reviewer's focus), `review_approve` (the
//! lane is approved; the task is done once every lane it needs is) and
//! `review_reject` (-> back to its previous assignee, with a link message;
//! every lane's approval is cleared). Only agents with role reviewer may
//! call them. A task awaits approval only while some lane it needs has a
//! live reviewer; otherwise a passed gate makes it done at once.
use crate::{fmt_err, opt_str, req_str, tool, Server, ToolOut};
use jg_proto::{AgentNames, Role, Task};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![
        tool(
            "review_next",
            "Reviewers only: claim the next task awaiting approval in your review lane (your focus: code, security, …; its gate passed and its commit is made). Returns the task and lane (your existing claim if you have one) and the command to see its change. Then call review_approve or review_reject.",
            json!({}),
            &[],
        ),
        tool(
            "review_approve",
            "Reviewers only: approve your lane of a task awaiting approval. The task becomes done (dependents may start) once every lane it needs is approved.",
            json!({
                "task": {"type": "string", "description": "Task id, e.g. \"t3\"."},
                "lane": {"type": "string", "description": "Review lane; must be your focus. Omit for your focus."},
                "note": {"type": "string", "description": "Optional remark, recorded with the approval."},
            }),
            &["task"],
        ),
        tool(
            "review_reject",
            "Reviewers only: reject a task awaiting approval in your lane. It goes back to the queue for its previous assignee with your reason as its note (every lane's approval is cleared: the next commit is reviewed again), and that agent gets a link message.",
            json!({
                "task": {"type": "string", "description": "Task id, e.g. \"t3\"."},
                "lane": {"type": "string", "description": "Review lane; must be your focus. Omit for your focus."},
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
    let Some((t, lane)) = srv.ledger.review_next_lane(&me).map_err(fmt_err)? else {
        return Ok(
            "No task is awaiting approval in your lane. End your turn: you are prompted when one is."
                .into(),
        );
    };
    if lane == jg_hook::review_guard::SECURITY_LANE {
        return Ok(format!(
            "Claimed review of task {id} (lane {lane}).\n{task}\n{steps}",
            id = t.id,
            task = crate::pretty(&srv.task_json(&t)),
            steps = jg_hook::review_guard::security_steps(
                &t.id,
                &srv.ledger
                    .get_agent(&me)
                    .map(|a| a.kind)
                    .unwrap_or_default(),
            ),
        ));
    }
    Ok(format!(
        "Claimed review of task {id} (lane {lane}).\n{task}\nSee its change: `{diff}` (bash). Check it against the goal{focus}, then call review_approve {{task: \"{id}\"}} or review_reject {{task: \"{id}\", reason}}.",
        id = t.id,
        focus = if lane == jg_proto::DEFAULT_LANE {
            String::new()
        } else {
            format!(" from the {lane} side")
        },
        task = crate::pretty(&srv.task_json(&t)),
        diff = diff_cmd(&t.id),
    ))
}

fn review_approve(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = reviewer_only(srv, "review_approve")?;
    let id = req_str(args, "task")?;
    let note = opt_str(args, "note")?;
    let lane = opt_str(args, "lane")?;
    let t = srv
        .ledger
        .review_approve_lane(
            &id,
            &me,
            lane.as_deref(),
            note.as_deref().filter(|n| !n.trim().is_empty()),
        )
        .map_err(fmt_err)?;
    let open: Vec<String> = srv
        .ledger
        .review_lanes(&t.id)
        .unwrap_or_default()
        .into_iter()
        .filter(|l| !l.approved)
        .map(|l| l.lane)
        .collect();
    let what = match &lane {
        Some(l) => format!("approved lane {l}"),
        None => "approved".to_string(),
    };
    let rest = if open.is_empty() {
        String::new()
    } else {
        format!(" (waiting on lane {})", open.join(", "))
    };
    Ok(format!(
        "{what}: task {} is now {}{rest}. Call review_next for more.",
        t.id,
        t.status.as_str()
    ))
}

fn review_reject(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = reviewer_only(srv, "review_reject")?;
    let id = req_str(args, "task")?;
    let reason = req_str(args, "reason")?;
    let lane = opt_str(args, "lane")?;
    let t = srv
        .ledger
        .review_reject_lane(&id, &me, lane.as_deref(), &reason)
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
