//! Typed errors: what went wrong, in words a client can act on.

use iroh::endpoint::ConnectionError;

/// The close codes a host uses (docs/protocol.md, Errors).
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

/// A `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything a client call can fail with. Each refusal carries the host's
/// reason text: show it to the user.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// This device is not paired with the host, or its pairing expired:
    /// pair it again ([`crate::Client::pair`]).
    #[error("not paired with the host: {0}")]
    NotPaired(String),
    /// The host revoked this device (or its pairing expired while connected).
    #[error("revoked by the host: {0}")]
    Revoked(String),
    /// The device's mode does not allow this: a write tool in read-only mode,
    /// a terminal in read-only mode, ...
    #[error("mode too low: {0}")]
    ModeTooLow(String),
    /// The host changed this device's mode while connected: reconnect.
    #[error("mode changed by the host, reconnect: {0}")]
    ModeChanged(String),
    /// The host's tunnel daemon stopped.
    #[error("the host's tunnel daemon stopped: {0}")]
    HostStopped(String),
    /// Any other refusal by the host (a stream kind off on this host, a bad
    /// terminal request, a denied confirm, a project outside the scope ...).
    #[error("refused by the host: {0}")]
    Refused(String),
    /// The pairing request was refused: wrong or used code, denied, timed out.
    #[error("pairing refused: {0}")]
    PairRefused(String),
    /// The host does not speak this protocol version (ALPN or MCP
    /// `protocolVersion`): update the host or this SDK.
    #[error("protocol version mismatch: {0}")]
    VersionMismatch(String),
    /// The host could not be reached (daemon down, relay unreachable, timeout).
    #[error("host unreachable: {0}")]
    Unreachable(String),
    /// An operator tool answered with `isError: true`.
    #[error("{tool}: {message}")]
    Tool { tool: String, message: String },
    /// A JSON-RPC error from the operator server.
    #[error("JSON-RPC error {code}: {message}")]
    Rpc { code: i64, message: String },
    /// The connection or stream ended (closed here, lost, or timed out).
    #[error("connection closed: {0}")]
    Closed(String),
    /// The host sent something this SDK does not understand.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// A bad argument: ticket, key, terminal size ...
    #[error("invalid input: {0}")]
    Invalid(String),
    /// Local I/O (key file, machine store, local endpoint).
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Error {
    /// The error for a connection the host (or the network) closed.
    pub(crate) fn from_close(e: &ConnectionError) -> Error {
        match e {
            ConnectionError::ApplicationClosed(c) => {
                let reason = String::from_utf8_lossy(&c.reason).into_owned();
                classify_close(c.error_code.into_inner(), reason)
            }
            ConnectionError::LocallyClosed => Error::Closed("closed by this client".into()),
            other => Error::Closed(other.to_string()),
        }
    }

    /// True for errors after which a new connection may work
    /// ([`Error::ModeChanged`], [`Error::Closed`], [`Error::Unreachable`]).
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Error::ModeChanged(_) | Error::Closed(_) | Error::Unreachable(_)
        )
    }
}

/// Maps a host close code and its reason text to an error.
pub(crate) fn classify_close(code: u64, reason: String) -> Error {
    let reason = if reason.is_empty() {
        "no reason given".to_string()
    } else {
        reason
    };
    match code {
        c if c == close::REVOKED as u64 => Error::Revoked(reason),
        c if c == close::MODE_CHANGED as u64 => Error::ModeChanged(reason),
        c if c == close::SHUTDOWN as u64 => Error::HostStopped(reason),
        c if c == close::REFUSED as u64 => classify_refusal(reason),
        c if c == close::DONE as u64 => Error::Closed(reason),
        _ => Error::Refused(reason),
    }
}

fn classify_refusal(reason: String) -> Error {
    let r = reason.to_ascii_lowercase();
    if r.contains("not paired") || r.contains("pairing expired") {
        Error::NotPaired(reason)
    } else if r.contains("needs mode")
        || r.contains("need mode")
        || r.contains("read-only devices")
        || r.contains("runs in read-only mode")
    {
        Error::ModeTooLow(reason)
    } else if r.contains("unknown stream kind") {
        Error::VersionMismatch(reason)
    } else {
        Error::Refused(reason)
    }
}

/// The error for a failed dial.
pub(crate) fn dial_error(msg: String) -> Error {
    let m = msg.to_ascii_lowercase();
    if m.contains("application protocol") || m.contains("alpn") {
        Error::VersionMismatch(format!(
            "the host does not offer this stream kind (an older or newer jonggrang?): {msg}"
        ))
    } else {
        Error::Unreachable(msg)
    }
}

/// The error for an operator tool that answered `isError: true`.
pub(crate) fn tool_error(tool: &str, message: String) -> Error {
    if message.contains("runs in read-only mode") {
        Error::ModeTooLow(message)
    } else {
        Error::Tool {
            tool: tool.to_string(),
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_codes_and_reasons_map_to_typed_errors() {
        let c = |code, r: &str| classify_close(code, r.to_string());
        assert!(matches!(c(1, "not paired"), Error::NotPaired(_)));
        assert!(matches!(
            c(1, "this device's pairing expired; pair it again"),
            Error::NotPaired(_)
        ));
        assert!(matches!(
            c(1, "the term stream needs mode control or full"),
            Error::ModeTooLow(_)
        ));
        assert!(matches!(
            c(1, "unknown stream kind"),
            Error::VersionMismatch(_)
        ));
        assert!(matches!(
            c(1, "the ssh stream is off on this host"),
            Error::Refused(_)
        ));
        assert!(matches!(c(2, "revoked by the host"), Error::Revoked(_)));
        assert!(matches!(c(3, ""), Error::ModeChanged(_)));
        assert!(matches!(c(4, "host daemon stopped"), Error::HostStopped(_)));
        assert!(matches!(c(0, "done"), Error::Closed(_)));
        assert!(c(3, "x").is_retryable());
        assert!(!c(2, "x").is_retryable());
    }

    #[test]
    fn tool_and_dial_errors() {
        assert!(matches!(
            tool_error(
                "task_add",
                "task_add refused: this operator server runs in read-only mode".into()
            ),
            Error::ModeTooLow(_)
        ));
        assert!(matches!(
            tool_error("task_get", "no task x".into()),
            Error::Tool { .. }
        ));
        assert!(matches!(
            dial_error("peer has no matching application protocol".into()),
            Error::VersionMismatch(_)
        ));
        assert!(matches!(
            dial_error("timed out".into()),
            Error::Unreachable(_)
        ));
    }
}
