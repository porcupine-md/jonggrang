//! jonggrang tunnel: the layer under `jonggrang tunnel` (design:
//! `docs/tunnel.md`).
//!
//! - [`proto`]: stream kinds and framing, independent of the transport.
//! - [`keys`]: the ed25519 key file (0600) shared by every transport.
//! - this module: the iroh transport. One iroh [`Endpoint`] per host (and per
//!   client device) carries every stream kind, each its own ALPN.
//!
//! - [`mode`], [`store`], [`wire`]: device modes, the tunnel dir's files
//!   (allowlist, saved machines, event log) and the request framing.
//! - [`daemon`]: the host daemon (`jonggrang tunnel up`) and pairing.
//! - [`ctl`]: the daemon's local control socket (unix).
//! - [`fwd`]: reverse unix-socket forwards (local MCP) and the client link.
//! - [`lite`]: the lite transport (TCP/WebSocket + Noise) for embedded clients.

pub mod client;
#[cfg(unix)]
pub mod copy;
pub mod ctl;
pub mod daemon;
#[cfg(unix)]
pub mod fwd;
pub mod keys;
pub mod lite;
pub mod mode;
pub mod peer;
pub mod portfwd;
pub mod proto;
pub mod scope;
pub mod store;
#[cfg(unix)]
pub mod term;
pub mod wire;

/// The `jonggrang://pair?…` URI of a pairing QR code (docs/protocol.md).
pub use jonggrang_sdk_core::pair_uri;

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{anyhow, bail, Context, Result};
use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey};
use iroh_mdns_address_lookup::MdnsAddressLookup;

pub use ::tokio;
pub use iroh;
pub use proto::{StreamKind, STREAM_HEADER};

/// Prefix of an encoded [`Ticket`].
pub const TICKET_PREFIX: &str = "jgt1";

/// Loads the endpoint key from `path` or creates it (see [`keys`]).
pub fn load_or_create_secret_key(path: &Path) -> Result<SecretKey> {
    Ok(SecretKey::from_bytes(&keys::load_or_create_key_bytes(
        path,
    )?))
}

/// Which relays an endpoint uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Relay {
    /// n0's public relays (the default).
    #[default]
    Default,
    /// Self-hosted iroh-relay servers (`--relay URL`).
    Custom(Vec<RelayUrl>),
    /// No relay: direct addresses only (tests, LAN).
    Disabled,
}

impl Relay {
    fn mode(&self) -> RelayMode {
        match self {
            Relay::Default => RelayMode::Default,
            Relay::Custom(urls) => RelayMode::custom(urls.iter().cloned()),
            Relay::Disabled => RelayMode::Disabled,
        }
    }
}

/// How to bind a [`Tunnel`].
#[derive(Debug, Clone)]
pub struct Config {
    pub relay: Relay,
    /// Stream kinds this endpoint accepts. Empty: dial only.
    pub accept: Vec<StreamKind>,
    /// Publish/resolve addresses through n0's DNS (pkarr). Off: peers need
    /// a ticket with a relay URL or direct addresses.
    pub address_lookup: bool,
    /// Bind the IP socket here instead of all interfaces (tests: 127.0.0.1:0).
    pub bind_addr: Option<SocketAddr>,
    /// Local network discovery (mDNS-like, iroh's `irohv1` service):
    /// resolve peers on the LAN by endpoint id alone, no internet needed.
    /// An endpoint that accepts streams (a host) also announces its id and
    /// LAN addresses; a dial-only endpoint only listens. On by default.
    pub mdns: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            relay: Relay::Default,
            accept: Vec::new(),
            address_lookup: false,
            bind_addr: None,
            mdns: true,
        }
    }
}

/// The environment variable that turns local network discovery off for
/// every client endpoint of this process (`1`, `true`, `yes`, `on`; `0`,
/// `false`, `no`, `off` or empty leave it on).
pub const NO_MDNS_ENV: &str = "JONGGRANG_NO_MDNS";

static CLIENT_MDNS_OFF: AtomicBool = AtomicBool::new(false);

/// Turns local network discovery off (or back on) for client endpoints
/// built by [`client_config`] in this process (`--no-mdns` on the client
/// commands).
pub fn set_client_mdns(on: bool) {
    CLIENT_MDNS_OFF.store(!on, Ordering::Relaxed);
}

/// Whether client endpoints use local network discovery: on unless
/// [`set_client_mdns`]`(false)` or [`NO_MDNS_ENV`] says off.
pub fn client_mdns() -> bool {
    !CLIENT_MDNS_OFF.load(Ordering::Relaxed) && !env_turns_off(std::env::var(NO_MDNS_ENV).ok())
}

fn env_turns_off(v: Option<String>) -> bool {
    match v.as_deref().map(str::trim) {
        None | Some("") => false,
        Some(v) => !matches!(
            v.to_ascii_lowercase().as_str(),
            "0" | "false" | "no" | "off"
        ),
    }
}

/// Whether local network discovery runs on a bound [`Tunnel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mdns {
    /// Turned off in the [`Config`].
    Off,
    /// Running: announcing (a host) and resolving on the LAN.
    On,
    /// Asked for, but it could not start (no IPv4 or IPv6 multicast
    /// socket): the endpoint works without it.
    Unavailable(String),
}

impl fmt::Display for Mdns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Mdns::Off => f.write_str("off"),
            Mdns::On => f.write_str("on"),
            Mdns::Unavailable(e) => write!(f, "unavailable ({e})"),
        }
    }
}

/// What a client needs to dial a host: its endpoint id plus a relay URL
/// and/or direct addresses. Text form: `jgt1` + base32 of the JSON form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub addr: EndpointAddr,
}

impl Ticket {
    pub fn new(addr: EndpointAddr) -> Self {
        Ticket { addr }
    }

    pub fn id(&self) -> EndpointId {
        self.addr.id
    }

    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(&self.addr).expect("EndpointAddr serializes");
        format!(
            "{TICKET_PREFIX}{}",
            data_encoding::BASE32_NOPAD
                .encode(&json)
                .to_ascii_lowercase()
        )
    }

    pub fn decode(text: &str) -> Result<Self> {
        let text = text.trim();
        let body = text
            .strip_prefix(TICKET_PREFIX)
            .ok_or_else(|| anyhow!("not a jonggrang tunnel ticket (want {TICKET_PREFIX}…)"))?;
        let json = data_encoding::BASE32_NOPAD
            .decode(body.to_ascii_uppercase().as_bytes())
            .map_err(|e| anyhow!("bad ticket encoding: {e}"))?;
        let addr: EndpointAddr = serde_json::from_slice(&json).context("bad ticket contents")?;
        Ok(Ticket { addr })
    }
}

impl Ticket {
    /// The same host with its relay URLs and at most `max_ip` direct
    /// addresses (LAN/VPN IPv4 first, then other IPv4, then IPv6, link-local
    /// IPv6 last): what the pairing QR code carries, so it stays small
    /// enough to scan. The device still finds the host through the relay
    /// and by its id (mDNS on the LAN).
    pub fn compact(&self, max_ip: usize) -> Ticket {
        use iroh::TransportAddr;
        let rank = |a: &SocketAddr| match a.ip() {
            std::net::IpAddr::V4(_) if lite::is_private(a.ip()) && !a.ip().is_loopback() => 0,
            std::net::IpAddr::V4(v) if !v.is_loopback() => 1,
            std::net::IpAddr::V6(v) if (v.segments()[0] & 0xffc0) != 0xfe80 && !v.is_loopback() => {
                2
            }
            _ => 3,
        };
        let mut ips: Vec<SocketAddr> = self
            .addr
            .addrs
            .iter()
            .filter_map(|a| match a {
                TransportAddr::Ip(ip) => Some(*ip),
                _ => None,
            })
            .collect();
        ips.sort_by_key(|a| rank(a));
        ips.truncate(max_ip);
        let keep = self
            .addr
            .addrs
            .iter()
            .filter(|a| match a {
                TransportAddr::Ip(ip) => ips.contains(ip),
                _ => true,
            })
            .cloned();
        Ticket::new(EndpointAddr::from_parts(self.addr.id, keep))
    }
}

impl fmt::Display for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

impl FromStr for Ticket {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ticket::decode(s)
    }
}

/// A bidirectional stream of one kind, on an open connection.
#[derive(Debug)]
pub struct Stream {
    pub kind: StreamKind,
    /// The authenticated endpoint id of the other side.
    pub peer: EndpointId,
    pub conn: Connection,
    pub send: SendStream,
    pub recv: RecvStream,
}

/// An iroh endpoint wrapped for jonggrang.
#[derive(Debug, Clone)]
pub struct Tunnel {
    ep: Endpoint,
    mdns: Mdns,
}

impl Tunnel {
    /// Binds an endpoint with `key` (see [`load_or_create_secret_key`]).
    pub async fn bind(key: SecretKey, config: Config) -> Result<Self> {
        Self::bind_ports(key, config, store::Ports::default()).await
    }

    /// [`Tunnel::bind`] on these UDP ports (`0`: random): on all
    /// interfaces, or as the port of a `bind_addr` whose port is `0`. The
    /// IPv6 socket may fail to bind, as iroh's default one may; the IPv4
    /// one must (a taken port is an error).
    pub async fn bind_ports(key: SecretKey, config: Config, ports: store::Ports) -> Result<Self> {
        Self::bind_alpns(key, config, ports, Vec::new()).await
    }

    /// [`Tunnel::bind_ports`], also accepting the ALPNs in `extra` (such as
    /// [`peer::PEER_ALPN`], which is no [`StreamKind`]). A connection on
    /// one of them is the caller's: [`Tunnel::accept`] refuses it.
    pub async fn bind_alpns(
        key: SecretKey,
        config: Config,
        ports: store::Ports,
        extra: Vec<Vec<u8>>,
    ) -> Result<Self> {
        let mut alpns: Vec<Vec<u8>> = config.accept.iter().map(|k| k.alpn().to_vec()).collect();
        alpns.extend(extra);
        let accepts = !alpns.is_empty();
        let mut b = if config.address_lookup {
            Endpoint::builder(presets::N0)
        } else {
            Endpoint::builder(presets::Minimal)
        };
        b = b
            .secret_key(key)
            .relay_mode(config.relay.mode())
            .alpns(alpns);
        if let Some(mut addr) = config.bind_addr {
            if addr.port() == 0 {
                addr.set_port(if addr.is_ipv4() { ports.v4 } else { ports.v6 });
            }
            b = b
                .clear_ip_transports()
                .bind_addr(addr)
                .map_err(|e| anyhow!("{e}"))?;
        } else if !ports.is_zero() {
            let v4 = SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, ports.v4));
            let v6 = SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, ports.v6));
            b = b
                .clear_ip_transports()
                .bind_addr(v4)
                .map_err(|e| anyhow!("{e}"))?
                .bind_addr_with_opts(
                    v6,
                    iroh::endpoint::BindOpts::default().set_is_required(false),
                )
                .map_err(|e| anyhow!("{e}"))?;
        }
        let ep = b
            .bind()
            .await
            .map_err(|e| anyhow!("binding iroh endpoint: {e}"))?;
        let mdns = if config.mdns {
            start_mdns(&ep, accepts)
        } else {
            Mdns::Off
        };
        Ok(Tunnel { ep, mdns })
    }

    /// Whether local network discovery runs on this endpoint.
    pub fn mdns(&self) -> &Mdns {
        &self.mdns
    }

    pub fn id(&self) -> EndpointId {
        self.ep.id()
    }

    /// A ticket for this endpoint as currently known (call after
    /// [`Tunnel::online`] when relays are on, so it carries the home relay).
    pub fn ticket(&self) -> Ticket {
        Ticket::new(self.ep.addr())
    }

    /// Waits until the endpoint has a home relay (relays on) or addresses.
    pub async fn online(&self) {
        self.ep.online().await
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.ep
    }

    /// Dials `to` on `kind`'s ALPN and opens one bidirectional stream.
    pub async fn open(&self, to: impl Into<EndpointAddr>, kind: StreamKind) -> Result<Stream> {
        let conn = self
            .ep
            .connect(to, kind.alpn())
            .await
            .map_err(|e| anyhow!("connecting ({kind}): {e}"))?;
        Self::open_on(conn, kind).await
    }

    /// Opens another stream on an existing connection.
    pub async fn open_on(conn: Connection, kind: StreamKind) -> Result<Stream> {
        let (mut send, recv) = conn
            .open_bi()
            .await
            .map_err(|e| anyhow!("opening {kind} stream: {e}"))?;
        send.write_all(STREAM_HEADER).await?;
        Ok(Stream {
            kind,
            peer: conn.remote_id(),
            conn,
            send,
            recv,
        })
    }

    /// Accepts the next connection and its first stream. `None` once the
    /// endpoint is closed. The caller decides whether `peer` may use `kind`.
    pub async fn accept(&self) -> Result<Option<Stream>> {
        let Some(incoming) = self.ep.accept().await else {
            return Ok(None);
        };
        let conn = incoming
            .accept()
            .map_err(|e| anyhow!("accepting connection: {e}"))?
            .await
            .map_err(|e| anyhow!("handshake: {e}"))?;
        let kind = StreamKind::from_alpn(conn.alpn())
            .ok_or_else(|| anyhow!("unknown ALPN {:?}", String::from_utf8_lossy(conn.alpn())))?;
        Self::accept_on(conn, kind).await.map(Some)
    }

    /// Accepts the next stream the peer opens on `conn`.
    pub async fn accept_on(conn: Connection, kind: StreamKind) -> Result<Stream> {
        let (send, mut recv) = conn
            .accept_bi()
            .await
            .map_err(|e| anyhow!("accepting {kind} stream: {e}"))?;
        let mut header = [0u8; 4];
        recv.read_exact(&mut header)
            .await
            .map_err(|e| anyhow!("reading stream header: {e}"))?;
        if &header != STREAM_HEADER {
            bail!("bad stream header {header:?}");
        }
        Ok(Stream {
            kind,
            peer: conn.remote_id(),
            conn,
            send,
            recv,
        })
    }

    pub async fn close(&self) {
        self.ep.close().await
    }
}

/// Adds iroh's local network discovery to `ep`; `advertise`: also announce
/// this endpoint (a host). A network without multicast leaves it off.
fn start_mdns(ep: &Endpoint, advertise: bool) -> Mdns {
    let services = match ep.address_lookup() {
        Ok(s) => s,
        Err(e) => return Mdns::Unavailable(e.to_string()),
    };
    match MdnsAddressLookup::builder()
        .advertise(advertise)
        .build(ep.id())
    {
        Ok(m) => {
            services.add(m);
            Mdns::On
        }
        Err(e) => Mdns::Unavailable(e.to_string()),
    }
}

/// A client endpoint that can dial `ticket`: the relays it names (none:
/// direct addresses only), no n0 address lookup, local network discovery
/// unless [`client_mdns`] says off (it finds the host on the LAN when the
/// ticket's addresses are stale and there is no internet).
pub fn client_config(ticket: &Ticket) -> Config {
    let relays: Vec<RelayUrl> = ticket.addr.relay_urls().cloned().collect();
    Config {
        relay: if relays.is_empty() {
            Relay::Disabled
        } else {
            Relay::Custom(relays)
        },
        accept: vec![],
        address_lookup: false,
        bind_addr: None,
        mdns: client_mdns(),
    }
}

/// `tunnel join`, blocking: pairs this device (key at `device_key`,
/// created if missing) with the host of `ticket` using `code`.
pub fn join_blocking(
    device_key: &Path,
    ticket: &Ticket,
    code: &str,
    name: &str,
) -> Result<wire::PairReply> {
    let key = load_or_create_secret_key(device_key)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let t = Tunnel::bind(key, client_config(ticket)).await?;
        let r = daemon::join(&t, ticket.addr.clone(), code, name).await;
        t.close().await;
        r
    })
}

/// `tunnel ssh-shim`, blocking: runs one ssh-style call against a saved
/// machine (see [`client`]) with this device's key, relaying the process's
/// stdio. Returns the exit status (255 and a message on stderr for a
/// transport failure or refusal, as ssh does).
pub fn ssh_shim_blocking(dir: &store::TunnelDir, args: &[String]) -> i32 {
    let call = match client::parse_ssh_args(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e:#}");
            return client::EXIT_TRANSPORT;
        }
    };
    let (host, command, stdin_null) = match call {
        client::ShimCall::Config { host, control } => {
            println!("hostname {host}");
            if let Some(c) = control {
                println!("controlpath {c}");
            }
            return 0;
        }
        client::ShimCall::Control { .. } => return 0,
        client::ShimCall::Exec {
            host,
            command,
            stdin_null,
        } => (host, command, stdin_null),
    };
    let run = || -> Result<i32> {
        let machines = store::Machines::load(&dir.machines())?;
        let (_, ticket) = client::resolve_machine(&machines, &host)?;
        let key_path = dir.device_key();
        if !key_path.exists() {
            bail!("this machine has no tunnel device key: pair it first (`jonggrang tunnel join <ticket>`)");
        }
        let key = load_or_create_secret_key(&key_path)?;
        let req = client::command_request(&command);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let r = rt.block_on(async {
            let t = Tunnel::bind(key, client_config(&ticket)).await?;
            let conn = client::dial(&t, &ticket).await?;
            let r = client::exec(conn.clone(), &req, stdin_null).await;
            conn.close(daemon::CLOSE_DONE.into(), b"done");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), t.close()).await;
            r
        });
        // A blocking stdin read may still be pending: do not wait for it.
        rt.shutdown_timeout(std::time::Duration::from_millis(100));
        r
    };
    let code = match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("jonggrang tunnel: {e:#}");
            client::EXIT_TRANSPORT
        }
    };
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    code
}

/// `tunnel connect <machine> --ssh`, blocking: the ssh `ProxyCommand` for a
/// saved machine. Pipes this process's stdin and stdout to the host's sshd
/// over the ssh stream. Returns the exit status (255 and a message on
/// stderr for a transport failure or refusal, as ssh's proxy does).
pub fn connect_ssh_blocking(dir: &store::TunnelDir, host: &str) -> i32 {
    connect_blocking(dir, host, StreamKind::Ssh)
}

/// `tunnel connect <machine> --ssh|--operator`, blocking: pipes stdin and
/// stdout to the host's `kind` stream (a raw-bytes kind: ssh or
/// operator). Exit status as [`connect_ssh_blocking`].
pub fn connect_blocking(dir: &store::TunnelDir, host: &str, kind: StreamKind) -> i32 {
    let run = || -> Result<()> {
        let machines = store::Machines::load(&dir.machines())?;
        let (machine, route) = client::resolve_route(&machines, host)?;
        let key_path = dir.device_key();
        if !key_path.exists() {
            bail!("this machine has no tunnel device key: pair it first (`jonggrang tunnel join <ticket>`)");
        }
        let key = load_or_create_secret_key(&key_path)?;
        let seed = key.to_bytes();
        // Lite serves only the operator, pair, term and pane streams.
        let lite_ok = matches!(kind, StreamKind::Operator);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let r = rt.block_on(async {
            let (ticket, fallback) = match route {
                client::Route::Lite { host, addrs } => {
                    if !lite_ok {
                        bail!("{host} is reached over lite, which serves no {kind} stream (only --operator)", host = machine.map(|m| m.name).unwrap_or_default());
                    }
                    let s = client::dial_lite(&addrs, &seed, &host, kind).await?;
                    return client::proxy_lite(s, kind, tokio::io::stdin(), tokio::io::stdout())
                        .await;
                }
                client::Route::Iroh { ticket, lite } => (ticket, lite),
            };
            let t = Tunnel::bind(key, client_config(&ticket)).await?;
            let conn = match client::dial_kind(&t, &ticket, kind).await {
                Ok(c) => c,
                Err(e) if lite_ok && !fallback.is_empty() => {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), t.close()).await;
                    let host = client::lite_host(&ticket.id().to_string())?;
                    let s = client::dial_lite(&fallback, &seed, &host, kind)
                        .await
                        .map_err(|l| anyhow::anyhow!("{e:#}; lite: {l:#}"))?;
                    return client::proxy_lite(s, kind, tokio::io::stdin(), tokio::io::stdout())
                        .await;
                }
                Err(e) => return Err(e),
            };
            let r = client::proxy_kind(conn.clone(), kind, tokio::io::stdin(), tokio::io::stdout())
                .await;
            conn.close(daemon::CLOSE_DONE.into(), b"done");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), t.close()).await;
            r
        });
        // A blocking stdin read may still be pending: do not wait for it.
        rt.shutdown_timeout(std::time::Duration::from_millis(100));
        r
    };
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("jonggrang tunnel: {e:#}");
            client::EXIT_TRANSPORT
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpn_round_trip() {
        for k in StreamKind::ALL {
            assert_eq!(StreamKind::from_alpn(k.alpn()), Some(k));
            assert!(k.alpn().starts_with(b"jonggrang/"));
        }
        assert_eq!(StreamKind::from_alpn(b"h3"), None);
    }

    #[test]
    fn key_created_private_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tunnel").join("node.key");
        let a = load_or_create_secret_key(&path).unwrap();
        let b = load_or_create_secret_key(&path).unwrap();
        assert_eq!(a.public(), b.public());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_or_create_secret_key(&path).is_err());
        }
    }

    #[test]
    fn ticket_round_trip() {
        let key = SecretKey::generate();
        let addr = EndpointAddr::new(key.public())
            .with_relay_url("https://relay.example.org./".parse().unwrap())
            .with_ip_addr("192.0.2.7:4433".parse().unwrap());
        let t = Ticket::new(addr);
        let text = t.encode();
        assert!(text.starts_with(TICKET_PREFIX));
        assert_eq!(Ticket::decode(&text).unwrap(), t);
        assert_eq!(text.parse::<Ticket>().unwrap().id(), key.public());
        assert!(Ticket::decode("nope").is_err());
        assert!(Ticket::decode("jgt1!!").is_err());
    }

    #[test]
    fn no_mdns_env_values() {
        for v in ["1", "true", "yes", "on", "YES"] {
            assert!(env_turns_off(Some(v.into())), "{v}");
        }
        for v in ["", " ", "0", "false", "no", "off", "Off"] {
            assert!(!env_turns_off(Some(v.into())), "{v:?}");
        }
        assert!(!env_turns_off(None));
        assert!(Config::default().mdns, "discovery is on by default");
    }

    fn local() -> Config {
        Config {
            relay: Relay::Disabled,
            accept: vec![],
            address_lookup: false,
            bind_addr: Some("127.0.0.1:0".parse().unwrap()),
            mdns: false,
        }
    }

    #[tokio::test]
    async fn two_endpoints_pipe_bytes_both_ways() {
        let host = Tunnel::bind(
            SecretKey::generate(),
            Config {
                accept: vec![StreamKind::Exec, StreamKind::Candi],
                ..local()
            },
        )
        .await
        .unwrap();
        let client = Tunnel::bind(SecretKey::generate(), local()).await.unwrap();
        let ticket = Ticket::decode(&host.ticket().encode()).unwrap();
        assert!(
            ticket.addr.ip_addrs().next().is_some(),
            "ticket has direct addrs"
        );
        let client_id = client.id();

        let server = {
            let host = host.clone();
            tokio::spawn(async move {
                let mut s = host.accept().await.unwrap().unwrap();
                assert_eq!(s.kind, StreamKind::Exec);
                assert_eq!(s.peer, client_id);
                // Echo upper-cased, then a second stream on the same connection.
                let buf = s.recv.read_to_end(1 << 20).await.unwrap();
                s.send.write_all(&buf.to_ascii_uppercase()).await.unwrap();
                s.send.finish().unwrap();
                let mut s2 = Tunnel::accept_on(s.conn.clone(), StreamKind::Exec)
                    .await
                    .unwrap();
                s2.send.write_all(b"server speaks first").await.unwrap();
                s2.send.finish().unwrap();
                let buf = s2.recv.read_to_end(1 << 20).await.unwrap();
                assert_eq!(buf, b"ok");
                s.conn.closed().await;
            })
        };

        let mut s = client
            .open(ticket.addr.clone(), StreamKind::Exec)
            .await
            .unwrap();
        s.send.write_all(b"hello tunnel").await.unwrap();
        s.send.finish().unwrap();
        let got = s.recv.read_to_end(1 << 20).await.unwrap();
        assert_eq!(got, b"HELLO TUNNEL");

        // Header lets the host see the stream although the client waits to read first.
        let mut s2 = Tunnel::open_on(s.conn.clone(), StreamKind::Exec)
            .await
            .unwrap();
        let got = s2.recv.read_to_end(1 << 20).await.unwrap();
        assert_eq!(got, b"server speaks first");
        s2.send.write_all(b"ok").await.unwrap();
        s2.send.finish().unwrap();
        s2.send.stopped().await.ok();
        s.conn.close(0u32.into(), b"done");
        server.await.unwrap();

        // A kind the host does not accept fails at the handshake (on both sides).
        let h = host.clone();
        let refused = tokio::spawn(async move { h.accept().await.map(|_| ()) });
        assert!(client.open(ticket.addr, StreamKind::Ssh).await.is_err());
        assert!(refused.await.unwrap().is_err());
        client.close().await;
        host.close().await;
    }
}
