//! The tunnel daemon's peer outbox and inbox on the project ledgers
//! (feature `peer`; docs/peers.md "Messages across servers").
//!
//! - [`LedgerPeerIo`] as `jg_tunnel::peer::Outbox` reads every project's
//!   `peer_outbox` (`link_send` to `name@peer` writes there, daemon or
//!   not), numbers rows per peer, settles acks (a refusal comes back to the
//!   sender as a link message from `jonggrang`) and drops a removed peer's
//!   queue.
//! - As `jg_tunnel::peer::Inbox` it writes a received envelope into the
//!   target project's `messages` with sender `name@peer`, once per
//!   envelope id ([`SqliteInbox::deliver_peer`]).
//!
//! The daemon wires it with `cfg.peer_io = PeerIo { outbox, inbox, wake }`
//! from [`LedgerPeerIo::outbox`], [`LedgerPeerIo::inbox`] and
//! [`LedgerPeerIo::wake`], and starts [`LedgerPeerIo::spawn_poller`] so a
//! row queued by another process wakes the live link.
use crate::{PeerDelivery, SqliteInbox};
use jg_core::peermsg::{PeerOut, PeerQueue, PeerRef, PEER_MAX_BODY};
use jg_core::SqliteLedger;
use jg_proto::Inbox as _;
use jg_tunnel::peer::{Ack, AckStatus, Envelope, Inbox, Outbox, Peer};
use jg_tunnel::tokio::sync::Notify;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// Lists the project roots the daemon serves (newest first): the recent
/// projects list in the CLI, temp dirs in tests.
pub type Roots = Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

/// The ledger-backed peer outbox and inbox (see the module docs).
pub struct LedgerPeerIo {
    roots: Roots,
    ledgers: Mutex<HashMap<PathBuf, Arc<SqliteLedger>>>,
    /// The last seq given out per peer (this run; at least the ledgers' max).
    seqs: Mutex<HashMap<String, u64>>,
    wake: Arc<Notify>,
}

/// The project a root serves to peers: its directory name.
pub fn project_name(root: &Path) -> Option<String> {
    root.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
}

/// A remote sender's name made safe to show (`name` in `name@peer`).
fn clean_sender(s: &str) -> String {
    let n: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '@' | '/' | '\\'))
        .take(64)
        .collect();
    if n.is_empty() {
        "unknown".into()
    } else {
        n
    }
}

impl LedgerPeerIo {
    pub fn new(roots: Roots) -> Arc<LedgerPeerIo> {
        Arc::new(LedgerPeerIo {
            roots,
            ledgers: Mutex::new(HashMap::new()),
            seqs: Mutex::new(HashMap::new()),
            wake: Arc::new(Notify::new()),
        })
    }

    pub fn outbox(self: &Arc<Self>) -> Arc<dyn Outbox> {
        self.clone()
    }

    pub fn inbox(self: &Arc<Self>) -> Arc<dyn Inbox> {
        self.clone()
    }

    /// Woken when a project queued something for a peer.
    pub fn wake(&self) -> Arc<Notify> {
        self.wake.clone()
    }

    /// Starts a thread that looks at the queues every `every` and wakes the
    /// links when a new row is waiting. It ends with the last handle.
    pub fn spawn_poller(self: &Arc<Self>, every: Duration) {
        let me: Weak<LedgerPeerIo> = Arc::downgrade(self);
        std::thread::spawn(move || {
            let mut last: Vec<String> = Vec::new();
            loop {
                std::thread::sleep(every);
                let Some(io) = me.upgrade() else { return };
                let mut now: Vec<String> = io
                    .ledgers()
                    .iter()
                    .flat_map(|(_, l)| l.peer_waiting().unwrap_or_default())
                    .flat_map(|p| {
                        io.pending(&p)
                            .into_iter()
                            .map(|(_, r)| r.id)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                now.sort();
                now.dedup();
                if now.iter().any(|id| last.binary_search(id).is_err()) {
                    io.notify();
                }
                last = now;
            }
        });
    }

    fn notify(&self) {
        self.wake.notify_waiters();
        self.wake.notify_one();
    }

    /// The served roots that hold a ledger, with it open (never creates one).
    fn ledgers(&self) -> Vec<(PathBuf, Arc<SqliteLedger>)> {
        let mut out = Vec::new();
        let mut cache = self.ledgers.lock().unwrap_or_else(|p| p.into_inner());
        for root in (self.roots)() {
            if out.iter().any(|(r, _)| *r == root) {
                continue;
            }
            if let Some(l) = cache.get(&root) {
                out.push((root, l.clone()));
                continue;
            }
            if !jg_core::db_path(&root).is_file() {
                continue;
            }
            if let Ok(l) = SqliteLedger::open(&root) {
                let l = Arc::new(l);
                cache.insert(root.clone(), l.clone());
                out.push((root, l));
            }
        }
        out
    }

    /// Every waiting row for `peer` across projects, with its root.
    fn pending(&self, peer: &str) -> Vec<(PathBuf, PeerOut)> {
        self.ledgers()
            .into_iter()
            .flat_map(|(root, l)| {
                l.peer_pending(peer)
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |r| (root.clone(), r))
            })
            .collect()
    }

    /// Tells the sender of a refused row why, as a link message.
    fn tell_refused(root: &Path, r: &PeerOut) {
        let to = if r.project.is_empty() {
            format!("{}@{}", r.recipient, r.peer_name)
        } else {
            format!("{}@{}/{}", r.recipient, r.peer_name, r.project)
        };
        let why = match r.reason.as_str() {
            "unknown_agent" => "no such agent there".to_string(),
            "out_of_scope" => "that project is not in the scope they gave us".to_string(),
            "mode" => "the mode they gave us does not allow it".to_string(),
            "too_large" => "the message is too large".to_string(),
            "rate_limited" => "rate limited by the peer; send it again later".to_string(),
            other => other.to_string(),
        };
        if let Ok(inbox) = SqliteInbox::open(root) {
            let _ = inbox.send(
                "jonggrang",
                &r.sender,
                &format!("message {} to {to} was refused: {why}", r.id),
            );
        }
    }

    fn envelope(r: &PeerOut) -> Envelope {
        Envelope {
            id: r.id.clone(),
            seq: r.seq,
            kind: "msg".into(),
            from: r.sender.clone(),
            to: r.recipient.clone(),
            project: r.project.clone(),
            at: u64::try_from(r.at).unwrap_or(0),
            body: r.body.clone(),
        }
    }
}

impl Outbox for LedgerPeerIo {
    /// Queues into the first served project (the daemon's own sends;
    /// agents queue through `link_send`).
    fn push(&self, peer: &str, env: Envelope) -> anyhow::Result<Envelope> {
        if env.body.len() > PEER_MAX_BODY {
            anyhow::bail!(
                "message of {} bytes is over the {} KiB limit",
                env.body.len(),
                PEER_MAX_BODY / 1024
            );
        }
        let (_, l) = self
            .ledgers()
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("no project ledger to queue into"))?;
        let p = PeerRef {
            id: peer.into(),
            name: peer.into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let project = (!env.project.is_empty()).then_some(env.project.as_str());
        let row = l
            .peer_queue(&PeerQueue {
                peer: &p,
                sender: &env.from,
                recipient: &env.to,
                project,
                body: &env.body,
            })
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = self
            .unacked(peer)
            .into_iter()
            .find(|e| e.id == row.id)
            .unwrap_or_else(|| Self::envelope(&row));
        self.notify();
        Ok(out)
    }

    fn unacked(&self, peer: &str) -> Vec<Envelope> {
        let mut rows = self.pending(peer);
        if rows.iter().any(|(_, r)| r.seq == 0) {
            let mut seqs = self.seqs.lock().unwrap_or_else(|p| p.into_inner());
            let floor = self
                .ledgers()
                .iter()
                .map(|(_, l)| l.peer_max_seq(peer).unwrap_or(0))
                .max()
                .unwrap_or(0);
            let last = seqs.entry(peer.to_string()).or_insert(0);
            *last = (*last).max(floor);
            let mut fresh: Vec<&mut (PathBuf, PeerOut)> =
                rows.iter_mut().filter(|(_, r)| r.seq == 0).collect();
            fresh.sort_by(|a, b| (a.1.at, &a.1.id).cmp(&(b.1.at, &b.1.id)));
            let ledgers = self.ledgers();
            for (root, r) in fresh {
                let Some((_, l)) = ledgers.iter().find(|(x, _)| x == root) else {
                    continue;
                };
                *last += 1;
                if l.peer_number(&r.id, *last).unwrap_or(false) {
                    r.seq = *last;
                }
            }
        }
        let mut out: Vec<Envelope> = rows
            .iter()
            .filter(|(_, r)| r.seq > 0)
            .map(|(_, r)| Self::envelope(r))
            .collect();
        out.sort_by_key(|e| e.seq);
        out
    }

    fn acked(&self, peer: &str, ack: &Ack) {
        for (root, l) in self.ledgers() {
            if let Ok(Some(r)) = l.peer_settle(peer, &ack.id, ack.status.as_str()) {
                if r.status == "refused" {
                    Self::tell_refused(&root, &r);
                }
                return;
            }
        }
    }

    fn drop_peer(&self, peer: &str, why: &str) {
        for (root, l) in self.ledgers() {
            for r in l.peer_drop(peer, why).unwrap_or_default() {
                Self::tell_refused(&root, &r);
            }
        }
    }
}

impl Inbox for LedgerPeerIo {
    fn deliver(&self, peer: &Peer, env: &Envelope) -> AckStatus {
        let Some(root) = (self.roots)().into_iter().find(|r| {
            project_name(r).as_deref() == Some(env.project.as_str())
                && jg_core::db_path(r).is_file()
        }) else {
            return AckStatus::OutOfScope;
        };
        let body = jg_hook::security::redact(&env.body).into_owned();
        if body.len() > PEER_MAX_BODY {
            return AckStatus::TooLarge;
        }
        let from = format!("{}@{}", clean_sender(&env.from), peer.name);
        let to = if env.to.trim().is_empty() {
            "lead"
        } else {
            env.to.trim()
        };
        match SqliteInbox::open(&root).and_then(|i| i.deliver_peer(&env.id, &from, to, &body)) {
            Ok(PeerDelivery::Delivered { .. }) => AckStatus::Delivered,
            Ok(PeerDelivery::UnknownAgent) => AckStatus::UnknownAgent,
            // A ledger that cannot be written: no status says "try again",
            // and an unacked envelope would block the queue; tell the
            // sender it did not arrive.
            Err(_) => AckStatus::UnknownAgent,
        }
    }
}

#[cfg(test)]
mod tests;
