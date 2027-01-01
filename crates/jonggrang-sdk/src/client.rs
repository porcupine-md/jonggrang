//! [`Client`]: pair with a host and connect to it; [`Session`]: the open
//! streams to one host.

#[cfg(feature = "iroh")]
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[cfg(feature = "iroh")]
use iroh::endpoint::{presets, Connection, RecvStream, SendStream};
#[cfg(feature = "iroh")]
use iroh::{dns::DnsResolver, Endpoint, RelayMode};
use iroh_base::RelayUrl;
use jonggrang_sdk_core::{PairTarget, PairUri, StreamKind};
#[cfg(feature = "iroh")]
use rustls::crypto::CryptoProvider;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::Notify;

use crate::device::{now, DeviceKey, Machine, Ticket};
#[cfg(feature = "iroh")]
use crate::error::dial_error;
use crate::error::{close, Error, Result};
use crate::lite::{self, LiteAddr, LiteConn};
use crate::operator::Operator;
use crate::pane::{PaneOptions, PaneStream};
use crate::terminal::{TermOptions, TermSend, Terminal};
use crate::wire;

/// ALPNs of protocol 1.
#[cfg(feature = "iroh")]
pub(crate) const ALPN_PAIR: &[u8] = b"jonggrang/pair/1";

/// How long a dial may take before the host counts as unreachable.
pub const DIAL_TIMEOUT: Duration = Duration::from_secs(20);

/// Which relays the client endpoint uses (the iroh transport; the lite
/// transport has none).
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
    #[cfg_attr(not(feature = "iroh"), allow(dead_code))]
    relays: Relays,
    #[cfg(feature = "iroh")]
    bind_addr: Option<SocketAddr>,
    #[cfg(feature = "iroh")]
    crypto: Option<Arc<CryptoProvider>>,
    #[cfg(feature = "iroh")]
    dns: Option<DnsResolver>,
    #[cfg(feature = "iroh")]
    mdns: bool,
    /// Tests: make starting local network discovery fail, as a phone
    /// without the multicast entitlement or a network without multicast.
    #[cfg(all(test, feature = "mdns"))]
    mdns_fail: bool,
    name: String,
}

/// Where a pairing stands, reported to the callback of
/// [`Client::pair_with`], [`Client::pair_lite_with`] and
/// [`Client::pair_from_uri_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PairProgress {
    /// Dialling the host (once per address tried).
    Connecting,
    /// The request (code and device name) is written: someone on the host
    /// has to approve it.
    WaitingForApproval,
    /// The host approved: the [`Machine`] comes back next.
    Approved,
    /// The host refused (wrong or used code, denied), with its reason.
    Denied(String),
    /// The code or the approval wait timed out on the host, with its reason.
    Expired(String),
}

impl PairProgress {
    /// The progress for a refusal: `Expired` when the host's reason says
    /// `timed out` or `expired`, else `Denied`.
    fn refused(reason: &str) -> PairProgress {
        let r = reason.to_ascii_lowercase();
        if r.contains("timed out") || r.contains("expired") {
            PairProgress::Expired(reason.to_string())
        } else {
            PairProgress::Denied(reason.to_string())
        }
    }
}

/// Cancels a pairing in progress: clone it, pass it to a `pair_*_with`
/// call and [`PairCancel::cancel`] from anywhere. The connection is closed
/// with close code `DONE` ("pairing cancelled") and the call returns
/// [`Error::Cancelled`]. Cancelling before the call starts makes it return
/// at once.
#[derive(Debug, Clone, Default)]
pub struct PairCancel(Arc<CancelState>);

#[derive(Debug, Default)]
struct CancelState {
    fired: AtomicBool,
    notify: Notify,
}

impl PairCancel {
    /// A handle that has not fired.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancels every pairing this handle (or a clone) was passed to.
    pub fn cancel(&self) {
        self.0.fired.store(true, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }

    /// True once [`PairCancel::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.0.fired.load(Ordering::SeqCst)
    }

    /// Resolves when the handle fires.
    async fn cancelled(&self) {
        loop {
            // Created before the check, so a cancel in between still wakes it.
            let n = self.0.notify.notified();
            if self.is_cancelled() {
                return;
            }
            n.await;
        }
    }
}

/// The progress callback of the `pair_*_with` calls.
type OnProgress<'a> = &'a (dyn Fn(PairProgress) + Send + Sync);

/// The host's answer to a pairing request.
pub use jonggrang_sdk_core::PairReply;
use jonggrang_sdk_core::PairRequest;

impl Client {
    /// A client with this device key (see [`crate::FileStore`]).
    pub fn new(key: DeviceKey) -> Self {
        Client {
            key,
            relays: Relays::default(),
            #[cfg(feature = "iroh")]
            bind_addr: None,
            #[cfg(feature = "iroh")]
            crypto: None,
            #[cfg(feature = "iroh")]
            dns: None,
            #[cfg(feature = "iroh")]
            mdns: true,
            #[cfg(all(test, feature = "mdns"))]
            mdns_fail: false,
            name: "jonggrang-sdk".into(),
        }
    }

    /// Which relays to use (default: the ones in the host's ticket).
    pub fn with_relays(mut self, relays: Relays) -> Self {
        self.relays = relays;
        self
    }

    /// The TLS crypto provider of the iroh endpoint (QUIC and the relays).
    /// Default: ring with feature `tls-ring` and on x86, x86_64, Apple,
    /// Windows and Android; the pure-Rust provider with `tls-rustcrypto`
    /// (on any target) and with `tls-auto` elsewhere. Without a provider
    /// (feature `iroh` alone, off those targets) this is required. Its TLS 1.3
    /// AES-128-GCM suite must support QUIC (`quic: Some`).
    #[cfg(feature = "iroh")]
    pub fn with_crypto_provider(mut self, provider: Arc<CryptoProvider>) -> Self {
        self.crypto = Some(provider);
        self
    }

    /// The DNS resolver of the iroh endpoint (relay names and host
    /// discovery). Default: iroh's, from the system configuration; on
    /// ESP-IDF, where there is none to read, pass
    /// `DnsResolver::custom(..)` over the platform's `getaddrinfo`.
    #[cfg(feature = "iroh")]
    pub fn with_dns_resolver(mut self, resolver: DnsResolver) -> Self {
        self.dns = Some(resolver);
        self
    }

    /// Local network discovery (default on): look the host up on the LAN
    /// by its endpoint id (iroh's mDNS-like `irohv1` service), so a paired
    /// device still finds it when the ticket's addresses are stale and
    /// there is no internet. The client only listens; it announces
    /// nothing. Needs the `mdns` feature (in the default set); without it
    /// this does nothing. Turn it off on networks you do not trust.
    #[cfg(feature = "iroh")]
    pub fn with_mdns(mut self, on: bool) -> Self {
        self.mdns = on;
        self
    }

    /// Whether local network discovery is used: [`Client::with_mdns`] and
    /// the `mdns` feature both on.
    #[cfg(feature = "iroh")]
    pub fn mdns(&self) -> bool {
        self.mdns && cfg!(feature = "mdns")
    }

    /// Bind the local UDP socket here (default: all interfaces, any port).
    #[cfg(feature = "iroh")]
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

    /// The endpoint builder with this client's crypto provider.
    #[cfg(feature = "iroh")]
    fn builder(&self) -> Result<iroh::endpoint::Builder> {
        if let Some(p) = &self.crypto {
            return Ok(Endpoint::builder(presets::Empty).crypto_provider(p.clone()));
        }
        // ring: tls-ring, or a ring target (iroh gets ring there, see
        // Cargo.toml) unless tls-rustcrypto asks for the pure-Rust provider.
        #[cfg(any(
            feature = "tls-ring",
            all(
                not(feature = "tls-rustcrypto"),
                any(
                    target_arch = "x86_64",
                    target_arch = "x86",
                    target_vendor = "apple",
                    target_os = "windows",
                    target_os = "android"
                )
            )
        ))]
        return Ok(Endpoint::builder(presets::Minimal));
        #[cfg(all(
            not(any(
                feature = "tls-ring",
                all(
                    not(feature = "tls-rustcrypto"),
                    any(
                        target_arch = "x86_64",
                        target_arch = "x86",
                        target_vendor = "apple",
                        target_os = "windows",
                        target_os = "android"
                    )
                )
            )),
            any(feature = "tls-rustcrypto", feature = "tls-auto")
        ))]
        return Ok(Endpoint::builder(presets::Empty)
            .crypto_provider(Arc::new(crate::rustcrypto::provider())));
        #[cfg(not(any(
            feature = "tls-ring",
            feature = "tls-rustcrypto",
            feature = "tls-auto",
            target_arch = "x86_64",
            target_arch = "x86",
            target_vendor = "apple",
            target_os = "windows",
            target_os = "android"
        )))]
        Err(Error::Invalid(
            "no TLS crypto provider: enable jonggrang-sdk's tls-auto, tls-ring or tls-rustcrypto \
             feature, or pass one with Client::with_crypto_provider"
                .into(),
        ))
    }

    #[cfg(feature = "iroh")]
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
        let mut b = self
            .builder()?
            .secret_key(self.key.secret())
            .relay_mode(relay);
        if let Some(dns) = &self.dns {
            b = b.dns_resolver(dns.clone());
        }
        if let Some(addr) = self.bind_addr {
            b = b
                .clear_ip_transports()
                .bind_addr(addr)
                .map_err(|e| Error::Invalid(format!("bind address {addr}: {e}")))?;
        }
        let ep = b.bind().await.map_err(|e| {
            Error::from(std::io::Error::other(format!("binding the endpoint: {e}")))
        })?;
        #[cfg(feature = "mdns")]
        if self.mdns {
            self.add_mdns(&ep);
        }
        Ok(ep)
    }

    /// Starts local network discovery on `ep`. Best effort: it only logs
    /// when it cannot start (no multicast on the network, a failed
    /// multicast join, an iOS app without the multicast entitlement) and
    /// the endpoint keeps the ticket's addresses, the relays and DNS. It
    /// never fails [`Client::connect`] or [`Client::pair`].
    #[cfg(feature = "mdns")]
    fn add_mdns(&self, ep: &Endpoint) {
        let services = match ep.address_lookup() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("local network discovery (mdns) off: {e}");
                return;
            }
        };
        #[cfg(test)]
        if self.mdns_fail {
            tracing::warn!("local network discovery (mdns) off: forced failure (test)");
            return;
        }
        match iroh_mdns_address_lookup::MdnsAddressLookup::builder()
            .advertise(false)
            .build(ep.id())
        {
            Ok(m) => {
                services.add(m);
            }
            Err(e) => tracing::warn!("local network discovery (mdns) off: {e}"),
        }
    }

    /// Pairs this device with the host of `ticket`, using the one-time
    /// `code` that `jonggrang tunnel pair` printed there (case, dashes and
    /// spaces ignored). Waits until someone on the host approves (up to the
    /// host's approval timeout). `device_name` is what the host shows and
    /// logs. Returns the [`Machine`] to save (e.g.
    /// [`crate::FileStore::save_machine`]) and later [`Client::connect`] to.
    /// [`Client::pair_with`] reports progress and can be cancelled.
    #[cfg(feature = "iroh")]
    pub async fn pair(&self, ticket: &Ticket, code: &str, device_name: &str) -> Result<Machine> {
        self.pair_with(ticket, code, device_name, &|_| {}, &PairCancel::new())
            .await
    }

    /// As [`Client::pair`], calling `progress` as the pairing moves on
    /// ([`PairProgress`]) and stopping with [`Error::Cancelled`] when
    /// `cancel` fires.
    ///
    /// ```no_run
    /// # async fn demo(client: jonggrang_sdk::Client, t: jonggrang_sdk::Ticket) {
    /// use jonggrang_sdk::{PairCancel, PairProgress};
    /// let cancel = PairCancel::new();
    /// let on = |p: PairProgress| println!("{p:?}");
    /// let r = client.pair_with(&t, "ABCD-EFGH", "my phone", &on, &cancel).await;
    /// # }
    /// ```
    #[cfg(feature = "iroh")]
    pub async fn pair_with(
        &self,
        ticket: &Ticket,
        code: &str,
        device_name: &str,
        progress: OnProgress<'_>,
        cancel: &PairCancel,
    ) -> Result<Machine> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        progress(PairProgress::Connecting);
        let ep = self.bind(ticket).await?;
        let r = self
            .pair_on(&ep, ticket, code, device_name, progress, cancel)
            .await;
        ep.close().await;
        r
    }

    #[cfg(feature = "iroh")]
    async fn pair_on(
        &self,
        ep: &Endpoint,
        ticket: &Ticket,
        code: &str,
        device_name: &str,
        progress: OnProgress<'_>,
        cancel: &PairCancel,
    ) -> Result<Machine> {
        let conn = tokio::select! {
            c = dial(ep, ticket, ALPN_PAIR) => c?,
            _ = cancel.cancelled() => return Err(Error::Cancelled),
        };
        let (send, recv) = open(&conn).await?;
        let conn = Conn::Iroh(conn);
        let reply = exchange_pair(
            &conn,
            Box::new(send),
            Box::new(recv),
            code,
            device_name,
            progress,
            cancel,
        )
        .await;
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
        self.pair_lite_with(
            addr,
            host_id,
            code,
            device_name,
            &|_| {},
            &PairCancel::new(),
        )
        .await
    }

    /// As [`Client::pair_lite`], with progress and cancel (see
    /// [`Client::pair_with`]).
    pub async fn pair_lite_with(
        &self,
        addr: &LiteAddr,
        host_id: &str,
        code: &str,
        device_name: &str,
        progress: OnProgress<'_>,
        cancel: &PairCancel,
    ) -> Result<Machine> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let host = lite::host_key(host_id)?;
        progress(PairProgress::Connecting);
        let (lc, r, mut w) = tokio::select! {
            d = lite::dial(&self.key, &host, addr, StreamKind::Pair, DIAL_TIMEOUT) => d?,
            _ = cancel.cancelled() => return Err(Error::Cancelled),
        };
        let conn = Conn::Lite(lc);
        if let Err(e) = tokio::io::AsyncWriteExt::write_all(&mut w, wire::STREAM_HEADER).await {
            return Err(conn.error(Error::Closed(e.to_string())).await);
        }
        let reply = exchange_pair(
            &conn,
            Box::new(w),
            Box::new(r),
            code,
            device_name,
            progress,
            cancel,
        )
        .await;
        if !matches!(reply, Err(Error::Cancelled)) {
            conn.close(close::DONE, "paired");
        }
        let id = iroh_base::EndpointId::from_bytes(&host)
            .map(|k| k.to_string())
            .unwrap_or_else(|_| host_id.trim().to_string());
        machine_from(reply?, id, addr.to_string(), "lite")
    }

    /// Pairs over lite with the first of `addrs` that answers (moving on
    /// only while one is unreachable: the code is one-time, so a refusal
    /// ends it).
    async fn pair_lite_any(
        &self,
        addrs: &[String],
        host: &str,
        code: &str,
        device_name: &str,
        progress: OnProgress<'_>,
        cancel: &PairCancel,
    ) -> Result<Machine> {
        let mut last = None;
        for a in addrs {
            let addr: LiteAddr = match a.parse() {
                Ok(a) => a,
                Err(e) => {
                    last = Some(e);
                    continue;
                }
            };
            match self
                .pair_lite_with(&addr, host, code, device_name, progress, cancel)
                .await
            {
                Err(e @ Error::Unreachable(_)) => last = Some(e),
                r => return r,
            }
        }
        Err(last.unwrap_or_else(|| Error::Invalid("pairing URI without an address".into())))
    }

    /// Pairs with the host a pairing URI names: the `jonggrang://pair?…`
    /// text of the QR code `jonggrang tunnel pair` shows (docs/protocol.md,
    /// "Pairing URI"). An iroh URI pairs as [`Client::pair`]; a lite one as
    /// [`Client::pair_lite`], trying its TCP addresses, then its WebSocket
    /// URLs, in order, moving on only while one is unreachable (the code is
    /// one-time, so a refusal ends it). An iroh URI's lite addresses
    /// (`addr`, `ws`) are kept in [`Machine::lite`]; they pair instead when
    /// the host is unreachable over iroh or this crate has no `iroh`
    /// feature (the machine is still saved as an iroh one).
    pub async fn pair_from_uri(&self, uri: &str, device_name: &str) -> Result<Machine> {
        self.pair_from_uri_with(uri, device_name, &|_| {}, &PairCancel::new())
            .await
    }

    /// As [`Client::pair_from_uri`], with progress and cancel (see
    /// [`Client::pair_with`]).
    pub async fn pair_from_uri_with(
        &self,
        uri: &str,
        device_name: &str,
        progress: OnProgress<'_>,
        cancel: &PairCancel,
    ) -> Result<Machine> {
        let u = PairUri::parse(uri).map_err(|e| Error::Invalid(e.to_string()))?;
        match u.target {
            PairTarget::Iroh { ticket, addrs, ws } => {
                let t: Ticket = ticket.parse()?;
                let lite: Vec<String> = addrs.into_iter().chain(ws).collect();
                #[cfg(feature = "iroh")]
                let r = match self
                    .pair_with(&t, &u.code, device_name, progress, cancel)
                    .await
                {
                    Err(Error::Unreachable(m)) if !lite.is_empty() => self
                        .pair_lite_any(&lite, &t.host_id(), &u.code, device_name, progress, cancel)
                        .await
                        .map_err(|e| match e {
                            Error::Unreachable(l) => Error::Unreachable(format!("{m}; lite: {l}")),
                            e => e,
                        }),
                    r => r,
                };
                #[cfg(not(feature = "iroh"))]
                let r = if lite.is_empty() {
                    Err(Error::Invalid(
                        "this pairing URI names an iroh host without lite addresses: it needs \
                         an iroh client (the `iroh` feature)"
                            .into(),
                    ))
                } else {
                    self.pair_lite_any(&lite, &t.host_id(), &u.code, device_name, progress, cancel)
                        .await
                };
                let mut m = r?;
                m.ticket = t.encode();
                m.transport = "iroh".into();
                m.lite = lite;
                Ok(m)
            }
            PairTarget::Lite { host, addrs, ws } => {
                let all: Vec<String> = addrs.into_iter().chain(ws).collect();
                let mut m = self
                    .pair_lite_any(&all, &host, &u.code, device_name, progress, cancel)
                    .await?;
                m.lite = all.into_iter().filter(|a| *a != m.ticket).collect();
                Ok(m)
            }
        }
    }

    /// A session with a paired host. Binds this device's endpoint; streams
    /// are dialled when you open them ([`Session::operator`],
    /// [`Session::terminal`]), so refusals show up there.
    /// A machine with `transport: "lite"` is dialled over lite (see
    /// [`Client::pair_lite`]).
    pub async fn connect(&self, machine: &Machine) -> Result<Session> {
        let lite = machine.lite_addrs();
        if machine.is_lite() {
            if lite.is_empty() {
                machine.lite_addr()?;
            }
            return self.connect_lite_any(lite, &machine.id);
        }
        #[cfg(feature = "iroh")]
        {
            let mut s = self.connect_ticket(&machine.ticket()?).await?;
            if let (Target::Iroh { fallback, .. }, false) = (&mut s.target, lite.is_empty()) {
                // A host id that is no lite key leaves iroh only.
                if let Ok(host) = lite::host_key(&machine.id) {
                    *fallback = Some(LiteFallback {
                        key: self.key.clone(),
                        host,
                        addrs: lite,
                        prefer: Arc::new(AtomicBool::new(false)),
                    });
                }
            }
            Ok(s)
        }
        #[cfg(not(feature = "iroh"))]
        {
            if !lite.is_empty() {
                return self.connect_lite_any(lite, &machine.id);
            }
            Err(Error::Invalid(format!(
                "{} is an iroh host without lite addresses: jonggrang-sdk was built without the \
                 iroh feature",
                machine.name
            )))
        }
    }

    /// A session with a host over the lite transport, by its address and
    /// host id. Nothing is dialled until a stream is opened.
    pub fn connect_lite(&self, addr: &LiteAddr, host_id: &str) -> Result<Session> {
        self.connect_lite_any(vec![addr.clone()], host_id)
    }

    /// A lite session that tries `addrs` in order on each stream.
    fn connect_lite_any(&self, addrs: Vec<LiteAddr>, host_id: &str) -> Result<Session> {
        Ok(Session {
            target: Target::Lite {
                key: self.key.clone(),
                addrs,
                host: lite::host_key(host_id)?,
            },
            client_name: self.name.clone(),
        })
    }

    /// As [`Client::connect`], with only a ticket.
    #[cfg(feature = "iroh")]
    pub async fn connect_ticket(&self, ticket: &Ticket) -> Result<Session> {
        let ep = self.bind(ticket).await?;
        Ok(Session {
            target: Target::Iroh {
                ep,
                ticket: ticket.clone(),
                fallback: None,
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
    #[cfg(feature = "iroh")]
    Iroh {
        ep: Endpoint,
        ticket: Ticket,
        /// The machine's lite addresses, tried when iroh is unreachable.
        fallback: Option<LiteFallback>,
    },
    Lite {
        key: DeviceKey,
        /// Tried in order while unreachable.
        addrs: Vec<LiteAddr>,
        host: [u8; 32],
    },
}

/// The lite addresses of an iroh machine ([`Machine::lite`]).
#[cfg(feature = "iroh")]
#[derive(Debug, Clone)]
struct LiteFallback {
    key: DeviceKey,
    host: [u8; 32],
    addrs: Vec<LiteAddr>,
    /// Set once iroh was unreachable and lite answered: later streams of
    /// this session go straight to lite.
    prefer: Arc<AtomicBool>,
}

/// A dialled stream: an iroh connection (streams not open yet) or a lite
/// stream with its header written.
#[cfg(feature = "iroh")]
enum Dialed {
    Iroh(Connection),
    Lite(Conn, StreamWrite, StreamRead),
}

/// Opens a lite stream of `kind` on the first of `addrs` that answers.
async fn lite_stream(
    key: &DeviceKey,
    host: &[u8; 32],
    addrs: &[LiteAddr],
    kind: StreamKind,
) -> Result<(Conn, StreamWrite, StreamRead)> {
    let mut last = None;
    for addr in addrs {
        match lite::dial(key, host, addr, kind, DIAL_TIMEOUT).await {
            Ok((lc, r, mut w)) => {
                let conn = Conn::Lite(lc);
                if let Err(e) =
                    tokio::io::AsyncWriteExt::write_all(&mut w, wire::STREAM_HEADER).await
                {
                    return Err(conn.error(Error::Closed(e.to_string())).await);
                }
                return Ok((conn, Box::new(w), Box::new(r)));
            }
            Err(e @ Error::Unreachable(_)) => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| Error::Invalid("no lite address".into())))
}

/// Dials `kind` over iroh, or over the fallback's lite addresses when iroh
/// is unreachable (or was, earlier in this session).
#[cfg(feature = "iroh")]
async fn dial_or_fallback(
    ep: &Endpoint,
    ticket: &Ticket,
    fallback: &Option<LiteFallback>,
    kind: StreamKind,
) -> Result<Dialed> {
    if let Some(f) = fallback
        .as_ref()
        .filter(|f| f.prefer.load(Ordering::SeqCst))
    {
        let (c, w, r) = lite_stream(&f.key, &f.host, &f.addrs, kind).await?;
        return Ok(Dialed::Lite(c, w, r));
    }
    match (dial(ep, ticket, kind.alpn()).await, fallback) {
        (Ok(c), _) => Ok(Dialed::Iroh(c)),
        (Err(Error::Unreachable(m)), Some(f)) => {
            match lite_stream(&f.key, &f.host, &f.addrs, kind).await {
                Ok((c, w, r)) => {
                    f.prefer.store(true, Ordering::SeqCst);
                    Ok(Dialed::Lite(c, w, r))
                }
                Err(Error::Unreachable(l)) => Err(Error::Unreachable(format!("{m}; lite: {l}"))),
                Err(e) => Err(e),
            }
        }
        (Err(e), _) => Err(e),
    }
}

impl Session {
    /// The host's ticket (`None` over the lite transport).
    pub fn ticket(&self) -> Option<&Ticket> {
        match &self.target {
            #[cfg(feature = "iroh")]
            Target::Iroh { ticket, .. } => Some(ticket),
            Target::Lite { .. } => None,
        }
    }

    /// The host's (first) lite address: `None` over iroh, unless the
    /// session fell back to the machine's lite addresses.
    pub fn lite_addr(&self) -> Option<&LiteAddr> {
        match &self.target {
            Target::Lite { addrs, .. } => addrs.first(),
            #[cfg(feature = "iroh")]
            Target::Iroh { fallback, .. } => fallback
                .as_ref()
                .filter(|f| f.prefer.load(Ordering::SeqCst))
                .and_then(|f| f.addrs.first()),
        }
    }

    /// How this session reaches the host: `iroh` or `lite` (also for an
    /// iroh machine once iroh was unreachable and its lite addresses
    /// answered).
    pub fn transport(&self) -> &'static str {
        match &self.target {
            #[cfg(feature = "iroh")]
            Target::Iroh { fallback, .. } => {
                if fallback
                    .as_ref()
                    .is_some_and(|f| f.prefer.load(Ordering::SeqCst))
                {
                    "lite"
                } else {
                    "iroh"
                }
            }
            Target::Lite { .. } => "lite",
        }
    }

    /// Opens a stream of `kind` with its header written.
    async fn stream(&self, kind: StreamKind) -> Result<(Conn, StreamWrite, StreamRead)> {
        match &self.target {
            #[cfg(feature = "iroh")]
            Target::Iroh {
                ep,
                ticket,
                fallback,
            } => match dial_or_fallback(ep, ticket, fallback, kind).await? {
                Dialed::Iroh(conn) => {
                    let (send, recv) = open(&conn).await?;
                    Ok((Conn::Iroh(conn), Box::new(send), Box::new(recv)))
                }
                Dialed::Lite(c, w, r) => Ok((c, w, r)),
            },
            Target::Lite { key, addrs, host } => lite_stream(key, host, addrs, kind).await,
        }
    }

    /// Opens an operator stream and initialises it (MCP `initialize`).
    /// The host runs a fresh operator server for it in this device's mode.
    pub async fn operator(&self) -> Result<Operator> {
        let (conn, send, recv) = self.stream(StreamKind::Operator).await?;
        Operator::start(conn, send, recv, &self.client_name).await
    }

    /// Watches one candi pane (its id from the operator's `pane_list`): a
    /// [`crate::PaneEvent::Snapshot`], then its raw output, resizes and exit.
    /// Viewing only (any mode): send input with the operator's `pane_send`
    /// / `pane_keys`; watching never resizes the pane. The host checks
    /// that the pane is in its tunnel's scope ([`Error::Refused`] if not).
    pub async fn pane_stream(&self, pane_id: &str) -> Result<PaneStream> {
        self.pane_stream_with(PaneOptions::new(pane_id)).await
    }

    /// As [`Session::pane_stream`], with the snapshot's scrollback size
    /// (`PaneOptions::new(id).scrollback_lines(n)`).
    pub async fn pane_stream_with(&self, opts: PaneOptions) -> Result<PaneStream> {
        if !PaneOptions::valid_pane(&opts.pane) {
            return Err(Error::Invalid(format!("pane id {:?}", opts.pane)));
        }
        let (conn, send, recv) = self.stream(StreamKind::Pane).await?;
        PaneStream::start(conn, send, recv, &opts).await
    }

    /// Opens a terminal of `cols` × `rows` on the host's candi (the session
    /// `jonggrang attach` picks), over iroh or lite. Needs mode control or
    /// full.
    pub async fn terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        self.terminal_with(TermOptions::new(cols, rows)).await
    }

    /// As [`Session::terminal`], with a candi session name and `$TERM`.
    pub async fn terminal_with(&self, opts: TermOptions) -> Result<Terminal> {
        crate::terminal::check(&opts)?;
        match &self.target {
            #[cfg(feature = "iroh")]
            Target::Iroh {
                ep,
                ticket,
                fallback,
            } => match dial_or_fallback(ep, ticket, fallback, StreamKind::Term).await? {
                Dialed::Iroh(conn) => {
                    let (send, recv) = open(&conn).await?;
                    Terminal::start(
                        Conn::Iroh(conn),
                        TermSend::Iroh(send),
                        Box::new(recv),
                        &opts,
                    )
                    .await
                }
                Dialed::Lite(conn, send, recv) => {
                    Terminal::start(conn, TermSend::Lite(send), recv, &opts).await
                }
            },
            Target::Lite { .. } => {
                let (conn, send, recv) = self.stream(StreamKind::Term).await?;
                Terminal::start(conn, TermSend::Lite(send), recv, &opts).await
            }
        }
    }

    /// Closes every connection of this session (and the iroh endpoint).
    pub async fn close(&self) {
        #[cfg(feature = "iroh")]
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
    #[cfg(feature = "iroh")]
    Iroh(Connection),
    Lite(LiteConn),
    /// A local operator server in a child process.
    #[cfg(feature = "stdio")]
    Stdio(crate::stdio::StdioConn),
}

impl Conn {
    /// Closes the connection with a close code and reason.
    pub(crate) fn close(&self, code: u32, reason: &str) {
        match self {
            #[cfg(feature = "iroh")]
            Conn::Iroh(c) => c.close(code.into(), reason.as_bytes()),
            Conn::Lite(l) => l.close(code, reason),
            #[cfg(feature = "stdio")]
            Conn::Stdio(c) => {
                let _ = (code, reason);
                c.close()
            }
        }
    }

    /// The host's reason when it closed the connection, else `fallback`.
    pub(crate) async fn error(&self, fallback: Error) -> Error {
        match self {
            #[cfg(feature = "iroh")]
            Conn::Iroh(c) => conn_error(c, fallback).await,
            Conn::Lite(l) => l.error(fallback).await,
            #[cfg(feature = "stdio")]
            Conn::Stdio(c) => c.error(fallback).await,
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
    progress: OnProgress<'_>,
    cancel: &PairCancel,
) -> Result<PairReply> {
    let req = PairRequest {
        code: code.into(),
        name: device_name.into(),
    };
    if let Err(e) = wire::write_json(&mut send, &req).await {
        return Err(conn.error(Error::Closed(e.to_string())).await);
    }
    progress(PairProgress::WaitingForApproval);
    let mut r = BufReader::new(recv);
    let read = tokio::select! {
        read = wire::read_json::<PairReply, _>(&mut r) => read,
        _ = cancel.cancelled() => {
            conn.close(close::DONE, "pairing cancelled");
            return Err(Error::Cancelled);
        }
    };
    match read {
        Ok(Some(reply)) => {
            if reply.ok {
                progress(PairProgress::Approved);
            } else {
                progress(PairProgress::refused(
                    reply.error.as_deref().unwrap_or("no reason given"),
                ));
            }
            Ok(reply)
        }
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
        lite: Vec::new(),
    })
}

/// Dials `ticket` on `alpn`.
#[cfg(feature = "iroh")]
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
#[cfg(feature = "iroh")]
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
#[cfg(feature = "iroh")]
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

#[cfg(all(test, feature = "iroh"))]
mod tests {
    use super::*;

    #[test]
    fn mdns_is_on_by_default_with_the_feature_and_can_be_turned_off() {
        let c = Client::new(DeviceKey::generate());
        assert_eq!(c.mdns(), cfg!(feature = "mdns"));
        assert!(!c.with_mdns(false).mdns());
    }

    /// A failed multicast join only logs: connecting still works over the
    /// ticket's addresses (here: a host that is not paired with us answers
    /// NotPaired, which needs a real connection).
    #[cfg(all(unix, feature = "mdns"))]
    #[tokio::test]
    async fn a_failed_mdns_start_never_fails_connect() {
        use jg_tunnel::daemon::{Daemon, DaemonConfig};
        use jg_tunnel::store::TunnelDir;

        let t = tempfile::tempdir().unwrap();
        let mut cfg = DaemonConfig::new(TunnelDir::new(t.path().join("tunnel")));
        cfg.relay = jg_tunnel::Relay::Disabled;
        cfg.address_lookup = false;
        cfg.mdns = false;
        cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
        let d = Daemon::start(cfg).await.unwrap();
        let ticket: Ticket = d.ticket().encode().parse().unwrap();

        let mut c = Client::new(DeviceKey::generate())
            .with_relays(Relays::Disabled)
            .with_bind_addr("127.0.0.1:0".parse().unwrap());
        c.mdns_fail = true;
        assert!(c.mdns());
        let session = c.connect_ticket(&ticket).await.unwrap();
        let err = tokio::time::timeout(Duration::from_secs(20), session.operator())
            .await
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, Error::NotPaired(_)), "{err:?}");
        session.close().await;
        d.shutdown().await;
    }
}
