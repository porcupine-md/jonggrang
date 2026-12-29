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
//!   WebSocket on a LAN or VPN, no iroh: [`LiteAddr`]).
//! - [`Session`]: one host; [`Session::operator`] and [`Session::terminal`].
//! - [`Operator`]: typed methods for the operator tools, [`Operator::call`]
//!   for any other, [`Operator::events`] as an async stream.
//! - [`Terminal`]: write input, read output, resize.
//! - [`FileStore`]: the device key and paired hosts in private files.
//! - [`Error`]: typed (not paired, revoked, mode too low, version mismatch, ...).
//!
//! Async on tokio: call it from inside a tokio runtime.

mod client;
mod device;
mod error;
mod lite;
mod operator;
mod terminal;
pub mod wire;

pub use client::{Client, PairReply, Relays, Session, DIAL_TIMEOUT};
pub use device::{DeviceKey, FileStore, Machine, Mode, Ticket, TICKET_PREFIX};
pub use error::{close, Error, Result};
pub use lite::{LiteAddr, LITE_PORT, LITE_WS_PATH};
pub use operator::{EventFilter, EventStream, EventsPage, NewTask, Operator, MCP_VERSIONS};
pub use terminal::{TermEvent, TermOptions, TermReader, TermWriter, Terminal};

/// The iroh crate this SDK is built on (for [`Ticket::addr`] and relay URLs).
pub use iroh;
/// JSON values, as the operator methods return them.
pub use serde_json::Value;

/// The client protocol version this SDK speaks (the `/1` ALPNs).
pub const PROTOCOL_VERSION: u32 = 1;
