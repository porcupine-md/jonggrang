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

    /// One `link_list` row per paired server, with its message counts here.
    /// A peer's agents are not listed: sharing them is not offered yet.
    pub(crate) fn peer_rows(&self) -> Vec<Value> {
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
                    "agents": "not shared",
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
            }));
        }
        rows
    }
}
