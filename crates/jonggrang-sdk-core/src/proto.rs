//! Stream kinds, the stream header and the connection close codes.

use core::fmt;

/// The client protocol version (the `/1` ALPNs).
pub const PROTOCOL_VERSION: u32 = 1;

/// Bytes the opener of every stream writes first (magic + version).
///
/// A QUIC peer only learns of a new stream once bytes arrive on it, so the
/// header makes `accept` return at once even when the opener then waits for
/// the other side to speak first. Other transports send it too, so both
/// ends check one framing.
pub const STREAM_HEADER: &[u8; 4] = b"JGT\x01";

/// The stream kinds one tunnel connection can carry. Each is its own ALPN,
/// so the host can refuse a kind (by mode or config) at the handshake. On a
/// transport without ALPN (the lite transport) the same string travels in
/// the handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    /// candi attach traffic (the client protocol candi speaks over ssh stdio).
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
    /// exit frames.
    Term,
    /// A viewer of one candi pane: a snapshot, then its raw output, resize
    /// and exit frames. Never resizes the pane; input goes through the
    /// operator's `pane_send` / `pane_keys`.
    Pane,
}

impl StreamKind {
    /// Every kind.
    pub const ALL: [StreamKind; 8] = [
        StreamKind::Candi,
        StreamKind::Exec,
        StreamKind::Fwd,
        StreamKind::Ssh,
        StreamKind::Pair,
        StreamKind::Operator,
        StreamKind::Term,
        StreamKind::Pane,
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
            StreamKind::Pane => b"jonggrang/pane/1",
        }
    }

    /// The kind with this ALPN.
    pub fn from_alpn(alpn: &[u8]) -> Option<StreamKind> {
        StreamKind::ALL.into_iter().find(|k| k.alpn() == alpn)
    }

    /// `candi`, `exec`, `fwd`, `ssh`, `pair`, `operator`, `term` or `pane`.
    pub fn name(self) -> &'static str {
        match self {
            StreamKind::Candi => "candi",
            StreamKind::Exec => "exec",
            StreamKind::Fwd => "fwd",
            StreamKind::Ssh => "ssh",
            StreamKind::Pair => "pair",
            StreamKind::Operator => "operator",
            StreamKind::Term => "term",
            StreamKind::Pane => "pane",
        }
    }
}

impl fmt::Display for StreamKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Connection close codes the host uses; the reason text says the rest.
pub mod close {
    /// Closed normally.
    pub const DONE: u32 = 0;
    /// Refused: not paired, pairing expired, mode too low, kind off, unknown ALPN.
    pub const REFUSED: u32 = 1;
    /// Revoked by the host, or the pairing expired while connected.
    pub const REVOKED: u32 = 2;
    /// The host changed this device's mode: reconnect.
    pub const MODE_CHANGED: u32 = 3;
    /// The host daemon stopped.
    pub const SHUTDOWN: u32 = 4;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpns_round_trip() {
        for k in StreamKind::ALL {
            assert_eq!(StreamKind::from_alpn(k.alpn()), Some(k));
            let alpn = core::str::from_utf8(k.alpn()).unwrap();
            assert_eq!(alpn, alloc::format!("jonggrang/{}/1", k.name()));
        }
        assert_eq!(StreamKind::from_alpn(b"jonggrang/nope/1"), None);
    }
}
