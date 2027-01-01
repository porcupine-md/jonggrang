//! # jonggrang-sdk
//!
//! A Rust client for [jonggrang](https://github.com/porcupine-md/jonggrang)
//! hosts. It speaks client protocol 1 (`docs/protocol.md` in the
//! repository) over [iroh](https://docs.rs/iroh): QUIC between two ed25519
//! keys, with hole punching and relay fallback. A host runs `jonggrang
//! tunnel up`; this SDK pairs a device with it, then drives its teams over
//! the operator API and opens its candi UI as a terminal.
//!
//! ```no_run
//! use jonggrang_sdk::{Client, FileStore, Ticket};
//!
//! # async fn demo() -> jonggrang_sdk::Result<()> {
//! let store = FileStore::new("/home/me/.config/my-app/jonggrang");
//! let client = Client::new(store.load_or_create_key()?);
//!
//! // Once: the host ran `jonggrang tunnel pair` and shows a ticket and a code.
//! let ticket: Ticket = "jgt1…".parse()?;
//! let machine = client.pair(&ticket, "ABCD-EFGH", "my bot").await?;
//! store.save_machine(&machine)?;
//!
//! // Every time after.
//! let session = client.connect(&store.machine(&machine.name)?).await?;
//! let op = session.operator().await?;
//! println!("{:#}", op.team_status().await?);
//! # Ok(()) }
//! ```
//!
//! - [`Client`]: a device key; [`Client::pair`] and [`Client::connect`];
//!   [`Client::pair_lite`] for hosts on the lite transport (plain TCP or
//!   WebSocket on a LAN or VPN, no iroh: [`LiteAddr`]);
//!   [`Client::pair_from_uri`] for the `jonggrang://pair?…` URI a pairing
//!   QR code carries ([`PairUri::parse`] reads it without pairing).
//! - [`Session`]: one host; [`Session::operator`], [`Session::terminal`]
//!   and [`Session::pane_stream`] (watch one pane: [`PaneEvent`]).
//! - [`Operator`]: [`Operator::api`] has a typed method for every operator
//!   tool (generated from the API spec: [`api`]), [`Operator::call`] calls
//!   any tool by name, [`Operator::events`] is an async stream.
//! - [`Terminal`]: write input, read output, resize.
//! - [`FileStore`]: the device key and paired hosts in private files.
//! - [`Error`]: typed (not paired, revoked, mode too low, version mismatch,
//!   ...), cloneable, with a machine-readable [`Error::code`].
//!
//! Async on tokio: call it from inside a tokio runtime.
//!
//! ## Features
//!
//! - `tls-auto` (default): the iroh transport with ring as its TLS crypto
//!   provider on x86, x86_64, Apple, Windows and Android (as iroh's own
//!   defaults), the pure-Rust provider on other targets (Linux on ARM and
//!   RISC-V): no C cross compiler needed.
//! - `tls-ring`: ring on every target (needs a C compiler for it).
//! - `desktop` (default): iroh's port mapping, metrics and Apple datapath.
//! - `tls-rustcrypto`: the iroh transport with a pure-Rust provider (no C
//!   compiler; ESP32 with ESP-IDF, RISC-V). Use it with
//!   `default-features = false`.
//! - `iroh`: the iroh transport alone; pass a provider with
//!   [`Client::with_crypto_provider`].
//! - No feature: the lite transport only, no iroh at all.

pub mod api;
mod client;
mod device;
mod error;
mod lite;
mod operator;
mod pane;
// The pure-Rust provider: feature tls-rustcrypto, or tls-auto (its crates
// are built then, even where ring is used).
#[cfg(any(feature = "tls-rustcrypto", feature = "tls-auto"))]
mod rustcrypto;
#[cfg(feature = "stdio")]
mod stdio;
mod terminal;
pub mod wire;

pub use client::{Client, PairCancel, PairProgress, PairReply, Relays, Session, DIAL_TIMEOUT};
pub use device::{DeviceKey, FileStore, Machine, Mode, Ticket, TICKET_PREFIX};
pub use error::{
    close, host_code_of_detail, startup_error, Error, Result, HOST_CODES, STARTUP_CODES,
};
pub use jonggrang_sdk_core::pair_uri::{PairTarget, PairUri, PairUriError, PAIR_URI_VERSION};
pub use lite::{LiteAddr, LITE_PORT, LITE_WS_PATH};
pub use operator::{
    ConfirmPending, EventFilter, EventStream, EventsPage, Grant, NewTask, Notification, Operator,
    CONFIRM_PENDING, EVENTS_CAPABILITY, EVENTS_NOTIFICATION, MCP_VERSIONS, PANE_CAPABILITY,
    PANE_NOTIFICATION,
};
pub use pane::{PaneCursor, PaneEvent, PaneOptions, PaneSnapshot, PaneStream};
#[cfg(feature = "stdio")]
pub use stdio::OperatorCommand;
pub use terminal::{TermEvent, TermOptions, TermReader, TermWriter, Terminal};

/// The iroh crate this SDK is built on (for [`Ticket::addr`] and relay URLs).
#[cfg(feature = "iroh")]
pub use iroh;
/// iroh's key and address types ([`Ticket::addr`], relay URLs), also
/// without the iroh transport.
pub use iroh_base;
/// rustls, for [`Client::with_crypto_provider`].
#[cfg(feature = "iroh")]
pub use rustls;
/// The pure-Rust crypto provider the `tls-rustcrypto` feature uses (with
/// QUIC packet protection), e.g. to pass to an iroh endpoint of your own.
#[cfg(any(feature = "tls-rustcrypto", feature = "tls-auto"))]
pub fn rustcrypto_provider() -> rustls::crypto::CryptoProvider {
    rustcrypto::provider()
}
/// JSON values, as the operator methods return them.
pub use serde_json::Value;

/// The client protocol version this SDK speaks (the `/1` ALPNs).
pub const PROTOCOL_VERSION: u32 = 1;
