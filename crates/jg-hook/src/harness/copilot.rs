//! GitHub Copilot CLI harness (`copilot`, npm `@github/copilot`).
//!
//! Sources (read 2026-12, CLI 1.0.129):
//! - Hooks reference:
//!   <https://docs.github.com/en/copilot/reference/hooks-reference>. Event
//!   names in PascalCase (`PreToolUse`, …) select the "VS Code compatible"
//!   payload: snake_case fields (`tool_name`, `tool_input`, `tool_result.
//!   text_result_for_llm`, `error`, `prompt`, `stop_hook_active`) and Claude
//!   tool names (`Bash`, `Read`, `Write`, `Edit`, `Grep`, `Glob`, `Agent`;
//!   `apply_patch` reports as `Edit`). Deny: `{"permissionDecision":"deny",
//!   "permissionDecisionReason":…}`; a command `preToolUse` hook that crashes
//!   or exits non-zero also denies (timeouts fail open). Stop:
//!   `{"decision":"block","reason":…}` (capped at 8 in a row). Context:
//!   `{"additionalContext":…}` on session start and after a tool (the docs
//!   say command hooks' prompt-submit output is dropped).
//! - Plugins: `--plugin-dir <dir>` loads a plugin (`plugin.json` +
//!   `hooks.json`) from any directory, read-only, and its hooks run even in
//!   an untrusted folder:
//!   <https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-plugin-reference>,
//!   changelog 1.0.119 <https://github.com/github/copilot-cli/blob/main/changelog.md>.
//! - MCP: `--additional-mcp-config @<file>` adds a server for the session
//!   (no folder trust needed); `env` values expand `${VAR}`; tools are named
//!   `<server>-<tool>`:
//!   <https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference>.
//! - `--yolo` (= `--allow-all`); `--model`; `--effort`
//!   (none|minimal|low|medium|high|xhigh|max, model dependent).
//! - No system-prompt flag: `COPILOT_CUSTOM_INSTRUCTIONS_DIRS` names extra
//!   directories searched for `AGENTS.md`:
//!   <https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-custom-instructions>.
//! - Auth: `COPILOT_GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_TOKEN`, or the stored
//!   login in `~/.copilot` (left alone: `COPILOT_HOME` is never changed).
//!
//! UNVERIFIED: copilot is not installed where this was written. Unconfirmed
//! in the docs: the argument names of `edit`/`create`/`view` (we read
//! `path` and `file_path`) and the shape of an `apply_patch` input.
use super::{
    field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec, Strategy, Tools,
};
use crate::install::{shell_word, write, write_json};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "copilot";

fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--yolo"]
    } else {
        &[]
    }
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: true,
    commands: &["copilot"],
    // `<server>-<tool>`: our server is `jonggrang`.
    tools: Tools::Mcp {
        prefix: "jonggrang-",
    },
    color: Color::Blue,
    skill_note:
        " You are a Copilot agent: the jonggrang tools are MCP tools named `jonggrang-<name>`.",
    launch_args,
    // No flag: the pointer goes in an AGENTS.md (`launch_flags`).
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render,
    install,
    installed: |_| false,
    strategies: &[Strategy::Flags(launch_flags)],
    env_allow: &["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"],
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

// ───────────────────────────── normalize ─────────────────────────────

/// Claude names (PascalCase payloads) and the runtime names (camelCase).
pub fn copilot_tool(name: &str) -> Tool {
    match name {
        "Bash" | "bash" | "powershell" => Tool::Bash,
        "Read" | "view" => Tool::Read,
        "Write" | "create" => Tool::Write,
        "Edit" | "edit" | "str_replace_editor" | "apply_patch" => Tool::Edit,
        "Grep" | "grep" | "rg" => Tool::Grep,
        "Glob" | "glob" => Tool::Glob,
        "Agent" | "Task" | "task" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

/// Tool arguments: an object, or a JSON string of one ("parsed from JSON
/// string when possible"; the camelCase `toolArgs` is documented as both).
fn tool_args(v: &Value) -> Value {
    match v.get("tool_input").or_else(|| v.get("toolArgs")) {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::String(s.clone())),
        Some(x) => x.clone(),
        None => Value::Null,
    }
}

/// The patch text of an `apply_patch` call, whatever shape its input has.
fn patch_text(ti: &Value) -> Option<String> {
    let s = match ti {
        Value::String(s) => Some(s.clone()),
        _ => ["input", "patch", "command"]
            .iter()
            .find_map(|k| field(ti, k)),
    }?;
    s.contains("*** Begin Patch").then_some(s)
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let ti = tool_args(v);
    if inp.session_id.is_none() {
        inp.session_id = field(v, "sessionId");
    }
    if let Some(name) = field(v, "tool_name").or_else(|| field(v, "toolName")) {
        let tool = copilot_tool(&name);
        inp.pattern = match tool {
            Tool::Grep => field(&ti, "glob"),
            Tool::Glob => field(&ti, "pattern"),
            _ => None,
        };
        match patch_text(&ti).filter(|_| tool == Tool::Edit) {
            Some(patch) => {
                let files = super::codex::patch_paths(&patch);
                inp.file_paths = files.iter().map(|(_, p)| p.clone()).collect();
                inp.file_path = inp.file_paths.first().cloned();
            }
            None => {
                inp.file_path = field(&ti, "path").or_else(|| field(&ti, "file_path"));
            }
        }
        if tool == Tool::Bash {
            inp.command = field(&ti, "command");
        }
        inp.tool = Some(tool);
    }
    let result = v.get("tool_result").or_else(|| v.get("toolResult"));
    inp.output = result
        .map(|r| {
            r.get("text_result_for_llm")
                .or_else(|| r.get("textResultForLlm"))
                .unwrap_or(r)
        })
        .or_else(|| v.get("error"))
        .filter(|r| !r.is_null())
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

// ───────────────────────────── render ─────────────────────────────

fn out(stdout: String) -> HookOutput {
    HookOutput {
        stdout,
        stderr: String::new(),
        exit_code: 0,
    }
}

/// One JSON object on stdout (Copilot ignores two), or nothing.
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        (HookEvent::PreTool, HookDecision::Block { reason }) => json!({
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }),
        (HookEvent::Stop, HookDecision::Block { reason }) => {
            json!({ "decision": "block", "reason": reason })
        }
        // Post-tool, prompt and session start cannot block: the reason
        // reaches the model as context.
        (_, HookDecision::Block { reason }) => json!({ "additionalContext": reason }),
        (HookEvent::PreTool | HookEvent::Stop, HookDecision::Allow { .. }) => {
            return out(String::new())
        }
        (_, HookDecision::Allow { context: Some(c) }) if !c.is_empty() => {
            json!({ "additionalContext": c })
        }
        (_, HookDecision::Allow { .. }) => return out(String::new()),
    };
    out(v.to_string())
}

// ───────────────────────────── launch ─────────────────────────────

/// (Copilot event, universal event). PascalCase: Claude-shaped payloads.
const EVENTS: &[(&str, &str)] = &[
    ("PreToolUse", "pre_tool"),
    ("PostToolUse", "post_tool"),
    ("PostToolUseFailure", "post_tool"),
    ("UserPromptSubmit", "prompt_submit"),
    ("Stop", "stop"),
    ("SessionStart", "session_start"),
];
/// Seconds. A timeout fails open, so keep it well above a hook's run time.
const HOOK_TIMEOUT: u64 = 60;
/// MCP tool timeout (ms): `task_done` runs the gate (up to 600 s).
const MCP_TIMEOUT_MS: u64 = 900_000;
/// Passed to the MCP server explicitly (`${VAR}` expands from Copilot's env).
const MCP_ENV: &[&str] = &["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"];

pub fn copilot_command(bin: &Path, event: &str) -> String {
    format!("{} hook {event} --agent copilot", shell_word(bin))
}

/// The plugin's `hooks.json`.
pub fn hooks_json(bin: &Path) -> Map<String, Value> {
    let mut hooks = Map::new();
    for (event, universal) in EVENTS {
        let cmd = copilot_command(bin, universal);
        hooks.insert(
            event.to_string(),
            json!([{
                "type": "command",
                "bash": cmd,
                "powershell": format!("& {cmd}"),
                "timeoutSec": HOOK_TIMEOUT,
            }]),
        );
    }
    let mut m = Map::new();
    m.insert("version".into(), json!(1));
    m.insert("hooks".into(), Value::Object(hooks));
    m
}

/// The `--additional-mcp-config` file.
pub fn mcp_json(bin: &Path) -> Map<String, Value> {
    let env: Map<String, Value> = MCP_ENV
        .iter()
        .map(|k| (k.to_string(), json!(format!("${{{k}}}"))))
        .collect();
    let mut m = Map::new();
    m.insert(
        "mcpServers".into(),
        json!({
            "jonggrang": {
                "type": "local",
                "command": bin.display().to_string(),
                "args": ["mcp"],
                "tools": ["*"],
                "env": env,
                "timeout": MCP_TIMEOUT_MS,
                // Always visible: the kickoff names them.
                "deferTools": "never",
            }
        }),
    );
    m
}

/// `AGENTS.md` of the instructions dir: the skill pointer.
pub fn agents_md(bin: &Path) -> String {
    let cmd = format!("{} skill", shell_word(bin));
    format!(
        "<!-- jonggrang: rewritten at every launch -->\n# jonggrang\n\n\
         You are an agent in a jonggrang team: several coding agents share this one checkout, \
         coordinated by tasks, file leases, a gate and messages. Before anything else, run `{cmd}` \
         in the shell and follow it; `{cmd} <topic>` gives details (`{cmd} --list` lists topics). \
         The jonggrang tools are MCP tools named `jonggrang-<name>` (`jonggrang-task_next`).\n"
    )
}

/// Everything in the shared dir (depends only on the binary):
/// `--plugin-dir <global>/plugin` (hooks), `--additional-mcp-config
/// @<global>/mcp.json`, and `COPILOT_CUSTOM_INSTRUCTIONS_DIRS` extended
/// with `<global>/instructions` (the user's own dirs kept).
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let plugin = c.global.join("plugin");
    let manifest = plugin.join("plugin.json");
    let mut man = Map::new();
    man.insert("name".into(), json!("jonggrang"));
    man.insert(
        "description".into(),
        json!("jonggrang team hooks (written at launch)"),
    );
    man.insert("version".into(), json!("1.0.0"));
    // `hooks.json` beside the manifest is found without a `hooks` field.
    write_json(&manifest, man)?;
    let hooks = plugin.join("hooks.json");
    write_json(&hooks, hooks_json(c.bin))?;
    let mcp = c.global.join("mcp.json");
    write_json(&mcp, mcp_json(c.bin))?;
    let instr = c.global.join("instructions");
    let md = instr.join("AGENTS.md");
    write(&md, &agents_md(c.bin))?;
    let dirs = match std::env::var("COPILOT_CUSTOM_INSTRUCTIONS_DIRS") {
        Ok(cur)
            if !cur.trim().is_empty() && !cur.split(',').any(|d| Path::new(d.trim()) == instr) =>
        {
            format!("{cur},{}", instr.display())
        }
        Ok(cur) if !cur.trim().is_empty() => cur,
        _ => instr.display().to_string(),
    };
    Ok(Launch {
        args: vec![
            "--plugin-dir".into(),
            plugin.display().to_string(),
            "--additional-mcp-config".into(),
            format!("@{}", mcp.display()),
        ],
        env: vec![("COPILOT_CUSTOM_INSTRUCTIONS_DIRS".into(), dirs)],
        files: vec![manifest, hooks, mcp, md],
    })
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} takes jonggrang's hooks and tools at launch; there is nothing to install"
    )))
}

/// `--model <id>`, `--effort <level>` (`off` is Copilot's `none`).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        let level = match e {
            Effort::Off => "none",
            e => e.as_str(),
        };
        args.extend(["--effort".to_string(), level.to_string()]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}
