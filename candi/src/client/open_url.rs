//! Client side of "open this URL on the laptop" (see `protocol::open_url`).
//!
//! The opener half (`send_open_request`) runs inside a pane, as
//! `jonggrang open`; the policy half runs in the attached client, where the
//! browser is.

use std::io;
use std::time::Duration;

use interprocess::local_socket::traits::Stream as _;

use crate::config::ClipboardPolicy as OpenPolicy;
use crate::protocol::open_url::{validate_url, OpenRequest, OpenResult, OPEN_RESULT_KIND};

/// Set by `jonggrang attach --open allow|ask|off`: the open policy for this
/// client, local or remote. It overrides `[open] local` and `remote`.
pub(crate) const OPEN_POLICY_ENV_VAR: &str = "CANDI_OPEN_POLICY";

/// How long the opener waits for the server's answer.
const OPEN_REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

/// What the client does with one URL a pane asked to open.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum OpenDecision {
    Open(String),
    Ask(String),
    Drop(&'static str),
}

/// The policy: the `--open` flag, else the config's `remote` or `local`.
pub(super) fn resolve_policy(
    flag: Option<&str>,
    remote: bool,
    config: crate::config::OpenConfig,
) -> OpenPolicy {
    if let Some(policy) = flag.and_then(OpenPolicy::parse) {
        return policy;
    }
    if remote {
        config.remote
    } else {
        config.local
    }
}

/// Decide one request. The URL is checked again here: a client must not
/// trust a server to have filtered it. `ask` with no way to prompt drops it.
pub(super) fn decide(policy: OpenPolicy, can_ask: bool, url: &str) -> OpenDecision {
    if policy == OpenPolicy::Off {
        return OpenDecision::Drop("policy off");
    }
    if validate_url(url).is_err() {
        return OpenDecision::Drop("not an http(s) URL");
    }
    match policy {
        OpenPolicy::Allow => OpenDecision::Open(url.to_owned()),
        OpenPolicy::Ask if can_ask => OpenDecision::Ask(url.to_owned()),
        OpenPolicy::Ask | OpenPolicy::Off => OpenDecision::Drop("cannot prompt"),
    }
}

/// The policy for a request that reached this client. Remote: an SSH machine
/// endpoint, or a client started by `--remote`.
pub(super) fn current_policy(remote_endpoint: bool) -> OpenPolicy {
    let remote =
        remote_endpoint || std::env::var_os(crate::remote::REMOTE_PREFERENCES_ENV_VAR).is_some();
    resolve_policy(
        std::env::var(OPEN_POLICY_ENV_VAR).ok().as_deref(),
        remote,
        crate::config::Config::load().config.open,
    )
}

/// Who asked, for the prompt: the agent or pane, and where it runs.
pub(super) fn open_source(
    endpoint: &super::endpoint::ClientEndpointId,
    request: &OpenRequest,
) -> String {
    let who = match (&request.agent, &request.pane_id) {
        (Some(agent), Some(pane)) => format!("agent {agent} (pane {pane})"),
        (Some(agent), None) => format!("agent {agent}"),
        (None, Some(pane)) => format!("pane {pane}"),
        (None, None) => "a pane".to_owned(),
    };
    let place = super::clipboard_forwarding::clipboard_source(endpoint);
    let place = place.strip_prefix("a pane ").unwrap_or(&place);
    format!("{who} {place}")
}

/// Send one open request to the candi server whose client socket is
/// `socket` and return its answer. Used by `jonggrang open` in a pane.
pub fn send_open_request(
    socket: &std::path::Path,
    request: &OpenRequest,
) -> io::Result<OpenResult> {
    let mut stream = crate::ipc::connect_local_stream(socket)?;
    let _ = stream.set_recv_timeout(Some(OPEN_REQUEST_TIMEOUT));
    crate::protocol::write_message(
        &mut stream,
        &crate::protocol::open_url::request_message(request),
    )
    .map_err(framing_error)?;
    let reply: crate::protocol::ServerMessage =
        crate::protocol::read_message(&mut stream, crate::protocol::MAX_FRAME_SIZE)
            .map_err(framing_error)?;
    match reply {
        crate::protocol::ServerMessage::EndpointControl { kind, data }
            if kind == OPEN_RESULT_KIND =>
        {
            serde_json::from_str(&data).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        }
        // An older server answers an unknown first frame with a failed Welcome.
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this candi server does not support opening links on the client (upgrade it)",
        )),
    }
}

fn framing_error(err: crate::protocol::FramingError) -> io::Error {
    io::Error::other(err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::OpenConfig;

    const URL: &str = "https://example.com/oauth?x=1";

    #[test]
    fn policy_defaults_ask_remote_and_allow_local_with_flag_override() {
        let config = OpenConfig::default();
        assert_eq!(resolve_policy(None, false, config), OpenPolicy::Allow);
        assert_eq!(resolve_policy(None, true, config), OpenPolicy::Ask);
        assert_eq!(resolve_policy(Some("off"), false, config), OpenPolicy::Off);
        assert_eq!(
            resolve_policy(Some("allow"), true, config),
            OpenPolicy::Allow
        );
        assert_eq!(resolve_policy(Some("bogus"), true, config), OpenPolicy::Ask);
    }

    #[test]
    fn decide_applies_policy_and_scheme_filter() {
        assert_eq!(
            decide(OpenPolicy::Allow, false, URL),
            OpenDecision::Open(URL.into())
        );
        assert_eq!(
            decide(OpenPolicy::Ask, true, URL),
            OpenDecision::Ask(URL.into())
        );
        assert!(matches!(
            decide(OpenPolicy::Ask, false, URL),
            OpenDecision::Drop(_)
        ));
        assert!(matches!(
            decide(OpenPolicy::Off, true, URL),
            OpenDecision::Drop(_)
        ));
        assert!(matches!(
            decide(OpenPolicy::Allow, true, "file:///etc/passwd"),
            OpenDecision::Drop(_)
        ));
        assert!(matches!(
            decide(OpenPolicy::Allow, true, "/tmp/x.html"),
            OpenDecision::Drop(_)
        ));
    }

    #[test]
    fn source_names_agent_and_pane() {
        let request = OpenRequest {
            url: URL.into(),
            pane_id: Some("p_2".into()),
            agent: Some("worker-1".into()),
        };
        let source = open_source(&super::super::endpoint::ClientEndpointId::Local, &request);
        assert!(source.starts_with("agent worker-1 (pane p_2)"), "{source}");
    }
}
