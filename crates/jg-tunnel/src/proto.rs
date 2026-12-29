//! The transport-agnostic protocol layer: stream kinds and the stream
//! header, from `jonggrang-sdk-core` (no_std), so the iroh transport here
//! and the lite transport for embedded clients carry the same streams.

pub use jonggrang_sdk_core::proto::{StreamKind, STREAM_HEADER};
