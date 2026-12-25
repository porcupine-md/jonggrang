use super::*;

use crate::config::ClipboardPolicy;

/// Set by `--clipboard allow|ask|off` (`jonggrang attach --clipboard …`):
/// the OSC 52 policy for this client, local or remote. It overrides
/// `[clipboard] local` and `remote` in the config.
pub(crate) const CLIPBOARD_POLICY_ENV_VAR: &str = "CANDI_CLIPBOARD_POLICY";

/// Most characters of clipboard text the ask prompt shows.
const PREVIEW_CHARS: usize = 160;

pub(super) fn decode_clipboard_payload(data: &str) -> Option<Vec<u8>> {
    use base64::Engine;

    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// What the client does with one OSC 52 write from a pane.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ClipboardDecision {
    /// Write the bytes to the local clipboard now.
    Write(Vec<u8>),
    /// Ask the user first, with a prompt in the client shell.
    Ask(Vec<u8>),
    /// Drop the write.
    Drop,
}

/// The policy for this client: the `--clipboard` flag, else the config's
/// `remote` or `local` value. A bad flag value falls back to the config.
pub(super) fn resolve_policy(
    flag: Option<&str>,
    remote: bool,
    config: crate::config::ClipboardConfig,
) -> ClipboardPolicy {
    if let Some(policy) = flag.and_then(ClipboardPolicy::parse) {
        return policy;
    }
    if remote {
        config.remote
    } else {
        config.local
    }
}

/// Decide one write. `can_ask` is false when no prompt can be shown (no
/// client shell, or another dialog is open): `ask` then drops the write,
/// because writing without asking is what the policy forbids.
pub(super) fn decide(policy: ClipboardPolicy, can_ask: bool, data: &str) -> ClipboardDecision {
    if policy == ClipboardPolicy::Off {
        return ClipboardDecision::Drop;
    }
    let Some(bytes) = decode_clipboard_payload(data) else {
        warn!("received invalid clipboard payload from server");
        return ClipboardDecision::Drop;
    };
    match policy {
        ClipboardPolicy::Allow => ClipboardDecision::Write(bytes),
        ClipboardPolicy::Ask if can_ask => ClipboardDecision::Ask(bytes),
        ClipboardPolicy::Ask | ClipboardPolicy::Off => ClipboardDecision::Drop,
    }
}

/// The policy for an OSC 52 write that reached this client. Remote: an SSH
/// machine endpoint, or a client started by `--remote`.
pub(super) fn current_policy(remote_endpoint: bool) -> ClipboardPolicy {
    let remote =
        remote_endpoint || std::env::var_os(crate::remote::REMOTE_PREFERENCES_ENV_VAR).is_some();
    resolve_policy(
        std::env::var(CLIPBOARD_POLICY_ENV_VAR).ok().as_deref(),
        remote,
        crate::config::Config::load().config.clipboard,
    )
}

/// Where the write came from, for the prompt.
pub(super) fn clipboard_source(endpoint: &super::endpoint::ClientEndpointId) -> String {
    if let super::endpoint::ClientEndpointId::Ssh(profile) = endpoint {
        return format!("a pane on SSH machine {profile}");
    }
    let identity = std::env::var(crate::remote::REMOTE_PREFERENCES_ENV_VAR)
        .ok()
        .and_then(|raw| serde_json::from_str::<(String, String)>(&raw).ok());
    match identity {
        Some((target, session)) => format!("a pane in session {session} on {target}"),
        None => "a pane in this session".to_owned(),
    }
}

/// One line of the clipboard text for the prompt: control characters shown
/// as `·`, cut at [`PREVIEW_CHARS`] with `…`, and the size when cut.
pub(crate) fn clipboard_preview(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let total = text.chars().count();
    let mut out: String = text
        .chars()
        .take(PREVIEW_CHARS)
        .map(|c| if c.is_control() { '·' } else { c })
        .collect();
    if total > PREVIEW_CHARS {
        out.push_str(&format!("… ({total} characters)"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClipboardConfig;

    const TEST: &str = "dGVzdA=="; // "test"

    #[test]
    fn default_policy_is_allow_locally_and_ask_remotely() {
        let config = ClipboardConfig::default();
        assert_eq!(resolve_policy(None, false, config), ClipboardPolicy::Allow);
        assert_eq!(resolve_policy(None, true, config), ClipboardPolicy::Ask);
    }

    #[test]
    fn flag_overrides_config_and_bad_flag_falls_back() {
        let config = ClipboardConfig::default();
        assert_eq!(
            resolve_policy(Some("off"), false, config),
            ClipboardPolicy::Off
        );
        assert_eq!(
            resolve_policy(Some("allow"), true, config),
            ClipboardPolicy::Allow
        );
        assert_eq!(
            resolve_policy(Some("sometimes"), true, config),
            ClipboardPolicy::Ask
        );
    }

    #[test]
    fn decide_follows_the_policy() {
        let bytes = b"test".to_vec();
        assert_eq!(
            decide(ClipboardPolicy::Allow, false, TEST),
            ClipboardDecision::Write(bytes.clone())
        );
        assert_eq!(
            decide(ClipboardPolicy::Ask, true, TEST),
            ClipboardDecision::Ask(bytes)
        );
        assert_eq!(
            decide(ClipboardPolicy::Off, true, TEST),
            ClipboardDecision::Drop
        );
    }

    #[test]
    fn ask_without_a_prompt_drops_instead_of_writing() {
        assert_eq!(
            decide(ClipboardPolicy::Ask, false, TEST),
            ClipboardDecision::Drop
        );
    }

    #[test]
    fn invalid_payload_is_dropped() {
        assert_eq!(
            decide(ClipboardPolicy::Allow, true, "%%%"),
            ClipboardDecision::Drop
        );
    }

    #[test]
    fn preview_hides_control_characters_and_cuts_long_text() {
        assert_eq!(clipboard_preview(b"rm -rf ~\n"), "rm -rf ~·");
        let long = "a".repeat(200);
        let preview = clipboard_preview(long.as_bytes());
        assert!(preview.ends_with("… (200 characters)"), "{preview}");
        assert_eq!(
            preview.chars().take_while(|c| *c == 'a').count(),
            PREVIEW_CHARS
        );
    }
}
