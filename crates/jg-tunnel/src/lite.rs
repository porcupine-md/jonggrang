//! The lite transport (docs/protocol.md, "Lite transport"): devices that
//! cannot run iroh (ESP32-class boards on the LAN or a VPN) reach the
//! daemon over plain TCP, or WebSocket on the same port, with the
//! `Noise_IK` handshake of [`jonggrang_sdk_core::lite`] on their ed25519
//! device key. One stream per connection, and the kinds a client SDK
//! needs: operator, pair, term and pane (no exec, ssh, candi or fwd).
//!
//! The same allowlist, modes, expiry, revoke (live lite connections are
//! closed with a close record), pairing rate limits and event log as the
//! iroh path. A connection reaches the stream handlers only after the
//! handshake finished and the first data record decrypted, and a replayed
//! first message (its ephemeral key seen before) is dropped without a
//! reply.
//!
//! WebSocket: a connection that starts with `GET ` is an HTTP upgrade on
//! [`WS_PATH`]; the bytes of the binary messages then form the same byte
//! stream as over TCP (the host sends one lite message per WebSocket
//! message). No TLS: Noise encrypts and authenticates every record.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use jonggrang_sdk_core::lite::{
    frame_message, take_message, Initiator, Record, Reply, Responder, Transport, FLAG_MUX,
    MAX_MESSAGE,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

use crate::daemon::{
    clean_name, decide_pair, random_bytes, serve_operator, serve_pane, serve_term, Closer, Conn,
    ConnId, Daemon, CLOSE_DONE, CLOSE_REFUSED,
};
use crate::mode::check_kind;
use crate::store::{now, Device, Event};
use crate::wire::{self, PairReply, PairRequest, PaneRequest};
use crate::{StreamKind, STREAM_HEADER};

/// The port `tunnel up --lite` listens on when no port is given.
pub const DEFAULT_PORT: u16 = 7394;
/// The WebSocket path of the lite transport.
pub const WS_PATH: &str = "/jonggrang-lite/1";
/// The largest transport message the host accepts.
pub const HOST_MAX_RECORD: u16 = MAX_MESSAGE as u16;
/// How long a peer may take for the handshake and its first record.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a handshake's ephemeral key is remembered against replays.
const REPLAY_WINDOW: Duration = Duration::from_secs(600);
/// Most ephemeral keys remembered (the oldest go first).
const REPLAY_MAX: usize = 65536;
/// Largest WebSocket frame payload taken (one lite message and a bit).
const WS_MAX_FRAME: u64 = 1 << 17;
/// Longest WebSocket upgrade request (all header lines).
const WS_MAX_REQUEST: usize = 8192;
/// Most streams open at once on one multiplexed connection.
pub const MUX_MAX_STREAMS: usize = 64;
/// Most device bytes queued for one stream's handler before the host
/// closes that stream.
const MUX_MAX_QUEUED: usize = 8 << 20;

/// The daemon's lite bookkeeping.
#[derive(Default)]
pub(crate) struct LiteState {
    replay: Mutex<Replay>,
    next_id: AtomicU64,
}

#[derive(Default)]
struct Replay {
    seen: HashMap<[u8; 32], Instant>,
    order: VecDeque<([u8; 32], Instant)>,
}

impl Replay {
    /// Remembers `e`; false when it was seen inside the window.
    fn fresh(&mut self, e: [u8; 32], at: Instant) -> bool {
        while let Some((k, t)) = self.order.front().copied() {
            if at.duration_since(t) < REPLAY_WINDOW && self.order.len() < REPLAY_MAX {
                break;
            }
            self.order.pop_front();
            if self.seen.get(&k) == Some(&t) {
                self.seen.remove(&k);
            }
        }
        if self.seen.contains_key(&e) {
            return false;
        }
        self.seen.insert(e, at);
        self.order.push_back((e, at));
        true
    }
}

/// Is `ip` on a LAN or VPN range: RFC 1918, CGNAT 100.64/10 (Tailscale
/// and friends), link-local, or IPv6 unique-local / link-local? Loopback
/// counts too (tests, one machine).
pub fn is_private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => {
            let o = v.octets();
            v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        std::net::IpAddr::V6(v) => {
            let s = v.segments()[0];
            v.is_loopback() || (s & 0xfe00) == 0xfc00 || (s & 0xffc0) == 0xfe80
        }
    }
}

/// This machine's IPv4 addresses on LAN/VPN ranges ([`is_private`],
/// loopback left out): where a bare `tunnel up --lite` listens.
#[cfg(unix)]
pub fn lan_addrs() -> Vec<std::net::IpAddr> {
    let mut out = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills ifap with a list freed below.
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        return out;
    }
    let mut cur = ifap;
    while !cur.is_null() {
        // SAFETY: cur is a node of the list getifaddrs returned.
        let ifa = unsafe { &*cur };
        if !ifa.ifa_addr.is_null() {
            // SAFETY: ifa_addr points to a sockaddr; the family says which.
            let fam = unsafe { (*ifa.ifa_addr).sa_family } as i32;
            if fam == libc::AF_INET {
                // SAFETY: an AF_INET address is a sockaddr_in.
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let ip = std::net::IpAddr::V4(ip);
                if is_private(ip) && !ip.is_loopback() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
        cur = ifa.ifa_next;
    }
    // SAFETY: ifap came from getifaddrs.
    unsafe { libc::freeifaddrs(ifap) };
    out
}

#[cfg(not(unix))]
pub fn lan_addrs() -> Vec<std::net::IpAddr> {
    Vec::new()
}

/// Accepts lite connections on `l` until the daemon stops.
pub(crate) async fn listen(d: Daemon, l: TcpListener) {
    loop {
        tokio::select! {
            r = l.accept() => {
                let Ok((s, from)) = r else { continue };
                let _ = s.set_nodelay(true);
                let d = d.clone();
                tokio::spawn(async move { handle(d, s, from).await });
            }
            _ = d.stopped() => return,
        }
    }
}

fn refuse_event(d: &Daemon, device: &str, kind: Option<StreamKind>, why: &str) {
    let mut e = Event::new("refuse").reason(format!("lite: {why}"));
    if !device.is_empty() {
        e = e.device(device);
    }
    if let Some(k) = kind {
        e = e.kind(k);
    }
    d.log(e);
}

/// What the handshake decided for an accepted stream.
enum Accepted {
    Pair(iroh::EndpointId),
    /// An operator, term or pane stream of a paired device.
    Device(Device, StreamKind),
    /// The peer stream of a paired server ([`crate::peer::PEER_ALPN`]).
    Peer(crate::peer::Peer),
}

async fn handle(d: Daemon, s: TcpStream, from: SocketAddr) {
    let (r, w) = s.into_split();
    let setup = async {
        let (reader, writer) = open_io(r, w).await?;
        handshake(&d, reader, writer, from).await
    };
    let Ok(Ok(Some((reader, writer, transport, first, accepted)))) =
        tokio::time::timeout(HANDSHAKE_TIMEOUT, setup).await
    else {
        return;
    };
    pump(d, reader, writer, transport, first, accepted, from).await;
}

/// Tells raw TCP from a WebSocket upgrade and answers the upgrade.
async fn open_io(r: OwnedReadHalf, mut w: OwnedWriteHalf) -> Result<(MsgReader, MsgWriter)> {
    let mut r = BufReader::new(r);
    let mut head = [0u8; 4];
    r.read_exact(&mut head).await?;
    if &head != b"GET " {
        let reader = MsgReader {
            r,
            ws: false,
            buf: head.to_vec(),
        };
        return Ok((reader, MsgWriter { w, ws: None }));
    }
    let mut request = b"GET ".to_vec();
    while !request.ends_with(b"\r\n\r\n") {
        if request.len() > WS_MAX_REQUEST {
            bail!("upgrade request too long");
        }
        let n = (&mut r)
            .take(WS_MAX_REQUEST as u64)
            .read_until(b'\n', &mut request)
            .await?;
        if n == 0 {
            bail!("upgrade request cut off");
        }
    }
    let text = String::from_utf8_lossy(&request);
    let mut lines = text.split("\r\n");
    let path = lines.next().and_then(|l| l.split(' ').nth(1)).unwrap_or("");
    let mut key = None;
    let mut upgrade = false;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if k == "upgrade" && v.eq_ignore_ascii_case("websocket") {
                upgrade = true;
            } else if k == "sec-websocket-key" {
                key = Some(v.to_string());
            }
        }
    }
    let (true, true, Some(key)) = (path == WS_PATH, upgrade, key) else {
        let body = format!("jonggrang lite: WebSocket upgrade on {WS_PATH} only\n");
        let resp = format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = w.write_all(resp.as_bytes()).await;
        bail!("not a lite WebSocket upgrade");
    };
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        ws_accept(&key)
    );
    w.write_all(resp.as_bytes()).await?;
    let reader = MsgReader {
        r,
        ws: true,
        buf: Vec::new(),
    };
    Ok((reader, MsgWriter { w, ws: Some(None) }))
}

/// `Sec-WebSocket-Accept` for a client's key (RFC 6455).
fn ws_accept(key: &str) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(key.as_bytes());
    h.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    data_encoding::BASE64.encode(&h.digest().bytes())
}

type Handshaked = (MsgReader, MsgWriter, Transport, Vec<u8>, Accepted);

/// The devices.json key of a device id: the iroh `EndpointId` string of the
/// same ed25519 key (lowercase hex in iroh 1.x), so a device paired over
/// iroh is the same device over lite. Bytes that are no valid key fall back
/// to plain lowercase hex (never paired, so never found).
pub(crate) fn device_key(id: &[u8; 32]) -> String {
    match iroh::EndpointId::from_bytes(id) {
        Ok(k) => k.to_string(),
        Err(_) => data_encoding::HEXLOWER.encode(id),
    }
}

/// The handshake up to the first data record. `Ok(None)`: refused or
/// dropped (already logged).
async fn handshake(
    d: &Daemon,
    mut reader: MsgReader,
    mut writer: MsgWriter,
    from: SocketAddr,
) -> Result<Option<Handshaked>> {
    let Some(msg) = reader.next().await? else {
        return Ok(None);
    };
    let mut resp = Responder::new(&d.inner.host_seed, random_bytes());
    let hello = match resp.read_hello(&msg) {
        Ok(h) => h,
        Err(e) => {
            refuse_event(d, "", None, &format!("handshake from {from} failed: {e}"));
            return Ok(None);
        }
    };
    let device = device_key(&hello.device_id);
    let mut eph = [0u8; 32];
    eph.copy_from_slice(&msg[..32]);
    if !d
        .inner
        .lite
        .replay
        .lock()
        .unwrap()
        .fresh(eph, Instant::now())
    {
        refuse_event(
            d,
            &device,
            hello.kind(),
            &format!("replayed handshake from {from}"),
        );
        return Ok(None);
    }
    let verdict: Result<Accepted, String> = match hello.kind() {
        None if hello.alpn == crate::peer::PEER_ALPN => d.check_peer(&device).map(Accepted::Peer),
        None => Err("unknown stream kind".into()),
        Some(StreamKind::Pair) => match iroh::EndpointId::from_bytes(&hello.device_id) {
            Err(_) => Err("bad device key".into()),
            Ok(peer) => d
                .inner
                .limiter
                .lock()
                .unwrap()
                .check(peer, Instant::now())
                .map(|()| Accepted::Pair(peer)),
        },
        Some(kind @ (StreamKind::Operator | StreamKind::Term | StreamKind::Pane)) => {
            device_verdict(d, &device, kind).map(|dev| Accepted::Device(dev, kind))
        }
        Some(k) => Err(format!(
            "the {k} stream is not served on the lite transport"
        )),
    };
    let accepted = match verdict {
        Ok(a) => a,
        Err(why) => {
            refuse_event(d, &device, hello.kind(), &why);
            // A removed peer is told it was revoked, so it stops redialing.
            let code = if hello.kind().is_none() && hello.alpn == crate::peer::PEER_ALPN {
                d.peer_store().refusal_code(&device)
            } else {
                CLOSE_REFUSED
            };
            if let Ok((out, _)) = resp.reply(&Reply::refuse(code, why)) {
                let mut framed = Vec::new();
                if frame_message(&out, &mut framed).is_ok() {
                    let _ = writer.send(&framed).await;
                }
            }
            writer.close().await;
            return Ok(None);
        }
    };
    // Device streams may multiplex (when the device offers it too).
    let flags = match accepted {
        Accepted::Device(..) => FLAG_MUX,
        _ => 0,
    };
    let (out, transport) = resp
        .reply(&Reply::accept(HOST_MAX_RECORD).with_flags(flags))
        .map_err(|e| anyhow!("{e}"))?;
    let mut transport = transport.ok_or_else(|| anyhow!("no transport"))?;
    let mut framed = Vec::new();
    frame_message(&out, &mut framed).map_err(|e| anyhow!("{e}"))?;
    writer.send(&framed).await?;
    // Act only once the device proved it finished the handshake.
    let Some(mut msg) = reader.next().await? else {
        return Ok(None);
    };
    let first = match transport.open(&mut msg) {
        Ok(Record::Data(b)) => b.to_vec(),
        _ => return Ok(None),
    };
    Ok(Some((reader, writer, transport, first, accepted)))
}

/// May this device open a `kind` stream now: paired, not expired, not a
/// peer's key, and its mode allows the kind.
fn device_verdict(d: &Daemon, device: &str, kind: StreamKind) -> Result<Device, String> {
    let peer_key = d.check_not_peer(device, kind);
    let dev = d.device(device).filter(|_| peer_key.is_ok());
    let known = d.inner.devices_has(device);
    match dev {
        None if known => Err("this device's pairing expired; pair it again".into()),
        _ if peer_key.is_err() => Err(peer_key.unwrap_err()),
        dev => check_kind(dev.as_ref().map(|x| x.mode), kind, false)
            .and_then(|()| dev.ok_or_else(|| "not paired".to_string())),
    }
}

/// Moves records between the connection and the stream handler until
/// either side ends, the host closes it (revoke, mode change, shutdown)
/// or a record fails to decrypt.
async fn pump(
    d: Daemon,
    mut reader: MsgReader,
    mut writer: MsgWriter,
    mut transport: Transport,
    first: Vec<u8>,
    accepted: Accepted,
    from: SocketAddr,
) {
    let accepted = match accepted {
        Accepted::Device(dev, kind) if transport.mux() => {
            let io = (reader, writer, transport);
            return mux_pump(d, io, dev, kind, first, from).await;
        }
        a => a,
    };
    let (close_tx, mut close_rx) = watch::channel::<Option<(u32, String)>>(None);
    let (handler_side, pump_side) = tokio::io::duplex(64 * 1024);
    let (mut pr, mut pw) = tokio::io::split(pump_side);
    let mut registered = None;
    match accepted {
        Accepted::Pair(peer) => {
            let d = d.clone();
            tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(handler_side);
                let mut r = BufReader::new(r);
                match read_request(&mut r).await {
                    Ok(req) if req.peer => {
                        crate::daemon::host_pair(&d, peer, req, &mut r, &mut w).await;
                    }
                    Ok(req) => {
                        let req = PairRequest {
                            code: req.code,
                            name: req.name,
                        };
                        let reply = decide_pair(&d, peer, req).await;
                        let _ = wire::write_json(&mut w, &reply).await;
                    }
                    Err(_) => {
                        let _ =
                            wire::write_json(&mut w, &PairReply::refused("bad pair request")).await;
                    }
                }
                let _ = w.shutdown().await;
            });
        }
        Accepted::Peer(peer) => {
            d.log(
                Event::new("connect")
                    .device(&peer.id)
                    .name(&peer.name)
                    .kind("peer")
                    .reason(format!("lite from {from}")),
            );
            let d = d.clone();
            tokio::spawn(async move {
                let (mut r, mut w) = tokio::io::split(handler_side);
                if read_header(&mut r).await.is_ok() {
                    let id = peer.id.clone();
                    let _ = d.serve_link(peer, r, w, &id, "lite").await;
                } else {
                    let _ = w.shutdown().await;
                }
            });
        }
        Accepted::Device(dev, kind) => {
            let id = ConnId::Lite(d.inner.lite.next_id.fetch_add(1, Ordering::SeqCst));
            d.inner.conns.lock().unwrap().insert(
                id,
                Conn {
                    device: dev.id.clone(),
                    name: dev.name.clone(),
                    kind,
                    mode: dev.mode,
                    since: now(),
                    transport: "lite",
                    closer: Closer::Lite(close_tx.clone()),
                },
            );
            d.log(
                Event::new("connect")
                    .device(&dev.id)
                    .name(&dev.name)
                    .kind(kind)
                    .mode(dev.mode)
                    .reason(format!("lite from {from}")),
            );
            registered = Some((id, dev.clone(), kind));
            // A revoke between the lookup and the insert: enforce once more.
            d.enforce();
            let d = d.clone();
            tokio::spawn(async move {
                let (r, mut w) = tokio::io::split(handler_side);
                let mut r = BufReader::new(r);
                if read_header(&mut r).await.is_ok() {
                    let _ = serve_device(&d, &dev, kind, r, &mut w).await;
                }
                let _ = w.shutdown().await;
            });
        }
    }
    let (net_tx, mut net_rx) = mpsc::channel::<io::Result<Option<Vec<u8>>>>(8);
    let read_task = tokio::spawn(async move {
        loop {
            let m = reader.next().await;
            let end = !matches!(m, Ok(Some(_)));
            if net_tx.send(m).await.is_err() || end {
                return;
            }
        }
    });
    let mut buf = vec![0u8; transport.max_data().min(16 * 1024)];
    let mut out = Vec::new();
    let mut end: Option<(u32, String)> = None;
    if pw.write_all(&first).await.is_err() {
        end = Some((CLOSE_DONE, "done".into()));
    }
    let mut net_reason = String::new();
    while end.is_none() {
        tokio::select! {
            m = net_rx.recv() => match m {
                Some(Ok(Some(mut msg))) => match transport.open(&mut msg) {
                    Ok(Record::Data(b)) => {
                        if pw.write_all(b).await.is_err() {
                            end = Some((CLOSE_DONE, "done".into()));
                        }
                    }
                    Ok(Record::Close { code, reason }) => {
                        net_reason = format!("closed by the device ({code}): {reason}");
                        break;
                    }
                    // Stream records are refused by `open` without FLAG_MUX.
                    Ok(_) => end = Some((CLOSE_REFUSED, "bad record: not multiplexed".into())),
                    Err(e) => end = Some((CLOSE_REFUSED, format!("bad record: {e}"))),
                },
                _ => {
                    net_reason = "the device went away".into();
                    break;
                }
            },
            n = pr.read(&mut buf) => match n {
                Ok(0) | Err(_) => end = Some((CLOSE_DONE, "done".into())),
                Ok(n) => {
                    out.clear();
                    let sent = transport.seal_data(&buf[..n], &mut out).is_ok()
                        && writer.send(&out).await.is_ok();
                    if !sent {
                        net_reason = "the device went away".into();
                        break;
                    }
                }
            },
            r = close_rx.changed() => {
                let v = close_rx.borrow().clone();
                match (r, v) {
                    (_, Some(c)) => end = Some(c),
                    (Err(_), None) => end = Some((CLOSE_DONE, "done".into())),
                    _ => {}
                }
            }
        }
    }
    if let Some((code, reason)) = &end {
        out.clear();
        if transport.seal_close(*code, reason, &mut out).is_ok() {
            let _ = writer.send(&out).await;
        }
        net_reason = reason.clone();
    }
    writer.close().await;
    read_task.abort();
    if let Some((id, dev, kind)) = registered {
        if d.inner.conns.lock().unwrap().remove(&id).is_some() {
            d.log(
                Event::new("disconnect")
                    .device(&dev.id)
                    .name(&dev.name)
                    .kind(kind)
                    .reason(format!("lite: {net_reason}")),
            );
        }
    }
}

// ---- multiplexed connections (FLAG_MUX) ---------------------------------

/// What a stream's tasks hand the mux pump.
enum MuxOut {
    Data(u32, Vec<u8>),
    /// The handler ended the stream.
    Done(u32),
}

/// One open stream of a multiplexed connection.
struct MuxStream {
    conn: ConnId,
    kind: StreamKind,
    dev: Device,
    /// Device bytes for the handler (unbounded: the pump never waits on a
    /// handler; [`MUX_MAX_QUEUED`] caps it).
    input: mpsc::UnboundedSender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    tasks: [tokio::task::AbortHandle; 3],
}

impl MuxStream {
    /// Ends the stream's tasks (the handler sees its input end and its
    /// output break) and unregisters it.
    fn stop(self, d: &Daemon, why: &str) {
        for t in &self.tasks {
            t.abort();
        }
        if d.inner.conns.lock().unwrap().remove(&self.conn).is_some() {
            d.log(
                Event::new("disconnect")
                    .device(&self.dev.id)
                    .name(&self.dev.name)
                    .kind(self.kind)
                    .reason(format!("lite: {why}")),
            );
        }
    }
}

/// Registers and starts a stream: its handler, a task feeding it device
/// bytes and one sending its output back to the pump.
#[allow(clippy::too_many_arguments)]
fn mux_start(
    d: &Daemon,
    id: u32,
    dev: Device,
    kind: StreamKind,
    from: SocketAddr,
    close_tx: &watch::Sender<Option<(u32, String)>>,
    out: &mpsc::Sender<MuxOut>,
    chunk: usize,
) -> MuxStream {
    let conn = ConnId::Lite(d.inner.lite.next_id.fetch_add(1, Ordering::SeqCst));
    d.inner.conns.lock().unwrap().insert(
        conn,
        Conn {
            device: dev.id.clone(),
            name: dev.name.clone(),
            kind,
            mode: dev.mode,
            since: now(),
            transport: "lite",
            // Every stream of a connection is the same device and mode:
            // a revoke or mode change closes the whole connection.
            closer: Closer::Lite(close_tx.clone()),
        },
    );
    d.log(
        Event::new("connect")
            .device(&dev.id)
            .name(&dev.name)
            .kind(kind)
            .mode(dev.mode)
            .reason(format!("lite from {from} (stream {id})")),
    );
    let (handler_side, pump_side) = tokio::io::duplex(64 * 1024);
    let (mut pr, mut pw) = tokio::io::split(pump_side);
    let handler = {
        let (d, dev) = (d.clone(), dev.clone());
        tokio::spawn(async move {
            let (r, mut w) = tokio::io::split(handler_side);
            let mut r = BufReader::new(r);
            if read_header(&mut r).await.is_ok() {
                let _ = serve_device(&d, &dev, kind, r, &mut w).await;
            }
            let _ = w.shutdown().await;
        })
    };
    let (input, mut input_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let queued = Arc::new(AtomicUsize::new(0));
    let feeder = {
        let queued = queued.clone();
        tokio::spawn(async move {
            while let Some(b) = input_rx.recv().await {
                queued.fetch_sub(b.len(), Ordering::SeqCst);
                if pw.write_all(&b).await.is_err() {
                    break;
                }
            }
            let _ = pw.shutdown().await;
        })
    };
    let reader = {
        let out = out.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; chunk];
            loop {
                match pr.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if out.send(MuxOut::Data(id, buf[..n].to_vec())).await.is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = out.send(MuxOut::Done(id)).await;
        })
    };
    // A revoke between the lookup and the insert: enforce once more.
    d.enforce();
    MuxStream {
        conn,
        kind,
        dev,
        input,
        queued,
        tasks: [
            handler.abort_handle(),
            feeder.abort_handle(),
            reader.abort_handle(),
        ],
    }
}

/// The pump of a multiplexed connection: stream 0 is the Hello's (plain
/// data records), the device opens more with open records, and either
/// side closes one stream with a stream close record while the others and
/// the connection stay up. The connection ends when the device closes it
/// or goes away, a record fails, the host closes it (revoke, mode change,
/// shutdown) or the daemon stops.
async fn mux_pump(
    d: Daemon,
    (mut reader, mut writer, mut transport): (MsgReader, MsgWriter, Transport),
    dev: Device,
    kind: StreamKind,
    first: Vec<u8>,
    from: SocketAddr,
) {
    let (close_tx, mut close_rx) = watch::channel::<Option<(u32, String)>>(None);
    let (out_tx, mut out_rx) = mpsc::channel::<MuxOut>(64);
    let chunk = (transport.max_data() - 4).min(16 * 1024);
    let mut streams: HashMap<u32, MuxStream> = HashMap::new();
    let device = dev.id.clone();
    let s0 = mux_start(&d, 0, dev, kind, from, &close_tx, &out_tx, chunk);
    streams.insert(0, s0);
    let mut last_id = 0u32;
    let (net_tx, mut net_rx) = mpsc::channel::<io::Result<Option<Vec<u8>>>>(8);
    let read_task = tokio::spawn(async move {
        loop {
            let m = reader.next().await;
            let end = !matches!(m, Ok(Some(_)));
            if net_tx.send(m).await.is_err() || end {
                return;
            }
        }
    });
    // Device bytes for stream `id`; false when the stream overflowed.
    let feed = |streams: &HashMap<u32, MuxStream>, id: u32, b: &[u8]| -> bool {
        let Some(s) = streams.get(&id) else {
            return true; // closed already: dropped
        };
        if s.queued.fetch_add(b.len(), Ordering::SeqCst) + b.len() > MUX_MAX_QUEUED {
            return false;
        }
        let _ = s.input.send(b.to_vec());
        true
    };
    let mut out = Vec::new();
    let mut end: Option<(u32, String)> = None;
    let mut net_reason = String::new();
    // Streams to close from the host side: (id, code, reason).
    let mut host_close: Vec<(u32, u32, String)> = Vec::new();
    if !feed(&streams, 0, &first) {
        host_close.push((0, CLOSE_REFUSED, "stream input overflow".into()));
    }
    while end.is_none() {
        for (id, code, reason) in host_close.drain(..) {
            if let Some(s) = streams.remove(&id) {
                s.stop(&d, &reason);
            }
            out.clear();
            if transport
                .seal_stream_close(id, code, &reason, &mut out)
                .is_err()
                || writer.send(&out).await.is_err()
            {
                net_reason = "the device went away".into();
                end = Some((CLOSE_DONE, net_reason.clone()));
            }
        }
        if end.is_some() {
            break;
        }
        tokio::select! {
            m = net_rx.recv() => match m {
                Some(Ok(Some(mut msg))) => match transport.open(&mut msg) {
                    Ok(Record::Data(b)) => {
                        if !feed(&streams, 0, b) {
                            host_close.push((0, CLOSE_REFUSED, "stream input overflow".into()));
                        }
                    }
                    Ok(Record::StreamData { stream, data }) => {
                        if !feed(&streams, stream, data) {
                            host_close.push((stream, CLOSE_REFUSED, "stream input overflow".into()));
                        }
                    }
                    Ok(Record::Open { stream, alpn }) => {
                        if stream <= last_id {
                            end = Some((CLOSE_REFUSED, format!("stream id {stream} reused")));
                            continue;
                        }
                        last_id = stream;
                        let verdict = match StreamKind::from_alpn(alpn) {
                            Some(k @ (StreamKind::Operator | StreamKind::Term | StreamKind::Pane)) => {
                                if streams.len() >= MUX_MAX_STREAMS {
                                    Err((Some(k), format!("more than {MUX_MAX_STREAMS} streams")))
                                } else {
                                    device_verdict(&d, &device, k)
                                        .map(|dev| (dev, k))
                                        .map_err(|e| (Some(k), e))
                                }
                            }
                            Some(k) => Err((
                                Some(k),
                                format!("the {k} stream is not served on the lite transport"),
                            )),
                            None => Err((None, "unknown stream kind".into())),
                        };
                        match verdict {
                            Ok((dev, k)) => {
                                // Accepted: the open record echoed, before any of its data.
                                out.clear();
                                if transport.seal_open(stream, alpn, &mut out).is_err()
                                    || writer.send(&out).await.is_err()
                                {
                                    net_reason = "the device went away".into();
                                    break;
                                }
                                let s = mux_start(&d, stream, dev, k, from, &close_tx, &out_tx, chunk);
                                streams.insert(stream, s);
                            }
                            Err((k, why)) => {
                                refuse_event(&d, &device, k, &why);
                                host_close.push((stream, CLOSE_REFUSED, why));
                            }
                        }
                    }
                    Ok(Record::StreamClose { stream, code, reason }) => {
                        if let Some(s) = streams.remove(&stream) {
                            s.stop(&d, &format!("stream closed by the device ({code}): {reason}"));
                        }
                    }
                    Ok(Record::Close { code, reason }) => {
                        net_reason = format!("closed by the device ({code}): {reason}");
                        break;
                    }
                    Err(e) => end = Some((CLOSE_REFUSED, format!("bad record: {e}"))),
                },
                _ => {
                    net_reason = "the device went away".into();
                    break;
                }
            },
            o = out_rx.recv() => match o {
                Some(MuxOut::Data(id, b)) if streams.contains_key(&id) => {
                    out.clear();
                    let sealed = if id == 0 {
                        transport.seal_data(&b, &mut out)
                    } else {
                        transport.seal_stream_data(id, &b, &mut out)
                    };
                    if sealed.is_err() || writer.send(&out).await.is_err() {
                        net_reason = "the device went away".into();
                        break;
                    }
                }
                Some(MuxOut::Done(id)) if streams.contains_key(&id) => {
                    host_close.push((id, CLOSE_DONE, "done".into()));
                }
                _ => {}
            },
            r = close_rx.changed() => {
                let v = close_rx.borrow().clone();
                match (r, v) {
                    (_, Some(c)) => end = Some(c),
                    (Err(_), None) => end = Some((CLOSE_DONE, "done".into())),
                    _ => {}
                }
            }
            _ = d.stopped() => end = Some((crate::daemon::CLOSE_SHUTDOWN, "host daemon stopped".into())),
        }
    }
    if let Some((code, reason)) = &end {
        out.clear();
        if transport.seal_close(*code, reason, &mut out).is_ok() {
            let _ = writer.send(&out).await;
        }
        net_reason = reason.clone();
    }
    writer.close().await;
    read_task.abort();
    for (_, s) in streams.drain() {
        s.stop(&d, &net_reason);
    }
}

/// Runs the handler of a device stream (after its header): the same
/// handlers as the iroh path, over the pump's byte stream.
async fn serve_device<R, W>(
    d: &Daemon,
    dev: &Device,
    kind: StreamKind,
    mut r: R,
    w: &mut W,
) -> Result<()>
where
    R: tokio::io::AsyncBufRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    match kind {
        StreamKind::Operator => serve_operator(d, dev, r, w).await,
        StreamKind::Term => serve_term(d, dev, r, w).await,
        StreamKind::Pane => {
            let req: PaneRequest =
                tokio::time::timeout(HANDSHAKE_TIMEOUT, wire::read_json(&mut r)).await??;
            serve_pane(d, dev, req, &mut r, w).await
        }
        _ => Ok(()),
    }
}

async fn read_header<R: AsyncRead + Unpin>(r: &mut R) -> Result<()> {
    let mut h = [0u8; 4];
    tokio::time::timeout(HANDSHAKE_TIMEOUT, r.read_exact(&mut h))
        .await
        .map_err(|_| anyhow!("no stream header"))??;
    if &h != STREAM_HEADER {
        bail!("bad stream header");
    }
    Ok(())
}

async fn read_request<R: tokio::io::AsyncBufRead + Unpin>(
    r: &mut R,
) -> Result<crate::daemon::PeerPairRequest> {
    read_header(r).await?;
    let mut req: crate::daemon::PeerPairRequest =
        tokio::time::timeout(HANDSHAKE_TIMEOUT, wire::read_json(r)).await??;
    if !req.peer {
        req.name = clean_name(&req.name);
    }
    Ok(req)
}

// ---- framing over TCP or WebSocket ------------------------------------

/// Reads whole lite messages (without their length prefix).
pub struct MsgReader {
    r: BufReader<OwnedReadHalf>,
    ws: bool,
    buf: Vec<u8>,
}

impl MsgReader {
    /// The next message; `None` at a clean end.
    pub async fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some((a, b)) = take_message(&self.buf) {
                let m = self.buf[a..b].to_vec();
                self.buf.drain(..b);
                return Ok(Some(m));
            }
            if !self.fill().await? {
                return if self.buf.is_empty() {
                    Ok(None)
                } else {
                    Err(io::ErrorKind::UnexpectedEof.into())
                };
            }
        }
    }

    /// More bytes into `buf`; false at the end of the stream.
    async fn fill(&mut self) -> io::Result<bool> {
        if !self.ws {
            let mut tmp = [0u8; 16 * 1024];
            let n = self.r.read(&mut tmp).await?;
            self.buf.extend_from_slice(&tmp[..n]);
            return Ok(n > 0);
        }
        loop {
            let Some((op, payload)) = ws_read_frame(&mut self.r).await? else {
                return Ok(false);
            };
            match op {
                0 | 2 => {
                    if !payload.is_empty() {
                        self.buf.extend_from_slice(&payload);
                        return Ok(true);
                    }
                }
                8 => return Ok(false),
                9 | 10 => {}
                _ => return Err(io::Error::other("text WebSocket messages are not lite")),
            }
        }
    }
}

/// Writes length-prefixed lite messages (as a WebSocket binary message
/// each, on a WebSocket connection).
pub struct MsgWriter {
    w: OwnedWriteHalf,
    /// `None`: raw TCP; `Some(mask)`: WebSocket, client frames masked.
    ws: Option<Option<[u8; 4]>>,
}

impl MsgWriter {
    pub async fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self.ws {
            None => self.w.write_all(bytes).await,
            Some(mask) => self.w.write_all(&ws_frame(2, bytes, mask)).await,
        }?;
        self.w.flush().await
    }

    /// Ends the connection (a WebSocket close frame first).
    pub async fn close(&mut self) {
        if let Some(mask) = self.ws {
            let _ = self.w.write_all(&ws_frame(8, &[], mask)).await;
        }
        let _ = self.w.shutdown().await;
    }
}

fn ws_frame(op: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let mut f = Vec::with_capacity(payload.len() + 14);
    f.push(0x80 | op);
    let m = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => f.push(m | n as u8),
        n if n <= 0xffff => {
            f.push(m | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(m | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        None => f.extend_from_slice(payload),
        Some(k) => {
            f.extend_from_slice(&k);
            f.extend(payload.iter().enumerate().map(|(i, b)| b ^ k[i % 4]));
        }
    }
    f
}

/// One WebSocket frame: `(opcode, unmasked payload)`; `None` at the end.
async fn ws_read_frame<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut h = [0u8; 2];
    match r.read_exact(&mut h[..1]).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    r.read_exact(&mut h[1..]).await?;
    let op = h[0] & 0x0f;
    let masked = h[1] & 0x80 != 0;
    let len = match h[1] & 0x7f {
        126 => r.read_u16().await? as u64,
        127 => r.read_u64().await?,
        n => n as u64,
    };
    if len > WS_MAX_FRAME {
        return Err(io::Error::other("WebSocket frame too large"));
    }
    let mut key = [0u8; 4];
    if masked {
        r.read_exact(&mut key).await?;
    }
    let mut p = vec![0u8; len as usize];
    r.read_exact(&mut p).await?;
    if masked {
        for (i, b) in p.iter_mut().enumerate() {
            *b ^= key[i % 4];
        }
    }
    Ok(Some((op, p)))
}

// ---- a stream to a lite host (peers) ------------------------------------

/// Dials the lite host `host_id` at `addr` (raw TCP) with the ed25519 seed
/// `seed`, asking for the stream `alpn` (a [`StreamKind`]'s, or
/// [`crate::peer::PEER_ALPN`]), and returns the stream's bytes: write the
/// stream header first. A pump task seals and opens the records; dropping
/// the stream (or shutting its write side) sends a close record. A refusal
/// is an error with the host's close code and reason.
pub async fn dial_stream(
    addr: SocketAddr,
    seed: &[u8; 32],
    host_id: &[u8; 32],
    alpn: &[u8],
) -> Result<tokio::io::DuplexStream> {
    dial_stream_on(addr, false, seed, host_id, alpn).await
}

/// [`dial_stream`] over raw TCP or (`websocket`) WebSocket on [`WS_PATH`].
pub async fn dial_stream_on(
    addr: SocketAddr,
    websocket: bool,
    seed: &[u8; 32],
    host_id: &[u8; 32],
    alpn: &[u8],
) -> Result<tokio::io::DuplexStream> {
    let (mut reader, mut writer) = connect_raw(addr, websocket).await?;
    let mut init = Initiator::new(seed, host_id, random_bytes()).map_err(|e| anyhow!("{e}"))?;
    let msg = init
        .hello_alpn(alpn, HOST_MAX_RECORD)
        .map_err(|e| anyhow!("{e}"))?;
    let mut framed = Vec::new();
    frame_message(&msg, &mut framed).map_err(|e| anyhow!("{e}"))?;
    writer.send(&framed).await?;
    let reply = tokio::time::timeout(HANDSHAKE_TIMEOUT, reader.next())
        .await
        .map_err(|_| anyhow!("no handshake answer from the host"))??
        .ok_or_else(|| anyhow!("the host closed the connection during the handshake"))?;
    // Keep the LiteError: a peer dialer reads a CLOSE_REVOKED refusal.
    let transport = init.finish(&reply).map_err(anyhow::Error::new)?;
    let (mine, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(client_pump(reader, writer, transport, theirs));
    Ok(mine)
}

/// Moves bytes between a [`dial_stream`] and the connection.
async fn client_pump(
    mut reader: MsgReader,
    mut writer: MsgWriter,
    mut transport: Transport,
    side: tokio::io::DuplexStream,
) {
    let (mut pr, mut pw) = tokio::io::split(side);
    let (net_tx, mut net_rx) = mpsc::channel::<io::Result<Option<Vec<u8>>>>(8);
    let read_task = tokio::spawn(async move {
        loop {
            let m = reader.next().await;
            let end = !matches!(m, Ok(Some(_)));
            if net_tx.send(m).await.is_err() || end {
                return;
            }
        }
    });
    let mut buf = vec![0u8; transport.max_data().min(16 * 1024)];
    let mut out = Vec::new();
    let mut close = None;
    loop {
        tokio::select! {
            m = net_rx.recv() => match m {
                Some(Ok(Some(mut msg))) => match transport.open(&mut msg) {
                    Ok(Record::Data(b)) => {
                        if pw.write_all(b).await.is_err() {
                            close = Some(CLOSE_DONE);
                            break;
                        }
                    }
                    _ => break,
                },
                _ => break,
            },
            n = pr.read(&mut buf) => match n {
                Ok(0) | Err(_) => {
                    close = Some(CLOSE_DONE);
                    break;
                }
                Ok(n) => {
                    out.clear();
                    let sent = transport.seal_data(&buf[..n], &mut out).is_ok()
                        && writer.send(&out).await.is_ok();
                    if !sent {
                        break;
                    }
                }
            },
        }
    }
    if let Some(code) = close {
        out.clear();
        if transport.seal_close(code, "done", &mut out).is_ok() {
            let _ = writer.send(&out).await;
        }
    }
    let _ = pw.shutdown().await;
    writer.close().await;
    read_task.abort();
}

// ---- a minimal client (tests and tools) --------------------------------

/// What a [`LiteClient`] received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    Data(Vec<u8>),
    Close(u32, String),
    /// Bytes of multiplexed stream `id` (stream 0's arrive as `Data`).
    StreamData(u32, Vec<u8>),
    /// The host closed multiplexed stream `id`: code and reason.
    StreamClose(u32, u32, String),
    /// The host accepted the open of multiplexed stream `id`.
    Opened(u32),
    /// The connection ended without a close record.
    End,
}

/// A minimal async lite client: one stream to a host, the handshake done.
pub struct LiteClient {
    reader: MsgReader,
    writer: MsgWriter,
    transport: Transport,
    /// The framed first handshake message this client sent.
    pub hello: Vec<u8>,
}

/// The first handshake message of a client, framed (for replay tests and
/// [`LiteClient::dial`]).
pub fn hello_message(
    device_seed: &[u8; 32],
    host_id: &[u8; 32],
    kind: StreamKind,
) -> Result<(Initiator, Vec<u8>)> {
    hello_message_flags(device_seed, host_id, kind, 0)
}

/// [`hello_message`] offering feature `flags` ([`FLAG_MUX`]).
pub fn hello_message_flags(
    device_seed: &[u8; 32],
    host_id: &[u8; 32],
    kind: StreamKind,
    flags: u8,
) -> Result<(Initiator, Vec<u8>)> {
    let mut init =
        Initiator::new(device_seed, host_id, random_bytes()).map_err(|e| anyhow!("{e}"))?;
    let msg = init
        .hello_flags(kind.alpn(), HOST_MAX_RECORD, flags)
        .map_err(|e| anyhow!("{e}"))?;
    let mut framed = Vec::new();
    frame_message(&msg, &mut framed).map_err(|e| anyhow!("{e}"))?;
    Ok((init, framed))
}

/// Connects to `addr` (raw TCP, or WebSocket on [`WS_PATH`]) and opens one
/// connection's stream without the handshake: for tests that send their
/// own bytes.
pub async fn connect_raw(addr: SocketAddr, websocket: bool) -> Result<(MsgReader, MsgWriter)> {
    let s = TcpStream::connect(addr).await?;
    let _ = s.set_nodelay(true);
    let (r, mut w) = s.into_split();
    let mut r = BufReader::new(r);
    if websocket {
        let req = format!(
            "GET {WS_PATH} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        w.write_all(req.as_bytes()).await?;
        let mut resp = Vec::new();
        while !resp.ends_with(b"\r\n\r\n") {
            if (&mut r).take(4096).read_until(b'\n', &mut resp).await? == 0 {
                bail!("WebSocket upgrade cut off");
            }
        }
        let text = String::from_utf8_lossy(&resp);
        if !text.starts_with("HTTP/1.1 101")
            || !text.contains(&ws_accept("dGhlIHNhbXBsZSBub25jZQ=="))
        {
            bail!(
                "WebSocket upgrade refused: {}",
                text.lines().next().unwrap_or("")
            );
        }
    }
    let reader = MsgReader {
        r,
        ws: websocket,
        buf: Vec::new(),
    };
    let ws = websocket.then_some(Some(random_bytes()[..4].try_into().expect("4 bytes")));
    Ok((reader, MsgWriter { w, ws }))
}

impl LiteClient {
    /// Dials the host (its id: the ed25519 public key), opens `kind` and
    /// writes the stream header. A refusal is an error with the host's
    /// close code and reason.
    pub async fn dial(
        addr: SocketAddr,
        websocket: bool,
        device_seed: &[u8; 32],
        host_id: &[u8; 32],
        kind: StreamKind,
    ) -> Result<LiteClient> {
        Self::dial_flags(addr, websocket, device_seed, host_id, kind, 0).await
    }

    /// [`LiteClient::dial`] offering multiplexing ([`FLAG_MUX`]):
    /// [`LiteClient::mux`] says whether the host granted it.
    pub async fn dial_mux(
        addr: SocketAddr,
        websocket: bool,
        device_seed: &[u8; 32],
        host_id: &[u8; 32],
        kind: StreamKind,
    ) -> Result<LiteClient> {
        Self::dial_flags(addr, websocket, device_seed, host_id, kind, FLAG_MUX).await
    }

    async fn dial_flags(
        addr: SocketAddr,
        websocket: bool,
        device_seed: &[u8; 32],
        host_id: &[u8; 32],
        kind: StreamKind,
        flags: u8,
    ) -> Result<LiteClient> {
        let (mut reader, mut writer) = connect_raw(addr, websocket).await?;
        let (init, hello) = hello_message_flags(device_seed, host_id, kind, flags)?;
        writer.send(&hello).await?;
        let msg = reader
            .next()
            .await?
            .ok_or_else(|| anyhow!("the host closed the connection during the handshake"))?;
        let transport = init.finish(&msg).map_err(|e| anyhow!("{e}"))?;
        let mut c = LiteClient {
            reader,
            writer,
            transport,
            hello,
        };
        c.send(STREAM_HEADER).await?;
        Ok(c)
    }

    /// Sends stream bytes.
    pub async fn send(&mut self, data: &[u8]) -> Result<()> {
        let mut out = Vec::new();
        self.transport
            .seal_data(data, &mut out)
            .map_err(|e| anyhow!("{e}"))?;
        self.writer.send(&out).await?;
        Ok(())
    }

    /// The next record.
    pub async fn recv(&mut self) -> Result<Received> {
        let Some(mut msg) = self.reader.next().await? else {
            return Ok(Received::End);
        };
        Ok(
            match self.transport.open(&mut msg).map_err(|e| anyhow!("{e}"))? {
                Record::Data(b) => Received::Data(b.to_vec()),
                Record::Close { code, reason } => Received::Close(code, reason.to_string()),
                Record::StreamData { stream: 0, data } => Received::Data(data.to_vec()),
                Record::StreamData { stream, data } => Received::StreamData(stream, data.to_vec()),
                Record::StreamClose {
                    stream,
                    code,
                    reason,
                } => Received::StreamClose(stream, code, reason.to_string()),
                Record::Open { stream, .. } => Received::Opened(stream),
            },
        )
    }

    /// Whether the host granted multiplexing ([`LiteClient::dial_mux`]).
    pub fn mux(&self) -> bool {
        self.transport.mux()
    }

    /// Opens stream `id` (above every earlier one; stream 0 is the one
    /// dialled) of `kind` on a multiplexed connection, and writes its
    /// stream header. The host answers [`Received::Opened`], or
    /// [`Received::StreamClose`] for a refusal.
    pub async fn open(&mut self, id: u32, kind: StreamKind) -> Result<()> {
        let mut out = Vec::new();
        self.transport
            .seal_open(id, kind.alpn(), &mut out)
            .map_err(|e| anyhow!("{e}"))?;
        self.writer.send(&out).await?;
        self.send_to(id, STREAM_HEADER).await
    }

    /// Sends bytes of stream `id` (multiplexed; 0 is the dialled stream).
    pub async fn send_to(&mut self, id: u32, data: &[u8]) -> Result<()> {
        if id == 0 {
            return self.send(data).await;
        }
        let mut out = Vec::new();
        self.transport
            .seal_stream_data(id, data, &mut out)
            .map_err(|e| anyhow!("{e}"))?;
        self.writer.send(&out).await?;
        Ok(())
    }

    /// Closes stream `id` alone (multiplexed).
    pub async fn close_stream(&mut self, id: u32) -> Result<()> {
        let mut out = Vec::new();
        self.transport
            .seal_stream_close(id, CLOSE_DONE, "done", &mut out)
            .map_err(|e| anyhow!("{e}"))?;
        self.writer.send(&out).await?;
        Ok(())
    }

    /// Reads data records until one line (`\n`) is complete; an error when
    /// the host closes first (with its code and reason).
    pub async fn read_line(&mut self, pending: &mut Vec<u8>) -> Result<String> {
        loop {
            if let Some(i) = pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = pending.drain(..=i).collect();
                return Ok(String::from_utf8_lossy(&line).trim_end().to_string());
            }
            match self.recv().await? {
                Received::Data(b) => pending.extend_from_slice(&b),
                Received::Close(code, reason) => bail!("closed ({code}): {reason}"),
                Received::End => bail!("the connection ended"),
                // Other streams of a multiplexed connection: not this line.
                Received::StreamData(..) | Received::StreamClose(..) | Received::Opened(_) => {}
            }
        }
    }

    /// Sends a close record and ends the connection.
    pub async fn close(mut self) {
        let mut out = Vec::new();
        if self
            .transport
            .seal_close(CLOSE_DONE, "done", &mut out)
            .is_ok()
        {
            let _ = self.writer.send(&out).await;
        }
        self.writer.close().await;
    }
}

#[cfg(test)]
mod tests;
