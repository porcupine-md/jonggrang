//! Device modes and what each may do: the same words as the operator MCP
//! (`read-only`, `control`, `full`). Checked per stream kind when a
//! connection arrives ([`check_kind`]) and again per exec request
//! ([`check_exec`]). Transport-agnostic.

use std::fmt;
use std::str::FromStr;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::proto::StreamKind;

/// What a paired device may do on this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Look only: the operator stream with only its read tools. No exec, no
    /// forwards, no terminal. candi attach needs a read-only
    /// attach in candi's protocol, which it has not yet: refused for now.
    ReadOnly,
    /// candi attach and the allowlisted jonggrang commands ([`CONTROL_COMMANDS`]).
    Control,
    /// Everything: any exec, and the ssh stream when the daemon enables it.
    Full,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::ReadOnly, Mode::Control, Mode::Full];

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

impl FromStr for Mode {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.trim() {
            "read-only" | "readonly" | "ro" => Ok(Mode::ReadOnly),
            "control" => Ok(Mode::Control),
            "full" => Ok(Mode::Full),
            other => bail!("unknown mode {other:?} (read-only, control or full)"),
        }
    }
}

/// The `jonggrang` subcommands a `control` device may exec (argv[1]).
/// `runtime`/`candi` carry candi's remote protocol, `mcp-forward` local
/// MCP, `status` and `--version` the probes.
pub const CONTROL_COMMANDS: &[&str] = &["runtime", "candi", "mcp-forward", "status", "--version"];

/// May a peer with `mode` (`None`: not paired, or expired) open `kind`?
/// `ssh` says whether the daemon serves the ssh stream at all. `Err` is the
/// refusal reason the peer sees.
pub fn check_kind(mode: Option<Mode>, kind: StreamKind, ssh: bool) -> Result<(), String> {
    use StreamKind::*;
    let Some(mode) = mode else {
        return match kind {
            Pair => Ok(()),
            _ => {
                Err("this device is not paired with the host (run `jonggrang tunnel join`)".into())
            }
        };
    };
    match (kind, mode) {
        (Pair | Operator, _) => Ok(()),
        (Term, Mode::ReadOnly) => Err("the term stream needs mode control or full".into()),
        (Term, Mode::Control | Mode::Full) => Ok(()),
        (Candi, Mode::ReadOnly) => {
            Err("read-only devices cannot attach yet (candi has no read-only attach)".into())
        }
        (Exec | Fwd, Mode::ReadOnly) => Err(format!("{kind} streams need mode control or full")),
        (Ssh, Mode::Full) if !ssh => {
            Err("the ssh stream is off on this host (tunnel up --ssh)".into())
        }
        (Ssh, Mode::Full) => Ok(()),
        (Ssh, _) => Err("the ssh stream needs mode full".into()),
        (Candi | Exec | Fwd, Mode::Control | Mode::Full) => Ok(()),
    }
}

/// One command an exec stream asks the host to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecRequest {
    /// A program and its arguments, no shell. `jonggrang` runs the
    /// daemon's own binary.
    Argv(Vec<String>),
    /// A command line for `sh -c` (mode full only).
    Shell(String),
    /// Files dropped onto a pane: make the host's private drop dir (0700,
    /// files older than a day removed) and print it. Run by the daemon
    /// itself, no shell, so `control` devices may use it.
    DropDir,
    /// Write stdin to this path (0600, new file) inside the drop dir.
    DropPut(String),
}

/// May a device with `mode` run `req`?
pub fn check_exec(mode: Mode, req: &ExecRequest) -> Result<(), String> {
    match (mode, req) {
        (Mode::Full, ExecRequest::Argv(v)) if v.is_empty() => Err("empty command".into()),
        (Mode::Full, _) => Ok(()),
        (Mode::ReadOnly, _) => Err("read-only devices cannot run commands".into()),
        (Mode::Control, ExecRequest::DropDir | ExecRequest::DropPut(_)) => Ok(()),
        (Mode::Control, ExecRequest::Shell(_)) => Err(
            "control devices cannot run shell commands, only allowlisted jonggrang commands".into(),
        ),
        (Mode::Control, ExecRequest::Argv(v)) => {
            let ok = v.first().is_some_and(|p| p == "jonggrang")
                && v.get(1)
                    .is_some_and(|c| CONTROL_COMMANDS.contains(&c.as_str()));
            if ok {
                Ok(())
            } else {
                Err(format!(
                    "control devices may run only `jonggrang {}`",
                    CONTROL_COMMANDS.join("|")
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use StreamKind::*;

    /// The mode enforcement table (docs/tunnel.md "Modes").
    #[test]
    fn mode_enforcement_table() {
        // (mode, kind, ssh on, allowed)
        let table: &[(Option<Mode>, StreamKind, bool, bool)] = &[
            (None, Pair, false, true),
            (None, Candi, true, false),
            (None, Exec, true, false),
            (None, Fwd, true, false),
            (None, Ssh, true, false),
            (None, Operator, true, false),
            (None, Term, true, false),
            (Some(Mode::ReadOnly), Operator, false, true),
            (Some(Mode::ReadOnly), Term, false, false),
            (Some(Mode::Control), Operator, false, true),
            (Some(Mode::Control), Term, false, true),
            (Some(Mode::Full), Operator, false, true),
            (Some(Mode::Full), Term, false, true),
            (Some(Mode::ReadOnly), Pair, false, true),
            (Some(Mode::ReadOnly), Candi, true, false),
            (Some(Mode::ReadOnly), Exec, true, false),
            (Some(Mode::ReadOnly), Fwd, true, false),
            (Some(Mode::ReadOnly), Ssh, true, false),
            (Some(Mode::Control), Candi, false, true),
            (Some(Mode::Control), Exec, false, true),
            (Some(Mode::Control), Fwd, false, true),
            (Some(Mode::Control), Ssh, true, false),
            (Some(Mode::Full), Candi, false, true),
            (Some(Mode::Full), Exec, false, true),
            (Some(Mode::Full), Fwd, false, true),
            (Some(Mode::Full), Ssh, false, false),
            (Some(Mode::Full), Ssh, true, true),
        ];
        for &(mode, kind, ssh, want) in table {
            assert_eq!(
                check_kind(mode, kind, ssh).is_ok(),
                want,
                "{mode:?} {kind} ssh={ssh}"
            );
        }
        let argv = |v: &[&str]| ExecRequest::Argv(v.iter().map(|s| s.to_string()).collect());
        let exec: &[(Mode, ExecRequest, bool)] = &[
            (Mode::ReadOnly, argv(&["jonggrang", "status"]), false),
            (
                Mode::Control,
                argv(&["jonggrang", "runtime", "session", "list"]),
                true,
            ),
            (Mode::Control, argv(&["jonggrang", "--version"]), true),
            (Mode::Control, argv(&["jonggrang", "task", "add"]), false),
            (Mode::Control, argv(&["jonggrang"]), false),
            (Mode::Control, argv(&["rm", "-rf", "/"]), false),
            (
                Mode::Control,
                ExecRequest::Shell("jonggrang status".into()),
                false,
            ),
            (Mode::Full, argv(&["rm", "x"]), true),
            (Mode::Full, ExecRequest::Shell("ls".into()), true),
            (Mode::Full, argv(&[]), false),
            (Mode::ReadOnly, ExecRequest::DropDir, false),
            (Mode::ReadOnly, ExecRequest::DropPut("/x".into()), false),
            (Mode::Control, ExecRequest::DropDir, true),
            (Mode::Control, ExecRequest::DropPut("/x".into()), true),
            (Mode::Full, ExecRequest::DropDir, true),
        ];
        for (mode, req, want) in exec {
            assert_eq!(check_exec(*mode, req).is_ok(), *want, "{mode} {req:?}");
        }
    }

    #[test]
    fn modes_parse_and_print() {
        for m in Mode::ALL {
            assert_eq!(m.as_str().parse::<Mode>().unwrap(), m);
            assert_eq!(
                serde_json::to_string(&m).unwrap(),
                format!("\"{}\"", m.as_str())
            );
        }
        assert!("root".parse::<Mode>().is_err());
    }
}
