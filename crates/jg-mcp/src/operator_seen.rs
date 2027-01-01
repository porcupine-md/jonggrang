//! Unseen state for operator clients (`notifications`, `mark_seen`).
//!
//! A pane is unseen while its agent finished and nobody looked at it
//! (candi `agent_status` `done`) or it holds an OSC 7501 done/error record
//! with `seen: false`; `mark_seen` clears both through candi's
//! `pane.mark_seen`, which emits `pane.agent_status_changed` /
//! `pane.program_status_changed`. Toasts are the `notify` tool's
//! `host.notify` lines and the board's `notify.*` ledger events; they have no
//! state of their own: a toast is seen once a `host.seen` line with
//! `notifications: true` whose scope covers it was written at or after it.
//! `mark_seen` writes that line, so it is also the event for the change.

use crate::operator::Operator;
use crate::operator_candi::{load_running, pane_target, space_arg, Space};
use crate::operator_events::{host_events_all, host_log, host_visible, op_projects, PaneExtras};
use crate::{opt_str, pretty, tool, ToolOut};
use serde_json::{json, Map, Value};

/// Default and most toasts `notifications` returns.
pub const NOTIFICATIONS_N: u64 = 50;
pub const NOTIFICATIONS_MAX: u64 = 500;

fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn flag(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

pub(crate) fn notifications_def() -> Value {
    tool(
        "notifications",
        "What the user has not looked at yet: unseen panes (an agent that finished, or an OSC 7501 done/error record, nobody has seen) and the last n toasts (the notify tool's host.notify and the board's notify.*), each with a seen flag. mark_seen marks them seen.",
        json!({
            "n": {"type": "integer", "description": "How many toasts. Default 50, at most 500."},
            "unseen_only": {"type": "boolean", "description": "Only unseen toasts. Default false."},
            "session": {"type": "string", "description": "candi session to look in (in scope). Default: the operator's own while it runs; when it is stopped, the one running session of a project in scope."},
            "project": {"type": "string", "description": "Project name or root path: look in the candi session that runs it. Not with session."}
        }),
        &[],
    )
}

pub(crate) fn mark_seen_def() -> Value {
    tool(
        "mark_seen",
        "Mark panes and/or toasts seen, as looking at them in candi would: a pane's finished status becomes idle and its done/error records seen (pane.agent_status_changed / pane.program_status_changed follow), toasts up to now become seen (a host.seen event follows). Pass pane, workspace, notifications or all.",
        json!({
            "pane": {"type": "string", "description": "One pane (see pane_list): bare, or qualified with its session (`jg-api/w1:p1`)."},
            "workspace": {"type": "string", "description": "Every unseen pane of this workspace (id or label)."},
            "notifications": {"type": "boolean", "description": "Every toast in scope up to now. Default false."},
            "all": {"type": "boolean", "description": "Every unseen pane in scope and every toast. Default false."},
            "session": {"type": "string", "description": "candi session to look in (in scope). Default: the operator's own while it runs; when it is stopped, the one running session of a project in scope."},
            "project": {"type": "string", "description": "Project name or root path: look in the candi session that runs it. Not with session."}
        }),
        &[],
    )
}

/// Is a candi pane unseen? `records` are its OSC 7501 records.
pub(crate) fn pane_unseen(pane: &Value, records: &[Value]) -> bool {
    s(pane, "agent_status") == "done"
        || records.iter().any(|r| {
            matches!(s(r, "state"), "done" | "error")
                && r.get("seen").and_then(Value::as_bool) == Some(false)
        })
}

/// The projects a toast belongs to (empty: unscoped, a whole-session one).
fn toast_scope(t: &Value) -> Vec<String> {
    if let Some(p) = t.get("project").and_then(Value::as_str) {
        return vec![p.to_string()];
    }
    t.pointer("/scope/projects")
        .and_then(Value::as_array)
        .map(|ps| {
            ps.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Does a `host.seen` line cover toast `t`? Its scope must hold every
/// project of the toast; an unscoped `host.seen` covers every toast.
fn covers(seen: &Value, t: &Value) -> bool {
    let mine = toast_scope(seen);
    if mine.is_empty() {
        return true;
    }
    let theirs = toast_scope(t);
    !theirs.is_empty() && theirs.iter().all(|p| mine.contains(p))
}

fn at_ms(e: &Value) -> u64 {
    e.get("at_ms")
        .and_then(Value::as_u64)
        .or_else(|| e.get("at").and_then(Value::as_u64).map(|s| s * 1000))
        .unwrap_or(0)
}

/// Toasts in scope, oldest first (the last `n`), each with `seen`.
fn toasts(op: &Operator, sp: &Space, n: usize) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = vec![];
    for root in crate::operator_events::scope_roots(op, sp) {
        let Ok(l) = jg_core::SqliteLedger::open(&root) else {
            continue;
        };
        let (mut before, mut kept) = (None, vec![]);
        while kept.len() < n {
            let page = l.events_page(before, 200).map_err(|e| e.to_string())?;
            let Some(last) = page.last() else { break };
            before = Some(last.seq);
            for e in page {
                if !e.kind.starts_with("notify.") {
                    continue;
                }
                let mut v = json!({"kind": e.kind, "project": root.display().to_string(),
                                   "seq": e.seq, "at": e.at});
                if let Some(t) = e.data.get("title").and_then(Value::as_str) {
                    v["title"] = json!(t);
                }
                if !e.data.is_null() {
                    v["data"] = e.data;
                }
                kept.push(v);
            }
        }
        kept.truncate(n);
        out.extend(kept);
    }
    let mut seen_marks = vec![];
    if let Some(path) = host_log(op) {
        let mine = op_projects(op);
        for e in host_events_all(&path) {
            match s(&e, "kind") {
                "host.seen" if e.get("notifications").and_then(Value::as_bool) == Some(true) => {
                    seen_marks.push(e)
                }
                "host.notify" if host_visible(&mine, &e) => out.push(e),
                _ => {}
            }
        }
    }
    for t in &mut out {
        let when = at_ms(t);
        let seen = seen_marks.iter().any(|m| at_ms(m) >= when && covers(m, t));
        if let Value::Object(o) = t {
            o.remove("scope");
            o.remove("args");
            o.insert("seen".into(), json!(seen));
        }
    }
    out.sort_by_key(at_ms);
    let skip = out.len().saturating_sub(n);
    Ok(out.split_off(skip))
}

/// The unseen panes in scope as `pane_list` shows them, with only their
/// unseen records.
fn unseen_panes(op: &Operator, sp: &Space) -> Result<Vec<(Value, Value)>, String> {
    let all = sp.panes(op)?;
    let extras = PaneExtras::load_records_in(op, &sp.session);
    Ok(all
        .into_iter()
        .filter(|p| pane_unseen(p, extras.records(s(p, "pane_id"))))
        .map(|p| {
            let mut v = sp.pane_view(&p);
            v["agent_status"] = json!(s(&p, "agent_status"));
            v["unseen"] = json!(true);
            let recs: Vec<Value> = extras
                .records(s(&p, "pane_id"))
                .iter()
                .filter(|r| r.get("seen").and_then(Value::as_bool) == Some(false))
                .cloned()
                .collect();
            v["records"] = json!(recs);
            (p, v)
        })
        .collect())
}

pub(crate) fn notifications(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let n = match args.get("n") {
        None | Some(Value::Null) => NOTIFICATIONS_N,
        Some(v) => v
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("n must be a positive whole number")?
            .min(NOTIFICATIONS_MAX),
    } as usize;
    let unseen_only = flag(args, "unseen_only")?;
    let sp = space_arg(op, args)?;
    let panes: Vec<Value> = unseen_panes(op, &sp)?.into_iter().map(|(_, v)| v).collect();
    let mut list = toasts(op, &sp, n)?;
    let unseen = list
        .iter()
        .filter(|t| t.get("seen") == Some(&json!(false)))
        .count();
    if unseen_only {
        list.retain(|t| t.get("seen") == Some(&json!(false)));
    }
    Ok(pretty(&json!({
        "panes": panes,
        "notifications": list,
        "unseen_notifications": unseen,
    })))
}

pub(crate) fn mark_seen(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let pane = opt_str(args, "pane")?.filter(|p| !p.trim().is_empty());
    let ws = opt_str(args, "workspace")?.filter(|w| !w.trim().is_empty());
    let all = flag(args, "all")?;
    let toasts_too = all || flag(args, "notifications")?;
    if pane.is_none() && ws.is_none() && !toasts_too {
        return Err("pass pane, workspace, notifications: true or all: true".into());
    }
    let (sp, pane) = match &pane {
        Some(_) => {
            let (session, id) = pane_target(op, args)?;
            (load_running(op, &session)?, Some(id))
        }
        None => (space_arg(op, args)?, None),
    };
    let mut targets: Vec<String> = vec![];
    if let Some(id) = &pane {
        let p = sp.pane(op, id)?;
        sp.touch(op, s(&p, "workspace_id"));
        targets.push(id.clone());
    }
    if ws.is_some() || all {
        let only = match &ws {
            Some(w) => Some(sp.workspace(Some(w))?),
            None => None,
        };
        if let Some(w) = &only {
            sp.touch(op, w);
        }
        for (p, _) in unseen_panes(op, &sp)? {
            let id = s(&p, "pane_id");
            if only.as_deref().is_none_or(|w| s(&p, "workspace_id") == w)
                && !targets.iter().any(|t| t == id)
            {
                targets.push(id.to_string());
            }
        }
    }
    for id in &targets {
        sp.call(op, "pane.mark_seen", json!({"pane_id": id}))?;
    }
    let mut marked = 0;
    if toasts_too {
        marked = toasts(op, &sp, NOTIFICATIONS_MAX as usize)?
            .iter()
            .filter(|t| t.get("seen") == Some(&json!(false)))
            .count();
    }
    let panes: Vec<String> = targets.iter().map(|id| sp.client_id(id)).collect();
    if let Some(log) = host_log(op) {
        if toasts_too || !targets.is_empty() {
            crate::operator_events::host_emit(
                &log,
                "seen",
                json!({"panes": panes, "notifications": toasts_too,
                       "client": op.client.borrow().clone(),
                       "scope": {"projects": op_projects(op)}}),
            );
        }
    }
    Ok(pretty(&json!({"panes": panes, "notifications": marked})))
}
