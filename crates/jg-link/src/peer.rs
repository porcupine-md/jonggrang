//! The tunnel daemon's peer outbox and inbox on the project ledgers
//! (feature `peer`; docs/peers.md "Messages across servers").
//!
//! - [`LedgerPeerIo`] as `jg_tunnel::peer::Outbox` reads every project's
//!   `peer_outbox` (`link_send` to `name@peer` writes there, daemon or
//!   not), numbers rows per peer, settles acks (a refusal comes back to the
//!   sender as a link message from `jonggrang`), drops a removed peer's
//!   queue and expires rows left undelivered past `peers.outbox_expiry`
//!   ([`LedgerPeerIo::expire`], on each outbox pass and poll).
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
use jg_core::peertask::PeerTask;
use jg_core::SqliteLedger;
use jg_proto::Inbox as _;
use jg_proto::Ledger as _;
use jg_tunnel::peer::{Ack, AckStatus, Envelope, Inbox, Outbox, Peer};
use jg_tunnel::tokio::sync::Notify;
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The refusal reason of a numbered row whose project the daemon stopped
/// serving before it was sent.
pub const PROJECT_GONE: &str = "project_gone";

/// Lists the project roots the daemon serves (newest first): the recent
/// projects list in the CLI, temp dirs in tests.
pub type Roots = Box<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

/// The time in Unix seconds (injected in tests).
pub type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

/// The poller sweeps expired rows at most this often (seconds); an outbox
/// pass for a link always does.
const EXPIRE_EVERY: i64 = 60;

/// The ledger-backed peer outbox and inbox (see the module docs).
pub struct LedgerPeerIo {
    roots: Roots,
    ledgers: Mutex<HashMap<PathBuf, Arc<SqliteLedger>>>,
    /// The last seq given out per peer (this run; at least the ledgers' max).
    seqs: Mutex<HashMap<String, u64>>,
    wake: Arc<Notify>,
    clock: Clock,
    /// When the poller last swept for expired rows.
    swept: Mutex<i64>,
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
        Self::with_clock(
            roots,
            Box::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            }),
        )
    }

    /// [`LedgerPeerIo::new`] with its own clock (tests).
    pub fn with_clock(roots: Roots, clock: Clock) -> Arc<LedgerPeerIo> {
        Arc::new(LedgerPeerIo {
            roots,
            ledgers: Mutex::new(HashMap::new()),
            seqs: Mutex::new(HashMap::new()),
            wake: Arc::new(Notify::new()),
            clock,
            swept: Mutex::new(i64::MIN),
        })
    }

    /// Expires every served project's rows still undelivered after its
    /// `peers.outbox_expiry` (default 7d; `0`: never): each becomes
    /// `expired`, its sender gets a message from `jonggrang`, and a task
    /// offer's proxy is blocked. The rows expired.
    pub fn expire(&self) -> Vec<PeerOut> {
        let now = (self.clock)();
        *self.swept.lock().unwrap_or_else(|p| p.into_inner()) = now;
        self.ledgers()
            .into_iter()
            .flat_map(|(_, l)| l.peer_expire(now, &Self::tell_expired).unwrap_or_default())
            .collect()
    }

    /// [`LedgerPeerIo::expire`] unless the last sweep was under
    /// [`EXPIRE_EVERY`] ago.
    fn expire_due(&self) {
        let last = *self.swept.lock().unwrap_or_else(|p| p.into_inner());
        if (self.clock)().saturating_sub(last) >= EXPIRE_EVERY {
            self.expire();
        }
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
                io.expire_due();
                io.sync();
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

    /// Queues the status changes and results of accepted task offers
    /// for their peers (`task_event`, `task_result`); the poller runs it.
    pub fn sync(&self) {
        let mut n = 0;
        for (_, l) in self.ledgers() {
            n += l.peer_task_sync().unwrap_or(0);
        }
        if n > 0 {
            self.notify();
        }
    }

    /// A link message from `jonggrang` to the project's lead (by role).
    fn tell_lead(root: &Path, l: &SqliteLedger, text: &str) {
        let lead = l
            .list_agents()
            .unwrap_or_default()
            .into_iter()
            .find(|a| a.role == jg_proto::Role::Lead)
            .map(|a| a.id)
            .unwrap_or_else(|| "lead".into());
        if let Ok(inbox) = SqliteInbox::open(root) {
            let _ = inbox.send("jonggrang", &lead, text);
        }
    }

    /// Tells whoever delegated `t` what became of it.
    fn tell_proxy(root: &Path, t: &PeerTask) {
        let to = if t.by.is_empty() { "lead" } else { &t.by };
        if let Ok(inbox) = SqliteInbox::open(root) {
            let _ = inbox.send("jonggrang", to, &format!("peer task {}", t.summary()));
        }
    }

    /// A task envelope: an offer to this server, or a reply about one of
    /// our offers.
    fn deliver_task(&self, peer: &Peer, env: &Envelope) -> AckStatus {
        if env.kind == "task_offer" {
            let Some((root, l)) = self
                .ledgers()
                .into_iter()
                .find(|(r, _)| project_name(r).as_deref() == Some(env.project.as_str()))
            else {
                return AckStatus::OutOfScope;
            };
            let from = clean_sender(&env.from);
            let pt = match l.peer_task_offered(&peer.id, &peer.name, &from, &env.body) {
                Ok(pt) => pt,
                // A malformed offer: no status says "invalid"; it cannot
                // reach anyone here.
                Err(_) => return AckStatus::UnknownAgent,
            };
            if pt.status != "offered" {
                return AckStatus::Delivered;
            }
            let q = format!("{}/{}", peer.name, pt.task_id);
            let gate = pt.offer.accept.as_deref().unwrap_or("(none)");
            if jg_core::peertask::auto_accept(&root) {
                let text = match l.peer_task_accept(&q, "auto") {
                    Ok((_, t)) => format!(
                        "task {} from peer {} ({}@{}) was accepted automatically \
                         (peer_tasks: auto) and queued as {}. Its gate: `{gate}`",
                        pt.task_id, peer.name, from, peer.name, t.id
                    ),
                    Err(e) => format!(
                        "task offer {q} from {from}@{} could not be accepted automatically: {e}. \
                         `jonggrang peer accept {q}` or `jonggrang peer refuse {q}`",
                        peer.name
                    ),
                };
                Self::tell_lead(&root, &l, &text);
            } else {
                Self::tell_lead(
                    &root,
                    &l,
                    &format!(
                        "task offer {q} from {from}@{}: {:?}. Its gate runs here under sh -c: \
                         `{gate}`. Paths: {}. Accept: `jonggrang peer accept {q} --yes`; \
                         refuse: `jonggrang peer refuse {q} --reason …` (`jonggrang peer offers` lists them)",
                        peer.name,
                        pt.offer.title,
                        pt.offer.paths.join(", ")
                    ),
                );
            }
            return AckStatus::Delivered;
        }
        for (root, l) in self.ledgers() {
            match l.peer_task_update(&peer.id, &env.kind, &env.body) {
                Ok(Some(t)) => {
                    if t.is_final() || matches!(t.status.as_str(), "blocked" | "review") {
                        Self::tell_proxy(&root, &t);
                    }
                    return AckStatus::Delivered;
                }
                Ok(None) => continue,
                Err(_) => return AckStatus::UnknownAgent,
            }
        }
        AckStatus::UnknownAgent
    }

    fn notify(&self) {
        self.wake.notify_waiters();
        self.wake.notify_one();
    }

    /// The served roots that hold a ledger, with it open (never creates one).
    /// A root that left the list is closed and its numbered rows refused
    /// ([`LedgerPeerIo::flush_gone`]).
    fn ledgers(&self) -> Vec<(PathBuf, Arc<SqliteLedger>)> {
        let roots = (self.roots)();
        let gone: Vec<(PathBuf, Arc<SqliteLedger>)> = {
            let mut cache = self.ledgers.lock().unwrap_or_else(|p| p.into_inner());
            let keys: Vec<PathBuf> = cache
                .keys()
                .filter(|k| !roots.contains(k))
                .cloned()
                .collect();
            keys.into_iter()
                .filter_map(|k| cache.remove(&k).map(|l| (k, l)))
                .collect()
        };
        for (_, l) in gone {
            Self::flush_gone(&l);
        }
        let mut out = Vec::new();
        let mut cache = self.ledgers.lock().unwrap_or_else(|p| p.into_inner());
        for root in roots {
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
                // The refusal notices go into `messages` inside the
                // ledger's transactions: make sure the table exists.
                let _ = SqliteInbox::open(&root);
                let l = Arc::new(l);
                cache.insert(root.clone(), l.clone());
                out.push((root, l));
            }
        }
        out
    }

    /// `root` is no longer served: refuses its rows already numbered for a
    /// link (`sent`), and tells each sender. Their seqs will not be sent;
    /// the link resyncs past them (`jg_tunnel::peer::run_link`), and
    /// refusing them keeps them from coming back at an old seq if the
    /// root is served again. Rows not numbered yet stay queued: they get
    /// fresh seqs if it comes back.
    fn flush_gone(l: &SqliteLedger) {
        for peer in l.peer_waiting().unwrap_or_default() {
            for r in l.peer_pending(&peer).unwrap_or_default() {
                if r.seq == 0 {
                    continue;
                }
                let _ = l.peer_settle_with(&peer, &r.id, PROJECT_GONE, &Self::tell_refused);
            }
        }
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

    /// Tells the sender of a refused row why, as a link message from
    /// `jonggrang`. Runs inside the ledger transaction that refuses the row
    /// (`peer_settle_with` / `peer_drop_with`), so whoever sees the row
    /// `refused` also sees this notice.
    fn tell_refused(conn: &Connection, r: &PeerOut) {
        if let Some(body) = Self::refusal(r) {
            let _ = crate::send_in(conn, "jonggrang", &r.sender, &body);
        }
    }

    /// Tells the sender of an expired row, as a link message from
    /// `jonggrang`, inside the transaction that expires it.
    fn tell_expired(conn: &Connection, r: &PeerOut) {
        if let Some(body) = Self::expiry(r) {
            let _ = crate::send_in(conn, "jonggrang", &r.sender, &body);
        }
    }

    /// The notice for an expired row: a message or a task offer (`None`:
    /// the replies `jonggrang` itself queued about a peer's task).
    fn expiry(r: &PeerOut) -> Option<String> {
        let age = r
            .reason
            .strip_prefix("undelivered after ")
            .unwrap_or("too long");
        let why = format!(
            "{} was unreachable for {age} (peers.outbox_expiry in jonggrang.yaml), so it was dropped",
            r.peer_name
        );
        match r.kind.as_str() {
            "msg" => {
                let to = if r.project.is_empty() {
                    format!("{}@{}", r.recipient, r.peer_name)
                } else {
                    format!("{}@{}/{}", r.recipient, r.peer_name, r.project)
                };
                Some(format!(
                    "message {} to {to} expired: {why}; send it again when {} is back",
                    r.id, r.peer_name
                ))
            }
            "task_offer" => {
                let id = serde_json::from_str::<serde_json::Value>(&r.body)
                    .ok()
                    .and_then(|v| v["id"].as_str().map(str::to_string))
                    .unwrap_or_default();
                Some(format!(
                    "task offer {id} to peer {} expired: {why}; its proxy {id}@{} is blocked",
                    r.peer_name, r.peer_name
                ))
            }
            _ => None,
        }
    }

    /// The notice for a refused row (`None`: kinds nobody is told about).
    fn refusal(r: &PeerOut) -> Option<String> {
        if r.kind != "msg" {
            if r.kind == "task_offer" {
                let id = serde_json::from_str::<serde_json::Value>(&r.body)
                    .ok()
                    .and_then(|v| v["id"].as_str().map(str::to_string))
                    .unwrap_or_default();
                return Some(format!(
                    "task offer {id} to peer {} was refused: {}",
                    r.peer_name,
                    match r.reason.as_str() {
                        "mode" => "they did not give us mode control",
                        "out_of_scope" => "that project is not in the scope they gave us",
                        "rate_limited" => "rate limited (10 offers an hour)",
                        other => other,
                    }
                ));
            }
            return None;
        }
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
            PROJECT_GONE => {
                "this project left the tunnel daemon's served projects before it was sent; \
                 send it again"
                    .to_string()
            }
            other => other.to_string(),
        };
        Some(format!("message {} to {to} was refused: {why}", r.id))
    }

    fn envelope(r: &PeerOut) -> Envelope {
        Envelope {
            id: r.id.clone(),
            seq: r.seq,
            kind: r.kind.clone(),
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
            .peer_queue_kind(
                &PeerQueue {
                    peer: &p,
                    sender: &env.from,
                    recipient: &env.to,
                    project,
                    body: &env.body,
                },
                if env.kind.is_empty() {
                    "msg"
                } else {
                    &env.kind
                },
            )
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
        // Throttled: this runs on every link loop turn, every dial tick and
        // every `peer list`; a full sweep takes a write lock per project.
        self.expire_due();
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
        for (_, l) in self.ledgers() {
            let settled = l.peer_settle_with(peer, &ack.id, ack.status.as_str(), &|c, r| {
                if r.status == "refused" {
                    Self::tell_refused(c, r);
                }
            });
            if let Ok(Some(_)) = settled {
                return;
            }
        }
    }

    fn drop_peer(&self, peer: &str, why: &str) {
        for (root, l) in self.ledgers() {
            let _ = l.peer_drop_with(peer, why, &Self::tell_refused);
            for t in l.peer_tasks_revoke(peer, why).unwrap_or_default() {
                if t.dir == "out" {
                    Self::tell_proxy(&root, &t);
                }
            }
        }
    }
}

/// The whole board of one project for a peer's `board_get`: the same
/// fields as the operator's `team_status` (tasks, agents, approvals). The
/// link cuts it to the peer's scope (`jg_tunnel::peer::board_view`)
/// before it leaves, so nothing here is sent as is.
pub fn board_json(l: &SqliteLedger) -> anyhow::Result<serde_json::Value> {
    use serde_json::json;
    let agents = l.list_agents()?;
    let name = |id: &str| {
        agents
            .iter()
            .find(|a| a.id.as_str() == id)
            .map(|a| a.name.to_string())
            .unwrap_or_else(|| id.to_string())
    };
    let tasks = l.list_tasks(None)?;
    let rows: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| {
            let mut v = json!({"id": t.id, "title": t.title, "status": t.status.as_str()});
            if let Some(a) = &t.assignee {
                v["assignee"] = json!(name(a));
            }
            if !t.deps.is_empty() {
                v["deps"] = json!(t.deps);
            }
            v
        })
        .collect();
    let approvals: Vec<serde_json::Value> = tasks
        .iter()
        .filter(|t| t.status == jg_proto::TaskStatus::Approval)
        .map(|t| {
            let lanes: Vec<serde_json::Value> = l
                .review_lanes(&t.id)
                .unwrap_or_default()
                .iter()
                .map(|x| json!({"lane": x.lane, "approved": x.approved}))
                .collect();
            let mut v = json!({"id": t.id, "title": t.title, "lanes": lanes});
            if let Some(a) = &t.assignee {
                v["assignee"] = json!(name(a));
            }
            v
        })
        .collect();
    let task_of = |id: &str| {
        tasks
            .iter()
            .find(|t| t.assignee.as_deref() == Some(id) && !t.status.is_finished())
            .map(|t| t.id.clone())
    };
    let agents: Vec<serde_json::Value> = agents
        .iter()
        .map(|a| {
            json!({"name": a.name, "role": a.role.as_str(), "status": a.status,
                   "task": task_of(&a.id)})
        })
        .collect();
    Ok(json!({"tasks": rows, "approvals": approvals, "agents": agents}))
}

impl Inbox for LedgerPeerIo {
    fn board(&self, _peer: &Peer, project: &str) -> Result<serde_json::Value, String> {
        let (_, l) = self
            .ledgers()
            .into_iter()
            .find(|(r, _)| project_name(r).as_deref() == Some(project))
            .ok_or_else(|| "out_of_scope".to_string())?;
        board_json(&l).map_err(|e| format!("reading the board: {e}"))
    }

    fn deliver(&self, peer: &Peer, env: &Envelope) -> AckStatus {
        if env.kind != "msg" && !env.kind.is_empty() {
            if env.kind.starts_with("task_") {
                return self.deliver_task(peer, env);
            }
            return AckStatus::UnknownAgent;
        }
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
