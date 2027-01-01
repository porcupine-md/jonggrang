//! Why `jonggrang mcp --operator` could not start, in a form a client can
//! act on (docs/operator-mcp.md "Startup failures").
//!
//! Before it exits, a server that cannot start prints one JSON line to
//! stderr, `{"jonggrang_error": {"code", "message", "hint"}}`, and exits
//! with the code's own exit status ([`StartupCode::exit_code`]). Clients
//! behind ssh see both; SDK stdio transports parse the line.

use serde_json::{json, Value};

/// The key of the stderr line's one object.
pub const KEY: &str = "jonggrang_error";

/// A stable startup failure class. The names reuse the operator error-code
/// vocabulary where they mean the same thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartupCode {
    /// A `--project` root that does not exist.
    NoProject,
    /// Something named on the command line is not there (a pane to stream).
    NotFound,
    /// candi (the session the server needs) is not running.
    NotRunning,
    /// The client and host disagree on the protocol: the host does not know
    /// a flag the client sent (the host is older), or the reverse.
    Version,
    /// The requested mode or scope is not allowed: an unknown `--mode`, a
    /// `--session` outside `--allow-session`.
    Mode,
    /// The global team file (jonggrang.yaml) is unreadable, or its
    /// `operator:` block has a bad value.
    Config,
    /// Pairing or the device was refused.
    Auth,
    /// A malformed command line (a flag without its value ...).
    Usage,
    /// Anything else: a bug or the host's I/O.
    Internal,
}

impl StartupCode {
    /// Every code, in exit-code order.
    pub const ALL: [StartupCode; 9] = [
        StartupCode::NoProject,
        StartupCode::NotFound,
        StartupCode::NotRunning,
        StartupCode::Version,
        StartupCode::Mode,
        StartupCode::Config,
        StartupCode::Auth,
        StartupCode::Usage,
        StartupCode::Internal,
    ];

    /// The machine code in the JSON line.
    pub fn as_str(self) -> &'static str {
        match self {
            StartupCode::NoProject => "no_project",
            StartupCode::NotFound => "not_found",
            StartupCode::NotRunning => "not_running",
            StartupCode::Version => "version",
            StartupCode::Mode => "mode",
            StartupCode::Config => "config",
            StartupCode::Auth => "auth",
            StartupCode::Usage => "usage",
            StartupCode::Internal => "internal",
        }
    }

    /// The process exit status, one per code (80..=88): clear of 1 (any
    /// other error), 2 (usage of other commands), 126/127 (shell) and 255
    /// (ssh).
    pub fn exit_code(self) -> i32 {
        match self {
            StartupCode::NoProject => 80,
            StartupCode::NotFound => 81,
            StartupCode::NotRunning => 82,
            StartupCode::Version => 83,
            StartupCode::Mode => 84,
            StartupCode::Config => 85,
            StartupCode::Auth => 86,
            StartupCode::Usage => 87,
            StartupCode::Internal => 88,
        }
    }

    /// The code for a machine code string.
    pub fn parse(s: &str) -> Option<StartupCode> {
        StartupCode::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// One startup failure: its class, what happened and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupError {
    pub code: StartupCode,
    pub message: String,
    pub hint: String,
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for StartupError {}

impl StartupError {
    pub fn new(code: StartupCode, message: impl Into<String>, hint: impl Into<String>) -> Self {
        StartupError {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }

    /// The JSON object of the stderr line.
    pub fn to_json(&self) -> Value {
        json!({KEY: {
            "code": self.code.as_str(),
            "message": self.message,
            "hint": self.hint,
        }})
    }

    /// The stderr line (one line, no newline).
    pub fn line(&self) -> String {
        self.to_json().to_string()
    }

    /// Prints the human message and then the JSON line to stderr; returns
    /// the exit status to use.
    pub fn report(&self) -> i32 {
        eprintln!("jonggrang: operator: {}", self.message);
        if !self.hint.is_empty() {
            eprintln!("jonggrang: hint: {}", self.hint);
        }
        eprintln!("{}", self.line());
        self.code.exit_code()
    }

    /// The error of a failed [`crate::operator::OperatorConfig::resolve`]:
    /// a bad `--mode` or a `--session` outside the allowed ones is `mode`,
    /// anything else (the team file's `operator:` block) is `config`.
    pub fn from_resolve(flags: &crate::operator::OperatorFlags, msg: &str) -> StartupError {
        let bad_flag_mode = flags.mode.is_some() && msg.starts_with("invalid mode");
        if bad_flag_mode {
            return StartupError::new(
                StartupCode::Mode,
                msg,
                "pass --mode read-only, control or full",
            );
        }
        if msg.starts_with("--session") {
            return StartupError::new(
                StartupCode::Mode,
                msg,
                "pick a --session in the allowed list, or widen operator.sessions / --allow-session",
            );
        }
        StartupError::new(
            StartupCode::Config,
            msg,
            "fix the operator: block of ~/.config/jonggrang/jonggrang.yaml (docs/operator-mcp.md)",
        )
    }

    /// Parses a stderr line printed by [`StartupError::report`]; `None` for
    /// any other line. An unknown code (a newer host) is `internal`.
    pub fn parse_line(line: &str) -> Option<StartupError> {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        let o = v.get(KEY)?;
        let code = o.get("code")?.as_str()?;
        let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(StartupError {
            code: StartupCode::parse(code).unwrap_or(StartupCode::Internal),
            message: text("message"),
            hint: text("hint"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operator::{OperatorConfig, OperatorFlags};

    #[test]
    fn codes_are_distinct_and_round_trip() {
        let mut exits = std::collections::HashSet::new();
        for c in StartupCode::ALL {
            assert!(exits.insert(c.exit_code()), "{c:?}");
            assert!(![0, 1, 2, 126, 127, 255].contains(&c.exit_code()));
            assert_eq!(StartupCode::parse(c.as_str()), Some(c));
            let e = StartupError::new(c, "m", "h");
            let back = StartupError::parse_line(&e.line()).unwrap();
            assert_eq!(back, e);
            assert!(!e.line().contains('\n'));
        }
        assert_eq!(StartupError::parse_line("error: nope"), None);
        assert_eq!(StartupError::parse_line("{\"other\":1}"), None);
        let future = StartupError::parse_line(r#"{"jonggrang_error":{"code":"new_thing"}}"#);
        assert_eq!(future.unwrap().code, StartupCode::Internal);
    }

    #[test]
    fn resolve_failures_are_classified() {
        let flag = OperatorFlags {
            mode: Some("god".into()),
            ..Default::default()
        };
        let msg = OperatorConfig::resolve(None, &flag, "default").unwrap_err();
        assert_eq!(
            StartupError::from_resolve(&flag, &msg).code,
            StartupCode::Mode
        );

        let block = json!({"mode": "god"});
        let none = OperatorFlags::default();
        let msg = OperatorConfig::resolve(Some(&block), &none, "default").unwrap_err();
        assert_eq!(
            StartupError::from_resolve(&none, &msg).code,
            StartupCode::Config
        );

        let scoped = OperatorFlags {
            session: Some("x".into()),
            sessions: vec!["a".into()],
            ..Default::default()
        };
        let msg = OperatorConfig::resolve(None, &scoped, "default").unwrap_err();
        assert_eq!(
            StartupError::from_resolve(&scoped, &msg).code,
            StartupCode::Mode
        );

        let block = json!({"confirm_timeout": 0});
        let msg = OperatorConfig::resolve(Some(&block), &none, "default").unwrap_err();
        assert_eq!(
            StartupError::from_resolve(&none, &msg).code,
            StartupCode::Config
        );
    }
}
