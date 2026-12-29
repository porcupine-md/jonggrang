//! [`Client`]: pair with a host and connect to it; [`Session`]: the open
//! streams to one host.

use std::net::SocketAddr;
use std::time::Duration;

use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, RelayMode, RelayUrl};
use jonggrang_sdk_core::StreamKind;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

use crate::device::{now, DeviceKey, Machine, Ticket};
use crate::error::{close, dial_error, Error, Result};
use crate::lite::{self, LiteAddr, LiteConn};
use crate::operator::Operator;
use crate::terminal::{TermOptions, Terminal};
use crate::wire;

/// ALPNs of protocol 1.
pub(crate) const ALPN_PAIR: &[u8] = b"jonggrang/pair/1";
pub(crate) const ALPN_TERM: &[u8] = b"jonggrang/term/1";

/// How long a dial may take before the host counts as unreachable.
pub const DIAL_TIMEOUT: Duration = Duration::from_secs(20);

/// Which relays the client endpoint uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Relays {
    /// The relays the host's ticket names (none: direct addresses only).
    #[default]
    FromTicket,
    /// n0's public relays.
    Public,
    /// These relays.
    Custom(Vec<RelayUrl>),
    /// No relay: direct addresses only (LAN, tests).
    Disabled,
}

/// A jonggrang client device: its key and how it binds its endpoint.
///
/// ```no_run
/// # async fn demo() -> jonggrang_sdk::Result<()> {
/// use jonggrang_sdk::{Client, FileStore};
/// let store = FileStore::jonggrang_default()?;
/// let client = Client::new(store.load_or_create_key()?);
/// let session = client.connect(&store.machine("work")?).await?;
/// let board = session.operator().await?.team_status().await?;
/// println!("{board:#}");
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct Client {
    key: DeviceKey,
    relays: Relays,
    bind_addr: Option<SocketAddr>,
    name: String,
}

/// The host's answer to a pairing request.
pub use jonggrang_sdk_core::PairReply;
use jonggrang_sdk_core::PairRequest;

impl Client {
    /// A client with this device key (see [`crate::FileStore`]).
    pub fn new(key: DeviceKey) -> Self {
        Client {
            key,
            relays: Relays::default(),
            bind_addr: None,
            name: "jonggrang-sdk".into(),
        }
    }

    /// Which relays to use (default: the ones in the host's ticket).
    pub fn with_relays(mut self, relays: Relays) -> Self {
        self.relays = relays;
        self
    }

    /// Bind the local UDP socket here (default: all interfaces, any port).
    pub fn with_bind_addr(mut self, addr: SocketAddr) -> Self {
        self.bind_addr = Some(addr);
        self
    }

    /// The `clientInfo.name` the operator server sees (default
    /// `jonggrang-sdk`). The host logs and confirms with the device's
    /// paired name whatever this says.
    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// This device's key.
    pub fn key(&self) -> &DeviceKey {
        &self.key
    }

    /// This device's id (what the host allowlists).
    pub fn device_id(&self) -> String {
        self.key.device_id()
    }

    async fn bind(&self, ticket: &Ticket) -> Result<Endpoint> {
        let relay = match &self.relays {
            Relays::FromTicket => {
                let urls: Vec<RelayUrl> = ticket.addr().relay_urls().cloned().collect();
                if urls.is_empty() {
                    RelayMode::Disabled
                } else {
                    RelayMode::custom(urls)
                }
            }
            Relays::Public => RelayMode::Default,
            Relays::Custom(urls) => RelayMode::custom(urls.iter().cloned()),
            Relays::Disabled => RelayMode::Disabled,
        };
        let mut b = Endpoint::builder(presets::Minimal)
            .secret_key(self.key.secret())
            .relay_mode(relay);
        if let Some(addr) = self.bind_addr {
            b = b
                .clear_ip_transports()
                .bind_addr(addr)
                .map_err(|e| Error::Invalid(format!("bind address {addr}: {e}")))?;
        }
        b.bind()
            .await
            .map_err(|e| Error::Io(std::io::Error::other(format!("binding the endpoint: {e}"))))
    }

    /// Pairs this device with the host of `ticket`, using the one-time
    /// `code` that `jonggrang tunnel pair` printed there (case, dashes and
    /// spaces ignored). Waits until someone on the host approves (up to the
    /// host's approval timeout). `device_name` is what the host shows and
    /// logs. Returns the [`Machine`] to save (e.g.
    /// [`crate::FileStore::save_machine`]) and later [`Client::connect`] to.
    pub async fn pair(&self, ticket: &Ticket, code: &str, device_name: &str) -> Result<Machine> {
        let ep = self.bind(ticket).await?;
        let r = self.pair_on(&ep, ticket, code, device_name).await;
        ep.close().await;
        r
    }

    async fn pair_on(
        &self,
        ep: &Endpoint,
        ticket: &Ticket,
        code: &str,
        device_name: &str,
    ) -> Result<Machine> {
        let conn = dial(ep, ticket, ALPN_PAIR).await?;
        let (send, recv) = open(&conn).await?;
        let conn = Conn::Iroh(conn);
        let reply = exchange_pair(&conn, Box::new(send), Box::new(recv), code, device_name).await;
        conn.close(close::DONE, "paired");
        let id = ticket.host_id();
        machine_from(reply?, id, ticket.encode(), "iroh")
    }

    /// Pairs this device with a host over the lite transport (plain TCP or
    /// WebSocket on a LAN or VPN, no iroh): `addr` and `host_id` are what
    /// `jonggrang tunnel pair --lite` printed with the one-time `code`.
    /// The returned [`Machine`] has `transport: "lite"` and keeps the
    /// address in its `ticket` field; [`Client::connect`] dials it over
    /// lite. The host must run `jonggrang tunnel up --lite`.
    pub async fn pair_lite(
        &self,
        addr: &LiteAddr,
        host_id: &str,
        code: &str,
        device_name: &str,
    ) -> Result<Machine> {
        let host = lite::host_key(host_id)?;
        let (lc, r, mut w) =
            lite::dial(&self.key, &host, addr, StreamKind::Pair, DIAL_TIMEOUT).await?;
        let conn = Conn::Lite(lc);
        if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut w, wire::STREAM_HEADER).await {
            return Err(conn.error(Error::Closed(e.to_string())).await);
        }
        let reply = exchange_pair(&conn, Box::new(w), Box::new(r), code, device_name).await;
        conn.close(close::DONE, "paired");
        let id = iroh::EndpointId::from_bytes(&host)
            .map(|k| k.to_string())
            .unwrap_or_else(|_| host_id.trim().to_string());
        machine_from(reply?, id, addr.to_string(), "lite")
    }

    /// A session with a paired host. Binds this device's endpoint; streams
    /// are dialled when you open them ([`Session::operator`],
    /// [`Session::terminal`]), so refusals show up there.
    /// A machine with `transport: "lite"` is dialled over lite (see
    /// [`Client::pair_lite`]).
    pub async fn connect(&self, machine: &Machine) -> Result<Session> {
        if machine.is_lite() {
            return self.connect_lite(&machine.lite_addr()?, &machine.id);
        }
        self.connect_ticket(&machine.ticket()?).await
    }

    /// A session with a host over the lite transport, by its address and
    /// host id. Nothing is dialled until a stream is opened.
    pub fn connect_lite(&self, addr: &LiteAddr, host_id: &str) -> Result<Session> {
        Ok(Session {
            target: Target::Lite {
                key: self.key.clone(),
                addr: addr.clone(),
                host: lite::host_key(host_id)?,
            },
            client_name: self.name.clone(),
        })
    }

    /// As [`Client::connect`], with only a ticket.
    pub async fn connect_ticket(&self, ticket: &Ticket) -> Result<Session> {
        let ep = self.bind(ticket).await?;
        Ok(Session {
            target: Target::Iroh {
                ep,
                ticket: ticket.clone(),
            },
            client_name: self.name.clone(),
        })
    }
}

/// One host, from this device: open its operator API and its terminal.
/// Each [`Session::operator`] and [`Session::terminal`] is its own
/// connection (one stream kind per connection); drop them or call
/// [`Session::close`] when done. Over iroh or the lite transport, as the
/// [`Machine`] says; the lite transport serves only the operator stream.
#[derive(Debug, Clone)]
pub struct Session {
    target: Target,
    client_name: String,
}

// One per session, built once: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
enum Target {
    Iroh {
        ep: Endpoint,
        ticket: Ticket,
    },
    Lite {
        key: DeviceKey,
        addr: LiteAddr,
        host: [u8; 32],
    },
}

impl Session {
    /// The host's ticket (`None` over the lite transport).
    pub fn ticket(&self) -> Option<&Ticket> {
        match &self.target {
            Target::Iroh { ticket, .. } => Some(ticket),
            Target::Lite { .. } => None,
        }
    }

    /// The host's lite address (`None` over iroh).
    pub fn lite_addr(&self) -> Option<&LiteAddr> {
        match &self.target {
            Target::Lite { addr, .. } => Some(addr),
            Target::Iroh { .. } => None,
        }
    }

    /// How this session reaches the host: `iroh` or `lite`.
    pub fn transport(&self) -> &'static str {
        match &self.target {
            Target::Iroh { .. } => "iroh",
            Target::Lite { .. } => "lite",
        }
    }

    /// Opens a stream of `kind` with its header written.
    async fn stream(&self, kind: StreamKind) -> Result<(Conn, StreamWrite, StreamRead)> {
        match &self.target {
            Target::Iroh { ep, ticket } => {
                let conn = dial(ep, ticket, kind.alpn()).await?;
                let (send, recv) = open(&conn).await?;
                Ok((Conn::Iroh(conn), Box::new(send), Box::new(recv)))
            }
            Target::Lite { key, addr, host } => {
                let (lc, r, mut w) = lite::dial(key, host, addr, kind, DIAL_TIMEOUT).await?;
                let conn = Conn::Lite(lc);
                if let Err(e) =
                    tokio::io::AsyncWriteExt::write_all(&mut w, wire::STREAM_HEADER).await
                {
                    return Err(conn.error(Error::Closed(e.to_string())).await);
                }
                Ok((conn, Box::new(w), Box::new(r)))
            }
        }
    }

    /// Opens an operator stream and initialises it (MCP `initialize`).
    /// The host runs a fresh operator server for it in this device's mode.
    pub async fn operator(&self) -> Result<Operator> {
        let (conn, send, recv) = self.stream(StreamKind::Operator).await?;
        Operator::start(conn, send, recv, &self.client_name).await
    }

    /// Opens a terminal of `cols` × `rows` on the host's candi (the session
    /// `jonggrang attach` picks). Needs mode control or full, and iroh.
    pub async fn terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        self.terminal_with(TermOptions::new(cols, rows)).await
    }

    /// As [`Session::terminal`], with a candi session name and `$TERM`.
    pub async fn terminal_with(&self, opts: TermOptions) -> Result<Terminal> {
        crate::terminal::check(&opts)?;
        match &self.target {
            Target::Iroh { ep, ticket } => {
                let conn = dial(ep, ticket, ALPN_TERM).await?;
                let (send, recv) = open(&conn).await?;
                Terminal::start(conn, send, recv, &opts).await
            }
            Target::Lite { .. } => {
                // The host refuses term over lite in the handshake; ask it,
                // so the error carries its reason.
                let (conn, _, _) = self.stream(StreamKind::Term).await?;
                conn.close(close::DONE, "done");
                Err(Error::Refused(
                    "the term stream is not served on the lite transport".into(),
                ))
            }
        }
    }

    /// Closes every connection of this session (and the iroh endpoint).
    pub async fn close(&self) {
        if let Target::Iroh { ep, .. } = &self.target {
            let _ = tokio::time::timeout(Duration::from_secs(2), ep.close()).await;
        }
    }
}

/// A stream's read half, over either transport.
pub(crate) type StreamRead = Box<dyn AsyncRead + Send + Unpin>;
/// A stream's write half, over either transport.
pub(crate) type StreamWrite = Box<dyn AsyncWrite + Send + Unpin>;

/// One connection, over iroh or lite: close it, or ask why it closed.
#[derive(Debug, Clone)]
pub(crate) enum Conn {
    Iroh(Connection),
    Lite(LiteConn),
}

impl Conn {
    /// Closes the connection with a close code and reason.
    pub(crate) fn close(&self, code: u32, reason: &str) {
        match self {
            Conn::Iroh(c) => c.close(code.into(), reason.as_bytes()),
            Conn::Lite(l) => l.close(code, reason),
        }
    }

    /// The host's reason when it closed the connection, else `fallback`.
    pub(crate) async fn error(&self, fallback: Error) -> Error {
        match self {
            Conn::Iroh(c) => conn_error(c, fallback).await,
            Conn::Lite(l) => l.error(fallback).await,
        }
    }
}

/// Sends the pair request and reads the host's answer.
async fn exchange_pair(
    conn: &Conn,
    mut send: StreamWrite,
    recv: StreamRead,
    code: &str,
    device_name: &str,
) -> Result<PairReply> {
    let req = PairRequest {
        code: code.into(),
        name: device_name.into(),
    };
    if let Err(e) = wire::write_json(&mut send, &req).await {
        return Err(conn.error(Error::Closed(e.to_string())).await);
    }
    let mut r = BufReader::new(recv);
    match wire::read_json(&mut r).await {
        Ok(Some(reply)) => Ok(reply),
        Ok(None) => Err(conn
            .error(Error::Closed("no answer from the host".into()))
            .await),
        Err(e) => Err(conn.error(Error::Protocol(e.to_string())).await),
    }
}

/// The machine to save from a pair reply.
fn machine_from(reply: PairReply, id: String, ticket: String, transport: &str) -> Result<Machine> {
    if !reply.ok {
        return Err(Error::PairRefused(
            reply.error.unwrap_or_else(|| "no reason given".into()),
        ));
    }
    let mode = reply
        .mode
        .ok_or_else(|| Error::Protocol("pair reply without a mode".into()))?;
    Ok(Machine {
        name: id.chars().take(10).collect(),
        id,
        ticket,
        mode,
        added: now(),
        expires: reply.expires,
        transport: transport.into(),
    })
}

/// Dials `ticket` on `alpn`.
async fn dial(ep: &Endpoint, ticket: &Ticket, alpn: &[u8]) -> Result<Connection> {
    match tokio::time::timeout(DIAL_TIMEOUT, ep.connect(ticket.addr().clone(), alpn)).await {
        Ok(Ok(c)) => Ok(c),
        Ok(Err(e)) => Err(dial_error(format!(
            "dialling {}: {e}",
            String::from_utf8_lossy(alpn)
        ))),
        Err(_) => Err(Error::Unreachable(format!(
            "the host did not answer within {}s: is its tunnel daemon running (`jonggrang tunnel up`)?",
            DIAL_TIMEOUT.as_secs()
        ))),
    }
}

/// Opens a stream and writes the header.
async fn open(conn: &Connection) -> Result<(SendStream, RecvStream)> {
    let (mut send, recv) = match conn.open_bi().await {
        Ok(s) => s,
        Err(e) => return Err(conn_error(conn, Error::Closed(e.to_string())).await),
    };
    if let Err(e) = send.write_all(wire::STREAM_HEADER).await {
        return Err(conn_error(conn, Error::Closed(e.to_string())).await);
    }
    Ok((send, recv))
}

/// The host's reason when it closed `conn` (it refuses a stream kind by
/// closing the connection), else `fallback`.
pub(crate) async fn conn_error(conn: &Connection, fallback: Error) -> Error {
    let reason = match conn.close_reason() {
        Some(r) => Some(r),
        None => tokio::time::timeout(Duration::from_millis(500), conn.closed())
            .await
            .ok(),
    };
    match reason {
        Some(r) => Error::from_close(&r),
        None => fallback,
    }
}
