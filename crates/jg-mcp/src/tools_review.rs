//! Review flow tools for reviewers: `review_next` (claim one review lane of
//! a task awaiting approval: the reviewer's focus), `review_approve` (the
//! lane is approved; the task is done once every lane it needs is) and
//! `review_reject` (-> back to its previous assignee, with a link message;
//! every lane's approval is cleared). Reviewers act in their lane; the
//! lead (and the human at the terminal, and the operator) approves or
//! rejects the whole task; anyone else is refused ([`authority`]). A task
//! awaits approval only while some lane it needs has a live reviewer;
//! otherwise a passed gate makes it done at once.
//!
//! The pub functions ([`authority`], [`next`], [`approve`], [`reject`],
//! [`awaiting`] and their `*_json` forms) are the one code path behind
//! these tools, the operator MCP's review tools and `jonggrang review`.
use crate::{fmt_err, opt_str, req_str, tool, Server, ToolOut};
use jg_proto::{AgentNames, Inbox, Ledger, Role, Task, TaskStatus};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![
        tool(
            "review_next",
            "Reviewers and the lead: claim the next task awaiting approval in your review lane (your focus: code, security, …; its gate passed and its commit is made). Returns the task and lane (your existing claim if you have one) and the command to see its change; the lead gets the oldest one, unclaimed. Then call review_approve or review_reject.",
            json!({}),
            &[],
        ),
        tool(
            "review_approve",
            "Reviewers and the lead: approve your lane of a task awaiting approval. The task becomes done (dependents may start) once every lane it needs is approved. The lead approves every lane at once (no lane).",
            json!({
                "task": {"type": "string", "description": "Task id, e.g. \"t3\"."},
                "lane": {"type": "string", "description": "Review lane; must be your focus. Omit for your focus."},
                "note": {"type": "string", "description": "Optional remark, recorded with the approval."},
            }),
            &["task"],
        ),
        tool(
            "review_reject",
            "Reviewers and the lead: reject a task awaiting approval in your lane (the lead: the whole task, no lane). It goes back to the queue for its previous assignee with your reason as its note (every lane's approval is cleared: the next commit is reviewed again), and that agent gets a link message.",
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

/// Who reviews, and with what authority (the same rules for the team MCP
/// tools, the operator MCP and `jonggrang review`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reviewer {
    /// A reviewer agent (its id): it works one lane, its focus.
    Lane(String),
    /// The lead's authority, with a label: an agent with role lead (its
    /// id), the human at the terminal ([`HUMAN`]) or the operator. It
    /// approves or rejects the whole task, whatever lanes it waits on.
    Lead(String),
}

impl Reviewer {
    /// The agent id or label recorded as the reviewer.
    pub fn id(&self) -> &str {
        match self {
            Reviewer::Lane(s) | Reviewer::Lead(s) => s,
        }
    }
}

/// Label of the human at the terminal (no `JG_AGENT`): counts as lead.
pub const HUMAN: &str = "human";

/// The authority of `agent` (an agent id; `None` = the human at the
/// terminal) with role `role` for `action`: reviewers review their lane,
/// the lead and the human the whole task; anyone else is refused.
pub fn authority(
    agent: Option<&str>,
    role: Option<Role>,
    action: &str,
) -> std::result::Result<Reviewer, String> {
    match (agent, role) {
        (None, _) => Ok(Reviewer::Lead(HUMAN.into())),
        (Some(a), Some(Role::Reviewer)) => Ok(Reviewer::Lane(a.into())),
        (Some(a), Some(Role::Lead)) => Ok(Reviewer::Lead(a.into())),
        _ => Err(format!(
            "{action} refused: only reviewers or the lead may review tasks"
        )),
    }
}

fn authority_of(srv: &Server, tool: &str) -> std::result::Result<Reviewer, String> {
    let role = srv.id.role;
    let me = match role {
        Some(Role::Reviewer | Role::Lead) => srv.me_id()?,
        _ => String::new(),
    };
    authority(Some(&me), role, tool)
}

/// How a reviewer sees a task's change.
pub fn diff_cmd(id: &str) -> String {
    format!("jonggrang diff {id}")
}

/// What [`next`] found: a task to review and, for a reviewer, the lane it
/// claimed (the lead claims nothing: `lane` is `None`).
#[derive(Debug, Clone)]
pub struct Next {
    pub task: Task,
    pub lane: Option<String>,
}

/// The next review: a reviewer claims one (task, lane) of its focus (its
/// existing claim if it has one); the lead gets the oldest task awaiting
/// approval, unclaimed.
pub fn next(ledger: &dyn Ledger, who: &Reviewer) -> std::result::Result<Option<Next>, String> {
    match who {
        Reviewer::Lane(me) => {
            Ok(ledger
                .review_next_lane(me)
                .map_err(fmt_err)?
                .map(|(task, lane)| Next {
                    task,
                    lane: Some(lane),
                }))
        }
        Reviewer::Lead(_) => Ok(ledger
            .list_tasks(Some(TaskStatus::Approval))
            .map_err(fmt_err)?
            .into_iter()
            .min_by_key(|t| t.updated_at)
            .map(|task| Next { task, lane: None })),
    }
}

/// What [`approve`] did: the task after it, the lane approved (`None`: all,
/// the lead's approval) and the lanes still open.
#[derive(Debug, Clone)]
pub struct Approved {
    pub task: Task,
    /// The lane given (`None`: the reviewer's focus, or all lanes).
    pub lane: Option<String>,
    /// The lead's approval: every lane at once.
    pub all: bool,
    pub open: Vec<String>,
}

/// Approve task `id`: a reviewer its lane (`lane`, default its focus), the
/// lead the whole task (no `lane`). A blank note is no note.
pub fn approve(
    ledger: &dyn Ledger,
    who: &Reviewer,
    id: &str,
    lane: Option<&str>,
    note: Option<&str>,
) -> std::result::Result<Approved, String> {
    let note = note.filter(|n| !n.trim().is_empty());
    let task = match who {
        Reviewer::Lane(me) => ledger
            .review_approve_lane(id, me, lane, note)
            .map_err(fmt_err)?,
        Reviewer::Lead(by) => {
            if let Some(l) = lane {
                return Err(format!(
                    "the lead approves the whole task, not lane {l}: omit the lane"
                ));
            }
            ledger.lead_approve(id, by, note).map_err(fmt_err)?
        }
    };
    let open = if task.status == TaskStatus::Approval {
        ledger
            .review_lanes(&task.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|l| !l.approved)
            .map(|l| l.lane)
            .collect()
    } else {
        vec![]
    };
    Ok(Approved {
        task,
        lane: lane.map(str::to_string),
        all: matches!(who, Reviewer::Lead(_)),
        open,
    })
}

/// What [`reject`] did: the task after it, and whether its previous
/// assignee was told (`told`, its name) or telling failed (`tell_error`).
#[derive(Debug, Clone)]
pub struct Rejected {
    pub task: Task,
    pub told: Option<String>,
    pub tell_error: Option<String>,
}

/// Reject task `id` with `reason`: back to the queue for its previous
/// assignee, who gets a link message from the reviewer.
pub fn reject(
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    who: &Reviewer,
    id: &str,
    lane: Option<&str>,
    reason: &str,
) -> std::result::Result<Rejected, String> {
    if reason.trim().is_empty() {
        return Err("a rejection needs a reason".into());
    }
    let task = match who {
        Reviewer::Lane(me) => ledger
            .review_reject_lane(id, me, lane, reason)
            .map_err(fmt_err)?,
        Reviewer::Lead(by) => {
            if let Some(l) = lane {
                return Err(format!(
                    "the lead rejects the whole task, not lane {l}: omit the lane"
                ));
            }
            ledger.lead_reject(id, by, reason).map_err(fmt_err)?
        }
    };
    let (mut told, mut tell_error) = (None, None);
    if let Some(a) = &task.assignee {
        match inbox.send(who.id(), a, &reject_message(&task, reason)) {
            Ok(_) => told = Some(AgentNames::of(ledger).name(a).to_string()),
            Err(e) => tell_error = Some(e.to_string()),
        }
    }
    Ok(Rejected {
        task,
        told,
        tell_error,
    })
}

/// Tasks awaiting approval, oldest first, as JSON: id, title, assignee
/// (by name), commit and lanes ({lane, approved, reviewer, since}: since is
/// the unix seconds of the claim or approval, null while open).
pub fn awaiting(ledger: &dyn Ledger) -> std::result::Result<Vec<Value>, String> {
    let names = AgentNames::of(ledger);
    let mut tasks = ledger
        .list_tasks(Some(TaskStatus::Approval))
        .map_err(fmt_err)?;
    tasks.sort_by_key(|t| t.updated_at);
    Ok(tasks
        .iter()
        .map(|t| {
            let lanes: Vec<Value> = ledger
                .review_lanes(&t.id)
                .unwrap_or_default()
                .iter()
                .map(|s| {
                    json!({"lane": s.lane, "approved": s.approved,
                           "reviewer": s.reviewer.as_deref().map(|r| names.name(r)),
                           "since": (s.since > 0).then_some(s.since)})
                })
                .collect();
            json!({"task": t.id, "title": t.title,
                   "assignee": t.assignee.as_deref().map(|a| names.name(a)),
                   "commit": t.note, "lanes": lanes})
        })
        .collect())
}

/// [`Next`] as JSON: {task, lane, claimed, diff} (`task` null: nothing).
pub fn next_json(ledger: &dyn Ledger, n: Option<&Next>) -> Value {
    match n {
        None => json!({"task": null}),
        Some(n) => {
            let mut task = crate::task_json(&n.task);
            if let Some(a) = &n.task.assignee {
                let names = AgentNames::of(ledger);
                task["assignee"] = json!(names.name(a));
            }
            json!({"task": task, "lane": n.lane, "claimed": n.lane.is_some(),
                   "diff": diff_cmd(&n.task.id)})
        }
    }
}

/// [`Approved`] as JSON: {task, status, lane, open}; `lane` is "all" for
/// the lead, null for a reviewer's focus.
pub fn approved_json(a: &Approved) -> Value {
    json!({"task": a.task.id, "status": a.task.status.as_str(),
           "lane": if a.all { Some("all") } else { a.lane.as_deref() },
           "open": a.open})
}

/// [`Rejected`] as JSON: {task, status, assignee, told, tell_error}.
pub fn rejected_json(ledger: &dyn Ledger, r: &Rejected) -> Value {
    let names = AgentNames::of(ledger);
    json!({"task": r.task.id, "status": r.task.status.as_str(),
           "assignee": r.task.assignee.as_deref().map(|a| names.name(a)),
           "told": r.told, "tell_error": r.tell_error})
}

fn review_next(srv: &Server) -> ToolOut {
    let who = authority_of(srv, "review_next")?;
    let Some(n) = next(srv.ledger, &who)? else {
        return Ok(
            "No task is awaiting approval in your lane. End your turn: you are prompted when one is."
                .into(),
        );
    };
    let t = &n.task;
    let Some(lane) = n.lane.as_deref() else {
        return Ok(format!(
            "Oldest task awaiting approval: {id} (not claimed: the lead reviews whole tasks).\n{task}\nSee its change: `{diff}` (bash), then call review_approve {{task: \"{id}\"}} or review_reject {{task: \"{id}\", reason}}.",
            id = t.id,
            task = crate::pretty(&srv.task_json(t)),
            diff = diff_cmd(&t.id),
        ));
    };
    if lane == jg_hook::review_guard::SECURITY_LANE {
        return Ok(format!(
            "Claimed review of task {id} (lane {lane}).\n{task}\n{steps}",
            id = t.id,
            task = crate::pretty(&srv.task_json(t)),
            steps = jg_hook::review_guard::security_steps(
                &t.id,
                &srv.ledger
                    .get_agent(who.id())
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
        task = crate::pretty(&srv.task_json(t)),
        diff = diff_cmd(&t.id),
    ))
}

/// One line saying what [`approve`] did.
pub fn approved_text(a: &Approved) -> String {
    let what = match (&a.lane, a.all) {
        (_, true) => "approved (every lane)".to_string(),
        (Some(l), _) => format!("approved lane {l}"),
        (None, _) => "approved".to_string(),
    };
    let rest = if a.open.is_empty() {
        String::new()
    } else {
        format!(" (waiting on lane {})", a.open.join(", "))
    };
    format!(
        "{what}: task {} is now {}{rest}.",
        a.task.id,
        a.task.status.as_str()
    )
}

/// One line saying what [`reject`] did.
pub fn rejected_text(r: &Rejected) -> String {
    let told = match (&r.told, &r.tell_error) {
        (Some(n), _) => format!(" {n} was told."),
        (None, Some(e)) => format!(" Telling its assignee failed ({e}): message them yourself."),
        _ => String::new(),
    };
    format!(
        "rejected: task {} is {} again.{told}",
        r.task.id,
        r.task.status.as_str()
    )
}

fn review_approve(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let who = authority_of(srv, "review_approve")?;
    let id = req_str(args, "task")?;
    let note = opt_str(args, "note")?;
    let lane = opt_str(args, "lane")?;
    let a = approve(srv.ledger, &who, &id, lane.as_deref(), note.as_deref())?;
    Ok(format!("{} Call review_next for more.", approved_text(&a)))
}

fn review_reject(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let who = authority_of(srv, "review_reject")?;
    let id = req_str(args, "task")?;
    let reason = req_str(args, "reason")?;
    let lane = opt_str(args, "lane")?;
    let r = reject(srv.ledger, srv.inbox, &who, &id, lane.as_deref(), &reason)?;
    Ok(format!("{} Call review_next for more.", rejected_text(&r)))
}

/// The link message a rejected task's previous assignee gets.
pub fn reject_message(t: &Task, reason: &str) -> String {
    format!(
        "Review rejected task {id} ({title}): {reason}\nIt is queued for you again (its commit stays). Call task_next to take it back, fix it, and task_done.",
        id = t.id,
        title = t.title,
        reason = reason.trim()
    )
}
