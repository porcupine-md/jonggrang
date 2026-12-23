//! `jonggrang.exec` / `jonggrang.exec.result`: run an allowlisted jonggrang
//! CLI command on the machine of the session's server.
//!
//! candi is embedded in the `jonggrang` binary. A client attached to a remote
//! server (`jonggrang attach --remote`) must not run `jonggrang …` on its own
//! machine: the project lives next to the server. The server runs the command
//! with its own executable and the client polls for the outcome, so a slow
//! command (`branch`) never holds the client's serial endpoint lane.

use serde::{Deserialize, Serialize};

/// Start `jonggrang --root <root> <args…>` in `root` on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecParams {
    /// Project (or branch) directory: the command's cwd and `--root`.
    pub root: String,
    /// Subcommand and operands, without `--root` (see [`jonggrang_exec_allowed`]).
    pub args: Vec<String>,
}

/// Poll a job started by `jonggrang.exec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecResultParams {
    pub job: String,
}

/// Outcome of a `jonggrang.exec` job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecOutcome {
    pub success: bool,
    /// Exit code; absent when the process was killed by a signal or did not start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Tail of stdout (bounded).
    pub stdout: String,
    /// Tail of stderr (bounded).
    pub stderr: String,
}

/// `jonggrang.root`: which jonggrang project each directory belongs to, on
/// the server's filesystem, and how the server's jonggrang binary is invoked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangRootParams {
    /// Absolute directories (pane cwds). At most [`JONGGRANG_ROOT_MAX_CWDS`].
    pub cwds: Vec<String>,
}

/// Most directories one `jonggrang.root` request may ask about.
pub const JONGGRANG_ROOT_MAX_CWDS: usize = 256;

/// One directory's project: the nearest ancestor holding `.jonggrang/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangRootEntry {
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

const MAX_OPERAND_BYTES: usize = 200;

/// A name or other operand: not a flag, no control characters.
fn operand(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_OPERAND_BYTES
        && !value.starts_with('-')
        && !value.chars().any(char::is_control)
}

/// Whether `args` (after `--root <root>`) is one of the commands a client may
/// run on the server. Everything else is rejected:
///
/// - `branch [NAME]`, `branch close NAME [--no-push] [--yes]`,
///   `branch list [--json]`, and the same under the old name `clone`
/// - `--json agent list` (the hidden-agent ledger query)
/// - `agent hide NAME`, `agent show NAME|--all`, `agent stop NAME`,
///   `agent rename OLD NEW`, `agent add --role worker --harness claude|pi`
/// - `compact on|off|status` (auto compact mode on a small terminal)
pub fn jonggrang_exec_allowed(args: &[String]) -> bool {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["branch" | "clone"] => true,
        ["branch" | "clone", "list"] | ["branch" | "clone", "list", "--json"] => true,
        ["branch" | "clone", "close", name, flags @ ..] => {
            operand(name)
                && flags.len() <= 2
                && flags
                    .iter()
                    .all(|flag| matches!(*flag, "--no-push" | "--yes"))
                && (flags.len() < 2 || flags[0] != flags[1])
        }
        ["branch" | "clone", name] => operand(name) && !matches!(*name, "close" | "list"),
        ["--json", "agent", "list"] => true,
        ["agent", "hide" | "stop", name] => operand(name),
        ["agent", "show", "--all"] => true,
        ["agent", "show", name] => operand(name),
        ["agent", "rename", old, new] => operand(old) && operand(new),
        ["agent", "add", "--role", "worker", "--harness", "claude" | "pi"] => true,
        ["compact", "on" | "off" | "status"] => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::jonggrang_exec_allowed;

    fn allowed(args: &[&str]) -> bool {
        jonggrang_exec_allowed(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn allowlist_accepts_the_client_commands() {
        for verb in ["branch", "clone"] {
            for args in [
                &[verb][..],
                &[verb, "feat-2"],
                &[verb, "list"],
                &[verb, "list", "--json"],
                &[verb, "close", "feat"],
                &[verb, "close", "feat", "--no-push", "--yes"],
            ] {
                assert!(allowed(args), "{args:?}");
            }
        }
        for args in [
            &["--json", "agent", "list"][..],
            &["agent", "hide", "worker-2"],
            &["agent", "show", "worker-2"],
            &["agent", "show", "--all"],
            &["agent", "stop", "worker-2"],
            &["agent", "rename", "worker-2", "fixer"],
            &["agent", "add", "--role", "worker", "--harness", "claude"],
            &["agent", "add", "--role", "worker", "--harness", "pi"],
            &["compact", "on"],
            &["compact", "off"],
            &["compact", "status"],
        ] {
            assert!(allowed(args), "{args:?}");
        }
    }

    #[test]
    fn allowlist_rejects_other_subcommands_and_flags() {
        for args in [
            &[][..],
            &["--root", "/elsewhere", "clone"],
            &["task", "done"],
            &["init"],
            &["skill"],
            &["board"],
            &["agent", "list"],
            &["agent", "forget", "--all"],
            &["compact"],
            &["compact", "toggle"],
            &["compact", "on", "--json"],
            &["agent", "restart", "worker-2"],
            &["agent", "add", "--role", "lead", "--harness", "claude"],
            &["agent", "add", "--role", "worker", "--harness", "sh"],
            &["agent", "hide", "--all"],
            &["agent", "hide", "a", "b"],
            &["agent", "rename", "a", "--json"],
            &["--json", "agent", "list", "--all"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
        for verb in ["branch", "clone"] {
            for args in [
                &[verb, "--force"][..],
                &[verb, "close"],
                &[verb, "close", "feat", "--force"],
                &[verb, "close", "feat", "--yes", "--yes"],
                &[verb, "close", "feat", "--no-push", "--yes", "--no-push"],
                &[verb, "close", "-x"],
                &[verb, "a\nb"],
                &[verb, "feat", "extra"],
                &["--root", "/elsewhere", verb],
            ] {
                assert!(!allowed(args), "{args:?}");
            }
            assert!(!allowed(&[verb, &"x".repeat(201)]));
        }
        assert!(!allowed(&["branches"]));
    }
}
