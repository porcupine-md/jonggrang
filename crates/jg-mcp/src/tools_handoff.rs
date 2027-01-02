//! Task split and handoff, callable by the current task's assignee.
//!
//! The ledger work lives in `jg_core::handoff` (the `Ledger` trait does not
//! expose it): these tools open `jg_core::SqliteLedger` on the server
//! ledger's root. The lead's board-update line and the recipient's notice
//! go through the server's inbox, like `link_send`.
use crate::{fmt_err, opt_str, req_str, str_list, tool, Server, ToolOut};
use jg_core::handoff::SplitPart;
use jg_core::SqliteLedger;
use jg_proto::{format_batch, Ledger, Role};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![
        tool(
            "task_split",
            "Split your current task. Narrows its lease to keep_paths (refused if a file the task already touched would fall outside) and queues parts as new tasks. Parts depend only on the deps you list, not on this task. Every open task that depends on this task also waits for the new parts (so e.g. a release cannot start before they land). The lead gets a board update line.",
            json!({
                "keep_paths": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Lease globs this task keeps, relative to the project root. Every file it has already touched must match one of them.",
                },
                "parts": {
                    "type": "array",
                    "description": "New queued tasks. Each object has title, goal, paths, accept, and optional deps (existing task ids).",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": {"type": "string", "description": "Short title of the new task."},
                            "goal": {"type": "string", "description": "What must be true when the new task is done."},
                            "paths": {"type": "array", "items": {"type": "string"}, "description": "Lease globs for the new task. Must not overlap keep_paths or another part."},
                            "accept": {"type": "string", "description": "Gate command for the new task, run from the project root."},
                            "deps": {"type": "array", "items": {"type": "string"}, "description": "Ids of existing tasks that must be done first. Omit to depend on nothing."}
                        },
                        "required": ["title", "goal", "paths", "accept"]
                    }
                }
            }),
            &["keep_paths", "parts"],
        ),
        tool(
            "task_handoff",
            "Give your current task up without finishing it. Uncommitted edits stay in the checkout and the touched-file list stays with the task; its leases are released at once (the uncommitted files it touched stay parked for it, so no other task takes them). note is stored and shown by task_next to the next assignee; omit it to reuse your latest checkpoint note (task_note). If to is set, that agent is offered the task first; otherwise another free agent is. Afterwards you may not claim a task until you are restarted with a fresh session: end your turn.",
            json!({
                "note": {"type": "string", "description": "What the next assignee needs to know (left as the task note; task_next shows it). Omit to reuse the task's latest checkpoint note (task_note)."},
                "to": {"type": "string", "description": "Agent id, name or alias who should get the task first. Omit to put it back on the queue for anyone."}
            }),
            &[],
        ),
    ]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "task_split" => task_split(srv, args),
        "task_handoff" => task_handoff(srv, args),
        _ => return None,
    })
}

/// The project's SQLite ledger. Refused where the root has no database:
/// opening would create one (e.g. in a test's working directory for a fake
/// ledger's empty root).
fn ledger(srv: &Server) -> Result<SqliteLedger, String> {
    let root = srv.ledger.root();
    if root.as_os_str().is_empty() || !jg_core::db_path(root).exists() {
        return Err(format!(
            "not a jonggrang project: {:?} has no ledger database",
            root
        ));
    }
    SqliteLedger::open(root).map_err(fmt_err)
}

fn tell(srv: &Server, from: &str, to: &str, body: &str) -> Result<(), String> {
    let msg = srv.inbox.send(from, to, body).map_err(fmt_err)?;
    if let Some(d) = srv.deliver {
        let _ = d(to, &format_batch(std::slice::from_ref(&msg)));
    }
    Ok(())
}

fn task_split(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    // Fail before opening the ledger so a schema probe with empty args does
    // not create a database in the process's working directory.
    if !args.contains_key("keep_paths") {
        return Err("missing required argument `keep_paths`".into());
    }
    let Some(raw_parts) = args.get("parts") else {
        return Err("missing required argument `parts`".into());
    };
    let keep = str_list(args, "keep_paths")?;
    let parts = parse_parts(raw_parts)?;
    let me = srv.me()?;
    let l = ledger(srv)?;
    let done = l.split_task(me, &keep, &parts).map_err(fmt_err)?;
    let added = if done.added.is_empty() {
        "no new tasks".to_string()
    } else {
        done.added
            .iter()
            .map(|t| format!("{} ({})", t.id, t.title))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let kept = if done.task.paths.is_empty() {
        "nothing".to_string()
    } else {
        done.task
            .paths
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out = format!("task {} now leases {kept}. Added {added}.", done.task.id);
    for (t, a) in &done.deps_added {
        out.push_str(&format!(
            " {t} depended on {} and now also waits for {}.",
            done.task.id,
            a.join(", ")
        ));
    }
    match lead_id(&l) {
        Some(id) => {
            let body = format!("[jonggrang] board update:\n- {}", done.line);
            if let Err(e) = tell(srv, "jonggrang", &id, &body) {
                out.push_str(&format!(" (warning: lead was not told: {e})"));
            }
        }
        None => out.push_str(" (no lead is registered, so no board update was sent)"),
    }
    Ok(out)
}

fn task_handoff(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let note = opt_str(args, "note")?.filter(|n| !n.trim().is_empty());
    let to = opt_str(args, "to")?;
    let me = srv.me()?;
    let l = ledger(srv)?;
    let note = match note {
        Some(n) => n,
        None => {
            let cur = srv.current(me)?;
            match l.task_note(&cur.id).map_err(fmt_err)? {
                Some(n) => n.text,
                None => {
                    return Err(format!(
                        "task_handoff needs a note: task {} has no checkpoint note (task_note) \
                         to reuse. Pass note: what is done, what is left, what failed.",
                        cur.id
                    ))
                }
            }
        }
    };
    let done = l.handoff_task(me, &note, to.as_deref()).map_err(fmt_err)?;
    if let Some(a) = &done.to {
        let body = format!(
            "{} handed you task {} without finishing it. Touched files stayed with the task; you get its leases when you claim it. Note: {}\nCall task_next — you are offered it first.",
            done.from_name, done.task.id, note.trim()
        );
        tell(srv, me, &a.id, &body)?;
        return Ok(format!(
            "handed task {} to {} (they get it first on task_next). Note stored; its leases were released (uncommitted touched files stay parked for the task). {RESTART}",
            done.task.id, a.name
        ));
    }
    Ok(format!(
        "handed task {} back to the queue. Note stored (task_next shows it to the next assignee); its leases were released and the uncommitted files it touched stay parked for the task. Uncommitted edits were left in the checkout. {RESTART}",
        done.task.id
    ))
}

/// After a handoff the giver claims nothing until restarted fresh
/// (`jg_core::fresh`).
const RESTART: &str = "Do not call task_next: you may not claim a task until you are restarted with a fresh session. End your turn now; the board restarts you.";

fn parse_parts(v: &Value) -> Result<Vec<SplitPart>, String> {
    let arr = v
        .as_array()
        .ok_or("argument `parts` must be a list of objects")?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("parts[{i}] must be an object"))?;
        let title = req_str(obj, "title").map_err(|e| format!("parts[{i}]: {e}"))?;
        let goal = opt_str(obj, "goal")?.unwrap_or_default();
        if !obj.contains_key("paths") {
            return Err(format!("parts[{i}]: missing required argument `paths`"));
        }
        let paths = str_list(obj, "paths")?;
        let accept = req_str(obj, "accept").map_err(|e| format!("parts[{i}]: {e}"))?;
        let deps = str_list(obj, "deps")?;
        out.push(SplitPart {
            title,
            goal,
            paths,
            accept,
            deps,
        });
    }
    Ok(out)
}

fn lead_id(l: &SqliteLedger) -> Option<String> {
    l.list_agents()
        .ok()
        .and_then(|all| all.into_iter().find(|a| a.role == Role::Lead).map(|a| a.id))
}
