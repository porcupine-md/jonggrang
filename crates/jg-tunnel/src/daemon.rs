//! The host daemon behind `jonggrang tunnel up`: one iroh endpoint that
//! accepts every stream kind, lets in only allowlisted device keys
//! (`devices.json`), enforces each device's mode per kind and per exec
//! request, runs pairing offers (a one-time code, then the host's
//! approval), rate-limits failed pair attempts, and closes a device's open
//! connections the moment it is revoked, expires or changes mode. Every
//! pair, connect, refuse and revoke goes to `tunnel.log`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{anyhow, Context, Result};
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use iroh::{EndpointAddr, EndpointId};
use serde::Serialize;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::sync::{mpsc, oneshot, watch};

use crate::mode::{check_exec, check_kind, ExecRequest, Mode};
use crate::peer::{PeerMode, PEER_ALPN};
use crate::scope::{RuntimePlan, Scope};
use crate::store::{log_event, now, Device, Devices, Event, Ports, TunnelDir};
use crate::wire::{self, CandiRequest, PairReply, PairRequest, PaneRequest, TermRequest};
use crate::{Config, Relay, StreamKind, Ticket, Tunnel, STREAM_HEADER};

/// Connection close codes the host uses (the reason text says the rest).
pub const CLOSE_REFUSED: u32 = jonggrang_sdk_core::close::REFUSED;
pub const CLOSE_REVOKED: u32 = jonggrang_sdk_core::close::REVOKED;
pub const CLOSE_MODE_CHANGED: u32 = jonggrang_sdk_core::close::MODE_CHANGED;
pub const CLOSE_SHUTDOWN: u32 = jonggrang_sdk_core::close::SHUTDOWN;
pub const CLOSE_DONE: u32 = jonggrang_sdk_core::close::DONE;

/// Failed pair attempts allowed per device key, and in all, per window.
const PAIR_FAILS_PER_PEER: usize = 5;
const PAIR_FAILS_TOTAL: usize = 20;
const PAIR_FAIL_WINDOW: Duration = Duration::from_secs(600);
/// Wrong codes one pairing offer survives before it closes.
pub const OFFER_MAX_FAILS: u32 = 5;
/// How long a peer may take to send its pair or stream request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How often the daemon re-reads `devices.json` and checks expiry.
const TICK: Duration = Duration::from_secs(2);

/// How to run the daemon.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub dir: TunnelDir,
    pub relay: Relay,
    /// Publish addresses through n0's DNS (on with the default relays).
    pub address_lookup: bool,
    /// Bind here instead of all interfaces (tests: 127.0.0.1:0).
    pub bind_addr: Option<SocketAddr>,
    /// The UDP port to bind, IPv4 and IPv6 (`tunnel up --port`); taken is
    /// an error. `None`: the ports in `ports.json` from the last run when
    /// free, else random ones (see [`Daemon::start`]).
    pub port: Option<u16>,
    /// Announce the host on the LAN (local network discovery, see
    /// [`crate::Config::mdns`]); `tunnel up --no-mdns` turns it off.
    pub mdns: bool,
    /// Serve the ssh stream (mode full only).
    pub ssh: bool,
    /// Where the ssh stream goes.
    pub ssh_addr: SocketAddr,
    /// How long a pair request waits for the host's approval.
    pub approve_timeout: Duration,
    /// The binary `jonggrang` means in exec and candi streams.
    pub exe: PathBuf,
    /// The dir fwd streams may listen in (the host's local MCP runtime
    /// dir); `None`: fwd streams are refused.
    pub fwd_root: Option<PathBuf>,
    /// Where the drop dir `jonggrang-drop-<uid>` goes; `None`:
    /// `$XDG_RUNTIME_DIR`, else `/tmp` (as over ssh).
    pub drop_base: Option<PathBuf>,
    /// The projects operator streams may see (`--project` of `jonggrang
    /// mcp --operator`); empty: the operator's own config decides.
    pub operator_projects: Vec<PathBuf>,
    /// The candi sessions this tunnel exposes (`tunnel up --session`);
    /// empty: every session. With `operator_projects` it scopes candi,
    /// exec `runtime` requests and term streams too ([`crate::scope`]).
    pub sessions: Vec<String>,
    /// What a term stream runs instead of `jonggrang attach --follow-size [--session S]`
    /// (tests); the request's session is then ignored.
    pub term_cmd: Option<Vec<std::ffi::OsString>>,
    /// Where the lite transport listens (TCP and WebSocket on each
    /// address, [`crate::lite`]); empty: lite is off.
    pub lite: Vec<SocketAddr>,
    /// Targets besides the host's loopback that `control` devices may
    /// forward to (`tunnel up --forward-allow`, [`crate::portfwd`]).
    pub forward_allow: Vec<crate::portfwd::AllowEntry>,
    /// `-R` forwards may listen on non-loopback addresses
    /// (`tunnel up --forward-allow-bind`).
    pub forward_allow_bind: bool,
    /// The peer links' outbox and inbox (default: in memory).
    pub peer_io: PeerIo,
    /// This server's name in the peer hello (default: the hostname).
    pub peer_name: String,
    /// How a revoke is delivered to a peer removed while offline.
    pub revoke_retry: RevokeRetry,
}

/// Retrying the delivery of a revoke to a removed peer: dials `first`
/// apart, doubling up to `max`, until it acks or `window` has passed since
/// the removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevokeRetry {
    pub first: Duration,
    pub max: Duration,
    pub window: Duration,
}

impl Default for RevokeRetry {
    fn default() -> Self {
        RevokeRetry {
            first: Duration::from_secs(30),
            max: Duration::from_secs(3600),
            window: Duration::from_secs(7 * 86_400),
        }
    }
}

impl DaemonConfig {
    /// The scope from `sessions` and `operator_projects`.
    pub fn scope(&self) -> Scope {
        Scope {
            sessions: self.sessions.clone(),
            projects: self.operator_projects.clone(),
        }
    }

    pub fn new(dir: TunnelDir) -> Self {
        DaemonConfig {
            dir,
            relay: Relay::Default,
            address_lookup: true,
            bind_addr: None,
            port: None,
            mdns: true,
            ssh: false,
            ssh_addr: "127.0.0.1:22".parse().expect("addr"),
            approve_timeout: Duration::from_secs(120),
            exe: std::env::current_exe().unwrap_or_else(|_| "jonggrang".into()),
            fwd_root: None,
            drop_base: None,
            operator_projects: Vec::new(),
            sessions: Vec::new(),
            term_cmd: None,
            lite: Vec::new(),
            forward_allow: Vec::new(),
            forward_allow_bind: false,
            peer_io: PeerIo::default(),
            peer_name: peers::local_name(),
            revoke_retry: RevokeRetry::default(),
        }
    }
}

/// What the host decided about a pair request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny(String),
}

/// A pair request with the right code, waiting for the host's answer.
#[derive(Debug)]
pub struct Approval {
    pub device: String,
    pub name: String,
    pub mode: Mode,
    /// Seconds the pairing will last (`None`: no expiry).
    pub expires: Option<u64>,
    /// A peer invite (`peer add`): the other server pairs both ways.
    pub peer: bool,
    /// A peer invite's projects (empty for a device).
    pub projects: Vec<String>,
    respond: oneshot::Sender<Answer>,
}

impl Approval {
    pub fn answer(self, a: Answer) {
        let _ = self.respond.send(a);
    }
}

/// An open pairing offer, as `tunnel pair` sees it.
#[derive(Debug)]
pub struct PairOffer {
    pub id: u64,
    /// The one-time code, `ABCD-EFGH`.
    pub code: String,
    pub ticket: Ticket,
    /// Requests that gave the right code. Ends when the offer closes
    /// (expired, too many wrong codes, cancelled, or used).
    pub requests: mpsc::Receiver<Approval>,
}

struct Offer {
    id: u64,
    code: String,
    mode: Mode,
    expires: Option<u64>,
    deadline: Instant,
    fails: u32,
    used: bool,
    /// A peer invite: the mode and projects the peer gets, and the name
    /// we ask to be known by there (`None`: ours).
    peer: Option<(PeerMode, Vec<String>, Option<String>)>,
    tx: mpsc::Sender<Approval>,
}

/// How the daemon closes a live connection, whatever its transport.
#[derive(Clone)]
pub(crate) enum Closer {
    Iroh(Connection),
    /// A lite connection's pump closes it with this code and reason.
    Lite(watch::Sender<Option<(u32, String)>>),
}

impl Closer {
    pub(crate) fn close(&self, code: u32, reason: &str) {
        match self {
            Closer::Iroh(c) => c.close(VarInt::from_u32(code), reason.as_bytes()),
            Closer::Lite(tx) => {
                let _ = tx.send(Some((code, reason.to_string())));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ConnId {
    Iroh(usize),
    Lite(u64),
}

pub(crate) struct Conn {
    pub(crate) device: String,
    pub(crate) name: String,
    pub(crate) kind: StreamKind,
    pub(crate) mode: Mode,
    pub(crate) since: u64,
    pub(crate) transport: &'static str,
    pub(crate) closer: Closer,
}

#[derive(Default)]
pub(crate) struct Limiter {
    peers: HashMap<EndpointId, Vec<Instant>>,
    all: Vec<Instant>,
}

impl Limiter {
    fn prune(&mut self, now: Instant) {
        let keep = |t: &Instant| now.duration_since(*t) < PAIR_FAIL_WINDOW;
        self.all.retain(keep);
        self.peers.retain(|_, v| {
            v.retain(keep);
            !v.is_empty()
        });
    }

    pub(crate) fn check(&mut self, peer: EndpointId, now: Instant) -> Result<(), String> {
        self.prune(now);
        if self
            .peers
            .get(&peer)
            .is_some_and(|v| v.len() >= PAIR_FAILS_PER_PEER)
            || self.all.len() >= PAIR_FAILS_TOTAL
        {
            return Err("too many failed pairing attempts; try again later".into());
        }
        Ok(())
    }

    pub(crate) fn fail(&mut self, peer: EndpointId, now: Instant) {
        self.peers.entry(peer).or_default().push(now);
        self.all.push(now);
    }
}

pub(crate) struct Inner {
    pub(crate) tunnel: Tunnel,
    pub(crate) cfg: DaemonConfig,
    devices: Mutex<(Devices, Option<SystemTime>)>,
    pub(crate) conns: Mutex<HashMap<ConnId, Conn>>,
    offers: Mutex<Vec<Offer>>,
    pub(crate) limiter: Mutex<Limiter>,
    next_offer: AtomicU64,
    pub(crate) stopped: watch::Sender<bool>,
    /// The host key's seed: the lite transport's Noise static key.
    pub(crate) host_seed: [u8; 32],
    /// The addresses the lite listeners are bound to.
    pub(crate) lite_addrs: Mutex<Vec<SocketAddr>>,
    pub(crate) lite: crate::lite::LiteState,
    pub(crate) peers: peers::PeerHub,
}

impl Inner {
    /// Is `id` in the allowlist at all (expired or not)?
    pub(crate) fn devices_has(&self, id: &str) -> bool {
        self.devices.lock().unwrap().0.get(id).is_some()
    }
}

/// A running daemon. Cheap to clone.
#[derive(Clone)]
pub struct Daemon {
    pub(crate) inner: Arc<Inner>,
}

/// `tunnel status` of a running daemon.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub running: bool,
    pub node_id: String,
    pub ticket: String,
    pub relay: String,
    /// Local network discovery: `on`, `off` or `unavailable (why)`.
    pub mdns: String,
    pub ssh: bool,
    /// Where the lite transport listens (empty: off).
    pub lite: Vec<String>,
    pub pairing_offers: usize,
    pub connections: Vec<ConnStatus>,
    /// What the tunnel exposes (`tunnel up --session` / `--project`).
    pub scope: Scope,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnStatus {
    pub device: String,
    pub name: String,
    pub kind: String,
    pub mode: Mode,
    pub since: u64,
    /// `iroh` or `lite`.
    pub transport: String,
}

fn mtime(p: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Random bytes (iroh's key generator is the crate's CSPRNG).
pub(crate) fn random_bytes() -> [u8; 32] {
    iroh::SecretKey::generate().to_bytes()
}

const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// A one-time pairing code, `ABCD-EFGH` (40 bits).
pub fn new_code() -> String {
    let b = random_bytes();
    let c: String = b[..8]
        .iter()
        .map(|x| CODE_ALPHABET[(*x & 31) as usize] as char)
        .collect();
    format!("{}-{}", &c[..4], &c[4..])
}

/// A code as typed: upper case, no dashes or spaces.
fn norm_code(c: &str) -> String {
    c.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Compares in time independent of where they differ.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A device name as shown: printable, at most 64 characters.
pub(crate) fn clean_name(n: &str) -> String {
    let n: String = n
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    if n.is_empty() {
        "device".into()
    } else {
        n
    }
}

/// How long [`Daemon::start`] retries a saved or given UDP port: a daemon
/// that just stopped (`tunnel down`, a service restart) may hold it a moment.
const PORT_RETRY: Duration = Duration::from_secs(2);

/// Binds on `ports`, retrying for [`PORT_RETRY`] while they are taken.
async fn bind_retrying(key: &iroh::SecretKey, config: &Config, ports: Ports) -> Result<Tunnel> {
    let until = Instant::now() + PORT_RETRY;
    loop {
        match Tunnel::bind_alpns(key.clone(), config.clone(), ports, vec![PEER_ALPN.to_vec()]).await
        {
            Err(_) if !ports.is_zero() && Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            r => return r,
        }
    }
}

impl Daemon {
    /// Binds the endpoint (the host key in `cfg.dir`, created if missing)
    /// and starts accepting.
    pub async fn start(cfg: DaemonConfig) -> Result<Daemon> {
        cfg.dir.ensure()?;
        let host_seed = crate::keys::load_or_create_key_bytes(&cfg.dir.host_key())?;
        let key = iroh::SecretKey::from_bytes(&host_seed);
        let path = cfg.dir.devices();
        let devices = Devices::load(&path)?;
        let peer_hub = peers::PeerHub::load(&crate::peer::peers_path(&cfg.dir))?;
        let config = Config {
            relay: cfg.relay.clone(),
            accept: StreamKind::ALL.to_vec(),
            address_lookup: cfg.address_lookup,
            bind_addr: cfg.bind_addr,
            mdns: cfg.mdns,
        };
        // Keep the UDP ports across restarts: a client whose saved ticket
        // has only a direct address (no relay, no mDNS) finds a restarted
        // daemon only on the same port.
        let ports_path = cfg.dir.ports();
        let saved = Ports::load(&ports_path);
        let want = match cfg.port {
            Some(p) => Ports { v4: p, v6: p },
            None => saved,
        };
        let mut port_note = None;
        let tunnel = match bind_retrying(&key, &config, want).await {
            Ok(t) => t,
            Err(e) if cfg.port.is_none() && !want.is_zero() => {
                let t = Tunnel::bind_alpns(key, config, Ports::default(), vec![PEER_ALPN.to_vec()])
                    .await?;
                port_note = Some(format!(
                    "the saved UDP port {} is taken ({e:#}); bound a new one: clients \
                     without a relay or mDNS need a fresh ticket (`tunnel pair`)",
                    want.v4
                ));
                t
            }
            Err(e) => {
                return Err(e.context(match cfg.port {
                    Some(p) => format!("binding UDP port {p} (`tunnel up --port`)"),
                    None => "binding the tunnel endpoint".into(),
                }))
            }
        };
        let mut bound = Ports::of(&tunnel.endpoint().bound_sockets());
        if bound.v6 == 0 {
            // No IPv6 socket this time: keep the saved one for the next run.
            bound.v6 = want.v6;
        }
        if bound != saved {
            if let Err(e) = bound.save(&ports_path) {
                eprintln!("jonggrang tunnel: saving the UDP ports: {e:#}");
            }
        }
        if cfg.relay != Relay::Disabled {
            // The ticket should carry the home relay; go on without it
            // when the relays cannot be reached.
            let _ = tokio::time::timeout(Duration::from_secs(10), tunnel.online()).await;
        }
        let mut listeners = Vec::new();
        for addr in &cfg.lite {
            let l = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("binding the lite transport on {addr}"))?;
            listeners.push(l);
        }
        let lite_addrs = listeners
            .iter()
            .filter_map(|l| l.local_addr().ok())
            .collect();
        let (stopped, _) = watch::channel(false);
        let inner = Arc::new(Inner {
            tunnel,
            devices: Mutex::new((devices, mtime(&path))),
            cfg,
            conns: Mutex::new(HashMap::new()),
            offers: Mutex::new(Vec::new()),
            limiter: Mutex::new(Limiter::default()),
            next_offer: AtomicU64::new(1),
            stopped,
            host_seed,
            lite_addrs: Mutex::new(lite_addrs),
            lite: crate::lite::LiteState::default(),
            peers: peer_hub,
        });
        let d = Daemon { inner };
        d.log(Event::new("up").device(d.id().to_string()));
        if let Some(note) = port_note {
            eprintln!("jonggrang tunnel: warning: {note}");
            d.log(Event::new("port").reason(note));
        }
        tokio::spawn(accept_loop(d.clone()));
        for l in listeners {
            tokio::spawn(crate::lite::listen(d.clone(), l));
        }
        tokio::spawn(tick_loop(d.clone()));
        Ok(d)
    }

    pub fn id(&self) -> EndpointId {
        self.inner.tunnel.id()
    }

    pub fn ticket(&self) -> Ticket {
        self.inner.tunnel.ticket()
    }

    pub fn config(&self) -> &DaemonConfig {
        &self.inner.cfg
    }

    /// The addresses the lite transport listens on (empty: off).
    pub fn lite_addrs(&self) -> Vec<SocketAddr> {
        self.inner.lite_addrs.lock().unwrap().clone()
    }

    /// Where a lite device dials: [`Daemon::lite_addrs`], with an
    /// all-interfaces bind expanded to this machine's LAN addresses.
    pub fn lite_dial_addrs(&self) -> Vec<SocketAddr> {
        let mut out = Vec::new();
        for a in self.lite_addrs() {
            if a.ip().is_unspecified() {
                out.extend(
                    crate::lite::lan_addrs()
                        .into_iter()
                        .map(|ip| SocketAddr::new(ip, a.port())),
                );
            } else {
                out.push(a);
            }
        }
        out
    }

    pub(crate) fn log(&self, e: Event) {
        let _ = log_event(&self.inner.cfg.dir.log(), &e);
    }

    /// The allowlisted, unexpired device with this id.
    pub(crate) fn device(&self, id: &str) -> Option<Device> {
        let g = self.inner.devices.lock().unwrap();
        g.0.get(id).filter(|d| !d.expired(now())).cloned()
    }

    /// Re-reads `devices.json` and closes the connections of devices that
    /// are gone (revoked), expired, or whose mode changed.
    pub fn reload(&self) -> Result<()> {
        let path = self.inner.cfg.dir.devices();
        let devices = Devices::load(&path)?;
        *self.inner.devices.lock().unwrap() = (devices, mtime(&path));
        self.enforce();
        Ok(())
    }

    pub(crate) fn enforce(&self) {
        let t = now();
        let devices = self.inner.devices.lock().unwrap().0.clone();
        let mut conns = self.inner.conns.lock().unwrap();
        conns.retain(|_, c| {
            let why = match devices.get(&c.device) {
                None => Some((CLOSE_REVOKED, "revoked by the host".to_string())),
                Some(d) if d.expired(t) => Some((CLOSE_REVOKED, "pairing expired".to_string())),
                // `mode=<new mode>` is machine-readable (docs/protocol.md).
                Some(d) if d.mode != c.mode => Some((
                    CLOSE_MODE_CHANGED,
                    format!("mode changed by the host; reconnect; mode={}", d.mode),
                )),
                Some(_) => None,
            };
            match why {
                Some((code, reason)) => {
                    let reason = reason.as_str();
                    c.closer.close(code, reason);
                    let _ = log_event(
                        &self.inner.cfg.dir.log(),
                        &Event::new("disconnect")
                            .device(&c.device)
                            .name(&c.name)
                            .kind(c.kind)
                            .reason(reason),
                    );
                    false
                }
                None => true,
            }
        });
    }

    /// Opens a pairing offer: a fresh one-time code valid for `ttl`; the
    /// device gets `mode`, for `expires` seconds (`None`: no expiry).
    pub fn offer_pair(&self, mode: Mode, expires: Option<u64>, ttl: Duration) -> PairOffer {
        self.open_offer(mode, expires, ttl, None)
    }

    fn open_offer(
        &self,
        mode: Mode,
        expires: Option<u64>,
        ttl: Duration,
        peer: Option<(PeerMode, Vec<String>, Option<String>)>,
    ) -> PairOffer {
        let (tx, requests) = mpsc::channel(1);
        let id = self.inner.next_offer.fetch_add(1, Ordering::SeqCst);
        let code = new_code();
        self.inner.offers.lock().unwrap().push(Offer {
            id,
            code: norm_code(&code),
            mode,
            expires,
            deadline: Instant::now() + ttl,
            fails: 0,
            used: false,
            peer,
            tx,
        });
        PairOffer {
            id,
            code,
            ticket: self.ticket(),
            requests,
        }
    }

    /// Closes an offer (its `requests` end).
    pub fn cancel_offer(&self, id: u64) {
        self.inner.offers.lock().unwrap().retain(|o| o.id != id);
    }

    pub fn status(&self) -> Status {
        let conns = self.inner.conns.lock().unwrap();
        let mut connections: Vec<ConnStatus> = conns
            .values()
            .map(|c| ConnStatus {
                device: c.device.clone(),
                name: c.name.clone(),
                kind: c.kind.to_string(),
                mode: c.mode,
                since: c.since,
                transport: c.transport.to_string(),
            })
            .collect();
        connections.sort_by_key(|c| c.since);
        let relay = match &self.inner.cfg.relay {
            Relay::Default => "default (n0)".to_string(),
            Relay::Custom(urls) => urls
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(", "),
            Relay::Disabled => "off".to_string(),
        };
        Status {
            running: true,
            node_id: self.id().to_string(),
            ticket: self.ticket().encode(),
            relay,
            mdns: self.inner.tunnel.mdns().to_string(),
            ssh: self.inner.cfg.ssh,
            lite: self.lite_addrs().iter().map(|a| a.to_string()).collect(),
            pairing_offers: self.inner.offers.lock().unwrap().len(),
            connections,
            scope: self.inner.cfg.scope(),
        }
    }

    /// Closes every connection and the endpoint.
    pub async fn shutdown(&self) {
        if *self.inner.stopped.borrow() {
            return;
        }
        for c in self.inner.conns.lock().unwrap().values() {
            c.closer.close(CLOSE_SHUTDOWN, "host daemon stopped");
        }
        self.close_peer_links();
        self.log(Event::new("down"));
        self.inner.tunnel.close().await;
        let _ = self.inner.stopped.send(true);
    }

    /// Waits until [`Daemon::shutdown`] ran.
    pub async fn stopped(&self) {
        let mut rx = self.inner.stopped.subscribe();
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// Claims the open offer with `code`: a peer invite when `want_peer`,
    /// else a device offer (the other kind does not match).
    fn claim_offer(&self, peer: EndpointId, code: &str, want_peer: bool) -> Result<Claim, String> {
        let code = norm_code(code);
        let now_i = Instant::now();
        let mut offers = self.inner.offers.lock().unwrap();
        offers.retain(|o| o.deadline > now_i);
        if let Some(o) = offers
            .iter_mut()
            .find(|o| !o.used && o.peer.is_some() == want_peer && same(&o.code, &code))
        {
            o.used = true;
            return Ok((o.id, o.mode, o.expires, o.peer.clone(), o.tx.clone()));
        }
        self.inner.limiter.lock().unwrap().fail(peer, now_i);
        for o in offers.iter_mut() {
            o.fails += 1;
        }
        offers.retain(|o| o.fails < OFFER_MAX_FAILS);
        Err("wrong or expired pairing code".into())
    }

    fn add_device(&self, d: Device) -> Result<()> {
        let path = self.inner.cfg.dir.devices();
        let mut g = self.inner.devices.lock().unwrap();
        let mut devices = Devices::load(&path)?;
        devices.upsert(d);
        devices.save(&path)?;
        *g = (devices, mtime(&path));
        Ok(())
    }
}

/// A claimed offer: id, mode, expiry, the peer invite's terms, approvals.
type Claim = (
    u64,
    Mode,
    Option<u64>,
    Option<(PeerMode, Vec<String>, Option<String>)>,
    mpsc::Sender<Approval>,
);

async fn accept_loop(d: Daemon) {
    while let Some(incoming) = d.inner.tunnel.endpoint().accept().await {
        let d = d.clone();
        tokio::spawn(async move {
            let Ok(accepting) = incoming.accept() else {
                return;
            };
            let Ok(conn) = accepting.await else {
                return;
            };
            handle_conn(d, conn).await;
        });
    }
}

async fn tick_loop(d: Daemon) {
    let mut stopped = d.inner.stopped.subscribe();
    loop {
        tokio::select! {
            _ = tokio::time::sleep(TICK) => {}
            _ = stopped.changed() => return,
        }
        let path = d.inner.cfg.dir.devices();
        let changed = d.inner.devices.lock().unwrap().1 != mtime(&path);
        if changed {
            let _ = d.reload();
        } else {
            d.enforce();
        }
        d.tick_peers();
        let now_i = Instant::now();
        d.inner
            .offers
            .lock()
            .unwrap()
            .retain(|o| o.deadline > now_i);
    }
}

fn refuse(d: &Daemon, conn: &Connection, kind: StreamKind, why: &str) {
    d.log(
        Event::new("refuse")
            .device(conn.remote_id().to_string())
            .kind(kind)
            .reason(why),
    );
    conn.close(VarInt::from_u32(CLOSE_REFUSED), why.as_bytes());
}

async fn handle_conn(d: Daemon, conn: Connection) {
    if conn.alpn() == PEER_ALPN {
        return peers::handle_peer_conn(d, conn).await;
    }
    let Some(kind) = StreamKind::from_alpn(conn.alpn()) else {
        conn.close(VarInt::from_u32(CLOSE_REFUSED), b"unknown stream kind");
        return;
    };
    if kind == StreamKind::Pair {
        handle_pair(&d, conn).await;
        return;
    }
    let peer = conn.remote_id().to_string();
    if let Err(why) = d.check_not_peer(&peer, kind) {
        return refuse(&d, &conn, kind, &why);
    }
    let dev = d.device(&peer);
    if dev.is_none() && d.inner.devices.lock().unwrap().0.get(&peer).is_some() {
        return refuse(
            &d,
            &conn,
            kind,
            "this device's pairing expired; pair it again",
        );
    }
    let verdict = check_kind(dev.as_ref().map(|x| x.mode), kind, d.inner.cfg.ssh).and_then(|()| {
        // Unix-socket forwards also need fwd_root (checked per request).
        if kind == StreamKind::Fwd && cfg!(not(unix)) {
            Err("fwd streams are off on this host".to_string())
        } else {
            Ok(())
        }
    });
    let dev = match (verdict, dev) {
        (Ok(()), Some(dev)) => dev,
        (Err(why), _) => return refuse(&d, &conn, kind, &why),
        (Ok(()), None) => return refuse(&d, &conn, kind, "not paired"),
    };
    let id = ConnId::Iroh(conn.stable_id());
    d.inner.conns.lock().unwrap().insert(
        id,
        Conn {
            device: dev.id.clone(),
            name: dev.name.clone(),
            kind,
            mode: dev.mode,
            since: now(),
            transport: "iroh",
            closer: Closer::Iroh(conn.clone()),
        },
    );
    d.log(
        Event::new("connect")
            .device(&dev.id)
            .name(&dev.name)
            .kind(kind)
            .mode(dev.mode),
    );
    // A revoke between the lookup and the insert: enforce once more.
    d.enforce();
    let seen = Seen::default();
    while let Ok((send, recv)) = conn.accept_bi().await {
        let d = d.clone();
        let dev = dev.clone();
        let conn = conn.clone();
        let seen = Arc::clone(&seen);
        tokio::spawn(async move {
            let _ = handle_stream(&d, &dev, kind, conn, send, recv, &seen).await;
        });
    }
    if d.inner.conns.lock().unwrap().remove(&id).is_some() {
        let reason = conn
            .close_reason()
            .map(|e| e.to_string())
            .unwrap_or_default();
        d.log(
            Event::new("disconnect")
                .device(&dev.id)
                .name(&dev.name)
                .kind(kind)
                .reason(reason),
        );
    }
}

async fn read_header(recv: &mut RecvStream) -> Result<()> {
    let mut h = [0u8; 4];
    tokio::time::timeout(REQUEST_TIMEOUT, recv.read_exact(&mut h))
        .await
        .map_err(|_| anyhow!("no stream header"))??;
    if &h != STREAM_HEADER {
        return Err(anyhow!("bad stream header"));
    }
    Ok(())
}

/// What one connection already logged (a browser opens many `-L`
/// streams to the same target: one log line).
type Seen = Arc<Mutex<std::collections::HashSet<String>>>;

/// A logger for forward and copy streams: `Ok(what)` once per connection
/// and target, `Err(why)` (a refusal) always.
fn stream_logger<'a>(
    d: &'a Daemon,
    dev: &'a Device,
    kind: StreamKind,
    event: &'static str,
    seen: &'a Seen,
) -> impl Fn(Result<String, String>) + Send + Sync + 'a {
    move |r: Result<String, String>| match r {
        Ok(what) => {
            if seen.lock().unwrap().insert(what.clone()) {
                d.log(
                    Event::new(event)
                        .device(&dev.id)
                        .name(&dev.name)
                        .kind(kind)
                        .mode(dev.mode)
                        .reason(what),
                );
            }
        }
        Err(why) => d.log(
            Event::new("refuse")
                .device(&dev.id)
                .name(&dev.name)
                .kind(kind)
                .reason(why),
        ),
    }
}

/// Where `control` devices may copy: the shared projects (`--project`,
/// else every project `jonggrang projects --json` lists) and the drop dir.
async fn copy_roots(cfg: &DaemonConfig) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = cfg.operator_projects.clone();
    if roots.is_empty() {
        let out = scoped_command(cfg, &cfg.exe)
            .args(["projects", "--json"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .await;
        if let Ok(v) = out.map(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout)) {
            let list = v.ok();
            let list = list
                .as_ref()
                .and_then(|v| v.get("projects").or(Some(v)))
                .and_then(|v| v.as_array());
            roots.extend(
                list.into_iter()
                    .flatten()
                    .filter_map(|p| p.get("path").and_then(|x| x.as_str()))
                    .map(PathBuf::from),
            );
        }
    }
    #[cfg(unix)]
    if let Ok(dd) = drop_dir(cfg.drop_base.as_deref()) {
        roots.push(dd);
    }
    roots
        .into_iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .filter(|r| r.parent().is_some())
        .collect()
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

async fn handle_stream(
    d: &Daemon,
    dev: &Device,
    kind: StreamKind,
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    seen: &Seen,
) -> Result<()> {
    read_header(&mut recv).await?;
    let mut r = BufReader::new(recv);
    match kind {
        StreamKind::Exec => {
            let req: ExecRequest =
                tokio::time::timeout(REQUEST_TIMEOUT, wire::read_json(&mut r)).await??;
            // The mode now, not at connect time.
            let mode = d.device(&dev.id).map(|x| x.mode);
            let verdict = match mode {
                Some(m) => check_exec(m, &req),
                None => Err("not paired".into()),
            };
            if let Err(why) = verdict {
                d.log(
                    Event::new("refuse")
                        .device(&dev.id)
                        .name(&dev.name)
                        .kind(kind)
                        .reason(&why),
                );
                wire::write_frame(&mut send, wire::TAG_ERROR, why.as_bytes()).await?;
                send.finish()?;
                return Ok(());
            }
            match scope_exec(&d.inner.cfg, &req).await {
                Err(why) => {
                    d.log(
                        Event::new("refuse")
                            .device(&dev.id)
                            .name(&dev.name)
                            .kind(kind)
                            .reason(&why),
                    );
                    wire::write_frame(&mut send, wire::TAG_ERROR, why.as_bytes()).await?;
                    send.finish()?;
                    return Ok(());
                }
                Ok(Some(out)) => {
                    wire::write_frame(&mut send, wire::TAG_STDOUT, &out).await?;
                    wire::write_frame(&mut send, wire::TAG_EXIT, &0i32.to_be_bytes()).await?;
                    send.finish()?;
                    return Ok(());
                }
                Ok(None) => {}
            }
            match req {
                #[cfg(unix)]
                ExecRequest::DropDir | ExecRequest::DropPut(_) => {
                    run_drop(&d.inner.cfg, req, r, send).await
                }
                ExecRequest::CopyGet { .. } | ExecRequest::CopyPut { .. } => {
                    let policy = crate::copy::HostPolicy {
                        mode: mode.unwrap_or(Mode::ReadOnly),
                        roots: copy_roots(&d.inner.cfg).await,
                        tunnel_dir: d.inner.cfg.dir.path.clone(),
                        home: home_dir(),
                    };
                    let log = stream_logger(d, dev, kind, "cp", seen);
                    let res = crate::copy::serve(&policy, req, &mut r, &mut send, &log).await;
                    // A put the host gave up on: the client stops sending.
                    let _ = r.get_mut().stop(VarInt::from_u32(0));
                    let _ = send.finish();
                    if res.is_ok() {
                        // Let the client read the verdict before the stream goes.
                        let _ = tokio::time::timeout(Duration::from_secs(5), send.stopped()).await;
                    }
                    res
                }
                req => run_exec(&d.inner.cfg, req, r, send).await,
            }
        }
        StreamKind::Candi => {
            let req: CandiRequest =
                tokio::time::timeout(REQUEST_TIMEOUT, wire::read_json(&mut r)).await??;
            match scope_runtime(&d.inner.cfg, &req.args).await {
                Err(why) => {
                    d.log(
                        Event::new("refuse")
                            .device(&dev.id)
                            .name(&dev.name)
                            .kind(kind)
                            .reason(&why),
                    );
                    let msg = format!("jonggrang tunnel: {why}\n");
                    tokio::io::AsyncWriteExt::write_all(&mut send, msg.as_bytes()).await?;
                    send.finish()?;
                    return Ok(());
                }
                Ok(Some(out)) => {
                    tokio::io::AsyncWriteExt::write_all(&mut send, &out).await?;
                    send.finish()?;
                    return Ok(());
                }
                Ok(None) => {}
            }
            let mut child = scoped_command(&d.inner.cfg, &d.inner.cfg.exe)
                .arg("runtime")
                .args(&req.args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .context("starting jonggrang runtime")?;
            let mut stdin = child.stdin.take().context("stdin")?;
            let mut stdout = child.stdout.take().context("stdout")?;
            let up = async {
                let _ = tokio::io::copy(&mut r, &mut stdin).await;
                drop(stdin);
            };
            let down = async {
                let _ = tokio::io::copy(&mut stdout, &mut send).await;
                let _ = send.finish();
            };
            tokio::join!(up, down);
            let _ = child.wait().await;
            Ok(())
        }
        StreamKind::Ssh => {
            let tcp = tokio::net::TcpStream::connect(d.inner.cfg.ssh_addr)
                .await
                .context("connecting to the local sshd")?;
            let (mut tr, mut tw) = tcp.into_split();
            let up = async {
                let _ = tokio::io::copy(&mut r, &mut tw).await;
                let _ = tokio::io::AsyncWriteExt::shutdown(&mut tw).await;
            };
            let down = async {
                let _ = tokio::io::copy(&mut tr, &mut send).await;
                let _ = send.finish();
            };
            tokio::join!(up, down);
            Ok(())
        }
        #[cfg(unix)]
        StreamKind::Fwd => {
            let v: serde_json::Value =
                tokio::time::timeout(REQUEST_TIMEOUT, wire::read_json(&mut r)).await??;
            if v.get("listen").is_some() {
                let req: crate::fwd::FwdRequest = serde_json::from_value(v)?;
                return crate::fwd::serve(conn, d.inner.cfg.fwd_root.clone(), send, r, req).await;
            }
            let Ok(req) = serde_json::from_value::<crate::portfwd::TcpRequest>(v) else {
                let rep = crate::fwd::FwdReply {
                    ok: false,
                    error: Some("unknown fwd request (this host's jonggrang is older?)".into()),
                    port: None,
                };
                wire::write_json(&mut send, &rep).await?;
                let _ = send.finish();
                return Ok(());
            };
            // The mode now, not at connect time.
            let Some(mode) = d.device(&dev.id).map(|x| x.mode) else {
                return Ok(());
            };
            let policy = crate::portfwd::Policy {
                mode,
                allow: d.inner.cfg.forward_allow.clone(),
                allow_bind: d.inner.cfg.forward_allow_bind,
            };
            let log = stream_logger(d, dev, kind, "forward", seen);
            match req {
                crate::portfwd::TcpRequest::TcpConnect { host, port } => {
                    crate::portfwd::serve_connect(&policy, &host, port, send, r, &log).await
                }
                crate::portfwd::TcpRequest::TcpListen { addr, port } => {
                    crate::portfwd::serve_listen(conn, &policy, &addr, port, send, r, &log).await
                }
            }
        }
        #[cfg(not(unix))]
        StreamKind::Fwd => Ok(()),
        StreamKind::Operator => {
            serve_operator(d, dev, r, &mut send).await?;
            let _ = send.finish();
            Ok(())
        }
        StreamKind::Term => {
            serve_term(d, dev, r, &mut send).await?;
            let _ = send.finish();
            Ok(())
        }
        StreamKind::Pane => {
            let req: PaneRequest =
                tokio::time::timeout(REQUEST_TIMEOUT, wire::read_json(&mut r)).await??;
            let res = serve_pane(d, dev, req, &mut r, &mut send).await;
            let _ = send.finish();
            res
        }
        StreamKind::Pair => Ok(()),
    }
}

/// Serves one term stream for `dev`, whatever the transport: reads the
/// [`TermRequest`] line, checks the candi session is in scope and runs
/// `jonggrang attach` in a pty between `r` and `w`. The mode was checked
/// when the stream was accepted.
#[cfg(unix)]
pub(crate) async fn serve_term<R, W>(d: &Daemon, dev: &Device, mut r: R, w: &mut W) -> Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    let kind = StreamKind::Term;
    let req: TermRequest = tokio::time::timeout(REQUEST_TIMEOUT, wire::read_json(&mut r)).await??;
    d.log(
        Event::new("term")
            .device(&dev.id)
            .name(&dev.name)
            .kind(kind)
            .mode(dev.mode),
    );
    let session = req
        .session
        .as_deref()
        .unwrap_or(crate::scope::DEFAULT_SESSION);
    if let Err(why) = scope_session(&d.inner.cfg, session).await {
        d.log(
            Event::new("refuse")
                .device(&dev.id)
                .name(&dev.name)
                .kind(kind)
                .reason(&why),
        );
        wire::write_frame(w, wire::TAG_ERROR, why.as_bytes()).await?;
        return Ok(());
    }
    let argv = term_argv(&d.inner.cfg, &req);
    crate::term::serve(argv, req, r, w).await
}

/// The term stream on a host without ptys: refused with an error frame.
#[cfg(not(unix))]
pub(crate) async fn serve_term<R, W>(_d: &Daemon, _dev: &Device, _r: R, w: &mut W) -> Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    let msg = "the term stream is not supported on this host";
    wire::write_frame(w, wire::TAG_ERROR, msg.as_bytes()).await?;
    Ok(())
}

/// Serves one pane stream for `dev` (in its mode now), whatever the
/// transport: `jonggrang mcp --operator … --pane-stream ID` does the scope
/// check and talks to candi; its stdout (the frames) is copied to `w`. The
/// client finishing its side (or the connection going) ends the child.
pub(crate) async fn serve_pane<R, W>(
    d: &Daemon,
    dev: &Device,
    req: PaneRequest,
    r: &mut R,
    w: &mut W,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let Some(mode) = d.device(&dev.id).map(|x| x.mode) else {
        return Ok(());
    };
    let refuse = |why: &str| {
        d.log(
            Event::new("refuse")
                .device(&dev.id)
                .name(&dev.name)
                .kind(StreamKind::Pane)
                .reason(why),
        );
    };
    if !PaneRequest::valid_pane(&req.pane) {
        let why = format!("bad pane id {:?}", req.pane);
        refuse(&why);
        wire::write_frame(w, wire::TAG_ERROR, why.as_bytes()).await?;
        return Ok(());
    }
    let mut cmd = tokio::process::Command::new(&d.inner.cfg.exe);
    cmd.args(pane_args(&d.inner.cfg, mode, &req));
    cmd.env(DEVICE_ENV, format!("{} ({})", dev.name, short_id(&dev.id)));
    for k in ["JG_AGENT", "JG_ROLE", "JG_ROOT", "JG_KIND"] {
        cmd.env_remove(k);
    }
    let mut child = match cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let why = format!("cannot start the pane viewer: {e}");
            refuse(&why);
            wire::write_frame(w, wire::TAG_ERROR, why.as_bytes()).await?;
            return Ok(());
        }
    };
    d.log(
        Event::new("pane")
            .device(&dev.id)
            .name(&dev.name)
            .kind(StreamKind::Pane)
            .mode(mode)
            .reason(&req.pane),
    );
    let mut stdout = child.stdout.take().context("stdout")?;
    let down = async {
        let _ = tokio::io::copy(&mut stdout, w).await;
        let _ = tokio::io::AsyncWriteExt::flush(w).await;
    };
    // The client sends nothing after the request: its end of stream (or
    // an error) means it stopped watching.
    let up = async {
        let mut sink = tokio::io::sink();
        let _ = tokio::io::copy(r, &mut sink).await;
    };
    tokio::select! {
        _ = down => {}
        _ = up => {}
    }
    let _ = child.start_kill();
    let _ = child.wait().await;
    Ok(())
}

/// `jonggrang mcp --operator … --pane-stream ID [--pane-scrollback N]`.
pub fn pane_args(cfg: &DaemonConfig, mode: Mode, req: &PaneRequest) -> Vec<String> {
    let mut v = operator_args(cfg, mode);
    v.push("--pane-stream".into());
    v.push(req.pane.clone());
    if let Some(n) = req.scrollback_lines {
        v.push("--pane-scrollback".into());
        v.push(n.to_string());
    }
    v
}

/// Runs an operator server for `dev` (in its mode now, not at connect
/// time) between `r` and `w`, whatever the transport.
pub(crate) async fn serve_operator<R, W>(
    d: &Daemon,
    dev: &Device,
    mut r: R,
    w: &mut W,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let Some(mode) = d.device(&dev.id).map(|x| x.mode) else {
        return Ok(());
    };
    let mut cmd = tokio::process::Command::new(&d.inner.cfg.exe);
    cmd.args(operator_args(&d.inner.cfg, mode));
    cmd.env(DEVICE_ENV, format!("{} ({})", dev.name, short_id(&dev.id)));
    for k in ["JG_AGENT", "JG_ROLE", "JG_ROOT", "JG_KIND"] {
        cmd.env_remove(k);
    }
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("starting the operator server")?;
    d.log(
        Event::new("operator")
            .device(&dev.id)
            .name(&dev.name)
            .kind(StreamKind::Operator)
            .mode(mode),
    );
    let mut stdin = child.stdin.take().context("stdin")?;
    let mut stdout = child.stdout.take().context("stdout")?;
    let up = async {
        let _ = tokio::io::copy(&mut r, &mut stdin).await;
        drop(stdin);
    };
    let down = async {
        let _ = tokio::io::copy(&mut stdout, w).await;
        let _ = tokio::io::AsyncWriteExt::flush(w).await;
    };
    tokio::join!(up, down);
    let _ = child.wait().await;
    Ok(())
}

/// The variable an operator stream's server finds the device in, for its
/// event log and confirm prompts (`name (id prefix)`).
pub const DEVICE_ENV: &str = "JG_TUNNEL_DEVICE";

fn short_id(id: &str) -> &str {
    id.get(..10).unwrap_or(id)
}

/// `jonggrang mcp --operator …` for a device in `mode`.
pub fn operator_args(cfg: &DaemonConfig, mode: Mode) -> Vec<String> {
    let mut v = vec![
        "mcp".to_string(),
        "--operator".to_string(),
        "--mode".to_string(),
        mode.as_str().to_string(),
    ];
    for p in &cfg.operator_projects {
        v.push("--project".into());
        v.push(p.display().to_string());
    }
    let scope = cfg.scope();
    if let Some(s) = scope.operator_session() {
        v.push("--session".into());
        v.push(s.to_string());
        for s in &scope.sessions {
            v.push("--allow-session".into());
            v.push(s.clone());
        }
    }
    v
}

/// A child process; under a scope without the variables that would point
/// candi at another session than its arguments name.
fn scoped_command(
    cfg: &DaemonConfig,
    prog: impl AsRef<std::ffi::OsStr>,
) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(prog);
    if !cfg.scope().is_empty() {
        for k in crate::scope::SESSION_ENV {
            c.env_remove(k);
        }
    }
    c
}

/// `jonggrang projects --json` on the host, when the scope names projects.
async fn projects_json(cfg: &DaemonConfig) -> Result<Option<serde_json::Value>, String> {
    if cfg.operator_projects.is_empty() {
        return Ok(None);
    }
    let out = scoped_command(cfg, &cfg.exe)
        .args(["projects", "--json"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot list this host's projects for the tunnel's scope: {e}"))?;
    serde_json::from_slice(&out.stdout)
        .map(Some)
        .map_err(|e| format!("cannot read this host's projects for the tunnel's scope: {e}"))
}

/// May the tunnel's devices reach candi session `name`?
pub(crate) async fn scope_session(cfg: &DaemonConfig, name: &str) -> Result<(), String> {
    let scope = cfg.scope();
    if scope.is_empty() {
        return Ok(());
    }
    scope.check_session(name, projects_json(cfg).await?.as_ref())
}

/// The scope on one `jonggrang runtime <args>` request: `Ok(None)` run
/// it, `Ok(Some(out))` answer `out` instead (a filtered session list),
/// `Err` refuse it.
pub(crate) async fn scope_runtime(
    cfg: &DaemonConfig,
    args: &[String],
) -> Result<Option<Vec<u8>>, String> {
    let scope = cfg.scope();
    if scope.is_empty() {
        return Ok(None);
    }
    match crate::scope::plan_runtime(args)? {
        RuntimePlan::Run(None) => Ok(None),
        RuntimePlan::Run(Some(s)) => scope_session(cfg, &s).await.map(|_| None),
        RuntimePlan::List { json } => {
            let projects = projects_json(cfg).await?;
            let out = scoped_command(cfg, &cfg.exe)
                .args(["runtime", "session", "list", "--json"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .await
                .map_err(|e| format!("session list: {e}"))?;
            let mut v: serde_json::Value =
                serde_json::from_slice(&out.stdout).map_err(|e| format!("session list: {e}"))?;
            scope.filter_list(&mut v, projects.as_ref());
            Ok(Some(if json {
                format!("{v}\n").into_bytes()
            } else {
                crate::scope::list_text(&v).into_bytes()
            }))
        }
    }
}

/// The scope on an exec request: `jonggrang runtime|candi …` as
/// [`scope_runtime`], `jonggrang mcp-forward … --session S` checks S.
/// Other commands (a full device's shell included) are not scoped.
async fn scope_exec(cfg: &DaemonConfig, req: &ExecRequest) -> Result<Option<Vec<u8>>, String> {
    let ExecRequest::Argv(v) = req else {
        return Ok(None);
    };
    if cfg.scope().is_empty() || v.first().map(String::as_str) != Some("jonggrang") {
        return Ok(None);
    }
    match v.get(1).map(String::as_str) {
        Some("runtime" | "candi") => scope_runtime(cfg, &v[2..]).await,
        Some("mcp-forward") => {
            let s = crate::scope::mcp_forward_session(&v[2..])?;
            scope_session(cfg, &s).await.map(|_| None)
        }
        _ => Ok(None),
    }
}

/// What a term stream runs: `jonggrang attach --follow-size [--session S]`.
/// `--follow-size`: the term view (the desktop app's terminal) never
/// resizes the panes of a tab another client is sizing, so it does not
/// make every harness there repaint on each keypress (docs/tunnel.md).
pub fn term_argv(cfg: &DaemonConfig, req: &TermRequest) -> Vec<std::ffi::OsString> {
    if let Some(c) = &cfg.term_cmd {
        return c.clone();
    }
    let mut v: Vec<std::ffi::OsString> = vec![
        cfg.exe.clone().into(),
        "attach".into(),
        "--follow-size".into(),
    ];
    // Under a scope the session is always named: never what the
    // daemon's environment or working dir would pick.
    let session = match &req.session {
        Some(s) => Some(s.as_str()),
        None if !cfg.scope().is_empty() => Some(crate::scope::DEFAULT_SESSION),
        None => None,
    };
    if let Some(s) = session {
        v.push("--session".into());
        v.push(s.into());
    }
    v
}

/// Largest dropped file the host takes (as candi's client limit).
#[cfg(unix)]
const MAX_DROP_BYTES: u64 = 50 * 1024 * 1024;

/// The host's private drop dir: `<base>/jonggrang-drop-<uid>`, 0700, a
/// real dir owned by this user; files older than a day are removed.
#[cfg(unix)]
pub fn drop_dir(base: Option<&std::path::Path>) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let base = base.map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
    });
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let d = base.join(format!("jonggrang-drop-{uid}"));
    match std::fs::create_dir(&d) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let m = std::fs::symlink_metadata(&d)?;
    if !m.is_dir() || m.uid() != uid {
        return Err(std::io::Error::other(format!(
            "{} is not a dir owned by this user",
            d.display()
        )));
    }
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    let day = Duration::from_secs(24 * 3600);
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let old = e
                .metadata()
                .ok()
                .filter(|m| m.is_file())
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > day);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(d)
}

/// Is `path` a plain file name directly inside `dir`?
#[cfg(unix)]
fn drop_target(dir: &std::path::Path, path: &str) -> Result<PathBuf, String> {
    let p = std::path::Path::new(path);
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let safe = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !safe || p.parent() != Some(dir) {
        return Err(format!(
            "{path:?} is not a file in the drop dir {}",
            dir.display()
        ));
    }
    Ok(p.to_path_buf())
}

/// [`ExecRequest::DropDir`] and [`ExecRequest::DropPut`], answered with
/// exec frames like a command.
#[cfg(unix)]
async fn run_drop(
    cfg: &DaemonConfig,
    req: ExecRequest,
    mut input: BufReader<RecvStream>,
    mut send: SendStream,
) -> Result<()> {
    let result: Result<Vec<u8>, String> = async {
        let dir = drop_dir(cfg.drop_base.as_deref()).map_err(|e| format!("drop dir: {e}"))?;
        match req {
            ExecRequest::DropPut(path) => {
                use std::os::unix::fs::OpenOptionsExt;
                let target = drop_target(&dir, &path)?;
                let f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&target)
                    .map_err(|e| format!("creating {}: {e}", target.display()))?;
                let mut f = tokio::fs::File::from_std(f);
                let mut limited = (&mut input).take(MAX_DROP_BYTES + 1);
                let n = tokio::io::copy(&mut limited, &mut f).await;
                let ok = matches!(n, Ok(n) if n <= MAX_DROP_BYTES);
                if !ok {
                    let _ = std::fs::remove_file(&target);
                    return Err(match n {
                        Ok(_) => format!("the file is over {} MB", MAX_DROP_BYTES >> 20),
                        Err(e) => format!("upload broke: {e}"),
                    });
                }
                Ok(Vec::new())
            }
            _ => Ok(format!("{}\n", dir.display()).into_bytes()),
        }
    }
    .await;
    let code: i32 = match result {
        Ok(out) => {
            if !out.is_empty() {
                wire::write_frame(&mut send, wire::TAG_STDOUT, &out).await?;
            }
            0
        }
        Err(why) => {
            wire::write_frame(&mut send, wire::TAG_STDERR, format!("{why}\n").as_bytes()).await?;
            1
        }
    };
    wire::write_frame(&mut send, wire::TAG_EXIT, &code.to_be_bytes()).await?;
    send.finish()?;
    Ok(())
}

async fn run_exec(
    cfg: &DaemonConfig,
    req: ExecRequest,
    mut input: BufReader<RecvStream>,
    mut send: SendStream,
) -> Result<()> {
    let mut cmd = match &req {
        ExecRequest::Argv(v) => {
            let prog = if v[0] == "jonggrang" {
                cfg.exe.clone()
            } else {
                PathBuf::from(&v[0])
            };
            let mut c = scoped_command(cfg, prog);
            c.args(&v[1..]);
            c
        }
        ExecRequest::Shell(s) => {
            let mut c = tokio::process::Command::new("sh");
            c.arg("-c").arg(s);
            c
        }
        ExecRequest::CopyGet { .. } | ExecRequest::CopyPut { .. } => {
            let msg = "copies are answered by the daemon";
            wire::write_frame(&mut send, wire::TAG_ERROR, msg.as_bytes()).await?;
            send.finish()?;
            return Ok(());
        }
        ExecRequest::DropDir | ExecRequest::DropPut(_) => {
            let msg = "drops are not supported on this host";
            wire::write_frame(&mut send, wire::TAG_ERROR, msg.as_bytes()).await?;
            send.finish()?;
            return Ok(());
        }
    };
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("cannot run the command: {e}");
            wire::write_frame(&mut send, wire::TAG_ERROR, msg.as_bytes()).await?;
            send.finish()?;
            return Ok(());
        }
    };
    let mut stdin = child.stdin.take().context("stdin")?;
    let stdin_task = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut input, &mut stdin).await;
    });
    let (tx, mut rx) = mpsc::channel::<(u8, Vec<u8>)>(16);
    for (tag, out) in [
        (
            wire::TAG_STDOUT,
            child
                .stdout
                .take()
                .map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        ),
        (
            wire::TAG_STDERR,
            child
                .stderr
                .take()
                .map(|o| Box::new(o) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        ),
    ] {
        let Some(mut out) = out else { continue };
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 16 * 1024];
            while let Ok(n) = out.read(&mut buf).await {
                if n == 0 || tx.send((tag, buf[..n].to_vec())).await.is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);
    while let Some((tag, data)) = rx.recv().await {
        wire::write_frame(&mut send, tag, &data).await?;
    }
    let status = child.wait().await?;
    stdin_task.abort();
    let code = exit_code(status);
    wire::write_frame(&mut send, wire::TAG_EXIT, &code.to_be_bytes()).await?;
    send.finish()?;
    Ok(())
}

pub(crate) fn exit_code(s: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return 128 + sig;
        }
    }
    s.code().unwrap_or(-1)
}

async fn handle_pair(d: &Daemon, conn: Connection) {
    let peer = conn.remote_id();
    if let Err(why) = d.inner.limiter.lock().unwrap().check(peer, Instant::now()) {
        return refuse(d, &conn, StreamKind::Pair, &why);
    }
    let Ok(Ok((mut send, mut recv))) =
        tokio::time::timeout(REQUEST_TIMEOUT, conn.accept_bi()).await
    else {
        return refuse(d, &conn, StreamKind::Pair, "no pair request");
    };
    if read_header(&mut recv).await.is_err() {
        return refuse(d, &conn, StreamKind::Pair, "bad pair stream");
    }
    let mut r = BufReader::new(recv);
    let req = match tokio::time::timeout(REQUEST_TIMEOUT, peers::read_pair_line(&mut r)).await {
        Ok(Ok(req)) => req,
        _ => return refuse(d, &conn, StreamKind::Pair, "bad pair request"),
    };
    if req.peer {
        peers::host_pair(d, peer, req, &mut r, &mut send).await;
    } else {
        let req = PairRequest {
            code: req.code,
            name: req.name,
        };
        let reply = decide_pair(d, peer, req).await;
        let _ = wire::write_json(&mut send, &reply).await;
    }
    let _ = send.finish();
    // Let the device read the reply and close first.
    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
}

/// Checks a pair request's code and asks the host to approve `peer`
/// (any transport): the reply to send back.
pub(crate) async fn decide_pair(d: &Daemon, peer: EndpointId, req: PairRequest) -> PairReply {
    let peer_s = peer.to_string();
    let name = clean_name(&req.name);
    match d.claim_offer(peer, &req.code, false) {
        Err(why) => {
            d.log(
                Event::new("refuse")
                    .device(&peer_s)
                    .name(&name)
                    .kind(StreamKind::Pair)
                    .reason(&why),
            );
            PairReply::refused(why)
        }
        Ok((offer, mode, expires, _, tx)) => {
            let (otx, orx) = oneshot::channel();
            let asked = tx
                .send(Approval {
                    device: peer_s.clone(),
                    name: name.clone(),
                    mode,
                    expires,
                    peer: false,
                    projects: Vec::new(),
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
            match answer {
                Answer::Approve => {
                    let expires_at = expires.map(|e| now() + e);
                    let dev = Device {
                        id: peer_s.clone(),
                        name: name.clone(),
                        mode,
                        added: now(),
                        expires: expires_at,
                    };
                    match d.add_device(dev) {
                        Ok(()) => {
                            d.log(Event::new("pair").device(&peer_s).name(&name).mode(mode));
                            PairReply {
                                ok: true,
                                mode: Some(mode),
                                expires: expires_at,
                                error: None,
                            }
                        }
                        Err(e) => {
                            PairReply::refused(format!("host could not save the device: {e:#}"))
                        }
                    }
                }
                Answer::Deny(why) => {
                    d.log(
                        Event::new("refuse")
                            .device(&peer_s)
                            .name(&name)
                            .kind(StreamKind::Pair)
                            .reason(&why),
                    );
                    PairReply::refused(why)
                }
            }
        }
    }
}

// ---- client side -------------------------------------------------------

/// The text a refused or revoked connection gives: the host's reason.
pub fn describe_error(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

/// Asks the host at `addr` to pair this device (`tunnel join`).
pub async fn join(
    tunnel: &Tunnel,
    addr: EndpointAddr,
    code: &str,
    name: &str,
) -> Result<PairReply> {
    let mut s = tunnel.open(addr, StreamKind::Pair).await?;
    wire::write_json(
        &mut s.send,
        &PairRequest {
            code: code.into(),
            name: name.into(),
        },
    )
    .await?;
    let mut r = BufReader::new(s.recv);
    let reply: Result<PairReply> = wire::read_json(&mut r).await;
    let reply = match reply {
        Ok(r) => r,
        Err(e) => {
            let why = s.conn.close_reason().map(|c| c.to_string());
            return Err(match why {
                Some(w) => anyhow!("the host refused: {w}"),
                None => e.context("reading the host's answer"),
            });
        }
    };
    s.conn.close(VarInt::from_u32(CLOSE_DONE), b"paired");
    Ok(reply)
}

/// Runs `req` on the host over an exec stream on `conn`, with `stdin`.
pub async fn exec_on(
    conn: Connection,
    req: &ExecRequest,
    stdin: &[u8],
) -> Result<wire::ExecOutput> {
    let mut s = Tunnel::open_on(conn, StreamKind::Exec).await?;
    wire::write_json(&mut s.send, req).await?;
    s.send.write_all(stdin).await?;
    s.send.finish()?;
    match wire::read_exec_output(&mut s.recv).await {
        Ok(o) => Ok(o),
        Err(e) => Err(match s.conn.close_reason() {
            Some(w) => anyhow!("connection closed: {w}"),
            None => e,
        }),
    }
}

mod peers;
pub(crate) use peers::host_pair;
pub use peers::{
    pair_iroh, pair_lite, pair_over, Decision, MemInbox, Offered, PeerGrant, PeerIo, PeerJoin,
    PeerPairReply, PeerPairRequest, PeerSaved,
};

#[cfg(test)]
mod tests;
