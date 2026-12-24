//! Antigravity CLI (`agy`): a stub (`available: false`). NOT VIABLE (no
//! launch injection).
//!
//! Hooks fit (`PreToolUse` → `{"decision":"deny","reason"}`:
//! <https://antigravity.google/docs/hooks?tab=cli>) and MCP too, but they
//! load only from `~/.gemini/config/` and `<workspace>/.agents/`; plugins come
//! only from `agy plugin install` (writes the home). `--settings` overrides
//! settings keys, which hold neither hooks nor MCP
//! (<https://antigravity.google/docs/settings/>,
//! <https://antigravity.google/docs/cli/reference/>).
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "antigravity";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["agy"],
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
