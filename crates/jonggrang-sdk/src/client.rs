//! [`Client`]: pair with a host and connect to it; [`Session`]: the open
//! streams to one host.

use std::net::SocketAddr;
use std::time::Duration;

use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
use iroh::{Endpoint, RelayMode, RelayUrl};
use serde::{Deserialize, Serialize};
use tokio::io::BufReader;

use crate::device::{now, DeviceKey, Machine, Mode, Ticket};
use crate::error::{close, dial_error, Error, Result};
use crate::operator::Operator;
use crate::terminal::{TermOptions, Terminal};
use crate::wire;

/// ALPNs of protocol 1.
pub(crate) const ALPN_PAIR: &[u8] = b"jonggrang/pair/1";
pub(crate) const ALPN_OPERATOR: &[u8] = b"jonggrang/operator/1";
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

/// The result of a successful pairing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
struct PairRequest<'a> {
    code: &'a str,
    name: &'a str,
}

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
        let (mut send, recv) = open(&conn).await?;
        let req = PairRequest {
            code,
            name: device_name,
        };
        if let Err(e) = wire::write_json(&mut send, &req).await {
            return Err(conn_error(&conn, Error::Closed(e.to_string())).await);
        }
        let mut r = BufReader::new(recv);
        let reply: Option<PairReply> = match wire::read_json(&mut r).await {
            Ok(r) => r,
            Err(e) => return Err(conn_error(&conn, Error::Protocol(e.to_string())).await),
        };
        let Some(reply) = reply else {
            return Err(conn_error(&conn, Error::Closed("no answer from the host".into())).await);
        };
        conn.close(close::DONE.into(), b"paired");
        if !reply.ok {
            return Err(Error::PairRefused(
                reply.error.unwrap_or_else(|| "no reason given".into()),
            ));
        }
        let mode = reply
            .mode
            .ok_or_else(|| Error::Protocol("pair reply without a mode".into()))?;
        let id = ticket.host_id();
        Ok(Machine {
            name: id.chars().take(10).collect(),
            id,
            ticket: ticket.encode(),
            mode,
            added: now(),
            expires: reply.expires,
            transport: "iroh".into(),
        })
    }

    /// A session with a paired host. Binds this device's endpoint; streams
    /// are dialled when you open them ([`Session::operator`],
    /// [`Session::terminal`]), so refusals show up there.
    pub async fn connect(&self, machine: &Machine) -> Result<Session> {
        self.connect_ticket(&machine.ticket()?).await
    }

    /// As [`Client::connect`], with only a ticket.
    pub async fn connect_ticket(&self, ticket: &Ticket) -> Result<Session> {
        let ep = self.bind(ticket).await?;
        Ok(Session {
            ep,
            ticket: ticket.clone(),
            client_name: self.name.clone(),
        })
    }
}

/// One host, from this device: open its operator API and its terminal.
/// Each [`Session::operator`] and [`Session::terminal`] is its own
/// connection (one ALPN per connection); drop them or call
/// [`Session::close`] when done.
#[derive(Debug, Clone)]
pub struct Session {
    ep: Endpoint,
    ticket: Ticket,
    client_name: String,
}

impl Session {
    /// The host's ticket.
    pub fn ticket(&self) -> &Ticket {
        &self.ticket
    }

    /// Opens an operator stream and initialises it (MCP `initialize`).
    /// The host runs a fresh operator server for it in this device's mode.
    pub async fn operator(&self) -> Result<Operator> {
        let conn = dial(&self.ep, &self.ticket, ALPN_OPERATOR).await?;
        let (send, recv) = open(&conn).await?;
        Operator::start(conn, send, recv, &self.client_name).await
    }

    /// Opens a terminal of `cols` × `rows` on the host's candi (the session
    /// `jonggrang attach` picks). Needs mode control or full.
    pub async fn terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        self.terminal_with(TermOptions::new(cols, rows)).await
    }

    /// As [`Session::terminal`], with a candi session name and `$TERM`.
    pub async fn terminal_with(&self, opts: TermOptions) -> Result<Terminal> {
        opts.check()?;
        let conn = dial(&self.ep, &self.ticket, ALPN_TERM).await?;
        let (send, recv) = open(&conn).await?;
        Terminal::start(conn, send, recv, &opts).await
    }

    /// Closes every connection of this session and the endpoint.
    pub async fn close(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ep.close()).await;
    }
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
