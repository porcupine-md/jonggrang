//! The term stream's request line (frames: [`crate::frame`]).

use alloc::string::String;

use serde::{Deserialize, Serialize};

/// What a term stream runs on the host: `jonggrang attach --follow-size [--session S]`
/// in a pty of this size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermRequest {
    /// Columns, at least 1.
    pub cols: u16,
    /// Rows, at least 1.
    pub rows: u16,
    /// A candi session name (letters, digits, `-`, `_`, `.`); `None`: the
    /// one `attach` picks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `$TERM` for the pty (default `xterm-256color`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
}

impl TermRequest {
    /// `cols` × `rows`, default session and `$TERM`.
    pub fn new(cols: u16, rows: u16) -> Self {
        TermRequest {
            cols,
            rows,
            session: None,
            term: None,
        }
    }

    /// Attach to this candi session.
    pub fn session(mut self, name: impl Into<String>) -> Self {
        self.session = Some(name.into());
        self
    }

    /// Use this `$TERM`.
    pub fn term(mut self, term: impl Into<String>) -> Self {
        self.term = Some(term.into());
        self
    }

    /// Is `s` a valid candi session name?
    pub fn valid_session(s: &str) -> bool {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{from_line, to_line};

    #[test]
    fn term_request_round_trips() {
        let t = TermRequest::new(120, 40).session("default");
        let line = to_line(&t).unwrap();
        assert_eq!(
            line,
            b"{\"cols\":120,\"rows\":40,\"session\":\"default\"}\n"
        );
        assert_eq!(from_line::<TermRequest>(&line).unwrap(), t);
        let t: TermRequest = from_line(b"{\"cols\":80,\"rows\":24}").unwrap();
        assert_eq!((t.cols, t.rows, t.session, t.term), (80, 24, None, None));
        assert!(TermRequest::valid_session("a-b_c.1"));
        assert!(!TermRequest::valid_session(""));
        assert!(!TermRequest::valid_session("a b"));
    }
}
