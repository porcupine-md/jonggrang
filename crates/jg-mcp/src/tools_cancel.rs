//! `task_cancel`: the lead drops a task that is no longer needed.
//!
//! The ledger work lives in `jg_core::cancel` (the `Ledger` trait does not
//! expose it): the tool opens `jg_core::SqliteLedger` on the server ledger's
//! root, like the handoff tools. The assignee of an active task is told
//! through the server's inbox (and delivered at once when possible); the
//! lead's board update comes from the `task.cancelled` event.
use crate::{fmt_err, req_str, tool, Server, ToolOut};
use jg_core::SqliteLedger;
use jg_proto::{format_batch, AgentNames};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![tool(
        "task_cancel",
        "Cancel a task that is no longer needed. Lead only. Its leases are released, its wait ends, its assignee goes idle and is told, and queued tasks that depend on it become blocked (\"dep <id> cancelled\"). Its uncommitted memory nodes are kept: the replacement commits them, else the next task about their paths. Refused for done and approval tasks. Terminal: the id stays taken.",
        json!({
            "task": {"type": "string", "description": "Id of the task to cancel, e.g. \"pane-image-drop\"."},
            "reason": {"type": "string", "description": "Why it is dropped (shown to the assignee and on the board). A task id in it (\"replaced by x-2\") names the replacement."},
            "replaced_by": {"type": "string", "description": "Id of the task that replaces it (may be added later): it commits the cancelled task's uncommitted memory nodes."},
        }),
        &["task", "reason"],
    )]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "task_cancel" => task_cancel(srv, args),
        _ => return None,
    })
}

fn task_cancel(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    srv.lead_only("task_cancel")?;
    let id = req_str(args, "task")?;
    let reason = req_str(args, "reason")?;
    let replaced_by = args.get("replaced_by").and_then(Value::as_str);
    let me = srv.me_id()?;
    let l = SqliteLedger::open(srv.ledger.root()).map_err(fmt_err)?;
    let r = l
        .cancel_task_with(&id, &me, &reason, replaced_by)
        .map_err(fmt_err)?;
    let names = AgentNames::of(&l);
    let mut out = format!(
        "⊘ {} cancelled (was {}); {} lease(s) released.",
        r.task.id,
        r.from.as_str(),
        r.released
    );
    if let Some(a) = &r.assignee {
        let body = jg_core::cancel::assignee_notice(&r.task, names.name(&me));
        let msg = srv.inbox.send("jonggrang", &a.id, &body).map_err(fmt_err)?;
        if let Some(d) = srv.deliver {
            let _ = d(&a.id, &format_batch(std::slice::from_ref(&msg)));
        }
        out.push_str(&format!(" {} is idle now and was told.", a.name));
    }
    if !r.blocked.is_empty() {
        out.push_str(&format!(
            " Blocked (dep {} cancelled): {}.",
            r.task.id,
            r.blocked.join(", ")
        ));
    }
    if let Some(line) = jg_core::cancel::kept_memory_line(&r) {
        out.push(' ');
        out.push_str(&line);
        out.push('.');
    }
    if !r.left_dirty.is_empty() {
        out.push_str(&format!(
            " Its uncommitted changes stay in the checkout and are no longer leased: {}. \
             Give them to a task that will commit them, or have them reverted.",
            r.left_dirty.join(", ")
        ));
    }
    Ok(out)
}
