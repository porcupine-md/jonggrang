//! opencode harness (plugin API V2).
//!
//! `install` writes a project plugin, `.opencode/plugins/jonggrang.ts`
//! (assets/opencode-plugin.ts), that pipes opencode's plugin hooks to
//! `jonggrang hook <event> --agent opencode` with the payload
//! `{event, tool, input, output, prompt, cwd, session_id, call_id,
//! stop_hook_active}` and applies the reply (the serialized
//! [`HookDecision`], as for Pi): a pre_tool block throws, context is appended
//! to the tool result or pushed as system text on the next model call, a stop
//! block prompts the session to continue. The jonggrang tools come from the
//! `jonggrang` MCP server in `.opencode/opencode.json` (`jonggrang_<tool>`).
//!
//! Launch: opencode has no permission flags; its base policy allows every
//! tool (only `.env` reads ask, and the hooks deny those for managed agents),
//! so both launch modes pass nothing. The skill pointer reaches the model
//! through the session_start context, there being no system-prompt flag.
use super::{field, flatten_text, render_json, Color, Spec, Tools};
use crate::install::{obj, read_json, write, write_json};
use jg_proto::{HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    &[]
}

pub const SPEC: Spec = Spec {
    name: "opencode",
    available: true,
    tools: Tools::Mcp {
        prefix: "jonggrang_",
    },
    color: Color::Cyan,
    skill_note: " You are an opencode agent: use the MCP tool names (`jonggrang_…`).",
    launch_args,
    skill_prompt_flag: None,
    normalize,
    render,
    install,
};

/// The plugin source; `"__JONGGRANG_BIN__"` (with quotes) is replaced by the
/// binary path as a JSON/TS string literal.
pub const OPENCODE_PLUGIN_TS: &str = include_str!("../../assets/opencode-plugin.ts");
const BIN_PLACEHOLDER: &str = "\"__JONGGRANG_BIN__\"";

/// The plugin with the binary path filled in.
pub fn opencode_plugin_source(bin: &Path) -> String {
    let lit = serde_json::to_string(&bin.display().to_string()).expect("string");
    OPENCODE_PLUGIN_TS.replace(BIN_PLACEHOLDER, &lit)
}

// ───────────────────────────── normalize ─────────────────────────────

/// opencode tool id → universal tool (V2 ids, and the V1 names still seen in
/// older builds: bash, task, list, multiedit).
pub fn opencode_tool(name: &str) -> Tool {
    match name {
        "read" => Tool::Read,
        "edit" | "multiedit" => Tool::Edit,
        "write" => Tool::Write,
        "shell" | "bash" => Tool::Bash,
        "grep" => Tool::Grep,
        "glob" | "list" => Tool::Glob,
        "subagent" | "task" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

/// A shell word in single quotes (for the synthetic multi-file command).
fn quote(p: &str) -> String {
    if !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+@:,=".contains(c)) {
        p.to_string()
    } else {
        format!("'{}'", p.replace('\'', r"'\''"))
    }
}

/// The path argument: V2 `path`, V1 `filePath`.
fn path_arg(ti: &Value) -> Option<String> {
    field(ti, "path")
        .or_else(|| field(ti, "filePath"))
        .or_else(|| field(ti, "file_path"))
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool") {
        if matches!(name.as_str(), "patch" | "apply_patch") {
            let text = field(ti, "patchText")
                .or_else(|| field(ti, "patch"))
                .or_else(|| field(ti, "command"))
                .unwrap_or_default();
            let files = super::codex::patch_paths(&text);
            match files.as_slice() {
                [(op, path)] => {
                    inp.tool = Some(if *op == super::codex::PatchOp::Add {
                        Tool::Write
                    } else {
                        Tool::Edit
                    });
                    inp.file_path = Some(path.clone());
                }
                [] => inp.tool = Some(Tool::Edit),
                // HookInput holds one path: a multi-file patch goes through
                // the bash guard as a command naming every file (see codex).
                many => {
                    inp.tool = Some(Tool::Bash);
                    let words: Vec<String> = many.iter().map(|(_, p)| quote(p)).collect();
                    inp.command = Some(format!("apply_patch -- {}", words.join(" ")));
                }
            }
        } else {
            let tool = opencode_tool(&name);
            match tool {
                Tool::Bash => {
                    inp.command = field(ti, "command").or_else(|| field(ti, "cmd"));
                }
                Tool::Grep => {
                    inp.pattern = field(ti, "include");
                    inp.file_path = path_arg(ti);
                }
                Tool::Glob => {
                    inp.pattern = field(ti, "pattern");
                    inp.file_path = path_arg(ti);
                }
                _ => inp.file_path = path_arg(ti),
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

/// The plugin reads the serialized decision, like Pi's extension.
fn render(_event: HookEvent, d: &HookDecision) -> crate::HookOutput {
    render_json(d)
}

// ───────────────────────────── install ─────────────────────────────

/// Env the MCP server needs, passed with opencode's `{env:NAME}` substitution.
const MCP_ENV: &[&str] = &["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"];
const PLUGIN_PKG: &str = "@opencode/plugin";

fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join(".opencode");

    let plugin_p = dir.join("plugins").join("jonggrang.ts");
    write(&plugin_p, &opencode_plugin_source(bin))?;

    // Project config under .opencode/ (the user's root opencode.json(c) is
    // left alone).
    let cfg_p = dir.join("opencode.json");
    let mut cfg = read_json(&cfg_p)?;
    cfg.entry("$schema")
        .or_insert_with(|| json!("https://opencode.ai/config.json"));
    let env: serde_json::Map<String, Value> = MCP_ENV
        .iter()
        .map(|k| (k.to_string(), json!(format!("{{env:{k}}}"))))
        .collect();
    obj(obj(&mut cfg, "mcp"), "servers").insert(
        "jonggrang".into(),
        json!({
            "type": "local",
            "command": [bin.display().to_string(), "mcp"],
            "environment": env,
        }),
    );
    write_json(&cfg_p, cfg)?;

    // The plugin imports `@opencode/plugin`; opencode installs the
    // dependencies a config directory's package.json lists.
    let pkg_p = dir.join("package.json");
    let mut pkg = read_json(&pkg_p)?;
    obj(&mut pkg, "dependencies")
        .entry(PLUGIN_PKG)
        .or_insert_with(|| json!("latest"));
    write_json(&pkg_p, pkg)?;

    Ok(vec![plugin_p, cfg_p, pkg_p])
}
