//! Amp (`amp`, Sourcegraph): a stub (`available: false`). NOT VIABLE (the
//! hook cannot be injected at launch).
//!
//! Its pre-tool hook is a TS plugin (`tool.call` → `{action:
//! "reject-and-continue", message}`: <https://ampcode.com/docs/plugin-api>),
//! and MCP fits (`--mcp-config`), but plugins load only from `.amp/plugins/`
//! or `~/.config/amp/plugins/` (<https://ampcode.com/docs/customize/plugins>);
//! `--settings-file` replaces the user settings file. Revisit if a
//! `--plugin <path>` flag is documented.
use super::{model_not_supported, render_json, Color, Launch, ModelCtx, Spec, Tools};
use jg_proto::{Error, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "amp";

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: false,
    commands: &["amp"],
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
