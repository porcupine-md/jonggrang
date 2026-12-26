//! `task_note`: a checkpoint note on a task (what is done, files touched,
//! what is left, how to verify). The board asks for one when the holder's
//! context reaches `watchdog.context_checkpoint` %; agents may write one any
//! time. The latest note is shown by `task_next`, `task_current` and
//! `task_get` (as `checkpoint`), and `task_handoff` reuses it when it gets no
//! note. Storage is `jg_core::task` (not on the `Ledger` trait), so this
//! opens `SqliteLedger` on the server ledger's root.
use crate::{fmt_err, opt_str, req_str, tool, Server, ToolOut};
use jg_core::task::TaskNote;
use jg_core::SqliteLedger;
use jg_proto::Role;
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![tool(
        "task_note",
        "Write a checkpoint note on your current task: what is done, the files touched, what is left, how to verify. The latest note is shown to whoever holds the task next (task_next, task_get), and task_handoff without a note reuses it. Call it when the board asks (context filling up) or any time; each call replaces the shown note.",
        json!({
            "text": {"type": "string", "description": "The checkpoint: done so far, files touched, what is left, how to verify. A few short lines."},
            "id": {"type": "string", "description": "Task id. Omit for your current task (the lead may name any unfinished task)."}
        }),
        &["text"],
    )]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "task_note" => task_note(srv, args),
        _ => return None,
    })
}

/// The project's SQLite ledger, only when its database exists (never
/// creates one, e.g. under a test's fake root).
pub(crate) fn sqlite(srv: &Server) -> Option<SqliteLedger> {
    let root = srv.ledger.root();
    if root.as_os_str().is_empty() || !jg_core::db_path(root).exists() {
        return None;
    }
    SqliteLedger::open(root).ok()
}

/// The latest checkpoint note of task `id`, if the ledger has one.
pub(crate) fn latest(srv: &Server, id: &str) -> Option<TaskNote> {
    sqlite(srv)?.task_note(id).ok().flatten()
}

/// A note as the `checkpoint` value of a task's JSON.
pub(crate) fn note_json(srv: &Server, n: &TaskNote) -> Value {
    let by = jg_proto::AgentNames::of(srv.ledger).name(&n.by).to_string();
    json!({"by": by, "at": n.at, "text": n.text})
}

fn task_note(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let text = req_str(args, "text")?;
    let me = srv.me_id()?;
    let t = match opt_str(args, "id")? {
        Some(id) => srv.ledger.get_task(&id).map_err(fmt_err)?,
        None => srv.current(srv.me()?)?,
    };
    let lead = srv.id.role == Some(Role::Lead);
    if t.assignee.as_deref() != Some(me.as_str()) && !lead {
        return Err(format!(
            "task_note refused: task {} is not yours; only its holder (or the lead) notes it",
            t.id
        ));
    }
    let l = sqlite(srv).ok_or("task_note: the project ledger is not available")?;
    l.add_task_note(&t.id, &me, &text).map_err(fmt_err)?;
    Ok(format!(
        "checkpoint note stored on task {}. Whoever holds it next sees it (task_next, task_get); \
         task_handoff without a note reuses it. Keep working.",
        t.id
    ))
}
