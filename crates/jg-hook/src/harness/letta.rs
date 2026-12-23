//! Letta Code (`letta`): a stub (`available: false`). NOT VIABLE (no
//! documented launch injection).
//!
//! Settings hooks are deprecated in favour of mods
//! (<https://docs.letta.com/letta-code/hooks>,
//! <https://docs.letta.com/configuration/mods/index.md>); mods load from
//! `~/.letta/mods/` only per the docs. `LETTA_MODS_DIR` / `LETTA_CONFIG_DIR`
//! exist in the source only and replace rather than add; MCP is per agent
//! in `~/.letta/settings.json`.
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "letta";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["letta"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Magenta,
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
