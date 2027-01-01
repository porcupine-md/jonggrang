//! `link_send` to `name@peer` and the peers in `link_list` (docs/peers.md
//! "Messages across servers"). The message goes to this project's
//! `peer_outbox`; the tunnel daemon forwards it (`jg_link::peer`).
use super::*;
use jg_core::peermsg::{self, PeerAddr, PeerQueue, PeerRef};
use jg_core::SqliteLedger;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long `link_send` waits for the peer's ack before answering
/// "queued".
const ACK_WAIT: Duration = Duration::from_secs(2);

#[cfg(test)]
thread_local! {
    /// Tests: the peers file and the ack wait.
    pub(crate) static TEST_PEERS: std::cell::RefCell<Option<(PathBuf, Duration)>> =
        const { std::cell::RefCell::new(None) };
}

fn peers_file() -> Option<PathBuf> {
    // Tests never read the user's real peers.json.
    #[cfg(test)]
    return TEST_PEERS.with(|t| t.borrow().clone()).map(|(p, _)| p);
    #[cfg(not(test))]
    peermsg::default_peers_file()
}

fn ack_wait() -> Duration {
    #[cfg(test)]
    if let Some((_, w)) = TEST_PEERS.with(|t| t.borrow().clone()) {
        return w;
    }
    ACK_WAIT
}

fn peers() -> Vec<PeerRef> {
    peers_file()
        .map(|p| peermsg::load_peers(&p))
        .unwrap_or_default()
}

/// The mode `id` gave this server there (`received` in peers.json).
fn received_mode(file: &std::path::Path, id: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    v["peers"]
        .as_array()?
        .iter()
        .find(|p| p["id"] == id)
        .map(|p| p["received"].as_str().unwrap_or("read-only").to_string())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Server<'_> {
    /// `link_send` to an address with `@`.
    pub(crate) fn link_send_peer(&self, addr: PeerAddr, body: &str) -> ToolOut {
        let my_id = self.me_id()?;
        let names = AgentNames::of(self.ledger);
        let me = names.name(&my_id).to_string();
        let all = peers();
        let p = peermsg::find_peer(&all, &addr.peer).map_err(fmt_err)?;
        if !p.active(now()) {
            return Err(format!(
                "peer {} is expired or revoked it; `jonggrang peer list` shows it",
                p.name
            ));
        }
        let ledger = SqliteLedger::open(self.ledger.root()).map_err(fmt_err)?;
        let row = ledger
            .peer_queue(&PeerQueue {
                peer: p,
                sender: &me,
                recipient: &addr.name,
                project: addr.project.as_deref(),
                body,
            })
            .map_err(fmt_err)?;
        let shown = PeerAddr {
            peer: p.name.clone(),
            ..addr
        };
        // Give a live link a moment to deliver it.
        let until = Instant::now() + ack_wait();
        let mut last = row.clone();
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            match ledger.peer_get(&row.id) {
                Ok(Some(r)) if r.status == "delivered" || r.status == "refused" => {
                    last = r;
                    break;
                }
                Ok(Some(r)) => last = r,
                _ => break,
            }
        }
        Ok(match last.status.as_str() {
            "delivered" => format!("delivered to {shown} (message {})", row.id),
            "refused" => format!(
                "refused by {}: {} (message {} to {shown})",
                p.name, last.reason, row.id
            ),
            "sent" => format!(
                "sent to {shown} (message {}): waiting for {}'s ack; you get a peer.delivered \
                 event, or a message from jonggrang if it is refused",
                row.id, p.name
            ),
            _ => format!(
                "queued for {} (offline): message {} to {shown} is sent when {} is reachable \
                 (the tunnel daemon must run: `jonggrang tunnel up`); you get a peer.delivered \
                 event, or a message from jonggrang if it is refused",
                p.name, row.id, p.name
            ),
        })
    }

    /// `task_add {board: "@peer[/project]"}`: delegates `nt` to a peer.
    pub(crate) fn task_add_peer(&self, board: &str, nt: NewTask) -> ToolOut {
        let Some(rest) = board.trim().strip_prefix('@') else {
            return Err(format!(
                "board {board:?}: use `@peer` or `@peer/project` (see `jonggrang peer list`)"
            ));
        };
        let addr = peermsg::parse_peer_addr(&format!("lead@{rest}"))
            .expect("has @")
            .map_err(fmt_err)?;
        let all = peers();
        let p = peermsg::find_peer(&all, &addr.peer).map_err(fmt_err)?;
        if !p.active(now()) {
            return Err(format!("peer {} is expired or revoked it", p.name));
        }
        match peers_file()
            .and_then(|f| received_mode(&f, &p.id))
            .as_deref()
        {
            Some("control") => {}
            m => {
                return Err(format!(
                    "task_add refused: peer {} gave this server mode {} there; delegating a task \
                     needs mode control (ask them: `jonggrang peer mode <us> control`)",
                    p.name,
                    m.unwrap_or("read-only")
                ))
            }
        }
        let by = AgentNames::of(self.ledger).name(&self.me_id()?).to_string();
        let root = self.ledger.root();
        let from_project = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let ledger = SqliteLedger::open(root).map_err(fmt_err)?;
        let pt = ledger
            .peer_task_offer(p, addr.project.as_deref(), &from_project, &by, &nt)
            .map_err(fmt_err)?;
        Ok(format!(
            "offered task {} to {}'s board: it waits there for a human or their lead to accept it \
             (its gate `{}` runs there). Here it is {}: task_get or task_wait {{on: \"{}\"}}; \
             you get a message from jonggrang when it is refused, blocked or done",
            pt.task_id,
            p.name,
            pt.offer.accept.as_deref().unwrap_or("none"),
            pt.proxy_id(),
            pt.proxy_id()
        ))
    }

    /// `task_get {id: "id@peer"}`.
    pub(crate) fn task_get_peer(&self, id: &str) -> ToolOut {
        let root = self.ledger.root();
        if !jg_core::db_path(root).is_file() {
            return Err(format!("there is no peer task {id}"));
        }
        let ledger = SqliteLedger::open(root).map_err(fmt_err)?;
        let pt = ledger
            .peer_task_get(id)
            .map_err(fmt_err)?
            .ok_or_else(|| format!("there is no peer task {id}"))?;
        let t = pt.as_task();
        Ok(pretty(&json!({
            "id": t.id,
            "peer": pt.peer_name,
            "title": t.title,
            "status": t.status.as_str(),
            "remote_status": pt.status,
            "remote_id": if pt.local_id.is_empty() { Value::Null } else { json!(pt.local_id) },
            "reason": if pt.reason.is_empty() { Value::Null } else { json!(pt.reason) },
            "accept": t.accept,
            "result": pt.result,
            "summary": pt.summary(),
        })))
    }

    /// One `link_list` row per paired server, with its message counts here
    /// and its agents as `<agent>@peer` rows when it shares them
    /// (`peermsg::peer_agents`), else `agents: "not shared"`.
    pub(crate) fn peer_rows(&self) -> Vec<Value> {
        let file = peers_file();
        let all = peers();
        // Never create a ledger just to list (a root without one: no counts).
        let root = self.ledger.root();
        let counts = if jg_core::db_path(root).is_file() {
            SqliteLedger::open(root)
                .and_then(|l| l.peer_counts())
                .unwrap_or_default()
        } else {
            vec![]
        };
        let t = now();
        let mut rows: Vec<Value> = all
            .iter()
            .map(|p| {
                let c = counts.iter().find(|c| c.peer == p.id);
                json!({
                    "peer": p.name,
                    "id": p.id.chars().take(10).collect::<String>(),
                    "status": if p.active(t) { "paired" } else { "expired or revoked" },
                    "address": format!("<agent>@{}", p.name),
                    "queued": c.map_or(0, |c| c.queued),
                    "delivered": c.map_or(0, |c| c.delivered),
                    "refused": c.map_or(0, |c| c.refused),
                    "expired": c.map_or(0, |c| c.expired),
                    "agents": match &file {
                        Some(f) if p.active(t) => peermsg::peer_agents(f, p),
                        _ => json!("not shared"),
                    },
                })
            })
            .collect();
        // Rows for peers removed since: their counts still show.
        for c in counts
            .iter()
            .filter(|c| !all.iter().any(|p| p.id == c.peer))
        {
            rows.push(json!({
                "peer": c.peer_name,
                "id": c.peer.chars().take(10).collect::<String>(),
                "status": "removed",
                "queued": c.queued,
                "delivered": c.delivered,
                "refused": c.refused,
                "expired": c.expired,
            }));
        }
        rows
    }
}
