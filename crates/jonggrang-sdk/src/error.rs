//! Typed errors: what went wrong, in words a client can act on.

#[cfg(feature = "iroh")]
use iroh::endpoint::ConnectionError;

/// The close codes a host uses (docs/protocol.md, Errors).
pub use jonggrang_sdk_core::close;

/// A `Result` with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything a client call can fail with. Each refusal carries the host's
/// reason text: show it to the user; [`Error::code`] is the same as a
/// stable machine-readable code. Cheap to clone.
#[derive(Debug, Clone, thiserror::Error)]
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
    /// An operator tool answered with `isError: true`. `code` is the host's
    /// machine-readable code (`confirm_denied`, `project_not_found`,
    /// `bad_argument`, ...: docs/operator-mcp.md, "Error codes"); `None`
    /// from a host that sends none.
    #[error("{tool}: {message}")]
    Tool {
        tool: String,
        message: String,
        code: Option<String>,
    },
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
    /// The call was cancelled here (a [`crate::PairCancel`] fired).
    #[error("cancelled")]
    Cancelled,
    /// Local I/O (key file, machine store, local endpoint).
    #[error("{0}")]
    Io(std::sync::Arc<std::io::Error>),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(std::sync::Arc::new(e))
    }
}

impl Error {
    /// The error for a connection the host (or the network) closed.
    #[cfg(feature = "iroh")]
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

    /// A stable machine-readable code: `not_paired`, `revoked`, `mode`
    /// (mode too low), `mode_changed`, `host_stopped`, `refused`,
    /// `pair_refused`, `version_mismatch`, `unreachable`, `closed`,
    /// `protocol`, `invalid`, `io`, `rpc`, `cancelled`; for [`Error::Tool`] the host's
    /// code (`failed` when it sent none).
    pub fn code(&self) -> &str {
        match self {
            Error::NotPaired(_) => "not_paired",
            Error::Revoked(_) => "revoked",
            Error::ModeTooLow(_) => "mode",
            Error::ModeChanged(_) => "mode_changed",
            Error::HostStopped(_) => "host_stopped",
            Error::Refused(_) => "refused",
            Error::PairRefused(_) => "pair_refused",
            Error::VersionMismatch(_) => "version_mismatch",
            Error::Unreachable(_) => "unreachable",
            Error::Tool { code, .. } => code.as_deref().unwrap_or("failed"),
            Error::Rpc { .. } => "rpc",
            Error::Closed(_) => "closed",
            Error::Protocol(_) => "protocol",
            Error::Invalid(_) => "invalid",
            Error::Io(_) => "io",
            Error::Cancelled => "cancelled",
        }
    }

    /// For [`Error::ModeChanged`]: the device's new mode, when the host
    /// named it (`mode=<mode>` in the close reason).
    pub fn new_mode(&self) -> Option<crate::Mode> {
        let Error::ModeChanged(reason) = self else {
            return None;
        };
        reason
            .split(|c: char| c == ';' || c.is_whitespace())
            .find_map(|w| w.trim().strip_prefix("mode="))
            .and_then(|m| m.parse().ok())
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
#[cfg_attr(not(feature = "iroh"), allow(dead_code))]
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

/// The error for an operator tool that answered `isError: true`, with the
/// host's code if it sent one.
pub(crate) fn tool_error(tool: &str, message: String, code: Option<String>) -> Error {
    if code.as_deref() == Some("mode") || message.contains("runs in read-only mode") {
        Error::ModeTooLow(message)
    } else {
        Error::Tool {
            tool: tool.to_string(),
            message,
            code,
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
        let e = c(3, "mode changed by the host; reconnect; mode=read-only");
        assert_eq!(e.code(), "mode_changed");
        assert_eq!(e.new_mode(), Some(crate::Mode::ReadOnly));
        assert_eq!(c(3, "mode changed by the host; reconnect").new_mode(), None);
        assert_eq!(c(2, "mode=full").new_mode(), None);
        let io: Error = std::io::Error::other("disk").into();
        assert_eq!(io.clone().code(), "io");
        assert!(!c(2, "x").is_retryable());
        assert_eq!(Error::Cancelled.code(), "cancelled");
        assert!(!Error::Cancelled.is_retryable());
    }

    #[test]
    fn tool_and_dial_errors() {
        assert!(matches!(
            tool_error(
                "task_add",
                "task_add refused: this operator server runs in read-only mode".into(),
                None
            ),
            Error::ModeTooLow(_)
        ));
        let e = tool_error("task_get", "no task x".into(), Some("not_found".into()));
        assert!(matches!(e, Error::Tool { .. }));
        assert_eq!(e.code(), "not_found");
        assert_eq!(e.clone().code(), "not_found");
        assert_eq!(tool_error("x", "y".into(), None).code(), "failed");
        assert_eq!(
            tool_error("x", "y".into(), Some("mode".into())).code(),
            "mode"
        );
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
