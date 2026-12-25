//! Kilo Code CLI harness (`kilo`; older installs `kilo-code`).
//!
//! Kilo is built on opencode and keeps its V1 plugin API
//! (<https://kilo.ai/docs/automate/extending/plugins>): a JS module whose
//! export returns hooks — `tool.execute.before` (throw to block; the error
//! is the tool's result), `tool.execute.after`, `chat.message`, `event`
//! (`session.idle` ends a turn). `assets/kilo-plugin.js` pipes them to
//! `jonggrang hook <event> --agent kilo` with the same payload as the
//! opencode plugin (`{event, tool, input, output, prompt, cwd, session_id,
//! call_id, stop_hook_active}`) and applies the serialized decision.
//!
//! Launch (<https://kilo.ai/docs/contributing/architecture/cli-runtime>:
//! layered, deep-merged config): `KILO_CONFIG_DIR=<global>` (an extra
//! config directory above the project's; its `plugin/` holds the plugin)
//! and `KILO_CONFIG=<global>/kilo.json` (an extra config file: the
//! `jonggrang` local MCP server, tools `jonggrang_<tool>`). Credentials stay
//! where they are; nothing is written into the project or `~/.config/kilo`.
//! Model: `-m provider/model` (<https://kilo.ai/docs/code-with-ai/platforms/cli-reference>);
//! effort is only documented for `kilo run --variant`, so it is refused.
//!
//! UNVERIFIED: Kilo is not installed where this was written. In particular
//! that `plugin/` inside `KILO_CONFIG_DIR` is loaded and that Kilo calls
//! `experimental.chat.system.transform` (without it, prompt/session
//! context is dropped; blocks still work).
use super::{
    field, flatten_text, render_json, Color, Launch, LaunchCtx, ModelCtx, Spec, Strategy, Tools,
};
use crate::install::{write, write_json};
use jg_proto::{Error, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "kilo";

fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--auto"]
    } else {
        &[]
    }
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: true,
    commands: &["kilo", "kilo-code"],
    tools: Tools::Mcp {
        prefix: "jonggrang_",
    },
    color: Color::Green,
    skill_note: " You are a Kilo agent: use the MCP tool names (`jonggrang_…`).",
    launch_args,
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render: |_, d| render_json(d),
    install,
    installed: |_| false,
    uninstall: |_| Ok(Vec::new()),
    strategies: &[Strategy::Env(launch_env)],
    env_allow: super::PROVIDER_KEYS,
    model_args,
};

/// `-m provider/model`; no effort.
fn model_args(m: &ModelCtx) -> Result<Launch> {
    if let Some(e) = m.effort {
        return Err(Error::Invalid(format!(
            "{NAME} cannot set effort {e} at launch (only `kilo run --variant` takes one)"
        )));
    }
    let mut l = Launch::default();
    if let Some(model) = m.model {
        let ok = model
            .split_once('/')
            .is_some_and(|(p, id)| !p.is_empty() && !id.is_empty());
        if !ok {
            return Err(Error::Invalid(format!(
                "{NAME} model {model:?} must be provider/model (e.g. anthropic/claude-sonnet-4)"
            )));
        }
        l.args.extend(["-m".to_string(), model.to_string()]);
    }
    Ok(l)
}

/// The plugin source; `"__JONGGRANG_BIN__"` (with quotes) becomes the
/// binary path as a JS string literal.
pub const KILO_PLUGIN_JS: &str = include_str!("../../assets/kilo-plugin.js");

pub fn kilo_plugin_source(bin: &Path) -> String {
    let lit = serde_json::to_string(&bin.display().to_string()).expect("string");
    KILO_PLUGIN_JS.replace("\"__JONGGRANG_BIN__\"", &lit)
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("input").unwrap_or(&empty);
    let path = |ti: &Value| {
        field(ti, "filePath")
            .or_else(|| field(ti, "path"))
            .or_else(|| field(ti, "file_path"))
    };
    if let Some(name) = field(v, "tool") {
        if matches!(name.as_str(), "patch" | "apply_patch") {
            let text = field(ti, "patchText")
                .or_else(|| field(ti, "patch"))
                .unwrap_or_default();
            let files = super::codex::patch_paths(&text);
            inp.file_paths = files.iter().map(|(_, p)| p.clone()).collect();
            inp.tool = Some(match files.as_slice() {
                [(super::codex::PatchOp::Add, _)] => Tool::Write,
                _ => Tool::Edit,
            });
            inp.file_path = inp.file_paths.first().cloned();
        } else {
            let tool = super::opencode::opencode_tool(&name);
            match tool {
                Tool::Bash => inp.command = field(ti, "command"),
                Tool::Grep => {
                    inp.pattern = field(ti, "include");
                    inp.file_path = path(ti);
                }
                Tool::Glob => {
                    inp.pattern = field(ti, "pattern");
                    inp.file_path = path(ti);
                }
                _ => inp.file_path = path(ti),
            }
            inp.tool = Some(tool);
        }
    }
    inp.output = v
        .get("output")
        .filter(|r| !r.is_null())
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

/// Env the MCP server needs, through Kilo's `{env:NAME}` substitution
/// (resolved in `KILO_CONFIG`, a trusted layer).
const MCP_ENV: &[&str] = &["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"];

/// The config `KILO_CONFIG` points at: the jonggrang MCP server.
pub fn config(bin: &Path) -> Map<String, Value> {
    let env: Map<String, Value> = MCP_ENV
        .iter()
        .map(|k| (k.to_string(), json!(format!("{{env:{k}}}"))))
        .collect();
    let mut cfg = Map::new();
    cfg.insert(
        "mcp".into(),
        json!({ "jonggrang": {
            "type": "local",
            "command": [bin.display().to_string(), "mcp"],
            "environment": env,
            "enabled": true,
        }}),
    );
    cfg
}

/// `KILO_CONFIG_DIR=<global>` (plugin) and `KILO_CONFIG=<global>/kilo.json` (MCP).
fn launch_env(c: &LaunchCtx) -> Result<Launch> {
    let plugin_p = c.global.join("plugin").join("jonggrang.js");
    write(&plugin_p, &kilo_plugin_source(c.bin))?;
    let cfg_p = c.global.join("kilo.json");
    write_json(&cfg_p, config(c.bin))?;
    Ok(Launch {
        args: vec![],
        env: vec![
            ("KILO_CONFIG_DIR".into(), c.global.display().to_string()),
            ("KILO_CONFIG".into(), cfg_p.display().to_string()),
        ],
        files: vec![plugin_p, cfg_p],
    })
}

/// Launch env only: never project files.
fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} gets its hooks at launch; there are no project files to install"
    )))
}
