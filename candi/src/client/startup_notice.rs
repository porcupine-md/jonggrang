//! A toast queued before the client attaches (e.g. "Session upgraded …").
//!
//! The local launcher (`server::autodetect`) runs the client in its own
//! process and queues the notice here. Under `jonggrang attach --remote` the
//! client is a child process of the SSH bridge, which passes the notice in
//! [`STARTUP_NOTICE_ENV_VAR`] (`title` newline `body`).

use std::sync::Mutex;

/// Env var a parent launcher sets on the client process: `title\nbody`.
pub(crate) const STARTUP_NOTICE_ENV_VAR: &str = "CANDI_STARTUP_NOTICE";

#[cfg(not(test))]
static PENDING: Mutex<Option<(String, String)>> = Mutex::new(None);
static ENV_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    // Tests run in parallel and every shell state takes the notice: keep it per thread.
    static PENDING: Mutex<Option<(String, String)>> = const { Mutex::new(None) };
}

fn with_pending<R>(f: impl FnOnce(&mut Option<(String, String)>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    #[cfg(test)]
    {
        PENDING.with(|pending| {
            f(&mut pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner))
        })
    }
}

/// Queue a notice for the client shell's first snapshot.
pub(crate) fn set(title: &str, body: &str) {
    with_pending(|pending| *pending = Some((title.to_owned(), body.to_owned())));
}

/// The env value that hands `title` / `body` to a child client.
pub(crate) fn env_value(title: &str, body: &str) -> String {
    format!("{title}\n{body}")
}

fn parse_env(value: &str) -> Option<(String, String)> {
    let (title, body) = value.split_once('\n')?;
    (!title.is_empty()).then(|| (title.to_owned(), body.to_owned()))
}

/// The queued notice, once; else the one a parent passed in the env, once.
pub(crate) fn take() -> Option<(String, String)> {
    if let Some(notice) = with_pending(Option::take) {
        return Some(notice);
    }
    if ENV_TAKEN.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    std::env::var(STARTUP_NOTICE_ENV_VAR)
        .ok()
        .and_then(|value| parse_env(&value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_value_round_trips() {
        let value = env_value("Session upgraded", "v1 → v2, panes kept");
        assert_eq!(
            parse_env(&value),
            Some(("Session upgraded".into(), "v1 → v2, panes kept".into()))
        );
        assert_eq!(parse_env("no newline"), None);
    }
}
