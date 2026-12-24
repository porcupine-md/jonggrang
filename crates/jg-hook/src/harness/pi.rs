//! Pi harness. Behaviour matches the previous match arms.
use super::{
    field, flatten_text, render_json, Color, Launch, LaunchCtx, ModelCtx, Spec, Strategy, Tools,
};
use crate::install::{remove_empty_dirs, remove_if_ours, write};
use jg_proto::{HookEvent, HookInput, Result, Tool};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn launch_args(_yolo: bool) -> &'static [&'static str] {
    // --approve trusts project-local files for this run: no trust prompt,
    // and a committed .pi/extensions/jonggrang.ts (`jonggrang init`) loads.
    &["--approve"]
}

pub const SPEC: Spec = Spec {
    name: "pi",
    available: true,
    commands: &["pi"],
    tools: Tools::Extension { prefix: "jg_" },
    color: Color::Magenta,
    skill_note: " You are a Pi agent: use the `jg_` tool names.",
    launch_args,
    skill_prompt_flag: Some("--append-system-prompt"),
    trust_args: None,
    normalize,
    render: render_pi,
    install,
    installed,
    uninstall,
    strategies: &[Strategy::Flags(launch_flags), Strategy::ProjectFiles],
    env_allow: super::PROVIDER_KEYS,
    model_args,
};

/// `--model provider/id --thinking E`: Pi takes every level.
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        args.extend(["--thinking".to_string(), e.to_string()]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

/// The Pi extension source; `"__JONGGRANG_BIN__"` (with quotes) is replaced by
/// the binary path as a JSON/TS string literal.
pub const PI_EXTENSION_TS: &str = include_str!("../../assets/pi-extension.ts");
const BIN_PLACEHOLDER: &str = "\"__JONGGRANG_BIN__\"";

pub fn pi_tool(name: &str) -> Tool {
    match name {
        "read" => Tool::Read,
        "edit" => Tool::Edit,
        "write" => Tool::Write,
        "bash" => Tool::Bash,
        "grep" => Tool::Grep,
        // find takes a file glob; ls lists a directory: both are listings.
        "find" | "ls" => Tool::Glob,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool") {
        let tool = pi_tool(&name);
        inp.pattern = match (&tool, name.as_str()) {
            (Tool::Grep, _) => field(ti, "glob"),
            (Tool::Glob, "find") => field(ti, "pattern"),
            _ => None,
        };
        inp.tool = Some(tool);
    }
    // Pi tools accept an `@` prefix on paths.
    inp.file_path = field(ti, "path")
        .or_else(|| field(ti, "file_path"))
        .map(|p| p.strip_prefix('@').map(str::to_string).unwrap_or(p));
    inp.command = field(ti, "command");
    inp.output = v
        .get("output")
        .filter(|r| !r.is_null())
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

fn render_pi(_event: HookEvent, d: &jg_proto::HookDecision) -> crate::HookOutput {
    render_json(d)
}

/// The Pi extension with the binary path filled in.
pub fn pi_extension_source(bin: &Path) -> String {
    let lit = serde_json::to_string(&bin.display().to_string()).expect("string");
    PI_EXTENSION_TS.replace(BIN_PLACEHOLDER, &lit)
}

/// Strategy 1: `--extension <dir>/jonggrang.ts` (verified with `pi --help`:
/// `--extension, -e <path>`; explicit paths load even with discovery off).
/// `--extension <global>/jonggrang.ts`: the extension only embeds the
/// binary path, so every project shares one copy.
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let p = c.global.join("jonggrang.ts");
    write(&p, &pi_extension_source(c.bin))?;
    Ok(Launch {
        args: vec!["--extension".into(), p.display().to_string()],
        env: vec![],
        files: vec![p],
    })
}

/// First line of the generated extension: what marks a file as ours.
pub(crate) const HEADER: &str = "// jonggrang — Pi extension.";

/// `.pi/extensions/jonggrang.ts`, when it is ours (pi would load it beside
/// the launch flag and run every hook twice).
fn uninstall(root: &Path) -> Result<Vec<PathBuf>> {
    let p = root.join(".pi").join("extensions").join("jonggrang.ts");
    if !remove_if_ours(&p, HEADER)? {
        return Ok(vec![]);
    }
    remove_empty_dirs(&root.join(".pi").join("extensions"), root);
    Ok(vec![p])
}

/// The project has our extension from `jonggrang init`.
fn installed(root: &Path) -> bool {
    root.join(".pi")
        .join("extensions")
        .join("jonggrang.ts")
        .is_file()
}

/// Strategy 3 / `jonggrang init`.
fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    // Pi auto-discovers project extensions from `.pi/extensions/*.ts` once the
    // project is trusted (`pi --approve` or the trust prompt).
    let p = root.join(".pi").join("extensions").join("jonggrang.ts");
    write(&p, &pi_extension_source(bin))?;
    Ok(vec![p])
}
