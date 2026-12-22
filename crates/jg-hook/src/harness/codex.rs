//! Codex stub. `available: false` until an adapter task fills this module.
use super::{render_json, Color, Spec, Tools};
use jg_proto::{Error, HookEvent, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

fn unsupported() -> Error {
    Error::Invalid("codex is not supported yet".into())
}

fn normalize(_v: &Value, _inp: &mut HookInput) -> Result<()> {
    Err(unsupported())
}

fn render(_event: HookEvent, d: &jg_proto::HookDecision) -> crate::HookOutput {
    render_json(d)
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(unsupported())
}

pub const SPEC: Spec = Spec {
    name: "codex",
    available: false,
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Green,
    skill_note: "",
    launch_args,
    skill_prompt_flag: None,
    normalize,
    render,
    install,
};
