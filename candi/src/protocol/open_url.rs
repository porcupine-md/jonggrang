//! "Open this URL on the laptop": `jonggrang open` (or `$BROWSER`) inside a
//! pane asks the candi server to open a link on the attached client.
//!
//! No new wire variants: `ServerMessage` and `ClientMessage` are frozen for
//! endpoint generation 1, so every message here is an `EndpointControl` with a
//! JSON payload.
//!
//! 1. The opener connects to the server's client socket and sends
//!    [`OPEN_REQUEST_KIND`] as its first frame (instead of a handshake).
//! 2. The server forwards [`OPEN_URL_KIND`] to the most recently active
//!    attached client and answers the opener with [`OPEN_RESULT_KIND`], then
//!    closes the connection.
//! 3. The client applies its `[open]` policy and opens the URL with the
//!    system opener. Old clients ignore the unknown control.

use serde::{Deserialize, Serialize};

use super::ServerMessage;

/// Opener -> server: first frame of a one-shot open request.
pub const OPEN_REQUEST_KIND: &str = "jonggrang.open.request.v1";
/// Server -> opener: what happened to the request.
pub const OPEN_RESULT_KIND: &str = "jonggrang.open.result.v1";
/// Server -> attached client: open this URL here.
pub const OPEN_URL_KIND: &str = "jonggrang.open.url.v1";

/// Longest URL accepted anywhere on the path (bytes).
pub const MAX_OPEN_URL_LEN: usize = 2048;

/// Opens one pane may ask for within [`OPEN_RATE_WINDOW`].
pub const OPEN_RATE_LIMIT: usize = 5;
/// Window of the per-pane rate limit.
pub const OPEN_RATE_WINDOW: std::time::Duration = std::time::Duration::from_secs(60);

/// What a pane asks to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequest {
    pub url: String,
    /// `CANDI_PANE_ID` of the asking pane, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<String>,
    /// Name of the agent in that pane (`JG_AGENT_NAME` / `JG_AGENT`), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// The server's answer to an [`OpenRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenResult {
    /// True when an attached client got the URL (it may still ask or refuse).
    pub delivered: bool,
    /// Why it was not delivered: `no_client`, `rate_limited`, `invalid`, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Human-readable detail for the error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl OpenResult {
    pub fn delivered() -> Self {
        Self {
            delivered: true,
            error: None,
            message: None,
        }
    }

    pub fn refused(code: &str, message: impl Into<String>) -> Self {
        Self {
            delivered: false,
            error: Some(code.to_owned()),
            message: Some(message.into()),
        }
    }
}

/// Whether `url` may be opened on a client: http(s) only, bounded length, no
/// whitespace or control characters (it is passed as one argv element, never
/// through a shell, but a prompt must show exactly what opens).
pub fn validate_url(url: &str) -> Result<(), String> {
    if url.len() > MAX_OPEN_URL_LEN {
        return Err(format!(
            "URL is {} bytes; the limit is {MAX_OPEN_URL_LEN}",
            url.len()
        ));
    }
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("only http:// and https:// URLs can be opened on the client".into());
    }
    if url.len() <= "https://".len() - usize::from(lower.starts_with("http://")) {
        return Err("URL has no host".into());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("URL contains whitespace or control characters".into());
    }
    Ok(())
}

pub fn request_message(request: &OpenRequest) -> super::ClientMessage {
    super::ClientMessage::EndpointControl {
        kind: OPEN_REQUEST_KIND.into(),
        data: serde_json::to_string(request).unwrap_or_default(),
    }
}

pub fn result_message(result: &OpenResult) -> ServerMessage {
    ServerMessage::EndpointControl {
        kind: OPEN_RESULT_KIND.into(),
        data: serde_json::to_string(result).unwrap_or_default(),
    }
}

pub fn url_message(request: &OpenRequest) -> ServerMessage {
    ServerMessage::EndpointControl {
        kind: OPEN_URL_KIND.into(),
        data: serde_json::to_string(request).unwrap_or_default(),
    }
}

/// Per-pane sliding-window rate limit kept by the server.
#[derive(Debug, Default)]
pub struct OpenRateLimiter {
    recent: std::collections::HashMap<String, std::collections::VecDeque<std::time::Instant>>,
}

impl OpenRateLimiter {
    /// Records one request from `pane` at `now`; false when it is over the limit.
    pub fn allow(&mut self, pane: &str, now: std::time::Instant) -> bool {
        self.recent.retain(|_, times| {
            times
                .back()
                .is_some_and(|t| now.duration_since(*t) < OPEN_RATE_WINDOW)
        });
        let times = self.recent.entry(pane.to_owned()).or_default();
        while times
            .front()
            .is_some_and(|t| now.duration_since(*t) >= OPEN_RATE_WINDOW)
        {
            times.pop_front();
        }
        if times.len() >= OPEN_RATE_LIMIT {
            return false;
        }
        times.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{read_message, write_message, ClientMessage};

    #[test]
    fn request_and_url_round_trip_through_the_frozen_framing() {
        let request = OpenRequest {
            url: "https://example.com/login?code=1".into(),
            pane_id: Some("p_3".into()),
            agent: Some("worker-1".into()),
        };
        let mut buf = Vec::new();
        write_message(&mut buf, &request_message(&request)).unwrap();
        let back: ClientMessage = read_message(&mut buf.as_slice(), 1 << 20).unwrap();
        let ClientMessage::EndpointControl { kind, data } = back else {
            panic!("not a control");
        };
        assert_eq!(kind, OPEN_REQUEST_KIND);
        assert_eq!(serde_json::from_str::<OpenRequest>(&data).unwrap(), request);

        let mut buf = Vec::new();
        write_message(&mut buf, &url_message(&request)).unwrap();
        let back: ServerMessage = read_message(&mut buf.as_slice(), 1 << 20).unwrap();
        assert!(
            matches!(back, ServerMessage::EndpointControl { kind, .. } if kind == OPEN_URL_KIND)
        );

        let mut buf = Vec::new();
        write_message(
            &mut buf,
            &result_message(&OpenResult::refused("no_client", "x")),
        )
        .unwrap();
        let ServerMessage::EndpointControl { data, .. } =
            read_message::<_, ServerMessage>(&mut buf.as_slice(), 1 << 20).unwrap()
        else {
            panic!("not a control");
        };
        let result: OpenResult = serde_json::from_str(&data).unwrap();
        assert!(!result.delivered);
        assert_eq!(result.error.as_deref(), Some("no_client"));
    }

    #[test]
    fn only_http_urls_without_control_characters_pass() {
        assert!(validate_url("https://example.com").is_ok());
        assert!(validate_url("HTTP://example.com/a").is_ok());
        for bad in [
            "file:///etc/passwd",
            "/etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://a b",
            "https://a\u{1b}[2J",
            "ftp://x",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
        let long = format!("https://x/{}", "a".repeat(MAX_OPEN_URL_LEN));
        assert!(validate_url(&long).is_err());
    }

    #[test]
    fn rate_limit_is_per_pane_and_slides() {
        let mut limiter = OpenRateLimiter::default();
        let t0 = std::time::Instant::now();
        for _ in 0..OPEN_RATE_LIMIT {
            assert!(limiter.allow("p1", t0));
        }
        assert!(!limiter.allow("p1", t0));
        assert!(limiter.allow("p2", t0));
        assert!(limiter.allow("p1", t0 + OPEN_RATE_WINDOW));
    }
}
