//! TCP port forwarding over the tunnel (`jonggrang tunnel forward`): `-L`
//! (a port on the laptop leads to a target the host reaches) and `-R` (a
//! port on the host leads to a target the laptop reaches), on the fwd ALPN
//! next to local MCP's unix-socket forwards ([`crate::fwd`]).
//!
//! Wire, after the stream header, one JSON line [`TcpRequest`]:
//!
//! - `{"tcp_connect": {"host": H, "port": P}}` (`-L`, one stream per local
//!   connection): the host checks its policy, connects to `H:P`, answers a
//!   [`FwdReply`] line, then raw bytes both ways.
//! - `{"tcp_listen": {"addr": A, "port": P}}` (`-R`, a control stream): the
//!   host checks its policy, listens on `A:P` and answers a [`FwdReply`]
//!   with the port it bound. Per accepted client it opens a stream back:
//!   header, a [`FwdOpen`] line `{"tcp": "A:P"}` (the request's `A:P`),
//!   then raw bytes both ways. It stops listening when the client finishes
//!   the control stream or the connection closes.
//!
//! An older host does not know these lines and ends the stream without an
//! answer: the client says [`TOO_OLD`].
//!
//! Host policy ([`Policy`]), checked per stream with the device's mode at
//! that moment: `read-only` may not forward; `control` may connect only to
//! the host's loopback unless the host allows more (`tunnel up
//! --forward-allow`); `full` may connect anywhere. `-R` listens only on the
//! host's loopback unless the host runs with `--forward-allow-bind`.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};

use crate::fwd::{FwdOpen, FwdReply};
use crate::mode::Mode;
use crate::{wire, StreamKind, Ticket, Tunnel, STREAM_HEADER};

/// What a client sees when the host's jonggrang predates forward/cp.
pub const TOO_OLD: &str = "this host's jonggrang is too old for forward/cp: update it there and restart its tunnel daemon";

/// A TCP request on a fwd stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TcpRequest {
    /// `-L`: connect to `host:port` on the host's side.
    TcpConnect { host: String, port: u16 },
    /// `-R`: listen on `addr:port` on the host.
    TcpListen { addr: String, port: u16 },
}

/// One `-L` or `-R` spec: `[BIND:]PORT:HOST:HOSTPORT`. For `-L`, `bind`
/// and `port` are on this machine and `host:host_port` is reached from the
/// host; for `-R` the other way round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub bind: String,
    pub port: u16,
    pub host: String,
    pub host_port: u16,
}

/// Splits on `:` outside `[...]` and strips the brackets.
fn split_colons(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (Vec::new(), String::new(), 0);
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ':' if depth == 0 => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn port(s: &str, what: &str) -> Result<u16> {
    s.parse()
        .map_err(|_| anyhow!("{what} {s:?} is not a port number"))
}

impl Spec {
    /// Parses `[BIND:]PORT:HOST:HOSTPORT` (IPv6 in brackets). Without
    /// BIND, 127.0.0.1.
    pub fn parse(s: &str) -> Result<Spec> {
        let p = split_colons(s);
        let (bind, rest) = match p.len() {
            3 => ("127.0.0.1".to_string(), &p[..]),
            4 => (p[0].clone(), &p[1..]),
            _ => bail!("{s:?} is not [BIND:]PORT:HOST:HOSTPORT"),
        };
        if rest[1].is_empty() || bind.is_empty() {
            bail!("{s:?} is not [BIND:]PORT:HOST:HOSTPORT");
        }
        let host_port = port(&rest[2], "target port")?;
        if host_port == 0 {
            bail!("{s:?}: the target port cannot be 0");
        }
        Ok(Spec {
            bind,
            port: port(&rest[0], "listen port")?,
            host: rest[1].clone(),
            host_port,
        })
    }

    /// `-L`/`-R` as given, e.g. `127.0.0.1:8080:localhost:3000`.
    pub fn text(&self) -> String {
        let b = |h: &str| {
            if h.contains(':') {
                format!("[{h}]")
            } else {
                h.to_string()
            }
        };
        format!(
            "{}:{}:{}:{}",
            b(&self.bind),
            self.port,
            b(&self.host),
            self.host_port
        )
    }
}

/// One host-side allowlist entry (`tunnel up --forward-allow`): a CIDR, an
/// IP or a host name, with an optional port (`10.0.0.0/8`, `db.lan:5432`,
/// `[fd00::1]:22`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowEntry {
    net: Net,
    port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Net {
    Cidr(IpAddr, u8),
    Host(String),
}

fn canon(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    }
}

fn in_cidr(net: IpAddr, len: u8, ip: IpAddr) -> bool {
    match (canon(net), canon(ip)) {
        (IpAddr::V4(n), IpAddr::V4(i)) => {
            let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
            u32::from(n) & mask == u32::from(i) & mask
        }
        (IpAddr::V6(n), IpAddr::V6(i)) => {
            let mask = if len == 0 {
                0
            } else {
                u128::MAX << (128 - len)
            };
            u128::from(n) & mask == u128::from(i) & mask
        }
        _ => false,
    }
}

impl AllowEntry {
    pub fn parse(e: &str) -> Result<AllowEntry> {
        let e = e.trim();
        let (net, port) = if let Some(rest) = e.strip_prefix('[') {
            let (inner, after) = rest
                .split_once(']')
                .ok_or_else(|| anyhow!("{e:?}: unclosed ["))?;
            let port = match after {
                "" => None,
                a => Some(port(
                    a.strip_prefix(':')
                        .ok_or_else(|| anyhow!("{e:?}: expected :PORT after ]"))?,
                    "port",
                )?),
            };
            (inner.to_string(), port)
        } else if e.matches(':').count() >= 2 {
            (e.to_string(), None)
        } else if let Some((n, p)) = e.split_once(':') {
            (n.to_string(), Some(port(p, "port")?))
        } else {
            (e.to_string(), None)
        };
        let net = if let Some((ip, len)) = net.split_once('/') {
            let ip: IpAddr = ip
                .parse()
                .map_err(|_| anyhow!("{e:?}: {ip:?} is not an IP address"))?;
            let max = if ip.is_ipv4() { 32 } else { 128 };
            let len: u8 = len
                .parse()
                .ok()
                .filter(|l| *l <= max)
                .ok_or_else(|| anyhow!("{e:?}: bad prefix length"))?;
            Net::Cidr(ip, len)
        } else if let Ok(ip) = net.parse::<IpAddr>() {
            Net::Cidr(ip, if ip.is_ipv4() { 32 } else { 128 })
        } else if !net.is_empty()
            && net
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            Net::Host(net.to_ascii_lowercase())
        } else {
            bail!("{e:?} is not a CIDR, IP or host name (with an optional :PORT)");
        };
        Ok(AllowEntry { net, port })
    }

    /// Parses every entry of comma-separated lists.
    pub fn parse_list(lists: &[String]) -> Result<Vec<AllowEntry>> {
        lists
            .iter()
            .flat_map(|l| l.split(','))
            .filter(|e| !e.trim().is_empty())
            .map(AllowEntry::parse)
            .collect()
    }

    fn port_ok(&self, port: u16) -> bool {
        self.port.is_none_or(|p| p == port)
    }

    fn allows_ip(&self, ip: IpAddr, port: u16) -> bool {
        matches!(self.net, Net::Cidr(n, len) if in_cidr(n, len, ip)) && self.port_ok(port)
    }

    fn allows_host(&self, host: &str, port: u16) -> bool {
        matches!(&self.net, Net::Host(h) if h.eq_ignore_ascii_case(host)) && self.port_ok(port)
    }
}

/// What one device may forward on this host.
#[derive(Debug, Clone)]
pub struct Policy {
    pub mode: Mode,
    pub allow: Vec<AllowEntry>,
    pub allow_bind: bool,
}

impl Policy {
    /// The addresses a `-L` stream to `host:port` may connect to.
    pub async fn connect_targets(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if self.mode == Mode::ReadOnly {
            return Err("read-only devices cannot forward ports".into());
        }
        let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| format!("cannot resolve {host} on the host: {e}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("{host} has no address on the host"));
        }
        if self.mode == Mode::Full {
            return Ok(addrs);
        }
        let by_name = self.allow.iter().any(|a| a.allows_host(host, port));
        let ok: Vec<SocketAddr> = addrs
            .into_iter()
            .filter(|a| {
                by_name
                    || canon(a.ip()).is_loopback()
                    || self.allow.iter().any(|e| e.allows_ip(a.ip(), port))
            })
            .collect();
        if ok.is_empty() {
            return Err(format!(
                "control devices may forward only to the host's loopback (127.0.0.1, ::1): \
                 {host}:{port} needs mode full or `tunnel up --forward-allow` on the host"
            ));
        }
        Ok(ok)
    }

    /// Where a `-R` stream may listen.
    pub fn bind_addr(&self, addr: &str, port: u16) -> Result<SocketAddr, String> {
        if self.mode == Mode::ReadOnly {
            return Err("read-only devices cannot forward ports".into());
        }
        let ip: IpAddr = match addr {
            "localhost" => IpAddr::V4(Ipv4Addr::LOCALHOST),
            "*" => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            a => a
                .parse()
                .map_err(|_| format!("-R listen address {a:?} is not an IP address"))?,
        };
        if !self.allow_bind && !ip.is_loopback() {
            return Err(format!(
                "-R listens only on the host's loopback ({ip} refused) unless the host runs \
                 `tunnel up --forward-allow-bind`"
            ));
        }
        Ok(SocketAddr::new(ip, port))
    }
}

/// Bytes both ways between a TCP connection and a stream until both end.
async fn pipe_tcp<R: AsyncRead + Unpin>(tcp: TcpStream, mut send: SendStream, mut recv: R) {
    let (mut tr, mut tw) = tcp.into_split();
    let up = async {
        let _ = tokio::io::copy(&mut tr, &mut send).await;
        let _ = send.finish();
    };
    let down = async {
        let _ = tokio::io::copy(&mut recv, &mut tw).await;
        let _ = tw.shutdown().await;
    };
    tokio::join!(up, down);
}

async fn reply(send: &mut SendStream, r: Result<Option<u16>, String>) -> Result<()> {
    let rep = match r {
        Ok(port) => FwdReply {
            ok: true,
            error: None,
            port,
        },
        Err(e) => FwdReply {
            ok: false,
            error: Some(e),
            port: None,
        },
    };
    wire::write_json(send, &rep).await
}

/// Host side of a `tcp_connect` stream. `log` gets `Ok(what)` for a
/// forward that started and `Err(why)` for a refusal.
pub async fn serve_connect(
    policy: &Policy,
    host: &str,
    port: u16,
    mut send: SendStream,
    r: BufReader<RecvStream>,
    log: &(dyn Fn(Result<String, String>) + Send + Sync),
) -> Result<()> {
    let addrs = match policy.connect_targets(host, port).await {
        Ok(a) => a,
        Err(why) => {
            log(Err(why.clone()));
            reply(&mut send, Err(why)).await?;
            let _ = send.finish();
            return Ok(());
        }
    };
    let mut last = None;
    let mut tcp = None;
    for a in &addrs {
        match tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(a)).await {
            Ok(Ok(t)) => {
                tcp = Some(t);
                break;
            }
            Ok(Err(e)) => last = Some(e.to_string()),
            Err(_) => last = Some("timed out".into()),
        }
    }
    let Some(tcp) = tcp else {
        let why = format!(
            "the host cannot connect to {host}:{port}: {}",
            last.unwrap_or_default()
        );
        reply(&mut send, Err(why)).await?;
        let _ = send.finish();
        return Ok(());
    };
    log(Ok(format!("-L to {host}:{port}")));
    reply(&mut send, Ok(None)).await?;
    pipe_tcp(tcp, send, r).await;
    Ok(())
}

/// Host side of a `tcp_listen` control stream (see the module docs).
pub async fn serve_listen(
    conn: Connection,
    policy: &Policy,
    addr: &str,
    port: u16,
    mut send: SendStream,
    mut r: BufReader<RecvStream>,
    log: &(dyn Fn(Result<String, String>) + Send + Sync),
) -> Result<()> {
    let bound = match policy.bind_addr(addr, port) {
        Ok(sa) => TcpListener::bind(sa)
            .await
            .map_err(|e| format!("the host cannot listen on {sa}: {e}")),
        Err(why) => {
            log(Err(why.clone()));
            Err(why)
        }
    };
    let listener = match bound {
        Ok(l) => l,
        Err(why) => {
            reply(&mut send, Err(why)).await?;
            let _ = send.finish();
            return Ok(());
        }
    };
    let local = listener.local_addr()?;
    log(Ok(format!("-R on {local}")));
    reply(&mut send, Ok(Some(local.port()))).await?;
    let key = format!("{addr}:{port}");
    let mut sink = [0u8; 64];
    loop {
        tokio::select! {
            a = listener.accept() => {
                let Ok((tcp, _)) = a else { break };
                let (conn, key) = (conn.clone(), key.clone());
                tokio::spawn(async move {
                    let _ = carry_back(conn, key, tcp).await;
                });
            }
            n = r.read(&mut sink) => {
                if !matches!(n, Ok(k) if k > 0) { break }
            }
            _ = conn.closed() => break,
        }
    }
    let _ = send.finish();
    Ok(())
}

async fn carry_back(conn: Connection, key: String, tcp: TcpStream) -> Result<()> {
    let (mut send, recv) = conn.open_bi().await?;
    send.write_all(STREAM_HEADER).await?;
    wire::write_json(
        &mut send,
        &FwdOpen {
            socket: String::new(),
            tcp: Some(key),
        },
    )
    .await?;
    pipe_tcp(tcp, send, recv).await;
    Ok(())
}

// ---- client side -------------------------------------------------------

/// What [`run`] reports.
#[derive(Debug, Clone)]
pub enum FwdEvent {
    /// Connected to the host (again); every `-R` listens.
    Connected,
    /// A `-R` listens on the host on this port.
    RemoteListening { spec: Spec, port: u16 },
    /// The connection dropped; next try after `retry`.
    Lost { why: String, retry: Duration },
    /// One forwarded connection failed (refused by the host's policy, or
    /// the target is down).
    Failed { spec: Spec, why: String },
}

/// Binds every `-L` spec on this machine (port 0: a free port).
pub async fn bind_local(specs: &[Spec]) -> Result<Vec<(Spec, TcpListener)>> {
    let mut out = Vec::new();
    for s in specs {
        let l = TcpListener::bind((s.bind.as_str(), s.port))
            .await
            .with_context(|| format!("listening on {}:{}", s.bind, s.port))?;
        out.push((s.clone(), l));
    }
    Ok(out)
}

/// Is this failure one a retry cannot fix?
fn fatal(why: &str) -> bool {
    why.contains(TOO_OLD)
        || why.contains("refused this device")
        || why.contains("was revoked")
        || why.contains("not paired")
        || why.contains("pairing expired")
        || why.contains("refused the connection")
}

fn closed_why(conn: &Connection, e: anyhow::Error) -> String {
    match conn.close_reason() {
        Some(c) => crate::client::describe_close(&c),
        None => format!("{e:#}"),
    }
}

/// Opens a fwd stream with `req` and reads the host's answer.
async fn request(
    conn: &Connection,
    req: &TcpRequest,
) -> Result<(SendStream, BufReader<RecvStream>, FwdReply), String> {
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Fwd)
        .await
        .map_err(|e| closed_why(conn, e))?;
    wire::write_json(&mut s.send, req)
        .await
        .map_err(|e| closed_why(conn, e))?;
    let mut r = BufReader::new(s.recv);
    match wire::read_json::<FwdReply, _>(&mut r).await {
        Ok(rep) if rep.ok => Ok((s.send, r, rep)),
        Ok(rep) => Err(format!(
            "the host refused: {}",
            rep.error.unwrap_or_default()
        )),
        Err(e) => Err(match conn.close_reason() {
            Some(c) => crate::client::describe_close(&c),
            None if e.to_string().contains("ended before") => TOO_OLD.to_string(),
            None => format!("reading the host's answer: {e:#}"),
        }),
    }
}

/// Dials and starts every `-R`; the control streams' ends signal on the
/// returned channel.
async fn connect_once(
    tunnel: &Tunnel,
    ticket: &Ticket,
    remote: &[Spec],
    events: &(dyn Fn(FwdEvent) + Send + Sync),
) -> Result<(Connection, mpsc::Receiver<String>), String> {
    let conn = crate::client::dial_kind(tunnel, ticket, StreamKind::Fwd)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let map: Arc<HashMap<String, Spec>> = Arc::new(
        remote
            .iter()
            .map(|s| (format!("{}:{}", s.bind, s.port), s.clone()))
            .collect(),
    );
    {
        let (conn, map) = (conn.clone(), Arc::clone(&map));
        tokio::spawn(async move {
            while let Ok((send, recv)) = conn.accept_bi().await {
                let map = Arc::clone(&map);
                tokio::spawn(async move {
                    let _ = connect_back(map, send, recv).await;
                });
            }
        });
    }
    let (tx, rx) = mpsc::channel(remote.len().max(1));
    for s in remote {
        let req = TcpRequest::TcpListen {
            addr: s.bind.clone(),
            port: s.port,
        };
        let (send, mut r, rep) = match request(&conn, &req).await {
            Ok(x) => x,
            Err(why) => {
                conn.close(crate::daemon::CLOSE_DONE.into(), b"forward refused");
                return Err(format!("-R {}: {why}", s.text()));
            }
        };
        events(FwdEvent::RemoteListening {
            spec: s.clone(),
            port: rep.port.unwrap_or(s.port),
        });
        let (tx, text) = (tx.clone(), s.text());
        tokio::spawn(async move {
            // Keep the send side open: finishing it stops the listener.
            let _send = send;
            let mut sink = [0u8; 64];
            while matches!(r.read(&mut sink).await, Ok(k) if k > 0) {}
            let _ = tx
                .send(format!("the host stopped listening for -R {text}"))
                .await;
        });
    }
    Ok((conn, rx))
}

async fn connect_back(
    map: Arc<HashMap<String, Spec>>,
    send: SendStream,
    mut recv: RecvStream,
) -> Result<()> {
    let mut h = [0u8; 4];
    recv.read_exact(&mut h).await?;
    if &h != STREAM_HEADER {
        bail!("bad stream header");
    }
    let mut r = BufReader::new(recv);
    let open: FwdOpen = wire::read_json(&mut r).await?;
    let spec = open
        .tcp
        .as_ref()
        .and_then(|k| map.get(k))
        .ok_or_else(|| anyhow!("no -R for {:?}", open.tcp))?;
    let tcp = TcpStream::connect((spec.host.as_str(), spec.host_port)).await?;
    pipe_tcp(tcp, send, r).await;
    Ok(())
}

async fn current(rx: &mut watch::Receiver<Option<Connection>>) -> Option<Connection> {
    let wait = rx.wait_for(|c| c.as_ref().is_some_and(|c| c.close_reason().is_none()));
    match tokio::time::timeout(Duration::from_secs(15), wait).await {
        Ok(Ok(c)) => c.clone(),
        _ => None,
    }
}

async fn local_accept(
    l: TcpListener,
    spec: Spec,
    rx: watch::Receiver<Option<Connection>>,
    events: Arc<dyn Fn(FwdEvent) + Send + Sync>,
) {
    while let Ok((tcp, _)) = l.accept().await {
        let (spec, mut rx, events) = (spec.clone(), rx.clone(), Arc::clone(&events));
        tokio::spawn(async move {
            let Some(conn) = current(&mut rx).await else {
                events(FwdEvent::Failed {
                    spec,
                    why: "not connected to the host; dropped a local connection".into(),
                });
                return;
            };
            let req = TcpRequest::TcpConnect {
                host: spec.host.clone(),
                port: spec.host_port,
            };
            match request(&conn, &req).await {
                Ok((send, r, _)) => pipe_tcp(tcp, send, r).await,
                Err(why) => events(FwdEvent::Failed { spec, why }),
            }
        });
    }
}

/// Backoff bounds for reconnecting.
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// Runs the forwards until a failure a retry cannot fix (returned as the
/// error) or the caller drops the future: `-L` listeners (from
/// [`bind_local`]) stay bound across reconnects; `-R` listeners are asked
/// for again after each reconnect. Reconnects with backoff when the
/// connection drops.
pub async fn run(
    tunnel: Tunnel,
    ticket: Ticket,
    local: Vec<(Spec, TcpListener)>,
    remote: Vec<Spec>,
    events: Arc<dyn Fn(FwdEvent) + Send + Sync>,
) -> Result<()> {
    let (tx, rx) = watch::channel::<Option<Connection>>(None);
    let mut tasks = tokio::task::JoinSet::new();
    for (spec, l) in local {
        tasks.spawn(local_accept(l, spec, rx.clone(), Arc::clone(&events)));
    }
    let mut backoff = BACKOFF_MIN;
    let mut first = true;
    loop {
        let started = Instant::now();
        let why = match connect_once(&tunnel, &ticket, &remote, &*events).await {
            Ok((conn, mut ended)) => {
                first = false;
                tx.send_replace(Some(conn.clone()));
                events(FwdEvent::Connected);
                let why = tokio::select! {
                    e = conn.closed() => crate::client::describe_close(&e),
                    // No -R: the channel closes at once; only a message counts.
                    Some(w) = ended.recv() => w,
                };
                tx.send_replace(None);
                conn.close(crate::daemon::CLOSE_DONE.into(), b"reconnecting");
                if started.elapsed() > BACKOFF_MAX {
                    backoff = BACKOFF_MIN;
                }
                why
            }
            Err(why) => why,
        };
        // The host's policy, an old host or a refused device do not change
        // on a retry; a busy -R port on the first try is a mistake too.
        if fatal(&why) || (first && why.starts_with("-R ")) {
            bail!("{why}");
        }
        events(FwdEvent::Lost {
            why,
            retry: backoff,
        });
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_parse() {
        let s = Spec::parse("8080:localhost:3000").unwrap();
        assert_eq!(
            (s.bind.as_str(), s.port, s.host.as_str(), s.host_port),
            ("127.0.0.1", 8080, "localhost", 3000)
        );
        let s = Spec::parse("0.0.0.0:5432:db.lan:5432").unwrap();
        assert_eq!(s.bind, "0.0.0.0");
        let s = Spec::parse("[::1]:22:[fd00::5]:2222").unwrap();
        assert_eq!((s.bind.as_str(), s.host.as_str()), ("::1", "fd00::5"));
        assert_eq!(s.text(), "[::1]:22:[fd00::5]:2222");
        for bad in ["8080", "8080:host", "x:h:1", "1:h:0", "a:b:c:d:e", "1::2"] {
            assert!(Spec::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn allow_entries_match() {
        let a = AllowEntry::parse_list(&["10.0.0.0/8,db.lan:5432".into(), "[fd00::1]:22".into()])
            .unwrap();
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(a[0].allows_ip(ip("10.1.2.3"), 80));
        assert!(!a[0].allows_ip(ip("11.1.2.3"), 80));
        assert!(a[0].allows_ip(ip("::ffff:10.0.0.1"), 1));
        assert!(a[1].allows_host("DB.lan", 5432));
        assert!(!a[1].allows_host("db.lan", 5433));
        assert!(a[2].allows_ip(ip("fd00::1"), 22));
        assert!(!a[2].allows_ip(ip("fd00::1"), 23));
        assert!(AllowEntry::parse("fd00::/8")
            .unwrap()
            .allows_ip(ip("fd12::1"), 9));
        for bad in ["10.0.0.0/33", "bad host", "[::1", "h:x"] {
            assert!(AllowEntry::parse(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn policy_by_mode() {
        let p = |mode, allow: &[&str], bind| Policy {
            mode,
            allow: allow
                .iter()
                .map(|a| AllowEntry::parse(a).unwrap())
                .collect(),
            allow_bind: bind,
        };
        let ctl = p(Mode::Control, &[], false);
        assert!(ctl.connect_targets("127.0.0.1", 80).await.is_ok());
        assert!(ctl.connect_targets("localhost", 80).await.is_ok());
        let err = ctl.connect_targets("10.9.9.9", 80).await.unwrap_err();
        assert!(err.contains("--forward-allow"), "{err}");
        let allowed = p(Mode::Control, &["10.0.0.0/8:80"], false);
        assert!(allowed.connect_targets("10.9.9.9", 80).await.is_ok());
        assert!(allowed.connect_targets("10.9.9.9", 81).await.is_err());
        assert!(p(Mode::Full, &[], false)
            .connect_targets("10.9.9.9", 80)
            .await
            .is_ok());
        let ro = p(Mode::ReadOnly, &[], true);
        assert!(ro.connect_targets("127.0.0.1", 80).await.is_err());
        assert!(ro.bind_addr("127.0.0.1", 80).is_err());
        assert!(ctl.bind_addr("127.0.0.1", 0).is_ok());
        assert!(ctl.bind_addr("0.0.0.0", 0).is_err());
        assert!(p(Mode::Full, &[], false).bind_addr("0.0.0.0", 0).is_err());
        assert!(p(Mode::Control, &[], true).bind_addr("0.0.0.0", 0).is_ok());
    }
}
