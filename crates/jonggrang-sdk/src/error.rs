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
    /// stable machine code, its `data.code` (`not_found`, `refused`,
    /// `confirm_denied`, `invalid_args`, `conflict`, ...: [`HOST_CODES`],
    /// docs/operator-mcp.md "Error codes"); from an older host that sends
    /// only `jonggrang.code`, that code mapped onto the same set; `None`
    /// from a host that sends neither. `detail` is the finer
    /// `jonggrang.code` (`project_not_found`, `out_of_scope`, ...) when sent.
    #[error("{tool}: {message}")]
    Tool {
        tool: String,
        message: String,
        code: Option<String>,
        detail: Option<String>,
    },
    /// A JSON-RPC error from the operator server. `code` is the JSON-RPC
    /// number; `host_code` the error's `data.code` ([`HOST_CODES`]) when
    /// the host sent one.
    #[error("JSON-RPC error {code}: {message}")]
    Rpc {
        code: i64,
        message: String,
        host_code: Option<String>,
    },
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
    /// A stdio operator server (`jonggrang mcp --operator`, maybe over
    /// ssh) could not start and said why in its stderr line
    /// `{"jonggrang_error": {code, message, hint}}` (docs/operator-mcp.md,
    /// Startup failures). `code` is one of [`STARTUP_CODES`] (a newer
    /// host may add more); `exit_code` is the process's exit status.
    #[error("the operator server could not start ({code}): {message}")]
    Startup {
        code: String,
        message: String,
        hint: String,
        exit_code: Option<i32>,
    },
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
    /// `protocol`, `invalid`, `io`, `rpc`, `cancelled`; for
    /// [`Error::Startup`] the server's startup code ([`STARTUP_CODES`]);
    /// for [`Error::Tool`]
    /// and [`Error::Rpc`] the host's code ([`HOST_CODES`]) when it sent one
    /// (else `failed` and `rpc`).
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
            Error::Rpc { host_code, .. } => host_code.as_deref().unwrap_or("rpc"),
            Error::Closed(_) => "closed",
            Error::Protocol(_) => "protocol",
            Error::Invalid(_) => "invalid",
            Error::Io(_) => "io",
            Error::Cancelled => "cancelled",
            Error::Startup { code, .. } => code,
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

/// Every machine code an operator host sends as `data.code` (the spec's
/// `operator.error_codes` enum).
pub const HOST_CODES: &[&str] = &[
    "not_found",
    "refused",
    "confirm_denied",
    "confirm_timeout",
    "confirm_nobody",
    "not_running",
    "unsupported",
    "mode",
    "invalid_args",
    "conflict",
    "busy",
    "internal",
];

/// Every startup code a stdio operator server prints in its
/// `jonggrang_error` stderr line, with its exit status.
pub const STARTUP_CODES: &[(&str, i32)] = &[
    ("no_project", 80),
    ("not_found", 81),
    ("not_running", 82),
    ("version", 83),
    ("mode", 84),
    ("config", 85),
    ("auth", 86),
    ("usage", 87),
    ("internal", 88),
];

/// The startup error in one stderr line of a stdio operator server
/// (`{"jonggrang_error": {code, message, hint}}`), else `None`.
pub fn startup_error(line: &str, exit_code: Option<i32>) -> Option<Error> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let o = v.get("jonggrang_error")?;
    let text = |k: &str| {
        o.get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let code = o.get("code")?.as_str()?.to_string();
    Some(Error::Startup {
        code,
        message: text("message"),
        hint: text("hint"),
        exit_code,
    })
}

/// An older host's finer `jonggrang.code` mapped onto [`HOST_CODES`].
pub fn host_code_of_detail(detail: &str) -> &str {
    match detail {
        "unknown_tool" | "project_not_found" | "no_board" => "not_found",
        "out_of_scope" => "refused",
        "project_ambiguous" | "bad_argument" => "invalid_args",
        "rate_limited" => "busy",
        "failed" => "internal",
        other => other,
    }
}

/// The error for an operator tool that answered `isError: true`, with the
/// host's `data.code` and `jonggrang.code` if it sent them.
pub(crate) fn tool_error(
    tool: &str,
    message: String,
    code: Option<String>,
    detail: Option<String>,
) -> Error {
    let code = code.or_else(|| {
        detail
            .as_deref()
            .map(|d| host_code_of_detail(d).to_string())
    });
    if code.as_deref() == Some("mode") || message.contains("runs in read-only mode") {
        Error::ModeTooLow(message)
    } else {
        Error::Tool {
            tool: tool.to_string(),
            message,
            code,
            detail,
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
    fn startup_lines_parse() {
        let e = startup_error(
            r#"{"jonggrang_error":{"code":"mode","message":"invalid mode `x`","hint":"pass --mode"}}"#,
            Some(84),
        )
        .unwrap();
        assert_eq!(e.code(), "mode");
        assert!(
            matches!(&e, Error::Startup { hint, exit_code: Some(84), .. } if hint == "pass --mode")
        );
        assert!(!e.is_retryable());
        assert!(e.to_string().contains("invalid mode"));
        assert!(startup_error("jonggrang: operator: x", None).is_none());
        assert!(startup_error(r#"{"error":"x"}"#, None).is_none());
        let codes: std::collections::HashSet<i32> = STARTUP_CODES.iter().map(|c| c.1).collect();
        assert_eq!(codes.len(), STARTUP_CODES.len());
    }

    #[test]
    fn tool_and_dial_errors() {
        assert!(matches!(
            tool_error(
                "task_add",
                "task_add refused: this operator server runs in read-only mode".into(),
                None,
                None
            ),
            Error::ModeTooLow(_)
        ));
        let e = tool_error(
            "task_get",
            "no task x".into(),
            Some("not_found".into()),
            Some("not_found".into()),
        );
        assert!(matches!(e, Error::Tool { .. }));
        assert_eq!(e.code(), "not_found");
        assert_eq!(e.clone().code(), "not_found");
        assert_eq!(tool_error("x", "y".into(), None, None).code(), "failed");
        assert_eq!(
            tool_error("x", "y".into(), Some("mode".into()), None).code(),
            "mode"
        );
        // data.code wins; the finer jonggrang.code stays as detail.
        let e = tool_error(
            "task_get",
            "no project b in this operator's scope".into(),
            Some("not_found".into()),
            Some("project_not_found".into()),
        );
        assert_eq!(e.code(), "not_found");
        assert!(matches!(&e, Error::Tool { detail: Some(d), .. } if d == "project_not_found"));
        // An older host: jonggrang.code only, mapped onto the stable set.
        for (d, want) in [
            ("out_of_scope", "refused"),
            ("bad_argument", "invalid_args"),
            ("failed", "internal"),
            ("confirm_denied", "confirm_denied"),
            ("rate_limited", "busy"),
        ] {
            let e = tool_error("t", "x".into(), None, Some(d.into()));
            assert_eq!(e.code(), want, "{d}");
            assert!(HOST_CODES.contains(&e.code()));
        }
        assert!(matches!(
            tool_error("t", "x".into(), None, Some("mode".into())),
            Error::ModeTooLow(_)
        ));
        let rpc = Error::Rpc {
            code: -32601,
            message: "method not found: x".into(),
            host_code: Some("not_found".into()),
        };
        assert_eq!(rpc.code(), "not_found");
        let rpc = Error::Rpc {
            code: -32601,
            message: "method not found: x".into(),
            host_code: None,
        };
        assert_eq!(rpc.code(), "rpc");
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
