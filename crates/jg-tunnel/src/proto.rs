//! The transport-agnostic protocol layer: stream kinds and the stream
//! header. Nothing here depends on iroh, so a later lightweight transport
//! (TCP or WebSocket with a Noise/TLS handshake on the same ed25519 device
//! keys, for embedded clients) carries the same streams.

use std::fmt;

/// Bytes the opener of every stream writes first (magic + version).
///
/// A QUIC peer only learns of a new stream once bytes arrive on it, so the
/// header makes `accept` return at once even when the opener then waits for
/// the other side to speak first (an ssh banner, a prompt). Other
/// transports send it too, so both ends check one framing.
pub const STREAM_HEADER: &[u8; 4] = b"JGT\x01";

/// The stream kinds one tunnel connection can carry. Each is its own ALPN,
/// so the host can refuse a kind (by mode or config) at the handshake. On a
/// transport without ALPN the same string is sent as the first frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    /// candi attach traffic (the client protocol candi speaks over ssh stdio today).
    Candi,
    /// Run a command as the daemon's user: stdin/stdout/stderr and exit status.
    Exec,
    /// Port / unix-socket forward (the `-R` reverse forwards of local MCP).
    Fwd,
    /// Raw bytes to the host's sshd (localhost:22), for `ssh -o ProxyCommand`.
    Ssh,
    /// Device pairing: a new device presents a pairing code to be approved.
    Pair,
    /// The operator API: newline-delimited MCP JSON-RPC to one operator
    /// server (`jonggrang mcp --operator`) per stream, in the device's mode.
    Operator,
    /// A terminal: `jonggrang attach` in a pty on the host, with resize and
    /// exit frames (docs/protocol.md).
    Term,
}

impl StreamKind {
    pub const ALL: [StreamKind; 7] = [
        StreamKind::Candi,
        StreamKind::Exec,
        StreamKind::Fwd,
        StreamKind::Ssh,
        StreamKind::Pair,
        StreamKind::Operator,
        StreamKind::Term,
    ];

    /// The ALPN for this kind, e.g. `jonggrang/candi/1`.
    pub fn alpn(self) -> &'static [u8] {
        match self {
            StreamKind::Candi => b"jonggrang/candi/1",
            StreamKind::Exec => b"jonggrang/exec/1",
            StreamKind::Fwd => b"jonggrang/fwd/1",
            StreamKind::Ssh => b"jonggrang/ssh/1",
            StreamKind::Pair => b"jonggrang/pair/1",
            StreamKind::Operator => b"jonggrang/operator/1",
            StreamKind::Term => b"jonggrang/term/1",
        }
    }

    pub fn from_alpn(alpn: &[u8]) -> Option<StreamKind> {
        StreamKind::ALL.into_iter().find(|k| k.alpn() == alpn)
    }

    pub fn name(self) -> &'static str {
        match self {
            StreamKind::Candi => "candi",
            StreamKind::Exec => "exec",
            StreamKind::Fwd => "fwd",
            StreamKind::Ssh => "ssh",
            StreamKind::Pair => "pair",
            StreamKind::Operator => "operator",
            StreamKind::Term => "term",
        }
    }
}

impl fmt::Display for StreamKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
