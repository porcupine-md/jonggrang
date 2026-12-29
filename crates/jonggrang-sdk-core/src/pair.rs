//! Pairing (stream kind `pair`): one request line, one reply line.

use alloc::string::String;

use serde::{Deserialize, Serialize};

use crate::Mode;

/// A new device asks to be paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    /// The one-time code `tunnel pair` printed on the host (`ABCD-EFGH`;
    /// case, dashes and spaces are ignored).
    pub code: String,
    /// The device's name, shown to whoever approves.
    pub name: String,
}

/// The host's answer to a [`PairRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairReply {
    /// Approved.
    pub ok: bool,
    /// The granted mode (when approved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// When the pairing expires, in Unix seconds (`None`: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// Why it was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PairReply {
    /// A refusal with this reason.
    pub fn refused(why: impl Into<String>) -> Self {
        PairReply {
            ok: false,
            mode: None,
            expires: None,
            error: Some(why.into()),
        }
    }

    /// An approval.
    pub fn approved(mode: Mode, expires: Option<u64>) -> Self {
        PairReply {
            ok: true,
            mode: Some(mode),
            expires,
            error: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{from_line, to_line};

    #[test]
    fn pair_messages_round_trip() {
        let req = PairRequest {
            code: "ABCD-EFGH".into(),
            name: "my phone".into(),
        };
        let line = to_line(&req).unwrap();
        assert_eq!(line, b"{\"code\":\"ABCD-EFGH\",\"name\":\"my phone\"}\n");
        assert_eq!(from_line::<PairRequest>(&line).unwrap(), req);

        let ok = PairReply::approved(Mode::Control, Some(1767225600));
        let line = to_line(&ok).unwrap();
        assert_eq!(
            line,
            b"{\"ok\":true,\"mode\":\"control\",\"expires\":1767225600}\n"
        );
        assert_eq!(from_line::<PairReply>(&line).unwrap(), ok);
        let no = PairReply::refused("wrong code");
        let line = to_line(&no).unwrap();
        assert_eq!(line, b"{\"ok\":false,\"error\":\"wrong code\"}\n");
        assert_eq!(from_line::<PairReply>(&line).unwrap(), no);
        // Unknown fields are ignored (protocol 1 is additive).
        let r: PairReply = from_line(b"{\"ok\":true,\"mode\":\"full\",\"new\":1}").unwrap();
        assert_eq!(r.mode, Some(Mode::Full));
    }
}
