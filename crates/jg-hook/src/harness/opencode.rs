//! opencode harness (plugin API V2).
//!
//! At launch, `OPENCODE_CONFIG_DIR` points at `.jonggrang/launch/opencode/`
//! holding a plugin, `plugins/jonggrang.ts` (assets/opencode-plugin.ts);
//! `install` (`jonggrang init`) writes the same under `.opencode/`. It pipes opencode's plugin hooks to
//! `jonggrang hook <event> --agent opencode` with the payload
//! `{event, tool, input, output, prompt, cwd, session_id, call_id,
//! stop_hook_active}` and applies the reply (the serialized
//! [`HookDecision`], as for Pi): a pre_tool block throws, context is appended
//! to the tool result or pushed as system text on the next model call, a stop
//! block prompts the session to continue. The jonggrang tools come from the
//! `jonggrang` MCP server in that directory's `opencode.json` (`jonggrang_<tool>`).
//!
//! Launch: opencode has no permission flags; its base policy allows every
//! tool (only `.env` reads ask, and the hooks deny those for managed agents),
//! so both launch modes pass nothing. The skill pointer reaches the model
//! through the session_start context, there being no system-prompt flag.
use super::{field, flatten_text, render_json, Color, Launch, LaunchCtx, Spec, Strategy, Tools};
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
    commands: &["opencode"],
    tools: Tools::Mcp {
        prefix: "jonggrang_",
    },
    color: Color::Cyan,
    skill_note: " You are an opencode agent: use the MCP tool names (`jonggrang_…`).",
    launch_args,
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render,
    install,
    installed,
    uninstall,
    strategies: &[Strategy::Env(launch_env), Strategy::ProjectFiles],
    env_allow: super::PROVIDER_KEYS,
    model_args,
};

/// Levels opencode's `reasoningEffort` provider option takes (`off` is `none`).
const EFFORTS: &[super::Effort] = &[
    super::Effort::Off,
    super::Effort::Minimal,
    super::Effort::Low,
    super::Effort::Medium,
    super::Effort::High,
    super::Effort::Xhigh,
];

/// `--model provider/model`, and the effort as the model's
/// `reasoningEffort` option in a generated config file that
/// `OPENCODE_CONFIG` points at (merged over the other configs, so it
/// works with project files from `jonggrang init` too). One file per
/// model and effort, so agents with different settings never share one.
fn model_args(m: &super::ModelCtx) -> Result<Launch> {
    let split = |model: &str| -> Option<(String, String)> {
        let (p, id) = model.split_once('/')?;
        (!p.is_empty() && !id.is_empty()).then(|| (p.to_string(), id.to_string()))
    };
    let parts = match m.model {
        Some(model) => Some(split(model).ok_or_else(|| {
            jg_proto::Error::Invalid(format!(
                "opencode model {model:?} must be provider/model (e.g. openai/gpt-5.5)"
            ))
        })?),
        None => None,
    };
    let mut l = Launch::default();
    if let Some(model) = m.model {
        l.args.extend(["--model".to_string(), model.to_string()]);
    }
    let Some(e) = m.effort else { return Ok(l) };
    if !EFFORTS.contains(&e) {
        return Err(super::effort_refused("opencode", e, EFFORTS));
    }
    let Some((provider, id)) = parts else {
        return Err(jg_proto::Error::Invalid(
            "opencode sets effort per model: give a provider/model with the effort".into(),
        ));
    };
    let Some(dir) = m.dir else { return Ok(l) };
    let v = match e {
        super::Effort::Off => "none",
        e => e.as_str(),
    };
    let slug: String = format!("{provider}-{id}-{v}")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect();
    let p = dir.join("models").join(format!("{slug}.json"));
    let mut cfg = serde_json::Map::new();
    cfg.insert("$schema".into(), json!("https://opencode.ai/config.json"));
    cfg.insert(
        "provider".into(),
        json!({ provider: { "models": { id: { "options": { "reasoningEffort": v } } } } }),
    );
    write_json(&p, cfg)?;
    l.env
        .push(("OPENCODE_CONFIG".into(), p.display().to_string()));
    l.files.push(p);
    Ok(l)
}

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
            // An edit tool, even for several files: the policies check every
            // path in file_paths before it runs (as for codex). A one-file
            // Add is a Write; no header (malformed patch): no target.
            inp.file_paths = files.iter().map(|(_, p)| p.clone()).collect();
            inp.tool = Some(match files.as_slice() {
                [(super::codex::PatchOp::Add, _)] => Tool::Write,
                _ => Tool::Edit,
            });
            inp.file_path = inp.file_paths.first().cloned();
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

/// Strategy 2: `OPENCODE_CONFIG_DIR=<launch dir>`, an extra config
/// directory opencode reads like a project `.opencode/` (plugins/,
/// opencode.json, package.json dependencies), on top of the user's and
/// the project's own config.
///
/// UNVERIFIED: opencode is not installed where this was written. Built from
/// the opencode docs (`OPENCODE_CONFIG_DIR`: custom config directory,
/// searched for agents, commands, modes and plugins like `.opencode`).
fn launch_env(c: &LaunchCtx) -> Result<Launch> {
    let files = write_config_dir(c.global, c.bin)?;
    Ok(Launch {
        args: vec![],
        env: vec![("OPENCODE_CONFIG_DIR".into(), c.global.display().to_string())],
        files,
    })
}

/// First line of the generated plugin: what marks a file as ours.
const HEADER: &str = "// jonggrang — opencode plugin.";

/// `.opencode/plugins/jonggrang.ts` (when ours), our MCP server out of
/// `.opencode/opencode.json` and our plugin dependency out of
/// `.opencode/package.json` (each deleted when nothing else is left).
fn uninstall(root: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join(".opencode");
    let mut out = Vec::new();
    let plugin_p = dir.join("plugins").join("jonggrang.ts");
    let had_plugin = crate::install::remove_if_ours(&plugin_p, HEADER)?;
    if had_plugin {
        out.push(plugin_p);
        crate::install::remove_empty_dirs(&dir.join("plugins"), root);
    }
    let cfg_p = dir.join("opencode.json");
    if cfg_p.is_file() {
        let before = read_json(&cfg_p)?;
        let mut cfg = before.clone();
        if let Some(servers) = cfg
            .get_mut("mcp")
            .and_then(|m| m.get_mut("servers"))
            .and_then(Value::as_object_mut)
        {
            servers.remove("jonggrang");
        }
        crate::install::prune_empty(&mut cfg);
        // `$schema` alone (ours, from install) is nothing left.
        if cfg.len() == 1 && cfg.contains_key("$schema") && cfg != before {
            cfg.clear();
        }
        if crate::install::rewrite_or_remove(&cfg_p, &before, cfg)? {
            out.push(cfg_p);
        }
    }
    let pkg_p = dir.join("package.json");
    if had_plugin && pkg_p.is_file() {
        let before = read_json(&pkg_p)?;
        let mut pkg = before.clone();
        if let Some(deps) = pkg.get_mut("dependencies").and_then(Value::as_object_mut) {
            deps.remove(PLUGIN_PKG);
        }
        crate::install::prune_empty(&mut pkg);
        if crate::install::rewrite_or_remove(&pkg_p, &before, pkg)? {
            out.push(pkg_p);
        }
    }
    crate::install::remove_empty_dirs(&dir, root);
    Ok(out)
}

/// The project has our plugin from `jonggrang init`.
fn installed(root: &Path) -> bool {
    root.join(".opencode")
        .join("plugins")
        .join("jonggrang.ts")
        .is_file()
}

/// Strategy 3 / `jonggrang init`: `.opencode/`.
fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    write_config_dir(&root.join(".opencode"), bin)
}

/// Plugin, config and package.json in config directory `dir`.
fn write_config_dir(dir: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let plugin_p = dir.join("plugins").join("jonggrang.ts");
    write(&plugin_p, &opencode_plugin_source(bin))?;

    // Config in `dir` (the project's root opencode.json(c) is left alone).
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
