//! Grok Build CLI (`grok`, xAI): a stub (`available: false`). NOT VIABLE for
//! the interactive TUI (no additive launch injection).
//!
//! Hooks are Claude-shaped and fit (<https://docs.grok.com/build/features/hooks>).
//! But extra hooks/MCP come only from `~/.grok/` or `.grok/`; `--plugin-dir`
//! is documented for `grok agent stdio` only, `GROK_HOME` replaces the whole
//! home (auth and sessions too), and the `GROK_CONFIG` overlay cannot add
//! hooks, MCP or plugins (<https://docs.grok.com/build/settings/reference>,
//! <https://docs.grok.com/build/cli/reference>). Revisit if the TUI takes
//! `--plugin-dir`.
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "grok";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["grok"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Blue,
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
