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

/// The team's candi workspace (`up` records it): each workspace holds its
/// own team, so tab and agent lookups stay inside it.
pub fn team_workspace(root: &std::path::Path) -> Option<String> {
    runtime_json(root)?
        .get("workspace")?
        .as_str()
        .map(str::to_string)
}

/// The board pane `up` created, if any.
pub fn board_pane(root: &std::path::Path) -> Option<String> {
    runtime_json(root)?
        .get("board_pane")?
        .as_str()
        .map(str::to_string)
}

/// Deliver `agent`'s pending messages now, if candi knows it and it is idle
/// (or `done`, Pi's word for waiting):
/// takes the next pi-link batch (acked exactly once) and prompts its pane.
/// `Ok(false)` = nothing delivered (not idle, no pane, nothing unread); the
/// messages then stay unread for the hooks to inject later.
/// Never before the agent's kickoff: not while `up` is starting it, nor while
/// its kickoff is still pending.
pub fn deliver_pending(h: &Candi, p: &Project, agent: &str) -> Result<bool> {
    let (ledger, inbox) = (&p.ledger, &p.inbox);
    let info = ledger.get_agent(agent)?;
    // `agent` may be a name or alias; keys and events use the id.
    let agent = info.id.as_str();
    if info.status == "starting" || crate::engine::kickoff_pending(p, agent) {
        return Ok(false);
    }
    let Some(pane) = info.pane_id.as_deref().filter(|p| !p.is_empty()) else {
        return Ok(false);
    };
    if !jg_runtime::is_ready_status(&h.agent_status(pane)?) {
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

/// The team's lead (its name), if one is registered.
pub fn lead_name(p: &Project) -> Option<String> {
    p.ledger
        .list_agents()
        .ok()?
        .into_iter()
        .find(|a| a.role == Role::Lead)
        .map(|a| a.name)
}

/// `lead` means the team's lead when no agent is called `lead`.
fn resolve_lead(p: &Project, to: &str) -> String {
    if to == "lead" && matches!(p.ledger.get_agent(to), Err(Error::NotFound(_))) {
        if let Some(n) = lead_name(p) {
            return n;
        }
    }
    to.to_string()
}

/// Send `body` to the team's lead from this identity ($JG_AGENT, else the
/// human), the same way `link send` does: stored in the inbox, then
/// delivered now when the lead is idle. Returns the toast to show.
pub fn send_to_lead(p: &Project, body: &str) -> anyhow::Result<String> {
    let from = agent_opt(None).unwrap_or_else(|| "human".into());
    let to_id = post_to_lead(p, &from, body)?;
    let delivered =
        candi_at(&p.root).is_some_and(|h| deliver_pending(&h, p, &to_id).unwrap_or(false));
    Ok(if delivered {
        "sent to lead".into()
    } else {
        "sent to lead (queued until the lead is idle)".into()
    })
}

/// Store `body` from `from` in the lead's inbox (a `link.sent` event marks
/// it a diff review). Returns the lead's id.
fn post_to_lead(p: &Project, from: &str, body: &str) -> anyhow::Result<String> {
    post_message(p, from, "lead", body, "diff_review").map(|(to, _)| to)
}

/// Store `body` from `from` for `to` (`lead` = the team's lead) and record
/// a `link.sent` event of `kind` (`quote`, `diff_review`). Returns the
/// recipient's id and the message id; delivery is the caller's.
pub fn post_message(
    p: &Project,
    from: &str,
    to: &str,
    body: &str,
    kind: &str,
) -> anyhow::Result<(String, i64)> {
    let to = if to == "lead" {
        lead_name(p).unwrap_or_else(|| "lead".into())
    } else {
        resolve_lead(p, to)
    };
    let from_id = canon_agent(&p.ledger, from);
    let to_id = canon_agent(&p.ledger, &to);
    if from_id == to_id {
        anyhow::bail!("you are the lead");
    }
    if body.trim().is_empty() {
        anyhow::bail!("message is empty");
    }
    let msg = p.inbox.send(from, &to, body)?;
    let _ = p.ledger.emit(
        "link.sent",
        None,
        Some(&from_id),
        json!({"to": to_id, "message_id": msg.id, "kind": kind}),
    );
    Ok((to_id, msg.id))
}

/// A local `link send` stored in the inbox (delivery is the caller's).
#[derive(Debug)]
pub struct Sent {
    pub msg: Message,
    /// The sender as recorded: its id here, or `name@<project>` from outside.
    pub from_id: String,
    pub to_id: String,
    pub broadcast: bool,
    pub unknown: bool,
}

/// Store `body` from `from` for `to` (`lead` = the team's lead, `*` = all)
/// in `p`'s inbox. `home` is the caller's own project: when it is another
/// project the sender becomes [`outside_label`] and the self check does not
/// apply (their `lead` is not ours).
pub fn store_send(
    p: &Project,
    home: &std::path::Path,
    from: &str,
    to: &str,
    body: &str,
) -> anyhow::Result<Sent> {
    let to = resolve_lead(p, to);
    let (from, from_id) = match outside_label(&p.root, home, from)? {
        Some(label) => (label.clone(), label),
        None => (from.to_string(), canon_agent(&p.ledger, from)),
    };
    let broadcast = to == BROADCAST;
    let to_id = canon_agent(&p.ledger, &to);
    if !broadcast && to_id == from_id {
        anyhow::bail!("cannot send a message to yourself");
    }
    if body.trim().is_empty() {
        anyhow::bail!("message is empty");
    }
    let unknown = !broadcast && matches!(p.ledger.get_agent(&to), Err(Error::NotFound(_)));
    if unknown {
        eprintln!(
            "warning: no such agent yet: {to:?} is not registered; the message is stored \
             and will be delivered if an agent with that name joins (see `link list`)"
        );
    }
    let msg = p.inbox.send(&from, &to, body)?;
    let _ = p.ledger.emit(
        "link.sent",
        None,
        Some(&from_id),
        json!({"to": if broadcast { BROADCAST } else { to_id.as_str() }, "message_id": msg.id}),
    );
    Ok(Sent {
        msg,
        from_id,
        to_id,
        broadcast,
        unknown,
    })
}

/// The sender label for a message sent into the project at `target` by a
/// caller whose own project is `home` ($JG_ROOT, else the one found from the
/// cwd). `None` when both are the same project, or when `home` is no
/// jonggrang project (a shell outside any team keeps its plain name).
/// Otherwise `name@<home project>`: `from` is resolved in the HOME ledger
/// (an id becomes its name), never in the target's, and the `@` keeps it
/// apart from every local agent name there, so it cannot pose as one.
pub fn outside_label(
    target: &std::path::Path,
    home: &std::path::Path,
    from: &str,
) -> anyhow::Result<Option<String>> {
    let canon = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if canon(target) == canon(home) || !crate::project::is_initialised(home) {
        return Ok(None);
    }
    let h = crate::project::open(home)?;
    let name = h
        .ledger
        .get_agent(from)
        .map(|a| a.name)
        .unwrap_or_else(|_| from.to_string());
    if name.contains('@') {
        anyhow::bail!("a sender name cannot contain '@': {name:?}");
    }
    let project: String = crate::project::project_name(home)
        .chars()
        .map(|c| {
            if c == '@' || c == '/' || c.is_whitespace() {
                '-'
            } else {
                c
            }
        })
        .collect();
    Ok(Some(format!("{name}@{project}")))
}

/// A diff review sink for the viewers: opens the project at `root` on each
/// send and posts to the lead ([`send_to_lead`]).
pub fn review_sink(root: &std::path::Path) -> jg_view::review::ReviewSink {
    let root = root.to_path_buf();
    jg_view::review::ReviewSink::new(move |body| {
        let p = crate::project::open(&root).map_err(|e| format!("{e:#}"))?;
        send_to_lead(&p, body).map_err(|e| format!("{e:#}"))
    })
}

pub fn run(p: &Project, cmd: LinkCmd, json: bool) -> anyhow::Result<i32> {
    match cmd {
        LinkCmd::Send { to, message, who } => {
            let from = agent_opt(who.agent).unwrap_or_else(|| "human".into());
            let body = message.join(" ");
            if let Some(addr) = jg_core::peermsg::parse_peer_addr(&to) {
                // An agent on a paired server: queue it for the tunnel daemon.
                let addr = addr?;
                let peers = jg_core::peermsg::default_peers_file()
                    .map(|f| jg_core::peermsg::load_peers(&f))
                    .unwrap_or_default();
                let peer = jg_core::peermsg::find_peer(&peers, &addr.peer)?;
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if !peer.active(t) {
                    anyhow::bail!("peer {} is expired or revoked", peer.name);
                }
                let row = p.ledger.peer_queue(&jg_core::peermsg::PeerQueue {
                    peer,
                    sender: &from,
                    recipient: &addr.name,
                    project: addr.project.as_deref(),
                    body: &body,
                })?;
                if json {
                    println!("{}", serde_json::to_string(&row)?);
                } else {
                    println!(
                        "queued for {} (message {}): the tunnel daemon sends it when {} is reachable",
                        peer.name, row.id, peer.name
                    );
                }
                return Ok(0);
            }
            // `--root OTHER` from inside another project: the caller is an
            // outside party there, shown as `name@<own project>`.
            let home = crate::project::resolve_root(None);
            let Sent {
                msg,
                from_id,
                to_id,
                broadcast,
                unknown,
            } = store_send(p, &home, &from, &to, &body)?;
            // `*`: every registered agent except the sender.
            let targets: Vec<AgentInfo> = if broadcast {
                p.ledger
                    .list_agents()?
                    .into_iter()
                    .filter(|a| a.id != from_id)
                    .collect()
            } else {
                vec![]
            };
            let h = candi_at(&p.root);
            let try_deliver = |id: &str| {
                h.as_ref()
                    .is_some_and(|h| deliver_pending(h, p, id).unwrap_or(false))
            };
            if broadcast {
                let delivered = targets.iter().filter(|a| try_deliver(&a.id)).count();
                let names: Vec<&str> = targets.iter().map(|a| a.name.as_str()).collect();
                if json {
                    print_json(
                        &json!({"message": msg, "recipients": names, "delivered": delivered}),
                    );
                } else {
                    println!(
                        "sent to all {} agents ({}): {delivered} delivered now, the rest on their next tool call",
                        names.len(),
                        names.join(", ")
                    );
                }
                return Ok(0);
            }
            let delivered = try_deliver(&to_id);
            let shown = msg.to.clone();
            if json {
                print_json(
                    &json!({"message": msg, "delivered": delivered, "unknown_agent": unknown}),
                );
            } else if delivered {
                println!("sent to {shown} (message {}), delivered now", msg.id);
            } else {
                println!(
                    "sent to {shown} (message {}): queued; will be delivered on their next tool call",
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
        LinkCmd::Quote(a) => crate::quote::run(p, a, json),
        LinkCmd::List => {
            let rows = agent_rows(p)?;
            let peers = peer_rows(&p.ledger, jg_core::peermsg::default_peers_file().as_deref());
            if json {
                let mut all = rows;
                all.extend(peers);
                print_json(&all);
            } else if rows.is_empty() && peers.is_empty() {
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
                for r in &peers {
                    let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                    let n = |k: &str| r[k].as_u64().unwrap_or(0);
                    println!(
                        "{}  {}  {}  {}",
                        bold(&pad(&s("peer"), 10)),
                        pad("peer", 6),
                        dim(&pad(&s("status"), 8)),
                        dim(&format!(
                            "{}  queued {} delivered {} refused {} expired {}",
                            r["address"].as_str().unwrap_or("-"),
                            n("queued"),
                            n("delivered"),
                            n("refused"),
                            n("expired")
                        ))
                    );
                    match r["agents"].as_array() {
                        Some(ags) if ags.is_empty() => {
                            println!("{}", dim(&format!("{}  no agents", pad("", 10))))
                        }
                        Some(ags) => {
                            for a in ags {
                                let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
                                println!(
                                    "{}  {}  {}  {}  {}",
                                    bold(&pad(&s("address"), 10)),
                                    pad("peer", 6),
                                    dim(&pad(&s("role"), 8)),
                                    pad(&agent_status(&s("status")), 8),
                                    a["task"].as_str().map(bold).unwrap_or_else(|| dim("—")),
                                );
                            }
                        }
                        None => {
                            if let Some(why) = r["agents"].as_str() {
                                println!("{}", dim(&format!("{}  agents: {why}", pad("", 10))));
                            }
                        }
                    }
                }
            }
            Ok(0)
        }
    }
}

/// One row per paired server in `peers_file`, with its message counts in
/// this project's ledger, as MCP `link_list` shows them: its agents as
/// `<agent>@peer` rows when it shares them (`peer scope --agents on` there),
/// else `agents: "not shared"`. Peers removed since keep a `removed` row
/// while counts remain.
pub fn peer_rows(l: &jg_core::SqliteLedger, peers_file: Option<&std::path::Path>) -> Vec<Value> {
    let all = peers_file
        .map(jg_core::peermsg::load_peers)
        .unwrap_or_default();
    let counts = l.peer_counts().unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let short = |id: &str| id.chars().take(10).collect::<String>();
    let mut rows: Vec<Value> = all
        .iter()
        .map(|p| {
            let c = counts.iter().find(|c| c.peer == p.id);
            json!({
                "peer": p.name,
                "id": short(&p.id),
                "status": if p.active(now) { "paired" } else { "expired or revoked" },
                "address": format!("<agent>@{}", p.name),
                "queued": c.map_or(0, |c| c.queued),
                "delivered": c.map_or(0, |c| c.delivered),
                "refused": c.map_or(0, |c| c.refused),
                "expired": c.map_or(0, |c| c.expired),
                "agents": match peers_file {
                    Some(f) if p.active(now) => jg_core::peermsg::peer_agents(f, p),
                    _ => json!("not shared"),
                },
            })
        })
        .collect();
    for c in counts
        .iter()
        .filter(|c| !all.iter().any(|p| p.id == c.peer))
    {
        rows.push(json!({
            "peer": c.peer_name,
            "id": short(&c.peer),
            "status": "removed",
            "queued": c.queued,
            "delivered": c.delivered,
            "refused": c.refused,
            "expired": c.expired,
        }));
    }
    rows
}

/// One row per registered agent: name, role, kind, status, task, context.
/// The status is candi's live one when candi is reachable, exactly as on the
/// board (`gone` for a closed pane); otherwise the ledger's last report.
pub fn agent_rows(p: &Project) -> anyhow::Result<Vec<Value>> {
    let agents = p.ledger.list_agents()?;
    let h = candi_at(&p.root);
    let (live, _) = crate::engine::live_view(h.as_ref(), &agents);
    Ok(rows_with_live(p, agents, &live))
}

/// [`agent_rows`] with candi's statuses given (`live` overrides the ledger).
pub fn rows_with_live(
    p: &Project,
    agents: Vec<AgentInfo>,
    live: &std::collections::HashMap<String, String>,
) -> Vec<Value> {
    let me = agent_opt(None).map(|m| canon_agent(&p.ledger, &m));
    let mut rows = Vec::new();
    for a in agents {
        let status = jg_runtime::shown_status(&a, live);
        let task = p.ledger.current_task(&a.id).ok().flatten().map(|t| t.id);
        let mut row = json!({
            "name": a.name,
            "id": a.id,
            "role": a.role.as_str(),
            "kind": a.kind,
            "status": status,
            "task": task,
            "context_used": a.context_used.map(|c| ((c as f64) * 100.0).round() / 100.0),
            "pane_id": a.pane_id,
            "last_seen": a.last_seen,
        });
        if me.as_deref() == Some(a.id.as_str()) {
            row["me"] = json!(true);
        }
        rows.push(row);
    }
    rows
}

/// `jonggrang mcp`: serve on stdio. Uses the real ledger when the project is
/// initialised; otherwise tools fail with a clear error.
/// Who `jonggrang mcp` serves ([`crate::identity::resolve`]): the agent of
/// the nearest ancestor process that runs as an agent (of the project at
/// `root`, or, when no `JG_ROOT` named it, of any project, whose `JG_ROOT`
/// is then the root), else `--agent` / `JG_AGENT`. An ancestor that
/// disagrees with them wins and an `identity.mismatch` event is recorded.
/// Some harnesses spawn stdio MCP servers with a minimal environment (kimi
/// via fastmcp, others on the MCP Python/TS SDKs): the ancestor covers
/// them. The role is the agent's ledger row, never `JG_ROLE`; tool
/// arguments never name the caller.
fn mcp_identity(root: &std::path::Path, agent: Option<String>) -> Identity {
    let who = crate::identity::resolve(root, agent, true);
    let ledger = crate::project::is_initialised(&who.root)
        .then(|| crate::project::open(&who.root).ok())
        .flatten();
    if who.agent.is_none() {
        eprintln!(
            "jonggrang mcp: no agent: JG_AGENT is not set and no ancestor process runs as an \
             agent of {}; the harness started this MCP server without the agent's JG_* \
             environment",
            who.root.display()
        );
    }
    let role = ledger.as_ref().and_then(|p| {
        who.report_mismatch(&p.ledger, "mcp");
        who.role(&p.ledger)
    });
    Identity {
        agent: who.agent,
        role,
        root: who.root,
    }
}

pub fn mcp(root: &std::path::Path, agent: Option<String>) -> anyhow::Result<i32> {
    let id = mcp_identity(root, agent);
    let root = id.root.clone();
    let root = root.as_path();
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
    // The binary this server runs: the board restarts it after a reinstall.
    crate::restale::record(&p, id.agent.as_deref());
    let deliver = |to: &str, _text: &str| -> Result<()> {
        let h = candi_at(&p.root).ok_or_else(|| Error::Other("candi not reachable".into()))?;
        if deliver_pending(&h, &p, to)? {
            Ok(())
        } else {
            Err(Error::Other("not delivered now".into()))
        }
    };
    let probe = || candi_at(&p.root).map(|h| Box::new(h) as Box<dyn jg_runtime::PaneProbe>);
    jg_mcp::serve_live(
        &mut input,
        &mut output,
        &id,
        &p.ledger,
        &p.inbox,
        Some(&deliver),
        Some(&probe),
    )?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, name: &str, role: Role) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        }
    }

    #[test]
    fn a_diff_review_lands_in_the_leads_inbox() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger
            .register_agent(agent("a1", "boss", Role::Lead))
            .unwrap();
        p.ledger
            .register_agent(agent("a2", "worker-1", Role::Worker))
            .unwrap();
        assert_eq!(lead_name(&p).as_deref(), Some("boss"));
        assert_eq!(resolve_lead(&p, "lead"), "boss");
        assert_eq!(resolve_lead(&p, "worker-1"), "worker-1");
        let body = "[quote] from the diff of task t1: a.rs:3\nfix it\n";
        assert_eq!(post_to_lead(&p, "human", body).unwrap(), "a1");
        let got = p.inbox.unread("a1").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].from, "human");
        assert_eq!(got[0].body, body);
        // The lead cannot review to itself; empty bodies are refused.
        assert!(post_to_lead(&p, "boss", body).is_err());
        assert!(post_to_lead(&p, "human", " ").is_err());
    }

    /// CLI `link list` shows peers and `task get id@peer` the proxy, as
    /// MCP `link_list` / `task_get` do (a sandbox peers.json, never the user's).
    #[test]
    fn link_list_and_task_get_show_peers() {
        use jg_core::peermsg::{PeerQueue, PeerRef};
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let file = dir.path().join("peers.json");
        assert!(peer_rows(&p.ledger, Some(&file)).is_empty());
        let id = "abcdef0123456789";
        std::fs::write(
            &file,
            json!({"peers": [{"id": id, "name": "bee", "projects": []}]}).to_string(),
        )
        .unwrap();
        let bee = PeerRef {
            id: id.into(),
            name: "bee".into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        p.ledger
            .peer_queue(&PeerQueue {
                peer: &bee,
                sender: "a1",
                recipient: "lead",
                project: None,
                body: "hi",
            })
            .unwrap();
        let rows = peer_rows(&p.ledger, Some(&file));
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["peer"], "bee");
        assert_eq!(rows[0]["address"], "<agent>@bee");
        assert_eq!(rows[0]["status"], "paired");
        assert_eq!(rows[0]["queued"], 1);
        // Removed from peers.json: its counts still show.
        std::fs::write(&file, r#"{"peers": []}"#).unwrap();
        assert_eq!(peer_rows(&p.ledger, Some(&file))[0]["status"], "removed");

        let nt = NewTask {
            id: Some("schema".into()),
            title: "add the schema".into(),
            goal: "g".into(),
            role: Role::Worker,
            paths: vec!["schema/**".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: Some("true".into()),
            preview: None,
            reviews: None,
        };
        let pt = p
            .ledger
            .peer_task_offer(&bee, None, "here", "lead", &nt)
            .unwrap();
        let (v, _) = crate::task::peer_task(&p.ledger, &pt.proxy_id()).unwrap();
        assert_eq!(v["id"], pt.proxy_id());
        assert_eq!(v["peer"], "bee");
        assert_eq!(v["title"], "add the schema");
        assert!(
            v["summary"].as_str().unwrap().contains("on peer bee"),
            "{v}"
        );
        let e = crate::task::peer_task(&p.ledger, "nope@bee").unwrap_err();
        assert!(e.to_string().contains("no peer task nope@bee"), "{e}");
    }

    #[test]
    fn without_a_lead_the_review_waits_for_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        assert_eq!(post_to_lead(&p, "human", "x").unwrap(), "lead");
        assert_eq!(p.inbox.unread("lead").unwrap().len(), 1);
    }

    fn project_with_lead(root: &std::path::Path, id: &str) -> Project {
        std::fs::create_dir_all(root).unwrap();
        let p = crate::project::open_unchecked(root).unwrap();
        p.ledger
            .register_agent(agent(id, "lead", Role::Lead))
            .unwrap();
        p.ledger
            .register_agent(agent(&format!("{id}9"), "worker-1", Role::Worker))
            .unwrap();
        p
    }

    /// `link send --root B lead …` from A's lead reaches B's lead as
    /// `lead@<A>`, B replies the same way, and inside one project the self
    /// check still refuses.
    #[test]
    fn a_lead_messages_another_projects_lead_and_gets_a_reply() {
        let dir = tempfile::tempdir().unwrap();
        let (ra, rb) = (dir.path().join("alpha"), dir.path().join("beta"));
        let a = project_with_lead(&ra, "a1");
        let b = project_with_lead(&rb, "a2");

        // A's lead (by id, as $JG_AGENT holds it) → B's lead.
        let s = store_send(&b, &ra, "a1", "lead", "hello from alpha").unwrap();
        assert_eq!(s.from_id, "lead@alpha");
        assert_eq!(s.to_id, "a2");
        let got = b.inbox.unread("a2").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].from, "lead@alpha");
        assert_eq!(got[0].body, "hello from alpha");

        // B's lead replies with --root A.
        let r = store_send(&a, &rb, "lead", "lead", "on it").unwrap();
        assert_eq!(r.from_id, "lead@beta");
        let got = a.inbox.unread("a1").unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].from, "lead@beta");

        // Same project: still "to yourself" (by name and by id).
        let e = store_send(&a, &ra, "lead", "lead", "x").unwrap_err();
        assert!(e.to_string().contains("yourself"), "{e}");
        assert!(store_send(&a, &ra, "a1", "lead", "x").is_err());
        // The same root spelled differently is still the same project.
        assert!(store_send(&a, &ra.join("."), "lead", "lead", "x").is_err());
    }

    /// An outside sender is always `name@project`: it can never pose as one
    /// of the target's agents, whatever name it claims.
    #[test]
    fn an_outside_sender_cannot_pose_as_a_local_agent() {
        let dir = tempfile::tempdir().unwrap();
        let (ra, rb) = (dir.path().join("alpha"), dir.path().join("beta"));
        let _a = project_with_lead(&ra, "a1");
        let b = project_with_lead(&rb, "a2");
        // Claims B's worker's name (and B's id): labelled, not resolved in B.
        let s = store_send(&b, &ra, "worker-1", "lead", "hi").unwrap();
        assert_eq!(s.from_id, "worker-1@alpha");
        let s = store_send(&b, &ra, "a29", "lead", "hi").unwrap();
        assert_eq!(s.from_id, "a29@alpha");
        // A name with '@' would fake the label: refused.
        assert!(store_send(&b, &ra, "lead@gamma", "lead", "hi").is_err());
        // A caller outside any project keeps its plain name (the human).
        let nowhere = dir.path().join("nowhere");
        std::fs::create_dir_all(&nowhere).unwrap();
        let s = store_send(&b, &nowhere, "human", "lead", "hi").unwrap();
        assert_eq!(s.from_id, "human");
    }
}
