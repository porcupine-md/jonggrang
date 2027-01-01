//! Operator tools for lease requests (docs/operator-mcp.md): list the open
//! requests of a project (`lease_requests`) and answer one for the holder,
//! as the user: release the lease (`lease_release`, the agent tool's
//! semantics, `commit: true` included) or keep it (`lease_keep`). The
//! requester, and the holder, are told over the link bus; the ledger
//! records `lease.released` / `lease.kept`.
use crate::operator::{Operator, ToolSpec, OPERATOR};
use crate::operator_agents::opt_bool;
use crate::operator_tools::{board, Board};
use crate::{fmt_err, opt_str, pretty, req_str, tool, ToolOut};
use jg_core::leasereq::LeaseRequest;
use jg_proto::{AgentNames, Inbox, Ledger, TaskStatus};
use serde_json::{json, Map, Value};

fn with_project(props: Value) -> Value {
    let mut p = props;
    if let Value::Object(o) = &mut p {
        o.insert(
            "project".into(),
            json!({"type": "string", "description": "Project name (as projects_list shows it) or root path. Optional when only one project is in scope."}),
        );
    }
    p
}

/// This module's tools.
pub fn defs() -> Vec<ToolSpec> {
    let s = |p: &str| json!({"type": "string", "description": p});
    vec![
        ToolSpec {
            name: "lease_requests",
            read_only: true,
            def: tool(
                "lease_requests",
                "A project's open lease requests (an agent asked the task leasing a file to release it), oldest first. Answer one with lease_release or lease_keep.",
                with_project(json!({})),
                &[],
            ),
        },
        ToolSpec {
            name: "lease_release",
            read_only: false,
            def: tool(
                "lease_release",
                "Release lease globs of a running task for its holder, as the user: every lease glob `glob` covers. Open requests for the freed paths are answered and their requesters told; the holder is told too. Refused, releasing nothing, when the task touched files there, unless commit is true (their change is committed first as a partial commit).",
                with_project(json!({
                    "task": s("The task holding the lease (claimed, running or waiting)."),
                    "glob": s("One of its lease globs (as team_status leases show them), or a broader glob covering several."),
                    "commit": {"type": "boolean", "description": "Hand off touched files: commit the task's change to them now (partial commit, no gate), then release. Default false. Needs the user's confirm in control mode."}
                })),
                &["task", "glob"],
            ),
        },
        ToolSpec {
            name: "lease_keep",
            read_only: false,
            def: tool(
                "lease_keep",
                "Decline an open lease request for its holder, as the user: the holder keeps its lease and the requester is told why over the link bus.",
                with_project(json!({
                    "request_id": {"type": "integer", "description": "The request's id (lease_requests)."},
                    "reason": s("Why the holder keeps it (the requester is told).")
                })),
                &["request_id", "reason"],
            ),
        },
    ]
}

/// Why `tool` needs the user's confirm in control mode, if it does.
pub fn confirm_reason(tool: &str, args: &Map<String, Value>) -> Option<&'static str> {
    (tool == "lease_release" && args.get("commit").and_then(Value::as_bool) == Some(true))
        .then_some("commits a running task's change as a partial commit")
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "lease_requests" => board(op, args, lease_requests),
        "lease_release" => lease_release(op, args),
        "lease_keep" => board(op, args, |p| lease_keep(p, args)),
        _ => return None,
    })
}

fn req_json(r: &LeaseRequest, names: &AgentNames) -> Value {
    json!({
        "id": r.id,
        "path": r.path,
        "reason": r.reason,
        "from_task": r.from_task,
        "from_agent": names.name(&r.from_agent),
        "to_task": r.to_task,
        "to_agent": names.name(&r.to_agent),
        "glob": r.glob,
        "at": r.created_at,
    })
}

fn lease_requests(p: &Board) -> ToolOut {
    let list = p.ledger.open_lease_requests().map_err(fmt_err)?;
    let names = AgentNames::of(&p.ledger);
    let reqs: Vec<Value> = list.iter().map(|r| req_json(r, &names)).collect();
    Ok(pretty(&json!({
        "project": p.root.display().to_string(),
        "requests": reqs,
    })))
}

/// Store a link message from the operator for agent id `to`.
fn tell(p: &Board, to: &str, body: &str) -> Result<(), String> {
    p.inbox
        .send(OPERATOR, to, body)
        .map(|_| ())
        .map_err(fmt_err)
}

fn lease_release(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let task = req_str(args, "task")?;
    let glob = req_str(args, "glob")?;
    let commit = opt_bool(args, "commit")?.unwrap_or(false);
    board(op, args, |p| {
        let t = p.ledger.get_task(&task).map_err(fmt_err)?;
        if !matches!(
            t.status,
            TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting
        ) {
            return Err(format!(
                "task {task} is {}: only a claimed, running or waiting task's lease can be released for its holder",
                t.status.as_str()
            ));
        }
        let holder = t
            .assignee
            .clone()
            .ok_or_else(|| format!("task {task} has no holder"))?;
        match p.ledger.current_task(&holder).map_err(fmt_err)? {
            Some(c) if c.id == task => {}
            _ => return Err(format!("task {task} is not its holder's current task")),
        }
        if commit {
            op.confirm("lease_release", confirm_reason("lease_release", args))?;
        }
        // The core refusals speak to the holder ("your task …").
        let refusal = |e: jg_proto::Error| fmt_err(e).replace("your task", "the task");
        let (rel, partial, paths) = if commit {
            let h = p
                .ledger
                .release_lease_commit(&holder, &glob)
                .map_err(refusal)?;
            (h.released, h.commit, h.paths)
        } else {
            let r = p.ledger.release_lease(&holder, &glob).map_err(refusal)?;
            (r, None, vec![])
        };
        let names = AgentNames::of(&p.ledger);
        let globs: Vec<String> = rel.globs.iter().map(|g| format!("`{g}`")).collect();
        let mut answered = Vec::new();
        for r in &rel.answered {
            let body = format!(
                "lease_request #{} answered: the user released `{}` of task {} for {}, so it no \
                 longer covers `{}`. Edit it now (your lease extends on the first edit).",
                r.id,
                r.glob,
                rel.task_id,
                names.name(&r.to_agent),
                r.path
            );
            tell(p, &r.from_agent, &body)?;
            answered.push(r.id);
        }
        let mut body = format!(
            "The user released {} of your task {task} (operator lease_release); do not edit \
             files there any more.",
            globs.join(", ")
        );
        if let Some(c) = &partial {
            body.push_str(&format!(
                " Partial commit {} holds your change to {}; it is no longer in your task's touched list.",
                &c[..c.len().min(10)],
                paths.join(", ")
            ));
        }
        tell(p, &holder, &body)?;
        Ok(pretty(&json!({
            "released": true,
            "task": rel.task_id,
            "holder": names.name(&holder),
            "globs": rel.globs,
            "commit": partial,
            "paths": paths,
            "answered": answered,
        })))
    })
}

fn request_id(args: &Map<String, Value>) -> Result<i64, String> {
    match args.get("request_id") {
        None | Some(Value::Null) => Err("missing required argument `request_id`".into()),
        Some(v) => v
            .as_i64()
            .ok_or_else(|| "request_id must be a whole number".into()),
    }
}

fn lease_keep(p: &Board, args: &Map<String, Value>) -> ToolOut {
    let id = request_id(args)?;
    let reason = opt_str(args, "reason")?.unwrap_or_default();
    if reason.trim().is_empty() {
        return Err("missing required argument `reason`".into());
    }
    let r = p
        .ledger
        .keep_lease_request(id, OPERATOR, &reason)
        .map_err(fmt_err)?;
    let names = AgentNames::of(&p.ledger);
    let holder = names.name(&r.to_agent).to_string();
    tell(
        p,
        &r.from_agent,
        &format!(
            "lease_request #{id} declined: the user keeps `{}` leased to task {} ({holder}). \
             Reason: {}. Keep working within your own paths, or task_wait {{path: \"{}\"}} to \
             sleep until it is free.",
            r.glob,
            r.to_task,
            reason.trim(),
            r.path
        ),
    )?;
    tell(
        p,
        &r.to_agent,
        &format!(
            "lease_request #{id} from {} for `{}` was declined by the user for you: you keep \
             `{}`; no need to answer it.",
            names.name(&r.from_agent),
            r.path,
            r.glob
        ),
    )?;
    Ok(pretty(&json!({
        "kept": true,
        "request": req_json(&r, &names),
        "reason": reason.trim(),
    })))
}
