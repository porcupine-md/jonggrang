//! jonggrang peers, the transport core (design: `docs/peers.md`): two
//! jonggrang servers that know each other and talk both ways.
//!
//! - [`PeerStore`]: `peers.json` in the tunnel dir (`0600`, a credential
//!   store agents cannot read), one [`Peer`] row per paired server.
//! - [`PeerUri`]: the `jonggrang://pair?…&peer=1` URI of `peer invite`.
//! - [`Hello`]: the first line each way after `JGT\x01`, and
//!   [`negotiate`] (version check, feature intersection).
//! - [`Envelope`] / [`Ack`] / [`Bye`]: one JSON line each.
//! - [`run_link`]: one live peer link over any byte stream (an iroh
//!   stream on [`PEER_ALPN`], or a lite stream): in-order delivery by
//!   `seq`, acks, resend of everything unacked after a reconnect, seen-id
//!   dedupe for 7 days, at most [`MAX_IN_FLIGHT`] unacked, [`MAX_BODY`]
//!   bodies, per-peer rate limits, mode and project scope, and a close
//!   (revoke, mode change) that the other side learns as a [`Bye`].
//! - [`BoardGet`] / [`BoardReply`]: a read of the peer's board on the live
//!   link (feature `board`; not stored, not acked: an answer or nothing),
//!   asked with [`PeerState::board`], served by [`Inbox::board`] and cut to
//!   the peer's scope by [`board_view`].
//! - [`Outbox`] / [`Inbox`]: where envelopes come from and go to; the
//!   messages layer backs them with the project ledger ([`MemOutbox`] is
//!   the in-memory one).
//! - [`check_peer_alpn`], [`check_device_kind`]: who may open what.
//! - [`Links`]: one live link per peer (lower host id wins a dial race),
//!   and closing a peer's link at once. [`Backoff`] for redials.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch, Notify};

use crate::pair_uri::{PairUri, PairUriError};
use crate::store::{lock_beside, log_event, now, write_private_atomic, Devices, Event, TunnelDir};
use crate::{StreamKind, STREAM_HEADER};

/// The ALPN of the peer stream (also the lite handshake's ALPN).
pub const PEER_ALPN: &[u8] = b"jonggrang/peer/1";
/// The peer protocol version in [`Hello::v`].
pub const PEER_VERSION: u32 = 1;
/// The features this build can carry on a link.
pub const FEATURES: &[&str] = &["msg", "task", "board"];
/// Largest envelope body, in bytes.
pub const MAX_BODY: usize = 64 * 1024;
/// Longest line on a peer stream (a body JSON-escaped, plus the fields).
pub const MAX_PEER_LINE: usize = 8 * MAX_BODY;
/// Most envelopes sent and not yet acked.
pub const MAX_IN_FLIGHT: usize = 64;
/// How long seen envelope ids are kept (and unsent envelopes live).
pub const SEEN_WINDOW: u64 = 7 * 86_400;
/// Per-peer limits: messages a minute, messages an hour, task offers an hour.
pub const MSGS_PER_MIN: usize = 60;
pub const MSGS_PER_HOUR: usize = 1000;
/// Board reads (`board_get`) a peer may make in a minute; past it the
/// answer is the error `rate_limited`.
pub const BOARD_GETS_PER_MIN: usize = 30;
pub const OFFERS_PER_HOUR: usize = 10;
/// Most out-of-order envelopes held back waiting for a gap.
const MAX_HELD: usize = MAX_IN_FLIGHT;
/// How long the other side may take for its header and hello.
const HELLO_TIMEOUT: Duration = Duration::from_secs(30);

/// `peers.json` in the tunnel dir.
pub fn peers_path(dir: &TunnelDir) -> PathBuf {
    dir.path.join("peers.json")
}

// ---- the store -----------------------------------------------------------

/// What a peer may do on this server (never `full`: a peer gets no shell,
/// exec, ssh, term or fwd in any mode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PeerMode {
    /// Board views and messages.
    #[default]
    ReadOnly,
    /// Also delegated tasks (`task_offer`).
    Control,
}

impl PeerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PeerMode::ReadOnly => "read-only",
            PeerMode::Control => "control",
        }
    }
}

impl std::fmt::Display for PeerMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for PeerMode {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.trim() {
            "read-only" | "readonly" | "ro" => Ok(PeerMode::ReadOnly),
            "control" => Ok(PeerMode::Control),
            other => bail!("bad peer mode {other:?} (read-only or control)"),
        }
    }
}

/// One paired server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// Its host id (the endpoint id of its `host.key`).
    pub id: String,
    /// Its name here (`name@peer`), unique in the store.
    pub name: String,
    /// How to dial it over iroh: a ticket (`jgt1…`); `None`: by id alone
    /// (mDNS, n0 lookup).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh: Option<String>,
    /// Its lite addresses (`HOST:PORT`), in dial order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
    /// `iroh` or `lite` to pin one transport; `None`: iroh, then lite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    /// What it may do here.
    pub granted: PeerMode,
    /// What it lets us do there (as it told us at pairing).
    pub received: PeerMode,
    /// The projects here it may see and message into (names).
    #[serde(default)]
    pub projects: Vec<String>,
    pub added: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// It removed us: no more dialing (`peer list`: revoked by peer).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub revoked_by_peer: bool,
    /// The projects there it lets us see and name, as it last told us (a
    /// hello or a `mode` envelope); `None`: not told yet (an older peer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_projects: Option<Vec<String>>,
    /// We share our agents with it (`peer scope <peer> --agents on`): its
    /// board reads of projects in its scope carry our agents' names,
    /// roles, status and current task id. Off by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents: bool,
    /// It shares its agents with us, as it last told us (a hello or a
    /// `mode` envelope); false from an older peer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub received_agents: bool,
}

impl Peer {
    pub fn expired(&self, now: u64) -> bool {
        self.expires.is_some_and(|e| e <= now)
    }

    /// Usable for a link: not expired, not revoked by the peer.
    pub fn active(&self, now: u64) -> bool {
        !self.expired(now) && !self.revoked_by_peer
    }

    pub fn in_scope(&self, project: &str) -> bool {
        valid_project(project) && self.projects.iter().any(|p| p == project)
    }

    /// The project an envelope's `project` names here: itself, or for an
    /// empty one (`name@peer` without `/project`) the only project in
    /// scope. `None`: out of scope, or more than one project to pick from.
    pub fn scope_project(&self, project: &str) -> Option<String> {
        match (project, self.projects.as_slice()) {
            ("", [only]) if valid_project(only) => Some(only.clone()),
            ("", _) => None,
            (p, _) if self.in_scope(p) => Some(p.to_string()),
            _ => None,
        }
    }
}

/// A project name as a peer may give it: no path tricks.
pub fn valid_project(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 128
        && p != "."
        && p != ".."
        && !p.contains(['/', '\\', '*', '@'])
        && !p.chars().any(char::is_control)
}

/// `peers.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerStore {
    #[serde(default)]
    pub peers: Vec<Peer>,
    /// Peers removed here (`peer remove`), newest last: a removed key that
    /// dials again is told it was revoked ([`crate::daemon::CLOSE_REVOKED`])
    /// instead of a plain refusal, so it stops redialing even when it was
    /// offline at the removal. Pairing the key again drops its row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<RemovedPeer>,
}

/// A peer removed here, remembered so its key learns it was revoked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedPeer {
    pub id: String,
    pub name: String,
    pub at: u64,
    /// Its last known addresses (as [`Peer::iroh`], [`Peer::lite`],
    /// [`Peer::transport`]): the daemon dials them to deliver the revoke.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    /// Delivering the revoke to an offline peer; `None`: nothing to
    /// deliver (a row from an older build, or the peer had revoked us).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke: Option<RevokeState>,
}

/// Where delivering a revoke to a removed peer stands
/// ([`RemovedPeer::revoke`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RevokeState {
    /// The daemon dials the peer (with backoff) until it acks.
    Pending,
    /// The peer read the revoke (or already no longer had us).
    Acked,
    /// No ack within the retry window (7 days by default).
    GaveUp,
}

impl RevokeState {
    pub fn as_str(self) -> &'static str {
        match self {
            RevokeState::Pending => "pending",
            RevokeState::Acked => "acked",
            RevokeState::GaveUp => "gave-up",
        }
    }
}

/// Most removed peers [`PeerStore`] remembers (the oldest are forgotten).
pub const MAX_REMOVED: usize = 1000;

impl PeerStore {
    /// Missing file: empty.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("reading the peers store {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(PeerStore::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Writes atomically, `0600`.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// Loads, applies `f`, saves: one read-modify-write, under the lock
    /// file beside `path` ([`lock_beside`]) so the CLI and the daemon
    /// never lose each other's changes.
    pub fn update<T>(path: &Path, f: impl FnOnce(&mut PeerStore) -> Result<T>) -> Result<T> {
        let _lock = lock_beside(path)?;
        let mut s = PeerStore::load(path)?;
        let out = f(&mut s)?;
        s.save(path)?;
        Ok(out)
    }

    pub fn get(&self, id: &str) -> Option<&Peer> {
        self.peers.iter().find(|p| p.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.id == id)
    }

    /// A peer by id, name or unique id prefix (6+ characters).
    pub fn find(&self, query: &str) -> Result<&Peer> {
        let q = query.trim();
        if let Some(p) = self.get(q) {
            return Ok(p);
        }
        let hits: Vec<&Peer> = self
            .peers
            .iter()
            .filter(|p| p.name == q || (q.len() >= 6 && p.id.starts_with(q)))
            .collect();
        match hits.as_slice() {
            [p] => Ok(p),
            [] => bail!("no peer {q:?} (see `jonggrang peer list`)"),
            _ => bail!("{q:?} matches {} peers; give more of its id", hits.len()),
        }
    }

    /// Adds `p`, replacing the row with its id; refuses a name another
    /// peer already has.
    pub fn upsert(&mut self, p: Peer) -> Result<()> {
        if self.peers.iter().any(|x| x.name == p.name && x.id != p.id) {
            bail!(
                "another peer is already called {:?}; pick another --name",
                p.name
            );
        }
        self.peers.retain(|x| x.id != p.id);
        self.removed.retain(|x| x.id != p.id);
        self.peers.push(p);
        Ok(())
    }

    /// `name` if no other peer than `id` has it, else `name-<id prefix>`
    /// (then a number) so two peers never share a name.
    pub fn unique_name(&self, name: &str, id: &str) -> String {
        let taken = |n: &str| self.peers.iter().any(|p| p.name == n && p.id != id);
        if !taken(name) {
            return name.to_string();
        }
        let base: String = format!("{name}-{}", &id[..6.min(id.len())]);
        let base: String = base.chars().take(32).collect();
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|i| {
                let s = i.to_string();
                format!("{}{s}", &base[..base.len().min(32 - s.len())])
            })
            .find(|n| !taken(n))
            .expect("some number is free")
    }

    /// Renames the peer `query` (name, id or id prefix) here to `new`
    /// (local only: the peer is not told). Refuses a name another peer
    /// has. The renamed row and its old name.
    pub fn rename(&mut self, query: &str, new: &str) -> Result<(Peer, String)> {
        let new = clean_peer_name(new)?;
        let id = self.find(query)?.id.clone();
        if self.peers.iter().any(|p| p.name == new && p.id != id) {
            bail!("another peer is already called {new:?}");
        }
        let p = self.get_mut(&id).expect("found above");
        let old = std::mem::replace(&mut p.name, new);
        Ok((p.clone(), old))
    }

    /// Removes the peer `id` and remembers it as removed (see
    /// [`PeerStore::removed`]), with a pending revoke for the daemon to
    /// deliver (none when the peer had already revoked us).
    pub fn remove(&mut self, id: &str) -> Option<Peer> {
        let i = self.peers.iter().position(|p| p.id == id)?;
        let p = self.peers.remove(i);
        self.removed.retain(|x| x.id != p.id);
        self.removed.push(RemovedPeer {
            id: p.id.clone(),
            name: p.name.clone(),
            at: now(),
            iroh: p.iroh.clone(),
            lite: p.lite.clone(),
            transport: p.transport.clone(),
            revoke: (!p.revoked_by_peer).then_some(RevokeState::Pending),
        });
        let extra = self.removed.len().saturating_sub(MAX_REMOVED);
        self.removed.drain(..extra);
        Some(p)
    }

    /// The removed peers whose revoke is still to be delivered.
    pub fn pending_revokes(&self) -> impl Iterator<Item = &RemovedPeer> {
        self.removed
            .iter()
            .filter(|r| r.revoke == Some(RevokeState::Pending) && self.get(&r.id).is_none())
    }

    /// Sets the revoke state of the removed row `id` removed at `at`
    /// (still pending); false when that row is gone (paired again) or
    /// already settled.
    pub fn settle_revoke(&mut self, id: &str, at: u64, to: RevokeState) -> bool {
        if self.get(id).is_some() {
            return false;
        }
        match self
            .removed
            .iter_mut()
            .find(|r| r.id == id && r.at == at && r.revoke == Some(RevokeState::Pending))
        {
            Some(r) => {
                r.revoke = Some(to);
                true
            }
            None => false,
        }
    }

    /// Was `id` a peer here that was removed (and not paired again)?
    pub fn was_removed(&self, id: &str) -> bool {
        self.get(id).is_none() && self.removed.iter().any(|x| x.id == id)
    }

    /// The close code for refusing the key `id` on the peer stream:
    /// [`crate::daemon::CLOSE_REVOKED`] for a removed peer (it stops
    /// redialing), else [`crate::daemon::CLOSE_REFUSED`].
    pub fn refusal_code(&self, id: &str) -> u32 {
        if self.was_removed(id) {
            crate::daemon::CLOSE_REVOKED
        } else {
            crate::daemon::CLOSE_REFUSED
        }
    }
}

/// A peer's local name: `[a-z0-9_-]`, at most 32, lower case (it is the
/// `@peer` of an address).
pub fn clean_peer_name(n: &str) -> Result<String> {
    let n = n.trim().to_ascii_lowercase();
    if n.is_empty()
        || n.len() > 32
        || !n
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("bad peer name {n:?}: 1 to 32 of a-z, 0-9, - and _");
    }
    Ok(n)
}

// ---- who may open what -----------------------------------------------------

/// May the key `id` open the peer stream? Only an active `peers.json`
/// key; a `devices.json` key (a tunnel device) may not.
pub fn check_peer_alpn(peers: &PeerStore, devices: &Devices, id: &str) -> Result<Peer, String> {
    match peers.get(id) {
        Some(p) if p.expired(now()) => Err("this peer's pairing expired; pair again".into()),
        Some(p) if p.revoked_by_peer => Err(REFUSED_REVOKED.into()),
        Some(p) => Ok(p.clone()),
        None if devices.get(id).is_some() => {
            Err("a tunnel device is not a peer: the peer stream is for paired servers".into())
        }
        None if peers.was_removed(id) => Err("revoked: this peer was removed here".into()),
        None => Err(REFUSED_UNKNOWN.into()),
    }
}

/// The refusal of a key that revoked us (we learned it): a revoke
/// delivery dial that gets it knows the peer has applied it.
pub const REFUSED_REVOKED: &str = "this peer was revoked";
/// The refusal of a key that is not a peer here.
pub const REFUSED_UNKNOWN: &str = "not a paired peer";

/// May the key `id` open a device stream of `kind`? A peer key may open
/// only `pair` (term, exec, ssh, candi, fwd and operator stay tunnel-device
/// features); others are left to the device checks.
pub fn check_device_kind(peers: &PeerStore, id: &str, kind: StreamKind) -> Result<(), String> {
    if kind != StreamKind::Pair && peers.get(id).is_some() {
        return Err(format!(
            "a peer may not open the {kind} stream (peers get messages and tasks only)"
        ));
    }
    Ok(())
}

// ---- the pairing URI with the peer flag --------------------------------------

/// A `jonggrang://pair` URI of `peer invite`: the tunnel pairing URI (v=1)
/// plus `peer=1`. A v=1 reader that does not know the flag ignores it and
/// sees a plain pairing URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerUri {
    pub pair: PairUri,
    /// `peer=1`: pair as a peer (both ways), not as a device.
    pub peer: bool,
}

impl PeerUri {
    /// Parses any pairing URI; `peer` says whether it carried `peer=1`.
    pub fn parse(text: &str) -> Result<PeerUri, PairUriError> {
        let pair = PairUri::parse(text)?;
        let s = text.trim().split('#').next().unwrap_or("");
        let query = s.split_once('?').map_or("", |(_, q)| q);
        let peer = query
            .split('&')
            .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == "peer"))
            .is_some_and(|(_, v)| v == "1");
        Ok(PeerUri { pair, peer })
    }

    pub fn to_uri(&self) -> String {
        let mut s = self.pair.to_uri();
        if self.peer {
            s.push_str("&peer=1");
        }
        s
    }
}

impl std::fmt::Display for PeerUri {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_uri())
    }
}

// ---- hello -------------------------------------------------------------------

/// The first line each way after `JGT\x01`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub v: u32,
    /// The sender's host id.
    pub host: String,
    /// The sender's own name for itself.
    pub name: String,
    /// The sender's jonggrang version.
    pub version: String,
    #[serde(default)]
    pub features: Vec<String>,
    /// What the sender gives the receiver there now (its `granted` and
    /// scope for us); `None` from an older peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<Grant>,
}

/// What one side lets the other do: its mode, the projects it may name
/// there and whether it sees that side's agents. Carried in the [`Hello`]
/// and in a `mode` envelope (body: this as JSON) when it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub mode: PeerMode,
    #[serde(default)]
    pub projects: Vec<String>,
    /// The sender shares its agents (`peer scope --agents on`); absent
    /// (false) from an older peer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents: bool,
}

/// The envelope type that tells the other side its new [`Grant`].
pub const MODE_ENVELOPE: &str = "mode";
/// Most projects a [`Grant`] may name.
const MAX_GRANT_PROJECTS: usize = 256;

impl Grant {
    /// The grant `peer` has here (what we give it).
    pub fn of(peer: &Peer) -> Grant {
        Grant {
            mode: peer.granted,
            projects: peer.projects.clone(),
            agents: peer.agents,
        }
    }

    /// A grant as the peer sent it, with bad project names dropped.
    pub fn cleaned(mut self) -> Grant {
        self.projects.retain(|p| valid_project(p));
        self.projects.truncate(MAX_GRANT_PROJECTS);
        self
    }

    /// Whether `peer`'s row already says this is what we received.
    pub fn matches_received(&self, peer: &Peer) -> bool {
        peer.received == self.mode
            && peer.received_projects.as_ref() == Some(&self.projects)
            && peer.received_agents == self.agents
    }

    /// Records this grant as what `peer` lets us do there.
    pub fn apply_received(&self, peer: &mut Peer) {
        peer.received = self.mode;
        peer.received_projects = Some(self.projects.clone());
        peer.received_agents = self.agents;
    }

    /// The `mode` envelope that announces this grant.
    pub fn envelope(&self) -> Envelope {
        Envelope {
            id: String::new(),
            seq: 0,
            kind: MODE_ENVELOPE.into(),
            from: "jonggrang".into(),
            to: String::new(),
            project: String::new(),
            at: 0,
            body: serde_json::to_string(self).expect("serializes"),
        }
    }
}

impl Hello {
    /// This build's hello for `host` called `name`.
    pub fn local(host: impl Into<String>, name: impl Into<String>) -> Hello {
        Hello {
            v: PEER_VERSION,
            host: host.into(),
            name: name.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            features: FEATURES.iter().map(|f| f.to_string()).collect(),
            grant: None,
        }
    }

    /// This hello, also telling the other side what it may do here.
    pub fn with_grant(mut self, grant: Grant) -> Hello {
        self.grant = Some(grant);
        self
    }
}

/// Checks the other side's hello against the authenticated key
/// `remote_id` and returns the features the link carries (both sides
/// have them). A newer protocol is refused with what to do.
pub fn negotiate(local: &Hello, remote: &Hello, remote_id: &str) -> Result<Vec<String>, String> {
    if remote.v > local.v {
        return Err(format!(
            "peer protocol {} is newer than ours ({}): upgrade jonggrang here (the peer runs {})",
            remote.v, local.v, remote.version
        ));
    }
    if remote.v < local.v || remote.v == 0 {
        return Err(format!(
            "peer protocol {} is older than ours ({}): upgrade jonggrang on the peer (it runs {})",
            remote.v, local.v, remote.version
        ));
    }
    if remote.host != remote_id {
        return Err("the hello's host id is not the key that connected".into());
    }
    Ok(local
        .features
        .iter()
        .filter(|f| remote.features.contains(f))
        .cloned()
        .collect())
}

// ---- envelopes -------------------------------------------------------------------

/// One envelope (`type`: `msg` in phase 1; `task_offer` and friends later).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// A ULID made by the sender ([`new_ulid`]).
    pub id: String,
    /// Per direction, per peer, increasing from 1.
    pub seq: u64,
    #[serde(rename = "type")]
    pub kind: String,
    /// Sender agent (name or id) on the sending server.
    pub from: String,
    /// Recipient agent on the receiving server (`*`: each agent).
    pub to: String,
    /// The receiving server's project.
    pub project: String,
    /// Unix seconds it was queued.
    pub at: u64,
    pub body: String,
}

/// `task_accept`, `task_refuse`, `task_event`, `task_result`: replies to a
/// `task_offer` this side sent (phase 2).
pub fn is_task_reply(kind: &str) -> bool {
    matches!(
        kind,
        "task_accept" | "task_refuse" | "task_event" | "task_result"
    )
}

/// Final status of an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AckStatus {
    Delivered,
    UnknownAgent,
    OutOfScope,
    Mode,
    TooLarge,
    RateLimited,
}

impl AckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AckStatus::Delivered => "delivered",
            AckStatus::UnknownAgent => "unknown_agent",
            AckStatus::OutOfScope => "out_of_scope",
            AckStatus::Mode => "mode",
            AckStatus::TooLarge => "too_large",
            AckStatus::RateLimited => "rate_limited",
        }
    }
}

/// `{"type":"ack","id":…,"seq":…,"status":…}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    pub id: String,
    pub seq: u64,
    pub status: AckStatus,
}

/// `{"type":"bye","code":…,"reason":…}`: the sender closes the link
/// (code [`crate::daemon::CLOSE_REVOKED`]: it removed us, stop retrying).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bye {
    pub code: u32,
    pub reason: String,
}

/// `{"type":"board_get","id":…,"project":…}`: asks for the board of
/// `project` on the other side; empty: every project in our scope there,
/// answered as `{"boards":[…]}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardGet {
    pub id: String,
    #[serde(default)]
    pub project: String,
}

/// `{"type":"board","id":…,"board":{…}}` or `…,"error":…}`: the answer to
/// the [`BoardGet`] with that id, already cut to the asker's scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardReply {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One line on the stream after the hellos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Envelope(Envelope),
    Ack(Ack),
    Bye(Bye),
    BoardGet(BoardGet),
    Board(BoardReply),
}

impl Line {
    pub fn encode(&self) -> Vec<u8> {
        let tagged = |t: &str, v: serde_json::Value| {
            let mut v = v;
            v["type"] = t.into();
            v
        };
        let v = match self {
            Line::Envelope(e) => serde_json::to_value(e),
            Line::Ack(a) => serde_json::to_value(a).map(|v| tagged("ack", v)),
            Line::Bye(b) => serde_json::to_value(b).map(|v| tagged("bye", v)),
            Line::BoardGet(b) => serde_json::to_value(b).map(|v| tagged("board_get", v)),
            Line::Board(b) => serde_json::to_value(b).map(|v| tagged("board", v)),
        }
        .expect("serializes");
        let mut out = serde_json::to_vec(&v).expect("serializes");
        out.push(b'\n');
        out
    }

    pub fn decode(line: &[u8]) -> Result<Line> {
        let v: serde_json::Value = serde_json::from_slice(line)?;
        Ok(match v.get("type").and_then(|t| t.as_str()) {
            Some("ack") => Line::Ack(serde_json::from_value(v)?),
            Some("bye") => Line::Bye(serde_json::from_value(v)?),
            Some("board_get") => Line::BoardGet(serde_json::from_value(v)?),
            Some("board") => Line::Board(serde_json::from_value(v)?),
            Some(_) => Line::Envelope(serde_json::from_value(v)?),
            None => bail!("peer line without a type"),
        })
    }
}

/// A new ULID: 48 bits of milliseconds, 80 random bits, Crockford base32.
pub fn new_ulid() -> String {
    const A: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
        & ((1 << 48) - 1);
    let r = iroh::SecretKey::generate().to_bytes();
    let mut rnd = [0u8; 16];
    rnd[6..].copy_from_slice(&r[..10]);
    let v = ((ms as u128) << 80) | u128::from_be_bytes(rnd);
    (0..26)
        .map(|i| {
            let shift: i32 = 125 - 5 * i;
            let c = if shift >= 0 { (v >> shift) & 31 } else { 0 };
            A[c as usize] as char
        })
        .collect()
}

// ---- outbox and inbox ---------------------------------------------------------

/// Where a link takes the envelopes it sends to one peer. Implementations
/// must be durable for real use (the project ledger); [`MemOutbox`] is
/// in memory.
pub trait Outbox: Send + Sync {
    /// Queues `env` for `peer`, giving it the next `seq` (and an id and
    /// `at` when empty); returns it as queued. Refuses a body over
    /// [`MAX_BODY`].
    fn push(&self, peer: &str, env: Envelope) -> Result<Envelope>;
    /// Every envelope for `peer` not acked yet, by ascending `seq`.
    fn unacked(&self, peer: &str) -> Vec<Envelope>;
    /// The peer answered `ack` (delivered or a final refusal): drop it
    /// from the queue and tell its sender.
    fn acked(&self, peer: &str, ack: &Ack);
    /// The peer is gone (removed here, or it revoked us): drop its queue
    /// and tell each waiting sender `why`.
    fn drop_peer(&self, peer: &str, why: &str);
}

/// Where a link hands the envelopes it receives (the project's link bus).
pub trait Inbox: Send + Sync {
    /// Delivers `env` from `peer` (already checked for size, rate, mode and
    /// scope): `Delivered` once it is stored, or a refusal such as
    /// `UnknownAgent`.
    fn deliver(&self, peer: &Peer, env: &Envelope) -> AckStatus;

    /// The whole board of `project` here (a project in `peer`'s scope,
    /// already checked), as JSON: `tasks`, `approvals`, `agents`. The link
    /// cuts it to the peer's scope with [`board_view`] before it leaves.
    fn board(&self, peer: &Peer, project: &str) -> Result<serde_json::Value, String> {
        let _ = (peer, project);
        Err("this server does not serve boards".into())
    }
}

/// The longest task or approval title a board shows a peer (characters).
pub const BOARD_TITLE_MAX: usize = 200;

/// How long [`PeerState::board`] waits for the answer by default.
pub const BOARD_TIMEOUT: Duration = Duration::from_secs(10);

/// What of a board a peer may see: the project name, its tasks (id,
/// title, status, deps), approvals (id, title, lanes) and counts per
/// status. Agents (name, role, status, current task id: no pane output),
/// and the assignee names that would reveal them, only with `agents`
/// (the peer's [`Peer::agents`], `peer scope --agents on`). Leases,
/// events, memory, paths, gates and goals never leave. Unknown fields of `full` are dropped, so a richer
/// board source cannot widen what a peer sees. Every string that leaves
/// (titles above all: free text an agent or a human wrote) goes through
/// `jg_hook::security::redact`, as messages do, and titles are cut to
/// [`BOARD_TITLE_MAX`] characters.
pub fn board_view(full: &serde_json::Value, project: &str, agents: bool) -> serde_json::Value {
    use serde_json::{json, Map, Value};
    fn clean(v: &Value, max: usize) -> Value {
        match v {
            Value::String(s) => {
                let r = jg_hook::security::redact(s);
                Value::String(match r.char_indices().nth(max) {
                    Some((i, _)) => format!("{}…", &r[..i]),
                    None => r.into_owned(),
                })
            }
            Value::Array(a) => Value::Array(a.iter().map(|x| clean(x, max)).collect()),
            // e.g. approval lanes (`{lane, state}`): their strings too.
            Value::Object(o) => {
                Value::Object(o.iter().map(|(k, x)| (k.clone(), clean(x, max))).collect())
            }
            x => x.clone(),
        }
    }
    let pick = |v: &Value, keys: &[&str]| -> Value {
        let mut m = Map::new();
        for k in keys {
            let max = if *k == "title" { BOARD_TITLE_MAX } else { 256 };
            match v.get(*k).map(|x| clean(x, max)) {
                Some(x) if !x.is_null() => {
                    m.insert((*k).to_string(), x);
                }
                _ => {}
            }
        }
        Value::Object(m)
    };
    let list = |k: &str| full[k].as_array().cloned().unwrap_or_default();
    let task_keys: &[&str] = if agents {
        &["id", "title", "status", "deps", "assignee"]
    } else {
        &["id", "title", "status", "deps"]
    };
    let tasks: Vec<Value> = list("tasks").iter().map(|t| pick(t, task_keys)).collect();
    let mut counts = Map::new();
    for t in &tasks {
        if let Some(st) = t["status"].as_str() {
            let n = counts.get(st).and_then(Value::as_u64).unwrap_or(0);
            counts.insert(st.to_string(), json!(n + 1));
        }
    }
    let approval_keys: &[&str] = if agents {
        &["id", "title", "lanes", "assignee"]
    } else {
        &["id", "title", "lanes"]
    };
    let approvals: Vec<Value> = list("approvals")
        .iter()
        .map(|t| pick(t, approval_keys))
        .collect();
    let mut out = json!({
        "project": project,
        "counts": counts,
        "tasks": tasks,
        "approvals": approvals,
        "agents_shared": agents,
    });
    if agents {
        out["agents"] = json!(list("agents")
            .iter()
            .map(|a| pick(a, &["name", "role", "status", "task"]))
            .collect::<Vec<_>>());
    }
    out
}

/// Fits a board answer (one board, or `{"boards":[…]}`) in one peer line:
/// drops finished tasks (done, cancelled) first, marking each board
/// `trimmed`; still too large: an error.
fn fit_board(mut board: serde_json::Value) -> Result<serde_json::Value, String> {
    let room = MAX_PEER_LINE - 1024;
    let size = |b: &serde_json::Value| serde_json::to_vec(b).map(|v| v.len()).unwrap_or(usize::MAX);
    if size(&board) <= room {
        return Ok(board);
    }
    let trim = |b: &mut serde_json::Value| {
        if let Some(ts) = b["tasks"].as_array_mut() {
            ts.retain(|t| !matches!(t["status"].as_str(), Some("done" | "cancelled")));
        }
        b["trimmed"] = true.into();
    };
    match board["boards"].as_array_mut() {
        Some(bs) => bs.iter_mut().for_each(trim),
        None => trim(&mut board),
    }
    if size(&board) <= room {
        Ok(board)
    } else {
        Err("the board is too large to send".into())
    }
}

/// One peer's queue: the last `seq` given out, and the unacked envelopes.
type Queue = (u64, BTreeMap<u64, Envelope>);

/// An in-memory [`Outbox`] (tests, and a reference for the ledger one).
#[derive(Default)]
pub struct MemOutbox {
    queues: Mutex<HashMap<String, Queue>>,
    /// Every ack and drop seen: `(peer, id, status or reason)`.
    pub log: Mutex<Vec<(String, String, String)>>,
    /// Woken on every push (hand it to the link of that peer).
    pub wake: Arc<Notify>,
}

impl MemOutbox {
    /// Drops envelopes queued more than [`SEEN_WINDOW`] ago; their ids.
    pub fn expire(&self, now: u64) -> Vec<String> {
        let mut gone = Vec::new();
        for (_, q) in self.queues.lock().unwrap().values_mut() {
            q.retain(|_, e| {
                let keep = now.saturating_sub(e.at) < SEEN_WINDOW;
                if !keep {
                    gone.push(e.id.clone());
                }
                keep
            });
        }
        gone
    }
}

impl Outbox for MemOutbox {
    fn push(&self, peer: &str, mut env: Envelope) -> Result<Envelope> {
        if env.body.len() > MAX_BODY {
            bail!(
                "message of {} bytes is over the {} KiB limit",
                env.body.len(),
                MAX_BODY / 1024
            );
        }
        let mut g = self.queues.lock().unwrap();
        let (seq, q) = g.entry(peer.to_string()).or_default();
        *seq += 1;
        env.seq = *seq;
        if env.id.is_empty() {
            env.id = new_ulid();
        }
        if env.at == 0 {
            env.at = now();
        }
        q.insert(env.seq, env.clone());
        drop(g);
        self.wake.notify_waiters();
        self.wake.notify_one();
        Ok(env)
    }

    fn unacked(&self, peer: &str) -> Vec<Envelope> {
        self.queues
            .lock()
            .unwrap()
            .get(peer)
            .map(|(_, q)| q.values().cloned().collect())
            .unwrap_or_default()
    }

    fn acked(&self, peer: &str, ack: &Ack) {
        if let Some((_, q)) = self.queues.lock().unwrap().get_mut(peer) {
            if q.get(&ack.seq).is_some_and(|e| e.id == ack.id) {
                q.remove(&ack.seq);
            } else {
                q.retain(|_, e| e.id != ack.id);
            }
        }
        self.log
            .lock()
            .unwrap()
            .push((peer.into(), ack.id.clone(), ack.status.as_str().into()));
    }

    fn drop_peer(&self, peer: &str, why: &str) {
        if let Some((_, q)) = self.queues.lock().unwrap().get_mut(peer) {
            let mut log = self.log.lock().unwrap();
            for e in q.values() {
                log.push((peer.into(), e.id.clone(), why.into()));
            }
            q.clear();
        }
    }
}

// ---- per-peer receive state ------------------------------------------------------

/// Sliding-window counters.
#[derive(Debug, Default)]
struct Window(VecDeque<Instant>);

impl Window {
    /// Drops the entries older than `span` (the longest span counted).
    fn prune(&mut self, now: Instant, span: Duration) {
        while self
            .0
            .front()
            .is_some_and(|t| now.duration_since(*t) >= span)
        {
            self.0.pop_front();
        }
    }

    /// The entries younger than `span`, without dropping any: a shorter
    /// window must not prune what a longer one still counts.
    fn within(&self, now: Instant, span: Duration) -> usize {
        self.0
            .iter()
            .rev()
            .take_while(|t| now.duration_since(**t) < span)
            .count()
    }
}

#[derive(Debug, Default)]
struct RecvState {
    /// The last `seq` processed from the peer (0: none yet this run).
    last_seq: u64,
    /// Envelopes that arrived ahead of a gap.
    held: BTreeMap<u64, Envelope>,
    /// A link just came up: its first envelope is the sender's lowest
    /// unacked seq ([`run_link`] resends from there), so anything below
    /// it is settled or gone on the sender's side and a gap there will
    /// never fill (a project dropped from the sender's served roots, a
    /// seq number given out and never used). The receive position
    /// rebases to it.
    resync: bool,
    /// Ids processed, with when and the status they got.
    seen: HashMap<String, (u64, AckStatus)>,
    msgs: Window,
    offers: Window,
    /// `board_get` lines answered (or refused) from the peer.
    board_gets: Window,
}

/// What a link keeps about one peer across reconnects: the receive
/// position, the seen ids (7 days) and the rate-limit windows. One per
/// peer, shared by every link to it.
#[derive(Debug, Default)]
pub struct PeerState {
    recv: Mutex<RecvState>,
    boards: Mutex<Boards>,
    /// Woken when a board read was queued for the live link.
    board_wake: Notify,
    /// The newest grant a `mode` envelope brought, not applied yet.
    grant: Mutex<Option<Grant>>,
}

/// Board reads to and from one peer.
#[derive(Debug, Default)]
struct Boards {
    /// The live link's token and negotiated features (`None`: offline).
    live: Option<(u64, Vec<String>)>,
    /// Reads waiting to go out on the link.
    queue: Vec<BoardGet>,
    /// Reads sent (or queued), by id, and who waits for each.
    pending: HashMap<String, oneshot::Sender<Result<serde_json::Value, String>>>,
}

static LINK_TOKENS: AtomicU64 = AtomicU64::new(1);

impl PeerState {
    pub fn new() -> Arc<PeerState> {
        Arc::new(PeerState::default())
    }

    /// Whether a link is up and carries `feature`.
    pub fn link_has(&self, feature: &str) -> Option<bool> {
        let b = self.boards.lock().unwrap();
        b.live.as_ref().map(|(_, f)| f.iter().any(|x| x == feature))
    }

    /// Reads the peer's board of `project` (empty: its only project in
    /// our scope there) over the live link, cut to the scope it gives us.
    /// Errors: offline, an older peer without `board`, its refusal (out of
    /// scope), or no answer within `wait`.
    pub async fn board(&self, project: &str, wait: Duration) -> Result<serde_json::Value, String> {
        let id = new_ulid();
        let rx = {
            let mut b = self.boards.lock().unwrap();
            match &b.live {
                None => return Err("offline".into()),
                Some((_, f)) if !f.iter().any(|x| x == "board") => {
                    return Err("the peer's jonggrang does not serve boards (upgrade it)".into())
                }
                _ => {}
            }
            let (tx, rx) = oneshot::channel();
            b.pending.insert(id.clone(), tx);
            b.queue.push(BoardGet {
                id: id.clone(),
                project: project.to_string(),
            });
            rx
        };
        self.board_wake.notify_one();
        let got = tokio::time::timeout(wait, rx).await;
        self.boards.lock().unwrap().pending.remove(&id);
        match got {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err("the link closed before the answer".into()),
            Err(_) => Err(format!("no answer within {} s", wait.as_secs())),
        }
    }

    fn link_up(&self, features: &[String]) -> u64 {
        let token = LINK_TOKENS.fetch_add(1, Ordering::SeqCst);
        self.boards.lock().unwrap().live = Some((token, features.to_vec()));
        self.recv.lock().unwrap().resync = true;
        token
    }

    /// The link `token` ended: reads still waiting on it fail.
    fn link_down(&self, token: u64) {
        let mut b = self.boards.lock().unwrap();
        if b.live.as_ref().is_some_and(|(t, _)| *t == token) {
            b.live = None;
            b.queue.clear();
            for (_, tx) in b.pending.drain() {
                let _ = tx.send(Err("the link closed before the answer".into()));
            }
        }
    }

    fn take_board_gets(&self) -> Vec<BoardGet> {
        std::mem::take(&mut self.boards.lock().unwrap().queue)
    }

    fn board_answered(&self, r: BoardReply) {
        let tx = self.boards.lock().unwrap().pending.remove(&r.id);
        if let Some(tx) = tx {
            let res = match (r.board, r.error) {
                (_, Some(e)) => Err(e),
                (Some(b), None) => Ok(b),
                (None, None) => Err("empty board answer".into()),
            };
            let _ = tx.send(res);
        }
    }

    /// Counts one `board_get` from the peer at `now_i`: false once it made
    /// [`BOARD_GETS_PER_MIN`] in the last minute (that one is not served).
    fn board_get_allowed(&self, now_i: Instant) -> bool {
        let minute = Duration::from_secs(60);
        let mut st = self.recv.lock().unwrap();
        st.board_gets.prune(now_i, minute);
        if st.board_gets.within(now_i, minute) >= BOARD_GETS_PER_MIN {
            return false;
        }
        st.board_gets.0.push_back(now_i);
        true
    }

    /// The grant the last `mode` envelope brought, once.
    fn take_grant(&self) -> Option<Grant> {
        self.grant.lock().unwrap().take()
    }

    /// Checks size, rate, mode and scope, then delivers. The status to ack.
    fn process(&self, peer: &Peer, inbox: &dyn Inbox, env: &Envelope, now_i: Instant) -> AckStatus {
        if env.kind == MODE_ENVELOPE {
            // Not a message: what the peer now lets us do there. Any mode,
            // any scope; applied by the link ([`LinkCtx::on_grant`]).
            return match serde_json::from_str::<Grant>(&env.body) {
                Ok(g) if env.body.len() <= MAX_BODY => {
                    *self.grant.lock().unwrap() = Some(g.cleaned());
                    AckStatus::Delivered
                }
                _ => AckStatus::TooLarge,
            };
        }
        let hour = Duration::from_secs(3600);
        let status = {
            let mut st = self.recv.lock().unwrap();
            st.msgs.prune(now_i, hour);
            if env.body.len() > MAX_BODY {
                Some(AckStatus::TooLarge)
            } else if env.kind == "task_offer" && peer.granted != PeerMode::Control {
                Some(AckStatus::Mode)
            } else if !is_task_reply(&env.kind) && peer.scope_project(&env.project).is_none() {
                Some(AckStatus::OutOfScope)
            } else if env.kind == "task_offer" {
                st.offers.prune(now_i, hour);
                if st.offers.within(now_i, hour) >= OFFERS_PER_HOUR {
                    Some(AckStatus::RateLimited)
                } else {
                    st.offers.0.push_back(now_i);
                    None
                }
            } else if st.msgs.within(now_i, Duration::from_secs(60)) >= MSGS_PER_MIN
                || st.msgs.within(now_i, hour) >= MSGS_PER_HOUR
            {
                Some(AckStatus::RateLimited)
            } else {
                st.msgs.0.push_back(now_i);
                None
            }
        };
        if status.is_none() && is_task_reply(&env.kind) {
            // A reply about a task we offered: it names our own project,
            // which the peer need not have in its scope here; the inbox
            // accepts it only for an offer we made to this peer.
            return inbox.deliver(peer, env);
        }
        status.unwrap_or_else(|| match peer.scope_project(&env.project) {
            Some(p) if p != env.project => {
                let mut env = env.clone();
                env.project = p;
                inbox.deliver(peer, &env)
            }
            _ => inbox.deliver(peer, env),
        })
    }

    /// Takes one received envelope; returns the acks to send, in order.
    /// A duplicate id is acked again with its first status and not
    /// delivered twice; one ahead of a gap waits for it. A new id at or
    /// below the last seq means the sender reset its seq counter (outbox
    /// rebuilt, re-paired, state lost): the receive position re-syncs to
    /// it, held envelopes of the old run are dropped, and it is delivered,
    /// so nothing is lost silently and the sender always gets an ack.
    fn receive(&self, peer: &Peer, inbox: &dyn Inbox, env: Envelope) -> Vec<(Ack, usize)> {
        self.receive_at(peer, inbox, env, Instant::now())
    }

    /// [`PeerState::receive`] at the given instant (tests inject time).
    fn receive_at(
        &self,
        peer: &Peer,
        inbox: &dyn Inbox,
        env: Envelope,
        now_i: Instant,
    ) -> Vec<(Ack, usize)> {
        let t = now();
        let mut out = Vec::new();
        let mut queue = {
            let mut st = self.recv.lock().unwrap();
            st.seen
                .retain(|_, (at, _)| t.saturating_sub(*at) < SEEN_WINDOW);
            if std::mem::take(&mut st.resync) && st.last_seq != 0 && env.seq > st.last_seq + 1 {
                // The first envelope of a link: the seqs below it will not come.
                let base = env.seq - 1;
                st.last_seq = base;
                st.held.retain(|seq, _| *seq > base);
            }
            if let Some((_, status)) = st.seen.get(&env.id) {
                let status = *status;
                out.push((
                    Ack {
                        id: env.id,
                        seq: env.seq,
                        status,
                    },
                    0,
                ));
                if env.seq != st.last_seq + 1 {
                    return out;
                }
                // It fills the gap: advance and drain what waited on it.
                st.last_seq = env.seq;
                match st.held.remove(&(env.seq + 1)) {
                    Some(next) => vec![next],
                    None => return out,
                }
            } else {
                if st.last_seq != 0 && env.seq <= st.last_seq {
                    // A new id at an old seq: the sender reset its counter.
                    st.held.clear();
                    st.last_seq = env.seq.saturating_sub(1);
                }
                if st.last_seq != 0 && env.seq > st.last_seq + 1 {
                    if st.held.len() < MAX_HELD {
                        st.held.insert(env.seq, env);
                    }
                    return out;
                }
                vec![env]
            }
        };
        while let Some(env) = queue.pop() {
            let size = env.body.len();
            let status = self.process(peer, inbox, &env, now_i);
            let mut st = self.recv.lock().unwrap();
            st.last_seq = env.seq;
            st.seen.insert(env.id.clone(), (t, status));
            if let Some(next) = st.held.remove(&(env.seq + 1)) {
                queue.push(next);
            }
            out.push((
                Ack {
                    id: env.id,
                    seq: env.seq,
                    status,
                },
                size,
            ));
        }
        out
    }
}

// ---- one live link -----------------------------------------------------------------

/// A dial the other side refused with [`crate::daemon::CLOSE_REVOKED`]:
/// it removed us (maybe while we were offline). Stop dialing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevokedByPeer(pub String);

impl std::fmt::Display for RevokedByPeer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "revoked by the peer: {}", self.0)
    }
}

impl std::error::Error for RevokedByPeer {}

/// How a link ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkEnd {
    /// Closed here (the `close` signal), with this code and reason.
    Closed(u32, String),
    /// The peer said bye with [`crate::daemon::CLOSE_REVOKED`]: it removed
    /// us. Stop dialing and drop its outbox.
    Revoked(String),
    /// The peer said bye for another reason (shutdown, mode change).
    PeerClosed(u32, String),
    /// The stream ended or broke: redial with backoff.
    Lost(String),
}

/// Everything [`run_link`] needs about one peer.
pub struct LinkCtx {
    /// Our hello.
    pub local: Hello,
    /// The authenticated other side's row in `peers.json`.
    pub peer: Peer,
    pub outbox: Arc<dyn Outbox>,
    pub inbox: Arc<dyn Inbox>,
    /// Kept across reconnects ([`PeerState::new`], one per peer).
    pub state: Arc<PeerState>,
    /// Woken when something was queued for this peer.
    pub wake: Arc<Notify>,
    /// `Some((code, reason))` closes the link with a bye (revoke: code
    /// [`crate::daemon::CLOSE_REVOKED`]; mode change, shutdown).
    pub close: watch::Receiver<Option<(u32, String)>>,
    /// `tunnel.log` (ids and sizes only, never bodies); `None`: no log.
    pub log: Option<PathBuf>,
    /// Called with what the peer now lets us do there (its hello's grant,
    /// a `mode` envelope): the daemon updates `received` in `peers.json`.
    pub on_grant: Option<GrantHook>,
}

/// See [`LinkCtx::on_grant`].
pub type GrantHook = Arc<dyn Fn(&Peer, &Grant) + Send + Sync>;

impl LinkCtx {
    fn log(&self, event: &str, why: String) {
        if let Some(p) = &self.log {
            let _ = log_event(
                p,
                &Event::new(event)
                    .device(&self.peer.id)
                    .name(&self.peer.name)
                    .kind("peer")
                    .reason(why),
            );
        }
    }
}

/// Reads one line of at most `max` bytes; `None` at a clean end.
async fn read_line<R: AsyncRead + Unpin>(
    r: &mut BufReader<R>,
    max: usize,
) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let n = (&mut *r)
        .take(max as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        bail!("peer line too long or cut off");
    }
    line.pop();
    Ok(Some(line))
}

/// Writes the stream header (the dialer, when the transport did not).
pub async fn write_header<W: AsyncWrite + Unpin>(w: &mut W) -> Result<()> {
    w.write_all(STREAM_HEADER).await?;
    Ok(())
}

/// Reads and checks the stream header (the acceptor).
pub async fn read_header<R: AsyncRead + Unpin>(r: &mut R) -> Result<()> {
    let mut h = [0u8; 4];
    tokio::time::timeout(HELLO_TIMEOUT, r.read_exact(&mut h))
        .await
        .map_err(|_| anyhow!("no stream header"))??;
    if &h != STREAM_HEADER {
        bail!("bad stream header");
    }
    Ok(())
}

/// Runs one peer link over `r`/`w`, after the stream header: hellos both
/// ways ([`negotiate`]; a refusal is sent as a bye and returned as an
/// error), then envelopes and acks both ways until it ends. Everything
/// unacked in the outbox is (re)sent from the lowest `seq`, at most
/// [`MAX_IN_FLIGHT`] at a time.
pub async fn run_link<R, W>(r: R, mut w: W, mut ctx: LinkCtx) -> Result<LinkEnd>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send,
{
    let mut r = BufReader::new(r);
    let mut hello = serde_json::to_vec(&ctx.local)?;
    hello.push(b'\n');
    w.write_all(&hello).await?;
    w.flush().await?;
    let remote: Hello = match tokio::time::timeout(HELLO_TIMEOUT, read_line(&mut r, 4096)).await {
        Ok(Ok(Some(l))) => serde_json::from_slice(&l).context("bad peer hello")?,
        Ok(Ok(None)) => bail!("the peer closed before its hello"),
        Ok(Err(e)) => return Err(e.context("reading the peer hello")),
        Err(_) => bail!("no hello from the peer"),
    };
    let features = match negotiate(&ctx.local, &remote, &ctx.peer.id) {
        Ok(f) => f,
        Err(why) => {
            let bye = Line::Bye(Bye {
                code: crate::daemon::CLOSE_REFUSED,
                reason: why.clone(),
            });
            let _ = w.write_all(&bye.encode()).await;
            let _ = w.flush().await;
            ctx.log("refuse", why.clone());
            bail!(why);
        }
    };
    ctx.log(
        "connect",
        format!(
            "peer link up ({}; features {})",
            remote.version,
            features.join(",")
        ),
    );
    if let (Some(g), Some(hook)) = (remote.grant.clone(), &ctx.on_grant) {
        hook(&ctx.peer, &g.cleaned());
    }

    let (tx, mut rx) = mpsc::channel::<Result<Option<Vec<u8>>>>(16);
    let reader = tokio::spawn(async move {
        loop {
            let l = read_line(&mut r, MAX_PEER_LINE).await;
            let end = !matches!(l, Ok(Some(_)));
            if tx.send(l).await.is_err() || end {
                return;
            }
        }
    });

    let peer_id = ctx.peer.id.clone();
    let token = ctx.state.link_up(&features);
    // Envelopes sent on this link and not acked yet, by seq.
    let mut in_flight: BTreeMap<u64, String> = BTreeMap::new();
    let mut sent_upto = 0u64;
    // A seq was skipped on this link (given out, then gone from the
    // outbox): the receiver would hold everything after it. Send nothing
    // past it; once all before it is acked, end the link so the next one
    // starts at the lowest unacked seq and the receiver resyncs there.
    let mut gap = None;
    let end = loop {
        // Send what fits.
        let gets = ctx.state.take_board_gets();
        if !gets.is_empty() {
            let mut batch = Vec::new();
            for g in gets {
                ctx.log("board_out", format!("{} project {:?}", g.id, g.project));
                batch.extend_from_slice(&Line::BoardGet(g).encode());
            }
            if let Err(e) = async {
                w.write_all(&batch).await?;
                w.flush().await
            }
            .await
            {
                break LinkEnd::Lost(format!("writing: {e}"));
            }
        }
        if in_flight.len() < MAX_IN_FLIGHT {
            let mut batch = Vec::new();
            for e in ctx.outbox.unacked(&peer_id) {
                if e.seq <= sent_upto {
                    continue;
                }
                if sent_upto > 0 && e.seq > sent_upto + 1 {
                    gap = Some(sent_upto + 1);
                    break;
                }
                if in_flight.len() >= MAX_IN_FLIGHT {
                    break;
                }
                sent_upto = e.seq;
                in_flight.insert(e.seq, e.id.clone());
                ctx.log(
                    "msg_out",
                    format!("{} seq {} {} bytes", e.id, e.seq, e.body.len()),
                );
                batch.extend_from_slice(&Line::Envelope(e).encode());
            }
            if !batch.is_empty() {
                if let Err(e) = async {
                    w.write_all(&batch).await?;
                    w.flush().await
                }
                .await
                {
                    break LinkEnd::Lost(format!("writing: {e}"));
                }
            }
        }
        if let (Some(missing), true) = (gap, in_flight.is_empty()) {
            ctx.log(
                "disconnect",
                format!("seq {missing} is gone from the outbox; resyncing"),
            );
            break LinkEnd::Lost(format!("seq {missing} is gone from the outbox; resync"));
        }
        let wake = ctx.wake.clone();
        let state = ctx.state.clone();
        tokio::select! {
            _ = wake.notified() => {}
            _ = state.board_wake.notified() => {}
            changed = ctx.close.changed() => {
                let v = ctx.close.borrow().clone();
                match (changed, v) {
                    (_, Some((code, reason))) => {
                        let bye = Line::Bye(Bye { code, reason: reason.clone() });
                        let _ = w.write_all(&bye.encode()).await;
                        let _ = w.flush().await;
                        break LinkEnd::Closed(code, reason);
                    }
                    (Err(_), None) => {
                        break LinkEnd::Closed(crate::daemon::CLOSE_DONE, "done".into());
                    }
                    _ => {}
                }
            }
            got = rx.recv() => {
                let line = match got {
                    Some(Ok(Some(l))) => l,
                    Some(Ok(None)) | None => break LinkEnd::Lost("the peer closed the stream".into()),
                    Some(Err(e)) => break LinkEnd::Lost(format!("{e:#}")),
                };
                match Line::decode(&line) {
                    Ok(Line::Envelope(env)) => {
                        ctx.log("msg_in", format!("{} seq {} {} bytes", env.id, env.seq, env.body.len()));
                        let acks = ctx.state.receive(&ctx.peer, ctx.inbox.as_ref(), env);
                        if let (Some(g), Some(hook)) = (ctx.state.take_grant(), &ctx.on_grant) {
                            hook(&ctx.peer, &g);
                        }
                        let mut out = Vec::new();
                        for (a, _) in acks {
                            if a.status != AckStatus::Delivered {
                                ctx.log("refuse", format!("{} seq {}: {}", a.id, a.seq, a.status.as_str()));
                            }
                            out.extend_from_slice(&Line::Ack(a).encode());
                        }
                        if !out.is_empty() {
                            if let Err(e) = async { w.write_all(&out).await?; w.flush().await }.await {
                                break LinkEnd::Lost(format!("writing: {e}"));
                            }
                        }
                    }
                    Ok(Line::BoardGet(g)) => {
                        let reply = answer_board_get(&ctx, &g);
                        ctx.log(
                            "board_in",
                            format!("{} project {:?}: {}", g.id, g.project, reply.error.as_deref().unwrap_or("served")),
                        );
                        let line = Line::Board(reply).encode();
                        if let Err(e) = async { w.write_all(&line).await?; w.flush().await }.await {
                            break LinkEnd::Lost(format!("writing: {e}"));
                        }
                    }
                    Ok(Line::Board(b)) => ctx.state.board_answered(b),
                    Ok(Line::Ack(a)) => {
                        in_flight.remove(&a.seq);
                        ctx.outbox.acked(&peer_id, &a);
                    }
                    Ok(Line::Bye(b)) => {
                        if b.code == crate::daemon::CLOSE_REVOKED {
                            // Acks the revoke (a delivery dial waits for it).
                            let _ = w.write_all(&Line::Bye(Bye {
                                code: crate::daemon::CLOSE_DONE,
                                reason: REVOKE_ACK.into(),
                            }).encode()).await;
                            let _ = w.flush().await;
                            ctx.outbox.drop_peer(&peer_id, &format!("revoked by peer: {}", b.reason));
                            ctx.log("revoke", format!("revoked by the peer: {}", b.reason));
                            break LinkEnd::Revoked(b.reason);
                        }
                        break LinkEnd::PeerClosed(b.code, b.reason);
                    }
                    Err(e) => break LinkEnd::Lost(format!("bad peer line: {e:#}")),
                }
            }
        }
    };
    reader.abort();
    ctx.state.link_down(token);
    let _ = w.shutdown().await;
    ctx.log("disconnect", format!("{end:?}"));
    Ok(end)
}

/// The reason of the bye that acks a revoke bye.
pub const REVOKE_ACK: &str = "revoke applied";
/// How long a revoke delivery waits for the ack after its bye.
const REVOKE_ACK_TIMEOUT: Duration = Duration::from_secs(15);
/// Most other lines a revoke delivery reads past while waiting for the ack.
const REVOKE_MAX_LINES: usize = 4 * MAX_IN_FLIGHT;

/// Delivers a revoke to a removed peer over `r`/`w` (stream header already
/// exchanged) instead of running a link: our hello, its hello, then a bye
/// with [`crate::daemon::CLOSE_REVOKED`] and `reason`. The peer applies it
/// as it applies a revoke on a live link and acks with a bye
/// ([`REVOKE_ACK`]); a clean end of its stream after our bye counts too
/// (an older build applies it without the ack). Lines it sends meanwhile
/// (its queued envelopes) are read past, never delivered. `sent` is called
/// once the bye is written. `Err`: not acked.
pub async fn deliver_revoke<R, W>(
    r: R,
    mut w: W,
    local: &Hello,
    peer_id: &str,
    reason: &str,
    sent: impl FnOnce(),
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut r = BufReader::new(r);
    let mut hello = serde_json::to_vec(local)?;
    hello.push(b'\n');
    w.write_all(&hello).await?;
    w.flush().await?;
    let remote: Hello = match tokio::time::timeout(HELLO_TIMEOUT, read_line(&mut r, 4096)).await {
        Ok(Ok(Some(l))) => serde_json::from_slice(&l).context("bad peer hello")?,
        Ok(Ok(None)) => bail!("the peer closed before its hello"),
        Ok(Err(e)) => return Err(e.context("reading the peer hello")),
        Err(_) => bail!("no hello from the peer"),
    };
    if remote.host != peer_id {
        bail!("the hello's host id is not the key that connected");
    }
    let bye = Line::Bye(Bye {
        code: crate::daemon::CLOSE_REVOKED,
        reason: reason.into(),
    });
    w.write_all(&bye.encode()).await?;
    w.flush().await?;
    sent();
    let wait = async {
        for _ in 0..REVOKE_MAX_LINES {
            match read_line(&mut r, MAX_PEER_LINE).await? {
                None => return Ok(()),
                Some(l) => match Line::decode(&l) {
                    Ok(Line::Bye(b)) if b.code == crate::daemon::CLOSE_DONE => return Ok(()),
                    Ok(Line::Bye(b)) => bail!("the peer closed: {} (code {})", b.reason, b.code),
                    _ => {}
                },
            }
        }
        bail!("no ack from the peer")
    };
    let out = tokio::time::timeout(REVOKE_ACK_TIMEOUT, wait)
        .await
        .map_err(|_| anyhow!("no ack from the peer"))?;
    let _ = w.shutdown().await;
    out
}

/// Answers a [`BoardGet`] from the peer: only for projects in its scope
/// (any mode may read), each cut to that scope with [`board_view`] (our
/// agents only when we share them with it, [`Peer::agents`]). An
/// empty project: every project in scope, as `{"boards":[…]}` (one that
/// cannot be read here shows as `{"project","error"}`).
pub fn serve_board(
    peer: &Peer,
    inbox: &dyn Inbox,
    project: &str,
) -> Result<serde_json::Value, String> {
    let one = |p: &str| {
        inbox
            .board(peer, p)
            .map(|full| board_view(&full, p, peer.agents))
    };
    if project.is_empty() {
        let boards: Vec<serde_json::Value> = peer
            .projects
            .iter()
            .filter(|p| peer.in_scope(p))
            .map(|p| one(p).unwrap_or_else(|e| serde_json::json!({"project": p, "error": e})))
            .collect();
        return fit_board(serde_json::json!({ "boards": boards }));
    }
    match peer.in_scope(project) {
        false => Err("out_of_scope".to_string()),
        true => one(project).and_then(fit_board),
    }
}

fn answer_board_get(ctx: &LinkCtx, g: &BoardGet) -> BoardReply {
    let res = if ctx.state.board_get_allowed(Instant::now()) {
        serve_board(&ctx.peer, ctx.inbox.as_ref(), &g.project)
    } else {
        Err(AckStatus::RateLimited.as_str().to_string())
    };
    match res {
        Ok(b) => BoardReply {
            id: g.id.clone(),
            board: Some(b),
            error: None,
        },
        Err(e) => BoardReply {
            id: g.id.clone(),
            board: None,
            error: Some(e),
        },
    }
}

// ---- over iroh ------------------------------------------------------------------------

/// Dials `to` on [`PEER_ALPN`] and opens the peer stream (header written).
pub async fn open_iroh(
    t: &crate::Tunnel,
    to: impl Into<iroh::EndpointAddr>,
) -> Result<(
    iroh::endpoint::Connection,
    iroh::endpoint::SendStream,
    iroh::endpoint::RecvStream,
)> {
    let conn = t
        .endpoint()
        .connect(to, PEER_ALPN)
        .await
        .map_err(|e| anyhow!("connecting (peer): {e}"))?;
    let (send, recv) = open_peer_stream(&conn).await?;
    Ok((conn, send, recv))
}

/// Opens the peer stream on a connection dialed on [`PEER_ALPN`] (header
/// written).
pub async fn open_peer_stream(
    conn: &iroh::endpoint::Connection,
) -> Result<(iroh::endpoint::SendStream, iroh::endpoint::RecvStream)> {
    let (mut send, recv) = conn
        .open_bi()
        .await
        .map_err(|e| anyhow!("opening the peer stream: {e}"))?;
    write_header(&mut send).await?;
    Ok((send, recv))
}

/// Accepts the peer stream on a connection that came in on
/// [`PEER_ALPN`] (header checked).
pub async fn accept_iroh(
    conn: &iroh::endpoint::Connection,
) -> Result<(iroh::endpoint::SendStream, iroh::endpoint::RecvStream)> {
    if conn.alpn() != PEER_ALPN {
        bail!("not a peer connection");
    }
    let (send, mut recv) = tokio::time::timeout(HELLO_TIMEOUT, conn.accept_bi())
        .await
        .map_err(|_| anyhow!("no peer stream"))?
        .map_err(|e| anyhow!("accepting the peer stream: {e}"))?;
    read_header(&mut recv).await?;
    Ok((send, recv))
}

// ---- one link per peer ------------------------------------------------------------------

struct Slot {
    token: u64,
    dialer: String,
    close: watch::Sender<Option<(u32, String)>>,
    transport: &'static str,
}

/// The live links of a daemon, one per peer.
#[derive(Default)]
pub struct Links {
    slots: Mutex<HashMap<String, Slot>>,
    next: AtomicU64,
}

/// A registered link: its token (for [`Links::unregister`]) and the close
/// signal to put in [`LinkCtx::close`].
pub struct Registered {
    pub token: u64,
    pub close: watch::Receiver<Option<(u32, String)>>,
}

impl Links {
    /// Registers a link to `peer` dialed by `dialer` (a host id; `local` is
    /// ours). A second link to the same peer: the one dialed by the lower
    /// host id wins (the other gets a bye), so both sides keep the same
    /// one; a redial by the same side replaces the old link. `None`: this
    /// link lost; close it.
    pub fn register(
        &self,
        peer: &str,
        dialer: &str,
        local: &str,
        transport: &'static str,
    ) -> Option<Registered> {
        let winner = if local < peer { local } else { peer };
        let mut g = self.slots.lock().unwrap();
        if let Some(old) = g.get(peer) {
            if old.dialer != dialer && old.dialer == winner {
                return None;
            }
            let _ = old.close.send(Some((
                crate::daemon::CLOSE_DONE,
                "replaced by another link".into(),
            )));
        }
        let token = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = watch::channel(None);
        g.insert(
            peer.to_string(),
            Slot {
                token,
                dialer: dialer.to_string(),
                close: tx,
                transport,
            },
        );
        Some(Registered { token, close: rx })
    }

    /// Forgets the link `token` to `peer` (when it ended).
    pub fn unregister(&self, peer: &str, token: u64) {
        let mut g = self.slots.lock().unwrap();
        if g.get(peer).is_some_and(|s| s.token == token) {
            g.remove(peer);
        }
    }

    /// Closes the live link to `peer` at once (revoke: the peer is told
    /// with a bye). False when there was none.
    pub fn close(&self, peer: &str, code: u32, reason: &str) -> bool {
        match self.slots.lock().unwrap().remove(peer) {
            Some(s) => {
                let _ = s.close.send(Some((code, reason.to_string())));
                true
            }
            None => false,
        }
    }

    /// The transport of the live link to `peer`, if one is up.
    pub fn online(&self, peer: &str) -> Option<&'static str> {
        self.slots.lock().unwrap().get(peer).map(|s| s.transport)
    }

    /// Closes the links of peers that are gone from `store`, expired, or
    /// whose granted mode, project scope or agent sharing changed (`started`: the row each
    /// link started with, i.e. its [`LinkCtx::peer`] snapshot). Returns the
    /// closed peer ids.
    pub fn enforce(&self, store: &PeerStore, started: &HashMap<String, Peer>) -> Vec<String> {
        let t = now();
        let peers: Vec<String> = self.slots.lock().unwrap().keys().cloned().collect();
        let mut closed = Vec::new();
        for id in peers {
            let why = match store.get(&id) {
                None => Some((crate::daemon::CLOSE_REVOKED, "revoked")),
                Some(p) if p.expired(t) => Some((crate::daemon::CLOSE_REVOKED, "pairing expired")),
                Some(p) if started.get(&id).is_some_and(|s| s.granted != p.granted) => {
                    Some((crate::daemon::CLOSE_MODE_CHANGED, "mode changed; reconnect"))
                }
                Some(p) if started.get(&id).is_some_and(|s| s.projects != p.projects) => Some((
                    crate::daemon::CLOSE_MODE_CHANGED,
                    "scope changed; reconnect",
                )),
                Some(p) if started.get(&id).is_some_and(|s| s.agents != p.agents) => Some((
                    crate::daemon::CLOSE_MODE_CHANGED,
                    "agent sharing changed; reconnect",
                )),
                _ => None,
            };
            if let Some((code, reason)) = why {
                if self.close(&id, code, reason) {
                    closed.push(id);
                }
            }
        }
        closed
    }
}

/// Redial delays: 1 s doubling to 60 s by default ([`Backoff::new`] for
/// other bounds); [`Backoff::reset`] after a link came up.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
    first: Duration,
    max: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff::new(Duration::from_secs(1), Self::MAX)
    }
}

impl Backoff {
    pub const MAX: Duration = Duration::from_secs(60);

    /// Delays from `first`, doubling up to `max`.
    pub fn new(first: Duration, max: Duration) -> Backoff {
        let max = max.max(first);
        Backoff {
            next: first,
            first,
            max,
        }
    }

    /// The delay before the next dial.
    pub fn next_delay(&mut self) -> Duration {
        let d = self.next;
        self.next = (self.next * 2).min(self.max);
        d
    }

    pub fn reset(&mut self) {
        self.next = self.first;
    }
}

#[cfg(test)]
mod tests;
