//! "Jump to session" handoff from the client shell to whatever launched it.
//!
//! The client detaches from its server and records the session it should
//! attach to next. The local launcher (`server::autodetect`) then attaches to
//! that session on this machine. Under `jonggrang attach --remote` the client
//! runs as a child process of the SSH bridge (`remote::attach`): the parent
//! passes a file in [`SWITCH_FILE_ENV_VAR`], the client writes the name into
//! it, and the parent reconnects its bridge to that session on the same host.

use std::path::Path;
use std::sync::Mutex;

/// File a child client writes the requested session name to.
pub(crate) const SWITCH_FILE_ENV_VAR: &str = "CANDI_SESSION_SWITCH_FILE";

static REQUESTED: Mutex<Option<String>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<String>> {
    REQUESTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Record that the client should attach to session `name` once it has detached.
pub(crate) fn request(name: &str) {
    *lock() = Some(name.to_owned());
    if let Some(path) = std::env::var_os(SWITCH_FILE_ENV_VAR) {
        if let Err(error) = std::fs::write(&path, name) {
            tracing::warn!(%error, "could not hand the session switch to the launcher");
        }
    }
}

/// The session the client asked to attach to next, once.
pub(crate) fn take() -> Option<String> {
    lock().take().filter(|name| valid(name))
}

/// The session a child client wrote to `path`, once (the file is removed).
pub(crate) fn take_from_file(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let _ = std::fs::remove_file(path);
    let name = text.trim().to_owned();
    valid(&name).then_some(name)
}

fn valid(name: &str) -> bool {
    name == crate::session::DEFAULT_SESSION_NAME || crate::session::validate_name(name).is_ok()
}

/// The candi session this client is attached to: the remote session under
/// `jonggrang attach --remote`, else the local session (`default` for the
/// shared one). It is what `jonggrang up --session` and the `session` of
/// `jonggrang projects` call it.
pub(crate) fn current_session_name() -> String {
    let remote = std::env::var(crate::remote::REMOTE_PREFERENCES_ENV_VAR).ok();
    session_name_from(remote.as_deref(), crate::session::active_name())
}

/// Whether this client is the child of `jonggrang attach --remote`: its
/// server, and so the projects it opens, are on another machine.
pub(crate) fn remote_client() -> bool {
    std::env::var_os(crate::remote::REMOTE_PREFERENCES_ENV_VAR).is_some()
}

/// [`current_session_name`] from the remote identity (a JSON `[target,
/// session]`) and the local active session.
fn session_name_from(remote_identity: Option<&str>, local: Option<String>) -> String {
    if let Some(identity) = remote_identity {
        if let Ok((_, session)) = serde_json::from_str::<(String, String)>(identity) {
            if valid(&session) {
                return session;
            }
        }
    }
    local
        .filter(|name| valid(name))
        .unwrap_or_else(|| crate::session::DEFAULT_SESSION_NAME.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requested_switch_is_taken_once() {
        request("team-a");
        assert_eq!(take().as_deref(), Some("team-a"));
        assert_eq!(take(), None);
    }

    #[test]
    fn the_current_session_is_the_remote_one_then_the_local_one() {
        assert_eq!(session_name_from(None, None), "default");
        assert_eq!(session_name_from(None, Some("work".into())), "work");
        assert_eq!(
            session_name_from(Some(r#"["host","team"]"#), Some("work".into())),
            "team"
        );
        assert_eq!(
            session_name_from(Some(r#"["host","default"]"#), None),
            "default"
        );
        // A broken or invalid identity falls back to the local session.
        assert_eq!(
            session_name_from(Some("not json"), Some("work".into())),
            "work"
        );
        assert_eq!(
            session_name_from(Some(r#"["host","../x"]"#), None),
            "default"
        );
        assert_eq!(session_name_from(None, Some("../x".into())), "default");
    }

    #[test]
    fn a_child_switch_file_is_read_once_and_validated() {
        let dir = std::env::temp_dir().join(format!("candi-switch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("switch");
        std::fs::write(&path, "work\n").unwrap();
        assert_eq!(take_from_file(&path).as_deref(), Some("work"));
        assert!(!path.exists());
        assert_eq!(take_from_file(&path), None);
        std::fs::write(&path, "../escape").unwrap();
        assert_eq!(take_from_file(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
