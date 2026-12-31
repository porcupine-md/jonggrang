//! # jonggrang-sdk-core
//!
//! The transport-independent core of jonggrang's client protocol 1
//! (`docs/protocol.md` in the repository), `#![no_std]` with `alloc`, so
//! embedded devices (ESP32 and similar, where iroh cannot run) can be
//! jonggrang clients. Everything here is sans-I/O: it encodes and decodes
//! bytes, and the caller moves them over whatever socket it has.
//!
//! - [`proto`]: stream kinds (their ALPNs), the stream header, close codes.
//! - [`frame`]: `[tag u8][len u32 BE][payload]` frames and JSON lines.
//! - [`mode`]: device modes (`read-only`, `control`, `full`).
//! - [`pair`]: the pairing request and reply.
//! - [`pair_uri`]: the `jonggrang://pair?…` URI a pairing QR code carries.
//! - [`term`]: the term stream's request and resize payloads.
//! - [`pane`]: the pane stream's request and snapshot.
//! - [`rpc`]: operator JSON-RPC (MCP) requests, responses and tool results.
//! - [`lite`]: the lite transport's `Noise_IK_25519_ChaChaPoly_SHA256`
//!   handshake on the device's ed25519 key, and its encrypted records.
//!
//! The iroh SDK (`jonggrang-sdk`) and the host (`jg-tunnel`) use these
//! types too, so every transport speaks one protocol.
//!
//! ## Memory
//!
//! No global state, and nothing kept between calls but the values you
//! hold: a lite handshake is a few hundred bytes of state, a
//! [`lite::Transport`] under 100 bytes plus the record buffer you pass (at
//! most the `max_record` you announced, 1 KiB to 64 KiB). Frames and JSON
//! values are heap-allocated with `alloc`, sized by the messages themselves.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod frame;
pub mod lite;
pub mod mode;
pub mod pair;
pub mod pair_uri;
pub mod pane;
pub mod proto;
pub mod rpc;
pub mod term;

pub use mode::Mode;
pub use pair::{PairReply, PairRequest};
pub use pair_uri::{PairTarget, PairUri, PairUriError, PAIR_URI_PREFIX, PAIR_URI_VERSION};
pub use pane::{PaneCursor, PaneRequest, PaneSnapshot};
pub use proto::{close, StreamKind, PROTOCOL_VERSION, STREAM_HEADER};
pub use term::TermRequest;

/// JSON values, as the operator API carries them.
pub use serde_json::Value;
