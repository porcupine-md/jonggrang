//! Lease request tools: ask the holder of a leased path to release it
//! (`lease_request`), give up part of your own lease (`lease_release`), and
//! list open requests (`lease_requests`).
//!
//! The requests live in the SQLite ledger (`jg_core::leasereq`), which the
//! `Ledger` trait does not expose: these tools open `jg_core::SqliteLedger`
//! on the server ledger's root. The link messages go through the server's
//! inbox (and live delivery when available), like `link_send`.
use crate::{fmt_err, opt_str, pretty, req_str, tool, Server, ToolOut};
use jg_core::leasereq::LeaseRequest;
use jg_core::SqliteLedger;
use jg_proto::{format_batch, AgentNames};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    vec![
        tool(
            "lease_request",
            "Ask the task that leases a file you need to release it. Records the request and sends the holder a link message saying how to answer. Meanwhile keep working, or task_wait {path} to sleep until the file is free; you get a link message when the holder releases it.",
            json!({
                "path": {"type": "string", "description": "The file you need to edit, relative to the project root, e.g. \"src/api/routes.rs\"."},
                "reason": {"type": "string", "description": "Why you need it (what you will change), shown to the holder."},
            }),
            &["path", "reason"],
        ),
        tool(
            "lease_release",
            "Give up lease globs of your current task (e.g. to answer a lease_request). Whole globs only: every lease glob the given glob covers is released. Refused, releasing nothing, when your task already touched a file under them, unless commit is true: then your change to those files is committed first as a partial task commit (only your task's change; refused when the file was already changed before you touched it), so another task can edit a shared file before your task is done. Open requests for released paths are answered (the requesters get a link message).",
            json!({
                "glob": {"type": "string", "description": "A lease glob of your task (as lease_list shows it), or a broader glob covering several."},
                "commit": {"type": "boolean", "description": "Hand off touched files: commit your change to them now (partial commit, no gate), then release. Default false."},
            }),
            &["glob"],
        ),
        tool(
            "lease_requests",
            "List open lease requests addressed to you (to answer with lease_release or link_send) and sent by you.",
            json!({}),
            &[],
        ),
    ]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "lease_request" => lease_request(srv, args),
        "lease_release" => lease_release(srv, args),
        "lease_requests" => lease_requests(srv),
        _ => return None,
    })
}

/// The SQLite ledger of the server's project. Refused when the root has no
/// `.jonggrang/` directory: opening would create a fresh database there
/// (e.g. in the test's working directory for a fake ledger's empty root).
fn ledger(srv: &Server) -> Result<SqliteLedger, String> {
    let root = srv.ledger.root();
    if root.as_os_str().is_empty() || !root.join(".jonggrang").is_dir() {
        return Err(format!(
            "not a jonggrang project: {:?} has no .jonggrang directory",
            root
        ));
    }
    SqliteLedger::open(root).map_err(fmt_err)
}

/// Store `body` for `to` (an agent id) and deliver it live when possible.
fn tell(srv: &Server, from: &str, to: &str, body: &str) -> Result<(), String> {
    let msg = srv.inbox.send(from, to, body).map_err(fmt_err)?;
    if let Some(d) = srv.deliver {
        let _ = d(to, &format_batch(std::slice::from_ref(&msg)));
    }
    Ok(())
}

fn lease_request(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = srv.me()?;
    let path = req_str(args, "path")?;
    let reason = opt_str(args, "reason")?.unwrap_or_default();
    let l = ledger(srv)?;
    let done = l.request_lease(me, &path, &reason).map_err(fmt_err)?;
    let r = &done.request;
    let names = AgentNames::of(srv.ledger);
    let holder = names.name(&r.to_agent).to_string();
    let asker = names.name(&r.from_agent).to_string();
    if !done.new {
        return Ok(format!(
            "you already asked {holder} for `{}` (request #{}, still open); not sent again. \
             Keep working, or task_wait {{path: \"{}\"}} to sleep until it is free.",
            r.path, r.id, r.path
        ));
    }
    let why = if r.reason.trim().is_empty() {
        String::new()
    } else {
        format!(" Reason: {}", r.reason.trim())
    };
    let body = format!(
        "lease_request #{id}: {asker} (task {from}) asks you to release `{path}`, which your \
         task {to} leases as `{glob}`.{why}\nTo answer: if you do not need it, call \
         lease_release {{glob: \"{glob}\"}} ({asker} is told automatically; if your task \
         already touched files under it, add commit: true to commit your change to them first). Otherwise link_send {asker} why not and when you \
         expect to be done, or make the change for them.",
        id = r.id,
        from = r.from_task,
        path = r.path,
        to = r.to_task,
        glob = r.glob,
    );
    tell(srv, me, &r.to_agent, &body)?;
    Ok(format!(
        "request #{} sent to {holder} (task {} leases `{}` as `{}`). You get a link message when \
         they release it. Meanwhile keep working within your own paths, or call \
         task_wait {{path: \"{}\"}} and stop to sleep until it is free.",
        r.id, r.to_task, r.path, r.glob, r.path
    ))
}

fn lease_release(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    let me = srv.me()?;
    let glob = req_str(args, "glob")?;
    let l = ledger(srv)?;
    let commit = args.get("commit").and_then(Value::as_bool).unwrap_or(false);
    let mut partial = None;
    let rel = if commit {
        let h = l.release_lease_commit(me, &glob).map_err(fmt_err)?;
        if let Some(c) = &h.commit {
            partial = Some(format!(
                " Partial commit {} holds your change to {}; it is no longer in your task's touched list.",
                &c[..c.len().min(10)],
                h.paths.join(", ")
            ));
        }
        h.released
    } else {
        l.release_lease(me, &glob).map_err(fmt_err)?
    };
    let names = AgentNames::of(srv.ledger);
    let mut told = Vec::new();
    for r in &rel.answered {
        let body = format!(
            "lease_request #{} answered: {} released `{}` (task {}), so it no longer covers \
             `{}`. Edit it now (your lease extends on the first edit).",
            r.id,
            names.name(&r.to_agent),
            r.glob,
            rel.task_id,
            r.path
        );
        tell(srv, me, &r.from_agent, &body)?;
        told.push(format!("#{} ({})", r.id, names.name(&r.from_agent)));
    }
    let globs: Vec<String> = rel.globs.iter().map(|g| format!("`{g}`")).collect();
    let mut out = format!(
        "task {} released {}; do not edit files there any more.",
        rel.task_id,
        globs.join(", ")
    );
    if let Some(p) = partial {
        out.push_str(&p);
    }
    if !told.is_empty() {
        out.push_str(&format!(" Answered requests: {}.", told.join(", ")));
    }
    Ok(out)
}

fn req_json(r: &LeaseRequest, names: &AgentNames) -> Value {
    json!({
        "id": r.id,
        "path": r.path,
        "reason": r.reason,
        "from": names.name(&r.from_agent),
        "from_task": r.from_task,
        "to": names.name(&r.to_agent),
        "to_task": r.to_task,
        "glob": r.glob,
    })
}

fn lease_requests(srv: &Server) -> ToolOut {
    let me = srv.me()?;
    let list = ledger(srv)?.lease_requests(me).map_err(fmt_err)?;
    if list.to_me.is_empty() && list.from_me.is_empty() {
        return Ok("no open lease requests to or from you".into());
    }
    let names = AgentNames::of(srv.ledger);
    let to: Vec<Value> = list.to_me.iter().map(|r| req_json(r, &names)).collect();
    let from: Vec<Value> = list.from_me.iter().map(|r| req_json(r, &names)).collect();
    Ok(pretty(&json!({"to_me": to, "from_me": from})))
}
