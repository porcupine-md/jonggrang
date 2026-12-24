//! Factory Droid harness: a stub slot (`available: false`). NOT VIABLE yet:
//! the jonggrang tools cannot reach a droid session without writing into the
//! project or the user's `~/.factory`.
//!
//! What works (docs.factory.com, 2026-12):
//! - Hooks are Claude-Code compatible (`PreToolUse` deny via
//!   `hookSpecificOutput.permissionDecision`, `Stop` block, `additionalContext`
//!   on prompt/session start) and can be passed per process with
//!   `--settings <file>` ("Runtime" level, merged on top of the hierarchy):
//!   <https://docs.factory.com/harness/hooks>,
//!   <https://docs.factory.com/droid-cli/cli-reference>.
//! - `--auto low|medium|high`, `--append-system-prompt`, `-m/--model`,
//!   `--reasoning-effort` (none|off|minimal|low|medium|high|xhigh|max).
//!
//! What blocks it: MCP servers are read only from `~/.factory/mcp.json` and
//! `.factory/mcp.json` in the project or its ancestors; there is no
//! `--mcp-config` flag and no `mcpServers` settings key, and no
//! `FACTORY_HOME` variable (<https://docs.factory.com/harness/mcp>). The only
//! documented relocation is a different `HOME`
//! (<https://docs.factory.com/droid-exec/ci-and-locked-down-environments>),
//! which drops the user's login and changes `HOME` for git, ssh and every
//! command the agent runs. Also unconfirmed: whether the interactive TUI
//! honours `--settings` hooks before the folder-trust prompt.
//!
//! Revisit when droid gains an MCP config flag (or `mcpServers` in a
//! `--settings` file): the hooks side would be a copy of the Claude adapter
//! with the tool names `Execute` (command), `Create`/`Edit`/`Read`
//! (file_path), `ApplyPatch` (input: codex-style patch), `Grep` (pattern).
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "droid";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["droid"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Green,
    skill_note: "",
    launch_args,
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render: |_, d| render_json(d),
    install,
    installed,
    strategies: &[],
    env_allow: &[],
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

fn not_yet() -> Error {
    Error::Invalid(format!("{NAME} is not supported yet"))
}

fn normalize(_v: &Value, _inp: &mut HookInput) -> Result<()> {
    Err(not_yet())
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(not_yet())
}

fn installed(_root: &Path) -> bool {
    false
}

/// Model and effort flags: none yet.
fn model_args(m: &ModelCtx) -> Result<Launch> {
    model_not_supported(NAME, m)
}
