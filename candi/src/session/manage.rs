//! Creating and renaming named sessions (`jonggrang runtime session
//! create|rename`). A named session is its directory under
//! `<config>/sessions/<name>`; its server starts on first attach (or
//! `jonggrang up --session <name>`). The default session always exists and
//! is never created or renamed.
use std::path::PathBuf;

use super::{
    client_socket_path_for, exact_session_dir, is_running_at, session_info, validate_name,
    SessionInfo, DEFAULT_SESSION_NAME,
};

fn sessions_dir() -> PathBuf {
    crate::config::config_dir().join("sessions")
}

/// A named session that does not exist yet, under any spelling.
fn check_new_name(name: &str) -> Result<(), String> {
    if name == DEFAULT_SESSION_NAME {
        return Err("the default session always exists".to_string());
    }
    validate_name(name)?;
    match exact_session_dir(name)? {
        Some(_) => Err(format!("session {name} already exists")),
        None => Ok(()),
    }
}

/// Create the named session `name` (stopped): its directory, user-only.
/// Refused for `default`, an invalid name or a session that exists.
pub fn create_session(name: &str) -> Result<SessionInfo, String> {
    check_new_name(name)?;
    let dir = sessions_dir();
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let path = dir.join(name);
    // create_dir, not create_dir_all: a racing create fails here.
    std::fs::create_dir(&path).map_err(|err| match err.kind() {
        std::io::ErrorKind::AlreadyExists => format!("session {name} already exists"),
        _ => err.to_string(),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
    }
    Ok(session_info(Some(name)))
}

/// Rename the stopped named session `from` to `to`. Refused for `default`
/// (either side), a running session (its sockets live in the directory),
/// an unknown `from` or a `to` that exists.
pub fn rename_session(from: &str, to: &str) -> Result<SessionInfo, String> {
    if from == DEFAULT_SESSION_NAME {
        return Err("the default session cannot be renamed".to_string());
    }
    validate_name(from)?;
    if from == to {
        return Err(format!("session {from} already has that name"));
    }
    let Some(old) = exact_session_dir(from)? else {
        return Err(format!("no session named {from}"));
    };
    if is_running_at(&old.join("candi.sock")) || is_running_at(&client_socket_path_for(Some(from)))
    {
        return Err(format!(
            "session {from} is running; stop it before renaming"
        ));
    }
    check_new_name(to)?;
    let new = sessions_dir().join(to);
    std::fs::rename(&old, &new).map_err(|err| err.to_string())?;
    Ok(session_info(Some(to)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sandboxed config home: never the user's real sessions.
    struct Sandbox {
        home: PathBuf,
        _guard: std::sync::MutexGuard<'static, ()>,
    }

    impl Sandbox {
        fn new(tag: &str) -> Sandbox {
            let guard = crate::config::test_config_env_lock()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let home = std::env::temp_dir().join(format!(
                "candi-session-{tag}-{}-{nanos}",
                std::process::id()
            ));
            std::env::set_var("XDG_CONFIG_HOME", &home);
            std::env::remove_var(super::super::SESSION_ENV_VAR);
            Sandbox {
                home,
                _guard: guard,
            }
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
            std::env::remove_var("XDG_CONFIG_HOME");
        }
    }

    fn names() -> Vec<String> {
        super::super::list_sessions()
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect()
    }

    #[test]
    fn create_makes_a_stopped_named_session() {
        let _s = Sandbox::new("create");
        let info = create_session("work").unwrap();
        assert_eq!(info.name, "work");
        assert!(!info.default);
        assert!(!info.running);
        assert_eq!(names(), vec!["default", "work"]);
        let again = create_session("work").unwrap_err();
        assert!(again.contains("already exists"), "{again}");
    }

    #[test]
    fn create_refuses_default_and_bad_names() {
        let _s = Sandbox::new("create-bad");
        assert!(create_session(DEFAULT_SESSION_NAME)
            .unwrap_err()
            .contains("always exists"));
        assert!(create_session("../x").is_err());
        assert!(create_session("").is_err());
        assert_eq!(names(), vec!["default"]);
    }

    #[test]
    fn rename_moves_a_stopped_session() {
        let _s = Sandbox::new("rename");
        create_session("old").unwrap();
        std::fs::write(sessions_dir().join("old").join("marker"), b"x").unwrap();
        let info = rename_session("old", "new").unwrap();
        assert_eq!(info.name, "new");
        assert_eq!(names(), vec!["default", "new"]);
        assert!(sessions_dir().join("new").join("marker").exists());
    }

    #[test]
    fn rename_refuses_default_unknown_and_taken_names() {
        let _s = Sandbox::new("rename-bad");
        create_session("a").unwrap();
        create_session("b").unwrap();
        assert!(rename_session(DEFAULT_SESSION_NAME, "x")
            .unwrap_err()
            .contains("cannot be renamed"));
        assert!(rename_session("a", DEFAULT_SESSION_NAME)
            .unwrap_err()
            .contains("always exists"));
        assert!(rename_session("nope", "x")
            .unwrap_err()
            .contains("no session"));
        assert!(rename_session("a", "b")
            .unwrap_err()
            .contains("already exists"));
        assert!(rename_session("a", "a").is_err());
        assert_eq!(names(), vec!["default", "a", "b"]);
    }

    #[cfg(unix)]
    #[test]
    fn rename_refuses_a_running_session() {
        let _s = Sandbox::new("rename-running");
        create_session("live").unwrap();
        let sock = super::super::api_socket_path_for(Some("live"));
        if sock.as_os_str().len() >= 100 {
            return; // too long for sun_path on this machine
        }
        let _listener = crate::ipc::bind_local_listener(&sock).unwrap();
        let err = rename_session("live", "other").unwrap_err();
        assert!(err.contains("is running"), "{err}");
        assert_eq!(names(), vec!["default", "live"]);
    }
}
