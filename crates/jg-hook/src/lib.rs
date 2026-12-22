//! Universal hook: normalise -> policies -> render. See ARCHITECTURE.md "Hooks".
use jg_proto::*;
use std::path::Path;

/// What the CLI must do after a hook ran: print `stdout`, print `stderr`, exit.
#[derive(Debug, Clone, PartialEq)]
pub struct HookOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Full hook run. `kind` is "claude" | "pi"; `event` is the universal event;
/// `raw` is the agent's native stdin JSON.
pub fn run(
    kind: &str,
    event: HookEvent,
    raw: &str,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
) -> HookOutput {
    let _ = (kind, event, raw, id, ledger, inbox);
    todo!("jg-hook")
}

/// Install hook wiring for `kind` into the project at `root`, pointing at the
/// `jonggrang` binary `bin`. Also registers the MCP server (`bin mcp`).
pub fn install(kind: &str, root: &Path, bin: &Path) -> Result<Vec<std::path::PathBuf>> {
    let _ = (kind, root, bin);
    todo!("jg-hook")
}
