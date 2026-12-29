//! Device modes: the operator MCP's words (`read-only`, `control`, `full`).

use core::fmt;
use core::str::FromStr;

use serde::{Deserialize, Serialize};

/// What a paired device may do on a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Look only: the operator API's read tools. No exec, forwards or terminal.
    ReadOnly,
    /// The operator API (risky tools need a confirm on the host), the
    /// terminal, candi attach and the allowlisted jonggrang commands.
    Control,
    /// Everything: any exec, and the ssh stream when the daemon enables it.
    Full,
}

impl Mode {
    /// Every mode, lowest first.
    pub const ALL: [Mode; 3] = [Mode::ReadOnly, Mode::Control, Mode::Full];

    /// `read-only`, `control` or `full`.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::ReadOnly => "read-only",
            Mode::Control => "control",
            Mode::Full => "full",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseModeError(pub alloc::string::String);

impl fmt::Display for ParseModeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown mode {:?} (read-only, control or full)", self.0)
    }
}

impl core::error::Error for ParseModeError {}

impl FromStr for Mode {
    type Err = ParseModeError;
    /// Also accepts `readonly` and `ro`.
    fn from_str(s: &str) -> Result<Self, ParseModeError> {
        match s.trim() {
            "read-only" | "readonly" | "ro" => Ok(Mode::ReadOnly),
            "control" => Ok(Mode::Control),
            "full" => Ok(Mode::Full),
            other => Err(ParseModeError(other.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_parse_and_print() {
        for m in Mode::ALL {
            assert_eq!(m.as_str().parse::<Mode>().unwrap(), m);
            assert_eq!(
                serde_json::to_string(&m).unwrap(),
                alloc::format!("\"{}\"", m.as_str())
            );
        }
        assert_eq!("ro".parse::<Mode>().unwrap(), Mode::ReadOnly);
        let e = "root".parse::<Mode>().unwrap_err();
        assert_eq!(
            alloc::format!("{e}"),
            "unknown mode \"root\" (read-only, control or full)"
        );
    }
}
