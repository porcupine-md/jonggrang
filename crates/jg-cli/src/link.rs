//! `link *`, live delivery through candi, and `mcp`.
use crate::project::{agent_opt, agent_required, Project};
use crate::style::*;
use crate::task::print_json;
use crate::LinkCmd;
use jg_proto::*;
use jg_runtime::Candi;
use serde_json::{json, Value};

/// The candi this project's team runs in, if a server is listening: the
/// socket `up` recorded in `.jonggrang/runtime.json`, else the usual
/// resolution. Never silently falls back from a recorded socket to another
/// session.
pub fn candi_at(root: &std::path::Path) -> Option<Candi> {
    match recorded_socket(root) {
        Some(sock) => {
            let h = Candi::with_socket(sock);
            h.ping().ok().map(|_| h)
        }
        None => Candi::connect().ok(),
    }
}

pub fn runtime_file(root: &std::path::Path) -> std::path::PathBuf {
    root.join(".jonggrang").join("runtime.json")
}

fn runtime_json(root: &std::path::Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(runtime_file(root)).ok()?).ok()
}

fn recorded_socket(root: &std::path::Path) -> Option<std::path::PathBuf> {
    runtime_json(root)?
        .get("socket")?
        .as_str()
        .map(std::path::PathBuf::from)
}

/// The board pane `up` created, if any.
pub fn board_pane(root: &std::path::Path) -> Option<String> {
    runtime_json(root)?
        .get("board_pane")?
        .as_str()
        .map(str::to_string)
}

/// Deliver `agent`'s pending messages now, if candi knows it and it is idle:
/// takes the next pi-link batch (acked exactly once) and prompts its pane.
/// `Ok(false)` = nothing delivered (not idle, no pane, nothing unread); the
/// messages then stay unread for the hooks to inject later.
pub fn deliver_pending(
    h: &Candi,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    agent: &str,
) -> Result<bool> {
    let info = ledger.get_agent(agent)?;
    let Some(pane) = info.pane_id.as_deref().filter(|p| !p.is_empty()) else {
        return Ok(false);
    };
    if h.agent_status(pane)? != "idle" {
        return Ok(false);
    }
    // Same selection as jg_link::take_batch, but keep the messages so a failed
    // prompt can put them back instead of losing them.
    let mut taken: Vec<Message> = Vec::new();
    let mut chars = 0usize;
    for m in inbox.unread(agent)? {
        let n = m.body.chars().count();
        if !taken.is_empty()
            && (taken.len() >= jg_link::BATCH_MAX_MSGS || chars + n > jg_link::BATCH_MAX_CHARS)
        {
            break;
        }
        chars += n;
        taken.push(m);
    }
    if taken.is_empty() {
        return Ok(false);
    }
    let ids: Vec<i64> = taken.iter().map(|m| m.id).collect();
    inbox.ack(&ids)?;
    if let Err(e) = h.prompt(pane, &format_batch(&taken)) {
        for m in &taken {
            let _ = inbox.send(&m.from, &m.to, &m.body);
        }
        return Err(e);
    }
    let _ = ledger.heartbeat(agent, Some("working"), None);
    let _ = ledger.emit(
        "link.delivered",
        None,
        Some(agent),
        json!({"messages": ids.len()}),
    );
    Ok(true)
}

pub fn run(p: &Project, cmd: LinkCmd, json: bool) -> anyhow::Result<i32> {
    match cmd {
        LinkCmd::Send { to, message, who } => {
            let from = agent_opt(who.agent).unwrap_or_else(|| "human".into());
            let body = message.join(" ");
            if to == from {
                anyhow::bail!("cannot send a message to yourself");
            }
            if body.trim().is_empty() {
                anyhow::bail!("message is empty");
            }
            let unknown = matches!(p.ledger.get_agent(&to), Err(Error::NotFound(_)));
            if unknown {
                eprintln!(
                    "warning: no such agent yet: {to:?} is not registered; the message is stored \
                     and will be delivered if an agent with that name joins (see `link list`)"
                );
            }
            let msg = p.inbox.send(&from, &to, &body)?;
            let _ = p.ledger.emit(
                "link.sent",
                None,
                Some(&from),
                json!({"to": to, "message_id": msg.id}),
            );
            let delivered = candi_at(&p.root)
                .map(|h| deliver_pending(&h, &p.ledger, &p.inbox, &to).unwrap_or(false))
                .unwrap_or(false);
            if json {
                print_json(
                    &json!({"message": msg, "delivered": delivered, "unknown_agent": unknown}),
                );
            } else if delivered {
                println!("sent to {to} (message {}), delivered now", msg.id);
            } else {
                println!(
                    "sent to {to} (message {}): queued; will be delivered on their next tool call",
                    msg.id
                );
            }
            Ok(0)
        }
        LinkCmd::Inbox { who } => {
            let me = agent_required(who.agent)?;
            let batch = jg_link::take_batch(
                &p.inbox,
                &me,
                jg_link::BATCH_MAX_MSGS,
                jg_link::BATCH_MAX_CHARS,
            )?;
            let more = p.inbox.unread(&me)?.len();
            if json {
                print_json(&json!({"batch": batch, "remaining": more}));
            } else {
                match batch {
                    Some(b) => print!("{b}"),
                    None => println!("{}", dim("inbox empty")),
                }
                if more > 0 {
                    println!(
                        "{}",
                        dim(&format!("{more} more unread: run link inbox again"))
                    );
                }
            }
            Ok(0)
        }
        LinkCmd::List => {
            let rows = agent_rows(p)?;
            if json {
                print_json(&rows);
            } else if rows.is_empty() {
                println!("{}", dim("no agents registered"));
            } else {
                for r in &rows {
                    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                    let ctx = r["context_used"].as_f64().map(|f| f as f32);
                    println!(
                        "{}  {}  {}  {}  {}  {}",
                        bold(&pad(&s("name"), 10)),
                        pad(&s("kind"), 6),
                        dim(&pad(&s("role"), 8)),
                        pad(&agent_status(&s("status")), 8),
                        pad(&r["task"].as_str().map(bold).unwrap_or_else(|| dim("—")), 4),
                        meter(ctx, 8)
                    );
                }
            }
            Ok(0)
        }
    }
}

/// One row per registered agent: name, role, kind, status, task, context.
pub fn agent_rows(p: &Project) -> anyhow::Result<Vec<Value>> {
    let me = agent_opt(None);
    let mut rows = Vec::new();
    for a in p.ledger.list_agents()? {
        let task = p.ledger.current_task(&a.name).ok().flatten().map(|t| t.id);
        let mut row = json!({
            "name": a.name,
            "role": a.role.as_str(),
            "kind": a.kind,
            "status": a.status,
            "task": task,
            "context_used": a.context_used.map(|c| ((c as f64) * 100.0).round() / 100.0),
            "pane_id": a.pane_id,
            "last_seen": a.last_seen,
        });
        if me.as_deref() == Some(a.name.as_str()) {
            row["me"] = json!(true);
        }
        rows.push(row);
    }
    Ok(rows)
}

/// `jonggrang mcp`: serve on stdio. Uses the real ledger when the project is
/// initialised; otherwise tools fail with a clear error.
pub fn mcp(root: &std::path::Path, agent: Option<String>) -> anyhow::Result<i32> {
    let id = Identity {
        agent: agent_opt(agent),
        role: std::env::var("JG_ROLE")
            .ok()
            .and_then(|r| Role::parse(r.trim())),
        root: root.to_path_buf(),
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut output = std::io::stdout();
    if !crate::project::is_initialised(root) {
        let ledger = jg_hook::NoLedger {
            root: root.to_path_buf(),
        };
        jg_mcp::serve(
            &mut input,
            &mut output,
            &id,
            &ledger,
            &jg_hook::NoInbox,
            None,
        )?;
        return Ok(0);
    }
    let p = crate::project::open(root)?;
    let deliver = |to: &str, _text: &str| -> Result<()> {
        let h = candi_at(&p.root).ok_or_else(|| Error::Other("candi not reachable".into()))?;
        if deliver_pending(&h, &p.ledger, &p.inbox, to)? {
            Ok(())
        } else {
            Err(Error::Other("not delivered now".into()))
        }
    };
    jg_mcp::serve(
        &mut input,
        &mut output,
        &id,
        &p.ledger,
        &p.inbox,
        Some(&deliver),
    )?;
    Ok(0)
}
