//! Goose (`goose`): a stub (`available: false`). NOT VIABLE (hooks cannot be
//! injected at launch).
//!
//! Hooks fit (`PreToolUse` in a plugin's `hooks/hooks.json`,
//! `{"decision":"block","reason"}`:
//! <https://goose-docs.ai/docs/guides/context-engineering/hooks.md>) and MCP
//! injects cleanly (`goose session --with-extension`), but plugins are found
//! only in `~/.agents/plugins/` or `<project>/.agents/plugins/`;
//! `GOOSE_PATH_ROOT` moves config, data and sessions all at once
//! (<https://goose-docs.ai/docs/guides/environment-variables.md>).
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "goose";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["goose"],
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
