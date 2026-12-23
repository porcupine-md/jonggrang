//! Cursor CLI (`cursor-agent`): a stub (`available: false`). NOT VIABLE.
//!
//! Hooks (`hooks.json`, `preToolUse` → `{"permission":"deny"}`) are documented
//! for the desktop Agents Window only (<https://docs.grok.com/build/agents-window/hooks>;
//! cursor.com/docs now redirects there): no page says they apply to the CLI,
//! and users report CLI gaps (preToolUse skipped for some tools, imported
//! PreToolUse gates failing open:
//! <https://forum.cursor.com/t/cursor-agent-imported-claude-code-plugin-hooks-get-a-cursor-shaped-payload-so-pretooluse-gates-fail-open/173171>).
//! No flag or env var adds a hooks file at launch either (only
//! `~/.cursor/hooks.json` / `.cursor/hooks.json`). Revisit if the CLI's hooks
//! and a launch-time config are documented.
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "cursor";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["cursor-agent"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Yellow,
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
