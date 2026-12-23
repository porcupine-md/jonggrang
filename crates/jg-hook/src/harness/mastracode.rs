//! Mastra Code (`mastracode`): a stub (`available: false`). NOT VIABLE (no
//! launch injection for the binary).
//!
//! Hooks fit (`PreToolUse`, block = exit 2 with a reason:
//! <https://code.mastra.ai/configuration>) and MCP too, but both load only
//! from `~/.mastracode/` and `.mastracode/`; the binary takes no flag or env
//! var for an extra hooks/MCP file. Injection needs a custom Node launcher
//! calling `runTui({createMastraCode: …})` (<https://code.mastra.ai/customization>),
//! i.e. not running `mastracode` itself.
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "mastracode";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["mastracode"],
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
