//! Peers in the daemon (design: `docs/peers.md`): the peer pairing
//! exchange on the pair stream, serving the peer stream (iroh on
//! [`PEER_ALPN`], and lite), one live link per peer, `peers.json` reloads
//! that close the links of removed or changed peers, and the dialer that
//! reaches each peer with queued envelopes (with backoff).
//!
//! Pairing, one code exchange for both directions:
//!
//! 1. B → A: [`PeerPairRequest`] (`{code, name, peer: true}`) on the pair
//!    stream. The code must belong to a peer offer
//!    ([`Daemon::offer_peer_pair`]); a tunnel device offer does not match.
//! 2. A's user approves B ([`super::Approval`] with `peer: true`).
//! 3. A → B: [`PeerPairReply`]: what B may do on A, A's host id, name and
//!    addresses.
//! 4. B's user is asked what A may do on B (the `decide` callback); B → A:
//!    [`PeerGrant`] with that mode and B's addresses.
//! 5. A writes its `peers.json` row for B, A → B: [`PeerSaved`]; then B
//!    writes its row for A.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{anyhow, bail, Context, Result};
use iroh::endpoint::{Connection, VarInt};
use iroh::{EndpointAddr, EndpointId};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufRead, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Notify};

use super::{
    mtime, Answer, Approval, Daemon, CLOSE_DONE, CLOSE_REFUSED, CLOSE_REVOKED, CLOSE_SHUTDOWN,
};
use crate::mode::Mode;
use crate::peer::{
    accept_iroh, check_peer_alpn, clean_peer_name, deliver_revoke, open_peer_stream, peers_path,
    run_link, write_header, AckStatus, Backoff, Envelope, Grant, Hello, Inbox, LinkCtx, LinkEnd,
    Links, MemOutbox, Outbox, Peer, PeerMode, PeerState, PeerStore, RemovedPeer, RevokeState,
    RevokedByPeer, PEER_ALPN,
};
use crate::store::{now, Event};
use crate::{wire, StreamKind, Ticket, Tunnel};

/// How long a dial (connect and stream open) may take.
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a link waits for the other side to read its bye.
const BYE_GRACE: Duration = Duration::from_secs(2);
/// How long the pairing side waits for the other user's answer.
const PAIR_ANSWER_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How long a failed iroh pairing waits for the other side to read its
/// last line before closing.
const PAIR_LINGER: Duration = Duration::from_secs(5);
/// Most lite addresses kept from a pairing.
const MAX_LITE_ADDRS: usize = 8;

// ---- where envelopes come from and go to ----------------------------------------

/// The daemon's peer outbox and inbox ([`DaemonConfig::peer_io`](super::DaemonConfig)).
/// The messages layer backs them with the project ledger; the default is
/// in memory ([`MemOutbox`], [`MemInbox`]).
#[derive(Clone)]
pub struct PeerIo {
    pub outbox: Arc<dyn Outbox>,
    pub inbox: Arc<dyn Inbox>,
    /// Woken when the outbox queued something (every link waits on it).
    pub wake: Arc<Notify>,
}

impl PeerIo {
    /// In-memory outbox and inbox; the inbox is returned too (tests).
    pub fn memory() -> (PeerIo, Arc<MemOutbox>, Arc<MemInbox>) {
        let outbox = Arc::new(MemOutbox::default());
        let inbox = Arc::new(MemInbox::default());
        let io = PeerIo {
            outbox: outbox.clone(),
            inbox: inbox.clone(),
            wake: outbox.wake.clone(),
        };
        (io, outbox, inbox)
    }
}

impl Default for PeerIo {
    fn default() -> Self {
        PeerIo::memory().0
    }
}

impl std::fmt::Debug for PeerIo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PeerIo")
    }
}

/// An in-memory [`Inbox`]: keeps what it got (once per envelope id).
#[derive(Default)]
pub struct MemInbox {
    /// `(peer id, envelope)` in delivery order.
    pub got: Mutex<Vec<(String, Envelope)>>,
}

impl Inbox for MemInbox {
    fn deliver(&self, peer: &Peer, env: &Envelope) -> AckStatus {
        let mut g = self.got.lock().unwrap();
        if !g.iter().any(|(_, e)| e.id == env.id) {
            g.push((peer.id.clone(), env.clone()));
        }
        AckStatus::Delivered
    }
}

/// This machine's name as a peer name (the hostname, cleaned), or
/// `jonggrang`.
pub fn local_name() -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .unwrap_or_default();
    let host = host.trim().split('.').next().unwrap_or("");
    peer_name_from(host, "jonggrang")
}

/// A peer name from any text: lower case, other characters as `-`, at
/// most 32; `fallback` when nothing is left.
fn peer_name_from(text: &str, fallback: &str) -> String {
    let n: String = text
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let n = n.trim_matches('-').to_string();
    clean_peer_name(&n).unwrap_or_else(|_| fallback.to_string())
}

/// Projects as `a,b`, or `no projects`.
/// `, agents shared` when `on`, else nothing (log text).
fn agents_text(on: bool) -> &'static str {
    if on {
        ", agents shared"
    } else {
        ""
    }
}

fn scope_text(ps: &[String]) -> String {
    if ps.is_empty() {
        "no projects".into()
    } else {
        ps.join(",")
    }
}

// ---- the daemon's peer state ----------------------------------------------------------

/// A dial in progress or waiting for its backoff.
#[derive(Default)]
struct Dial {
    busy: bool,
    backoff: Backoff,
    next: Option<Instant>,
}

/// The daemon's peers: `peers.json`, the live links, per-peer state.
pub(crate) struct PeerHub {
    store: Mutex<(PeerStore, Option<SystemTime>)>,
    links: Links,
    /// The row each live link started with, and its token.
    started: Mutex<HashMap<String, (u64, Peer)>>,
    states: Mutex<HashMap<String, Arc<PeerState>>>,
    dials: Mutex<HashMap<String, Dial>>,
    /// Revoke deliveries to removed peers, by peer id.
    revokes: Mutex<HashMap<String, Dial>>,
}

impl PeerHub {
    pub(crate) fn load(path: &Path) -> Result<PeerHub> {
        Ok(PeerHub {
            store: Mutex::new((PeerStore::load(path)?, mtime(path))),
            links: Links::default(),
            started: Mutex::new(HashMap::new()),
            states: Mutex::new(HashMap::new()),
            dials: Mutex::new(HashMap::new()),
            revokes: Mutex::new(HashMap::new()),
        })
    }
}

// ---- the pairing exchange --------------------------------------------------------------

/// B's first line on the pair stream: a tunnel [`wire::PairRequest`] plus
/// `peer`. A device sends no `peer` (false).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerPairRequest {
    pub code: String,
    /// What A should call B.
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peer: bool,
}

/// A → B after A's user decided.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerPairReply {
    pub ok: bool,
    /// Always true: tells a peer reply from a device one.
    #[serde(default)]
    pub peer: bool,
    /// What B may do on A.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PeerMode>,
    /// The projects on A that B may name (`None`: an older A).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<String>>,
    /// Unix seconds the pairing ends (`None`: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// A's host id.
    #[serde(default)]
    pub host: String,
    /// A's own name (a suggestion; B names A itself).
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PeerPairReply {
    fn refused(why: impl Into<String>) -> Self {
        PeerPairReply {
            peer: true,
            error: Some(why.into()),
            ..Default::default()
        }
    }
}

/// B → A: what B's user lets A do on B, and B's addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerGrant {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granted: Option<PeerMode>,
    /// The projects on B that A may name (`None`: an older B).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A → B: A saved its row (or why not).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSaved {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What `peer add` sends and saves on B.
#[derive(Debug, Clone, Default)]
pub struct PeerJoin {
    /// The one-time code from `peer invite`.
    pub code: String,
    /// What A should call us.
    pub name_there: String,
    /// What we call A (`name@peer` here).
    pub name_here: String,
    /// Our iroh ticket for A to dial us (`None`: by id alone).
    pub iroh: Option<String>,
    /// Our lite addresses for A to dial us.
    pub lite: Vec<String>,
    /// A's lite addresses we were given (`peer add --lite`), dialed first.
    pub peer_lite: Vec<String>,
    /// A's iroh ticket we were given.
    pub peer_iroh: Option<String>,
    /// `iroh` or `lite` to pin a transport for A.
    pub transport: Option<String>,
}

/// What A offered, shown to B's user before B grants anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// A's host id.
    pub host: String,
    /// A's own name.
    pub name: String,
    /// What we may do on A.
    pub mode: PeerMode,
    pub expires: Option<u64>,
}

/// B's user's answer: what A may do here, in which projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub granted: PeerMode,
    pub projects: Vec<String>,
}

fn clean_addrs(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in v {
        let a = a.trim().to_string();
        if !a.is_empty() && a.len() <= 128 && !a.chars().any(char::is_control) && !out.contains(&a)
        {
            out.push(a);
        }
        if out.len() >= MAX_LITE_ADDRS {
            break;
        }
    }
    out
}

/// Project names a peer sent: valid ones only, at most 256.
fn clean_projects(v: Vec<String>) -> Vec<String> {
    Grant {
        mode: PeerMode::ReadOnly,
        projects: v,
        agents: false,
    }
    .cleaned()
    .projects
}

/// A ticket whose id is `id`, else `None`.
fn ticket_for(t: Option<String>, id: &str) -> Option<String> {
    let t = t?;
    let ok = Ticket::decode(&t).is_ok_and(|k| k.id().to_string() == id);
    ok.then_some(t)
}

fn mode_of(m: PeerMode) -> Mode {
    match m {
        PeerMode::ReadOnly => Mode::ReadOnly,
        PeerMode::Control => Mode::Control,
    }
}

/// A's side of a peer pairing on the pair stream, after the request line
/// (any transport). Writes `peers.json` only after both humans said yes.
pub(crate) async fn host_pair<R, W>(
    d: &Daemon,
    from: EndpointId,
    req: PeerPairRequest,
    r: &mut R,
    w: &mut W,
) where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let id = from.to_string();
    let refuse = |why: &str| {
        d.log(
            Event::new("refuse")
                .device(&id)
                .name(&req.name)
                .kind("peer")
                .reason(format!("peer pairing: {why}")),
        );
    };
    let claim = match d.claim_offer(from, &req.code, true) {
        Ok(c) => c,
        Err(why) => {
            refuse(&why);
            let _ = wire::write_json(w, &PeerPairReply::refused(why)).await;
            return;
        }
    };
    let (offer, _, expires, peer_offer, tx) = claim;
    let (granted, projects, known_as) = peer_offer.unwrap_or_default();
    let name = {
        let store = d.inner.peers.store.lock().unwrap().0.clone();
        store.unique_name(&peer_name_from(&req.name, "peer"), &id)
    };
    let (otx, orx) = oneshot::channel();
    let asked = tx
        .send(Approval {
            device: id.clone(),
            name: name.clone(),
            mode: mode_of(granted),
            expires,
            peer: true,
            projects: projects.clone(),
            respond: otx,
        })
        .await
        .is_ok();
    let answer = if !asked {
        Answer::Deny("nobody on the host to approve the pairing".into())
    } else {
        match tokio::time::timeout(d.inner.cfg.approve_timeout, orx).await {
            Ok(Ok(a)) => a,
            Ok(Err(_)) => Answer::Deny("nobody on the host to approve the pairing".into()),
            Err(_) => Answer::Deny("timed out waiting for the host's approval".into()),
        }
    };
    d.cancel_offer(offer);
    if let Answer::Deny(why) = answer {
        refuse(&why);
        let _ = wire::write_json(w, &PeerPairReply::refused(why)).await;
        return;
    }
    let expires_at = expires.map(|e| now() + e);
    let reply = PeerPairReply {
        ok: true,
        peer: true,
        mode: Some(granted),
        projects: Some(projects.clone()),
        expires: expires_at,
        host: d.id().to_string(),
        name: known_as.unwrap_or_else(|| d.inner.cfg.peer_name.clone()),
        iroh: Some(d.ticket().encode()),
        lite: d.lite_dial_addrs().iter().map(|a| a.to_string()).collect(),
        error: None,
    };
    if wire::write_json(w, &reply).await.is_err() {
        return;
    }
    let grant: PeerGrant = match tokio::time::timeout(PAIR_ANSWER_TIMEOUT, wire::read_json(r)).await
    {
        Ok(Ok(g)) => g,
        _ => return refuse("no answer from the other side"),
    };
    let received = match (grant.ok, grant.granted) {
        (true, Some(m)) => m,
        _ => {
            let why = grant.error.unwrap_or_else(|| "declined".into());
            return refuse(&format!("the other side declined: {why}"));
        }
    };
    let peer = Peer {
        id: id.clone(),
        name: name.clone(),
        iroh: ticket_for(grant.iroh, &id),
        lite: clean_addrs(grant.lite),
        transport: None,
        granted,
        received,
        projects,
        added: now(),
        expires: expires_at,
        revoked_by_peer: false,
        received_projects: grant.projects.map(clean_projects),
        agents: false,
        received_agents: false,
    };
    let saved = PeerStore::update(&peers_path(&d.inner.cfg.dir), |s| s.upsert(peer));
    let reply = match saved {
        Ok(()) => {
            let _ = d.reload_peers();
            d.log(
                Event::new("pair")
                    .device(&id)
                    .name(&name)
                    .kind("peer")
                    .reason(format!("granted {granted}, received {received}")),
            );
            PeerSaved {
                ok: true,
                error: None,
            }
        }
        Err(e) => {
            let why = format!("host could not save the peer: {e:#}");
            refuse(&why);
            PeerSaved {
                ok: false,
                error: Some(why),
            }
        }
    };
    let _ = wire::write_json(w, &reply).await;
    let _ = w.flush().await;
}

/// B's side of a peer pairing over an open pair stream to A (`host`: A's
/// authenticated id), after the stream header: sends the request, asks
/// `decide` what A may do here, and saves the row for A in `peers`.
pub async fn pair_over<R, W, F, Fut>(
    r: R,
    mut w: W,
    host: &str,
    join: &PeerJoin,
    decide: F,
    peers: &Path,
) -> Result<Peer>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(Offered) -> Fut,
    Fut: Future<Output = std::result::Result<Decision, String>>,
{
    let mut name_here = match join.name_here.trim() {
        "" => String::new(),
        n => clean_peer_name(n)?,
    };
    let mut r = BufReader::new(r);
    wire::write_json(
        &mut w,
        &PeerPairRequest {
            code: join.code.clone(),
            name: join.name_there.clone(),
            peer: true,
        },
    )
    .await?;
    let reply: PeerPairReply = wire::read_json(&mut r)
        .await
        .context("reading the other server's answer")?;
    if !reply.peer {
        bail!("that code is a tunnel device pairing, not a peer invite (`jonggrang peer invite`)");
    }
    if !reply.ok {
        bail!(
            "the other server refused: {}",
            reply.error.unwrap_or_else(|| "no reason given".into())
        );
    }
    if reply.host != host {
        bail!("the other server answered with another host id");
    }
    let mode = reply
        .mode
        .ok_or_else(|| anyhow!("the other server sent no mode"))?;
    if name_here.is_empty() {
        // No name given here: the one it asked for, made unique.
        let fallback = format!("peer-{}", &host[..6.min(host.len())]);
        name_here =
            PeerStore::load(peers)?.unique_name(&peer_name_from(&reply.name, &fallback), host);
    }
    let offered = Offered {
        host: host.to_string(),
        name: reply.name.clone(),
        mode,
        expires: reply.expires,
    };
    let decision = match decide(offered).await {
        Ok(d) => d,
        Err(why) => {
            let _ = wire::write_json(
                &mut w,
                &PeerGrant {
                    error: Some(why.clone()),
                    ..Default::default()
                },
            )
            .await;
            bail!("pairing declined: {why}");
        }
    };
    wire::write_json(
        &mut w,
        &PeerGrant {
            ok: true,
            granted: Some(decision.granted),
            projects: Some(decision.projects.clone()),
            iroh: join.iroh.clone(),
            lite: join.lite.clone(),
            error: None,
        },
    )
    .await?;
    let saved: PeerSaved = wire::read_json(&mut r)
        .await
        .context("reading the other server's confirmation")?;
    if !saved.ok {
        bail!(
            "the other server could not save the pairing: {}",
            saved.error.unwrap_or_default()
        );
    }
    let mut lite = join.peer_lite.clone();
    lite.extend(reply.lite);
    let peer = Peer {
        id: host.to_string(),
        name: name_here,
        iroh: ticket_for(reply.iroh, host).or_else(|| ticket_for(join.peer_iroh.clone(), host)),
        lite: clean_addrs(lite),
        transport: join.transport.clone(),
        granted: decision.granted,
        received: mode,
        projects: decision.projects,
        added: now(),
        expires: reply.expires,
        revoked_by_peer: false,
        received_projects: reply.projects.map(clean_projects),
        agents: false,
        received_agents: false,
    };
    PeerStore::update(peers, |s| s.upsert(peer.clone()))?;
    Ok(peer)
}

/// [`pair_over`] on an iroh pair stream to `addr`, from `tunnel` (its key
/// is the identity A saves: use the host key).
pub async fn pair_iroh<F, Fut>(
    tunnel: &Tunnel,
    addr: EndpointAddr,
    join: &PeerJoin,
    decide: F,
    peers: &Path,
) -> Result<Peer>
where
    F: FnOnce(Offered) -> Fut,
    Fut: Future<Output = std::result::Result<Decision, String>>,
{
    let host = addr.id.to_string();
    let mut s = tunnel.open(addr, StreamKind::Pair).await?;
    let out = pair_over(&mut s.recv, &mut s.send, &host, join, decide, peers).await;
    let out = out.map_err(|e| match s.conn.close_reason() {
        Some(w) if format!("{e:#}").contains("reading") => anyhow!("the other server refused: {w}"),
        _ => e,
    });
    if out.is_err() && s.conn.close_reason().is_none() {
        // Linger until A has read our last line (a decline): it finishes
        // its side once it is done. Closing at once drops the unsent
        // grant and A would report "no answer" instead of "declined".
        let _ = s.send.finish();
        let _ = tokio::time::timeout(PAIR_LINGER, async {
            let mut sink = Vec::new();
            let _ = tokio::io::AsyncReadExt::read_to_end(&mut s.recv, &mut sink).await;
        })
        .await;
    }
    s.conn.close(VarInt::from_u32(CLOSE_DONE), b"paired");
    out
}

/// [`pair_over`] on a lite pair stream to `addr` (A's id: `host`), with
/// the ed25519 seed `seed` (the host key).
pub async fn pair_lite<F, Fut>(
    addr: SocketAddr,
    seed: &[u8; 32],
    host: EndpointId,
    join: &PeerJoin,
    decide: F,
    peers: &Path,
) -> Result<Peer>
where
    F: FnOnce(Offered) -> Fut,
    Fut: Future<Output = std::result::Result<Decision, String>>,
{
    let mut s =
        crate::lite::dial_stream(addr, seed, host.as_bytes(), StreamKind::Pair.alpn()).await?;
    write_header(&mut s).await?;
    let (r, w) = tokio::io::split(s);
    pair_over(r, w, &host.to_string(), join, decide, peers).await
}

// ---- the daemon's side -------------------------------------------------------------------

impl Daemon {
    /// Opens a peer invite: a one-time code valid for `ttl`; the peer gets
    /// `granted` on `projects` here, for `expires` seconds (`None`: no
    /// expiry). Requests come as [`Approval`]s with `peer: true`.
    pub fn offer_peer_pair(
        &self,
        granted: PeerMode,
        projects: Vec<String>,
        expires: Option<u64>,
        ttl: Duration,
    ) -> super::PairOffer {
        self.offer_peer_pair_as(granted, projects, expires, ttl, None)
    }

    /// [`Daemon::offer_peer_pair`], asking the other side to call us
    /// `known_as` (`peer invite --as`; `None`: our peer name). It may
    /// pick another name.
    pub fn offer_peer_pair_as(
        &self,
        granted: PeerMode,
        projects: Vec<String>,
        expires: Option<u64>,
        ttl: Duration,
        known_as: Option<String>,
    ) -> super::PairOffer {
        self.open_offer(
            mode_of(granted),
            expires,
            ttl,
            Some((granted, projects, known_as)),
        )
    }

    /// Pairs with the peer at `addr` over iroh, as this daemon (its host
    /// key), and saves it in `peers.json`.
    pub async fn pair_peer_iroh<F, Fut>(
        &self,
        addr: EndpointAddr,
        join: &PeerJoin,
        decide: F,
    ) -> Result<Peer>
    where
        F: FnOnce(Offered) -> Fut,
        Fut: Future<Output = std::result::Result<Decision, String>>,
    {
        let p = pair_iroh(&self.inner.tunnel, addr, join, decide, &self.peers_file()).await?;
        self.after_pair(&p);
        Ok(p)
    }

    /// Pairs with the peer `host` at the lite address `addr`, as this
    /// daemon (its host key), and saves it in `peers.json`.
    pub async fn pair_peer_lite<F, Fut>(
        &self,
        addr: SocketAddr,
        host: EndpointId,
        join: &PeerJoin,
        decide: F,
    ) -> Result<Peer>
    where
        F: FnOnce(Offered) -> Fut,
        Fut: Future<Output = std::result::Result<Decision, String>>,
    {
        let p = pair_lite(
            addr,
            &self.inner.host_seed,
            host,
            join,
            decide,
            &self.peers_file(),
        )
        .await?;
        self.after_pair(&p);
        Ok(p)
    }

    fn after_pair(&self, p: &Peer) {
        let _ = self.reload_peers();
        self.log(
            Event::new("pair")
                .device(&p.id)
                .name(&p.name)
                .kind("peer")
                .reason(format!("granted {}, received {}", p.granted, p.received)),
        );
    }

    fn peers_file(&self) -> std::path::PathBuf {
        peers_path(&self.inner.cfg.dir)
    }

    /// `peers.json` as the daemon last read it.
    pub fn peer_store(&self) -> PeerStore {
        self.inner.peers.store.lock().unwrap().0.clone()
    }

    /// Re-reads `peers.json` and closes the links of peers that are gone
    /// (revoked: the peer is told), expired, or whose mode or scope changed.
    pub fn reload_peers(&self) -> Result<()> {
        let path = self.peers_file();
        let store = PeerStore::load(&path)?;
        let old = std::mem::replace(
            &mut *self.inner.peers.store.lock().unwrap(),
            (store.clone(), mtime(&path)),
        )
        .0;
        self.enforce_peers();
        self.announce_grants(&old, &store);
        Ok(())
    }

    /// Queues a `mode` envelope for each peer whose granted mode or scope
    /// changed between `old` and `new`, so it learns at once (and a dial
    /// starts when it is offline). Its next hello says the same.
    fn announce_grants(&self, old: &PeerStore, new: &PeerStore) {
        for p in &new.peers {
            let Some(was) = old.get(&p.id) else { continue };
            if Grant::of(was) == Grant::of(p) || !p.active(now()) {
                continue;
            }
            match self.peer_send(&p.id, Grant::of(p).envelope()) {
                Ok(e) => self.log(
                    Event::new("mode_out")
                        .device(&p.id)
                        .name(&p.name)
                        .kind("peer")
                        .reason(format!(
                            "{} seq {}: told it may {} on {}{}",
                            e.id,
                            e.seq,
                            p.granted,
                            scope_text(&p.projects),
                            agents_text(p.agents)
                        )),
                ),
                Err(e) => self.log(
                    Event::new("refuse")
                        .device(&p.id)
                        .name(&p.name)
                        .kind("peer")
                        .reason(format!("could not queue the mode change: {e:#}")),
                ),
            }
        }
    }

    /// The peer `p` told us what it lets us do there (`g`): saves it as
    /// `received` / `received_projects` / `received_agents` and logs `mode_changed` when it
    /// differs from what `peers.json` says.
    pub(crate) fn peer_granted(&self, id: &str, g: &Grant) {
        let changed = PeerStore::update(&self.peers_file(), |s| {
            Ok(match s.get_mut(id) {
                Some(p) if !g.matches_received(p) => {
                    let was = (p.received, p.received_projects.clone(), p.received_agents);
                    g.apply_received(p);
                    Some((p.name.clone(), was))
                }
                _ => None,
            })
        });
        if let Ok(Some((name, (mode, projects, agents)))) = changed {
            let _ = self.reload_peers();
            let was = match projects {
                Some(ps) => format!("{mode} on {}{}", scope_text(&ps), agents_text(agents)),
                None => mode.to_string(),
            };
            self.log(
                Event::new("mode_changed")
                    .device(id)
                    .name(name)
                    .kind("peer")
                    .reason(format!(
                        "it now lets us {} on {}{} (was {was})",
                        g.mode,
                        scope_text(&g.projects),
                        agents_text(g.agents)
                    )),
            );
        }
    }

    pub(crate) fn enforce_peers(&self) {
        let hub = &self.inner.peers;
        let store = self.peer_store();
        let started: HashMap<String, Peer> = hub
            .started
            .lock()
            .unwrap()
            .iter()
            .map(|(k, (_, p))| (k.clone(), p.clone()))
            .collect();
        for id in hub.links.enforce(&store, &started) {
            let name = started.get(&id).map(|p| p.name.clone()).unwrap_or_default();
            let (event, why) = match store.get(&id) {
                None => {
                    // Its queue is dropped and its delegated tasks end
                    // (each waiting sender is told).
                    self.inner
                        .cfg
                        .peer_io
                        .outbox
                        .drop_peer(&id, "peer removed here");
                    ("revoke", "removed here: link closed".to_string())
                }
                Some(p) if p.expired(now()) => ("revoke", "pairing expired".to_string()),
                Some(_) => ("disconnect", "mode or scope changed".to_string()),
            };
            self.log(
                Event::new(event)
                    .device(&id)
                    .name(name)
                    .kind("peer")
                    .reason(why),
            );
        }
    }

    /// Queues `env` for the peer `peer` (its id) and dials it when no link
    /// is up. The envelope as queued (seq, id).
    pub fn peer_send(&self, peer: &str, env: Envelope) -> Result<Envelope> {
        let p = self
            .peer_store()
            .get(peer)
            .cloned()
            .ok_or_else(|| anyhow!("no peer {peer}"))?;
        if !p.active(now()) {
            bail!("peer {} is expired or revoked", p.name);
        }
        let env = self.inner.cfg.peer_io.outbox.push(peer, env)?;
        self.inner.cfg.peer_io.wake.notify_waiters();
        self.dial_due(Some(peer));
        Ok(env)
    }

    /// The transport of the live link to `peer`, if one is up.
    pub fn peer_online(&self, peer: &str) -> Option<&'static str> {
        self.inner.peers.links.online(peer)
    }

    /// Reads the board of `project` on the peer `peer` (its id; empty
    /// project: its only one in our scope) over the live link, cut to the
    /// scope it gives us. Offline: an error, and a dial is started.
    pub async fn peer_board(
        &self,
        peer: &str,
        project: &str,
        wait: Duration,
    ) -> Result<serde_json::Value, String> {
        if self.peer_online(peer).is_none() {
            self.dial_due(Some(peer));
            return Err("offline".into());
        }
        let state = self.inner.peers.states.lock().unwrap().get(peer).cloned();
        match state {
            Some(st) => st.board(project, wait).await,
            None => Err("offline".into()),
        }
    }

    /// Closes every live peer link (daemon shutdown).
    pub(crate) fn close_peer_links(&self) {
        let ids: Vec<String> = self
            .inner
            .peers
            .started
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        for id in ids {
            self.inner
                .peers
                .links
                .close(&id, CLOSE_SHUTDOWN, "host daemon stopped");
        }
    }

    /// The tick's peer work: reload `peers.json` when it changed (else
    /// check expiry), then dial peers with queued envelopes.
    pub(crate) fn tick_peers(&self) {
        let path = self.peers_file();
        let changed = self.inner.peers.store.lock().unwrap().1 != mtime(&path);
        if changed {
            let _ = self.reload_peers();
        } else {
            self.enforce_peers();
        }
        self.dial_due(None);
        self.revoke_due();
    }

    /// Starts a revoke delivery to each removed peer whose revoke is
    /// pending, with no delivery running and no backoff pending; gives up
    /// on those removed longer than the retry window ago.
    pub(crate) fn revoke_due(&self) {
        let store = self.peer_store();
        let retry = self.inner.cfg.revoke_retry;
        let now_i = Instant::now();
        for r in store.pending_revokes().cloned().collect::<Vec<_>>() {
            if now().saturating_sub(r.at) >= retry.window.as_secs() {
                self.inner.peers.revokes.lock().unwrap().remove(&r.id);
                self.settle_revoke(
                    &r,
                    RevokeState::GaveUp,
                    "revoke_gave_up",
                    format!(
                        "no ack within {}s of the removal; it learns it when it next dials",
                        retry.window.as_secs()
                    ),
                );
                continue;
            }
            {
                let mut all = self.inner.peers.revokes.lock().unwrap();
                let dial = all.entry(r.id.clone()).or_insert_with(|| Dial {
                    backoff: Backoff::new(retry.first, retry.max),
                    ..Dial::default()
                });
                if dial.busy || dial.next.is_some_and(|n| n > now_i) {
                    continue;
                }
                dial.busy = true;
            }
            let d = self.clone();
            tokio::spawn(async move {
                let res = d.deliver_revoke(&r).await;
                let acked = match res {
                    Ok(why) => {
                        d.settle_revoke(&r, RevokeState::Acked, "revoke_acked", why);
                        true
                    }
                    Err(e) => {
                        d.log(
                            Event::new("revoke_retry")
                                .device(&r.id)
                                .name(&r.name)
                                .kind("peer")
                                .reason(format!("delivering the revoke: {e:#}")),
                        );
                        false
                    }
                };
                let mut all = d.inner.peers.revokes.lock().unwrap();
                if acked {
                    all.remove(&r.id);
                } else if let Some(dial) = all.get_mut(&r.id) {
                    dial.busy = false;
                    dial.next = Some(Instant::now() + dial.backoff.next_delay());
                }
            });
        }
    }

    /// Marks the pending revoke of `r` as `to` in `peers.json` and logs
    /// `event` (nothing when the row is gone: paired again).
    fn settle_revoke(&self, r: &RemovedPeer, to: RevokeState, event: &str, why: String) {
        let done = PeerStore::update(&self.peers_file(), |s| Ok(s.settle_revoke(&r.id, r.at, to)));
        if let Ok(true) = done {
            let _ = self.reload_peers();
            self.log(
                Event::new(event)
                    .device(&r.id)
                    .name(&r.name)
                    .kind("peer")
                    .reason(why),
            );
        }
    }

    /// Whether the revoke of `r` is still to be delivered, by `peers.json`
    /// on disk (a fresh `peer add` cancels it).
    fn revoke_still_pending(&self, r: &RemovedPeer) -> bool {
        PeerStore::load(&self.peers_file())
            .map(|s| s.pending_revokes().any(|x| x.id == r.id && x.at == r.at))
            .unwrap_or(false)
    }

    /// Dials the removed peer `r` (iroh, then lite; or its pinned
    /// transport) and delivers the revoke. `Ok`: acked (how).
    async fn deliver_revoke(&self, r: &RemovedPeer) -> Result<String> {
        if !self.revoke_still_pending(r) {
            return Ok("cancelled: paired again".into());
        }
        let order: &[&str] = match r.transport.as_deref() {
            Some("iroh") => &["iroh"],
            Some("lite") => &["lite"],
            _ if !r.lite.is_empty() => &["iroh", "lite"],
            _ => &["iroh"],
        };
        let mut errors = Vec::new();
        for t in order {
            let res = match *t {
                "iroh" => self.revoke_iroh(r).await,
                _ => self.revoke_lite(r).await,
            };
            match res {
                Ok(how) => return Ok(how),
                Err(e) => errors.push(format!("{t}: {e:#}")),
            }
        }
        bail!(errors.join("; "))
    }

    /// The revoke exchange on an open peer stream.
    async fn revoke_over<R, W>(
        &self,
        r: &RemovedPeer,
        rd: R,
        w: W,
        transport: &str,
    ) -> Result<String>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        if !self.revoke_still_pending(r) {
            return Ok("cancelled: paired again".into());
        }
        let local = Hello::local(self.id().to_string(), &self.inner.cfg.peer_name);
        deliver_revoke(rd, w, &local, &r.id, "revoked", || {
            self.log(
                Event::new("revoke_sent")
                    .device(&r.id)
                    .name(&r.name)
                    .kind("peer")
                    .reason(format!("told it was removed here (over {transport})")),
            )
        })
        .await?;
        Ok(format!("it applied the revoke (over {transport})"))
    }

    async fn revoke_iroh(&self, r: &RemovedPeer) -> Result<String> {
        let addr = iroh_addr(&r.id, r.iroh.as_deref())?;
        let conn = tokio::time::timeout(
            DIAL_TIMEOUT,
            self.inner.tunnel.endpoint().connect(addr, PEER_ALPN),
        )
        .await
        .map_err(|_| anyhow!("timed out"))?
        .map_err(|e| anyhow!("connecting (peer): {e}"))?;
        let res = match open_peer_stream(&conn).await {
            Ok((send, recv)) => self.revoke_over(r, recv, send, "iroh").await,
            Err(e) => Err(e),
        };
        let res = match res {
            Err(e) => match refusal_close(&conn)
                .await
                .and_then(|(c, why)| no_longer_ours(c, &why))
            {
                Some(how) => Ok(how),
                None => Err(e),
            },
            ok => ok,
        };
        conn.close(VarInt::from_u32(CLOSE_DONE), b"done");
        res
    }

    async fn revoke_lite(&self, r: &RemovedPeer) -> Result<String> {
        let id: EndpointId = r.id.parse().map_err(|e| anyhow!("bad peer id: {e}"))?;
        let mut errors = Vec::new();
        for a in &r.lite {
            let addrs: Vec<SocketAddr> = match tokio::net::lookup_host(a.as_str()).await {
                Ok(it) => it.collect(),
                Err(e) => {
                    errors.push(format!("{a}: {e}"));
                    continue;
                }
            };
            for sa in addrs {
                let dialed = tokio::time::timeout(
                    DIAL_TIMEOUT,
                    crate::lite::dial_stream(sa, &self.inner.host_seed, id.as_bytes(), PEER_ALPN),
                )
                .await
                .map_err(|_| anyhow!("timed out"))
                .and_then(|r| r);
                match dialed {
                    Ok(mut s) => {
                        write_header(&mut s).await?;
                        let (rd, w) = tokio::io::split(s);
                        return self.revoke_over(r, rd, w, "lite").await;
                    }
                    Err(e) => {
                        if let Some(how) =
                            lite_refusal(&e).and_then(|(c, why)| no_longer_ours(c, &why))
                        {
                            return Ok(how);
                        }
                        errors.push(format!("{sa}: {e:#}"))
                    }
                }
            }
        }
        bail!(errors.join("; "))
    }

    /// Starts a dial to each active peer (or just `only`) that has queued
    /// envelopes, no live link, no dial running and no backoff pending.
    fn dial_due(&self, only: Option<&str>) {
        let store = self.peer_store();
        let t = now();
        let now_i = Instant::now();
        for p in store.peers {
            if only.is_some_and(|o| o != p.id) || !p.active(t) {
                continue;
            }
            if self.peer_online(&p.id).is_some()
                || self.inner.cfg.peer_io.outbox.unacked(&p.id).is_empty()
            {
                continue;
            }
            {
                let mut dials = self.inner.peers.dials.lock().unwrap();
                let dial = dials.entry(p.id.clone()).or_default();
                if dial.busy || dial.next.is_some_and(|n| n > now_i) {
                    continue;
                }
                dial.busy = true;
            }
            let d = self.clone();
            tokio::spawn(async move {
                let came_up = match d.dial(&p).await {
                    // The link came up (and ended): redial at the next tick.
                    Ok(_) => true,
                    Err(e) => {
                        d.log(
                            Event::new("refuse")
                                .device(&p.id)
                                .name(&p.name)
                                .kind("peer")
                                .reason(format!("dialing the peer: {e:#}")),
                        );
                        false
                    }
                };
                let mut dials = d.inner.peers.dials.lock().unwrap();
                let dial = dials.entry(p.id.clone()).or_default();
                dial.busy = false;
                if came_up {
                    dial.backoff.reset();
                    dial.next = None;
                } else {
                    dial.next = Some(Instant::now() + dial.backoff.next_delay());
                }
            });
        }
    }

    /// Dials `p` (iroh, then lite; or the pinned transport) and runs the
    /// link until it ends. `Err`: no link came up.
    async fn dial(&self, p: &Peer) -> Result<LinkEnd> {
        let lite_ok = !p.lite.is_empty();
        let order: &[&str] = match p.transport.as_deref() {
            Some("iroh") => &["iroh"],
            Some("lite") => &["lite"],
            _ if lite_ok => &["iroh", "lite"],
            _ => &["iroh"],
        };
        let mut errors = Vec::new();
        for t in order {
            let r = match *t {
                "iroh" => self.dial_iroh(p).await,
                _ => self.dial_lite(p).await,
            };
            match r {
                Ok(end) => return Ok(end),
                Err(e) => {
                    if let Some(RevokedByPeer(why)) = revoked_by_peer(&e) {
                        self.peer_revoked_us(p, &why);
                        return Ok(LinkEnd::Revoked(why));
                    }
                    errors.push(format!("{t}: {e:#}"))
                }
            }
        }
        bail!(errors.join("; "))
    }

    /// `p` told us it removed us (a bye, or a dial refused with
    /// CLOSE_REVOKED): mark it revoked by peer (no more dialing), drop
    /// its queue (each waiting sender is told) and log it.
    fn peer_revoked_us(&self, p: &Peer, why: &str) {
        self.inner
            .cfg
            .peer_io
            .outbox
            .drop_peer(&p.id, &format!("revoked by peer: {why}"));
        self.log(
            Event::new("revoke")
                .device(&p.id)
                .name(&p.name)
                .kind("peer")
                .reason(format!("revoked by the peer: {why}")),
        );
        self.mark_revoked_by_peer(&p.id);
    }

    fn mark_revoked_by_peer(&self, id: &str) {
        let marked = PeerStore::update(&self.peers_file(), |s| {
            if let Some(p) = s.get_mut(id) {
                p.revoked_by_peer = true;
            }
            Ok(())
        });
        if marked.is_ok() {
            let _ = self.reload_peers();
        }
    }

    async fn dial_iroh(&self, p: &Peer) -> Result<LinkEnd> {
        let addr = iroh_addr(&p.id, p.iroh.as_deref())?;
        let conn = tokio::time::timeout(
            DIAL_TIMEOUT,
            self.inner.tunnel.endpoint().connect(addr, PEER_ALPN),
        )
        .await
        .map_err(|_| anyhow!("timed out"))?
        .map_err(|e| anyhow!("connecting (peer): {e}"))?;
        let local = self.id().to_string();
        let end = match open_peer_stream(&conn).await {
            Ok((send, recv)) => self.serve_link(p.clone(), recv, send, &local, "iroh").await,
            Err(e) => Err(e),
        };
        if end.is_err() {
            // A removed key is closed with CLOSE_REVOKED: say so, typed.
            if let Some(why) = revoked_close(&conn).await {
                return Err(anyhow::Error::new(RevokedByPeer(why)));
            }
        }
        finish_conn(&conn).await;
        end
    }

    async fn dial_lite(&self, p: &Peer) -> Result<LinkEnd> {
        let id: EndpointId = p.id.parse().map_err(|e| anyhow!("bad peer id: {e}"))?;
        let mut errors = Vec::new();
        for a in &p.lite {
            let addrs: Vec<SocketAddr> = match tokio::net::lookup_host(a.as_str()).await {
                Ok(it) => it.collect(),
                Err(e) => {
                    errors.push(format!("{a}: {e}"));
                    continue;
                }
            };
            for sa in addrs {
                let dialed = tokio::time::timeout(
                    DIAL_TIMEOUT,
                    crate::lite::dial_stream(sa, &self.inner.host_seed, id.as_bytes(), PEER_ALPN),
                )
                .await
                .map_err(|_| anyhow!("timed out"))
                .and_then(|r| r);
                match dialed {
                    Ok(mut s) => {
                        write_header(&mut s).await?;
                        let (r, w) = tokio::io::split(s);
                        let local = self.id().to_string();
                        return self.serve_link(p.clone(), r, w, &local, "lite").await;
                    }
                    // It removed us: no other address will say otherwise.
                    Err(e) if revoked_by_peer(&e).is_some() => return Err(e),
                    Err(e) => errors.push(format!("{sa}: {e:#}")),
                }
            }
        }
        bail!(errors.join("; "))
    }

    /// Runs one link to `peer` over `r`/`w` (stream header already
    /// exchanged), dialed by `dialer`. A second link loses to the one dialed
    /// by the lower host id. `Err`: the link did not come up (hello).
    pub(crate) async fn serve_link<R, W>(
        &self,
        peer: Peer,
        r: R,
        w: W,
        dialer: &str,
        transport: &'static str,
    ) -> Result<LinkEnd>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send,
    {
        let hub = &self.inner.peers;
        let local = self.id().to_string();
        let Some(reg) = hub.links.register(&peer.id, dialer, &local, transport) else {
            self.log(
                Event::new("refuse")
                    .device(&peer.id)
                    .name(&peer.name)
                    .kind("peer")
                    .reason("another link to this peer is up"),
            );
            return Ok(LinkEnd::Closed(CLOSE_DONE, "another link is up".into()));
        };
        hub.started
            .lock()
            .unwrap()
            .insert(peer.id.clone(), (reg.token, peer.clone()));
        // A change between the lookup and the register: enforce once more.
        self.enforce_peers();
        let state = hub
            .states
            .lock()
            .unwrap()
            .entry(peer.id.clone())
            .or_default()
            .clone();
        let io = &self.inner.cfg.peer_io;
        let ctx = LinkCtx {
            local: Hello::local(&local, &self.inner.cfg.peer_name).with_grant(Grant::of(&peer)),
            peer: peer.clone(),
            outbox: io.outbox.clone(),
            inbox: io.inbox.clone(),
            state,
            wake: io.wake.clone(),
            close: reg.close,
            log: Some(self.inner.cfg.dir.log()),
            on_grant: Some({
                let d = self.clone();
                Arc::new(move |p: &Peer, g: &Grant| d.peer_granted(&p.id, g))
            }),
        };
        let end = run_link(r, w, ctx).await;
        hub.links.unregister(&peer.id, reg.token);
        {
            let mut started = hub.started.lock().unwrap();
            if started.get(&peer.id).is_some_and(|(t, _)| *t == reg.token) {
                started.remove(&peer.id);
            }
        }
        if let Ok(LinkEnd::Revoked(_)) = &end {
            self.mark_revoked_by_peer(&peer.id);
        }
        end
    }
}

/// Where to dial the host `id` over iroh: its ticket's address when the
/// ticket is its own, else by id alone.
fn iroh_addr(id: &str, ticket: Option<&str>) -> Result<EndpointAddr> {
    let id: EndpointId = id.parse().map_err(|e| anyhow!("bad peer id: {e}"))?;
    Ok(ticket
        .and_then(|t| Ticket::decode(t).ok())
        .filter(|t| t.id() == id)
        .map(|t| t.addr)
        .unwrap_or_else(|| EndpointAddr::new(id)))
}

/// The code and reason the other side closed `conn` with, if it did (it
/// waits a moment for the close to arrive).
async fn refusal_close(conn: &Connection) -> Option<(u32, String)> {
    let e = match conn.close_reason() {
        Some(e) => e,
        None => tokio::time::timeout(BYE_GRACE, conn.closed()).await.ok()?,
    };
    match e {
        iroh::endpoint::ConnectionError::ApplicationClosed(c) => Some((
            u32::try_from(c.error_code.into_inner()).ok()?,
            String::from_utf8_lossy(&c.reason).into_owned(),
        )),
        _ => None,
    }
}

/// The code and reason of a lite refusal in a dial error.
fn lite_refusal(e: &anyhow::Error) -> Option<(u32, String)> {
    e.chain().find_map(
        |c| match c.downcast_ref::<jonggrang_sdk_core::lite::LiteError>() {
            Some(jonggrang_sdk_core::lite::LiteError::Refused { code, reason }) => {
                Some((*code, reason.clone()))
            }
            _ => None,
        },
    )
}

/// A refusal of a revoke delivery dial that means the peer no longer has
/// us as an active peer (it removed us too, already learned the revoke,
/// or never knew us): nothing left to deliver. `Some(how)`.
fn no_longer_ours(code: u32, why: &str) -> Option<String> {
    let done = code == CLOSE_REVOKED
        || (code == CLOSE_REFUSED
            && [crate::peer::REFUSED_REVOKED, crate::peer::REFUSED_UNKNOWN]
                .iter()
                .any(|r| why.starts_with(r)));
    done.then(|| format!("it no longer has us: {why}"))
}

/// The reason, when the other side closed `conn` with CLOSE_REVOKED (it
/// waits a moment for the close to arrive).
async fn revoked_close(conn: &Connection) -> Option<String> {
    let e = match conn.close_reason() {
        Some(e) => e,
        None => tokio::time::timeout(BYE_GRACE, conn.closed()).await.ok()?,
    };
    match e {
        iroh::endpoint::ConnectionError::ApplicationClosed(c)
            if c.error_code == VarInt::from_u32(CLOSE_REVOKED) =>
        {
            Some(String::from_utf8_lossy(&c.reason).into_owned())
        }
        _ => None,
    }
}

/// A dial error that says the other side removed us: an iroh close or a
/// lite refusal with CLOSE_REVOKED.
fn revoked_by_peer(e: &anyhow::Error) -> Option<RevokedByPeer> {
    e.chain().find_map(|c| {
        if let Some(r) = c.downcast_ref::<RevokedByPeer>() {
            return Some(r.clone());
        }
        match c.downcast_ref::<jonggrang_sdk_core::lite::LiteError>() {
            Some(jonggrang_sdk_core::lite::LiteError::Refused { code, reason })
                if *code == CLOSE_REVOKED =>
            {
                Some(RevokedByPeer(reason.clone()))
            }
            _ => None,
        }
    })
}

/// Lets the other side read a bye, then closes `conn`.
async fn finish_conn(conn: &Connection) {
    let _ = tokio::time::timeout(BYE_GRACE, conn.closed()).await;
    conn.close(VarInt::from_u32(CLOSE_DONE), b"done");
}

/// A connection that came in on [`PEER_ALPN`]: only an active
/// `peers.json` key may open it (a tunnel device may not).
pub(crate) async fn handle_peer_conn(d: Daemon, conn: Connection) {
    let id = conn.remote_id().to_string();
    let verdict = d.check_peer(&id);
    let peer = match verdict {
        Ok(p) => p,
        Err(why) => {
            d.log(
                Event::new("refuse")
                    .device(&id)
                    .kind("peer")
                    .reason(why.clone()),
            );
            let code = d.peer_store().refusal_code(&id);
            conn.close(VarInt::from_u32(code), why.as_bytes());
            return;
        }
    };
    let (send, recv) = match accept_iroh(&conn).await {
        Ok(s) => s,
        Err(e) => {
            conn.close(VarInt::from_u32(CLOSE_REFUSED), format!("{e:#}").as_bytes());
            return;
        }
    };
    let _ = d.serve_link(peer, recv, send, &id, "iroh").await;
    finish_conn(&conn).await;
}

impl Daemon {
    /// May the key `id` open the peer stream ([`check_peer_alpn`])?
    pub(crate) fn check_peer(&self, id: &str) -> std::result::Result<Peer, String> {
        let peers = self.peer_store();
        let devices = self.inner.devices.lock().unwrap().0.clone();
        check_peer_alpn(&peers, &devices, id)
    }

    /// May the key `id` open a device stream of `kind` (a peer key may
    /// open only pair)?
    pub(crate) fn check_not_peer(
        &self,
        id: &str,
        kind: StreamKind,
    ) -> std::result::Result<(), String> {
        crate::peer::check_device_kind(&self.peer_store(), id, kind)
    }
}

/// Reads the first line of a pair stream: a device's request, or a peer's.
pub(crate) async fn read_pair_line<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<PeerPairRequest> {
    wire::read_json(r).await
}
