//! Qwen Code harness (`qwen`, QwenLM/qwen-code, a Gemini CLI fork whose
//! hooks are now Claude-Code shaped).
//!
//! Sources (main at 0.31.0, read 2026-12):
//! - Hooks: <https://github.com/QwenLM/qwen-code/blob/main/docs/users/features/hooks.md>.
//!   Events `PreToolUse`, `PostToolUse`, `PostToolUseFailure`,
//!   `UserPromptSubmit`, `Stop`, `SessionStart`; `timeout` in seconds.
//!   Stdin: `hook_event_name`, `session_id`, `cwd`, `tool_name`,
//!   `tool_input`, `tool_response` (`{llmContent, returnDisplay}`),
//!   `error`, `prompt`, `stop_hook_active`. Deny:
//!   `hookSpecificOutput.permissionDecision: "deny"` (runs before
//!   permission checks, so it holds under `--yolo`; also for calls made from
//!   an `exec` script). Stop: `{"decision":"block","reason"}` (capped at 8
//!   in a row). Context: `hookSpecificOutput.additionalContext`.
//! - Settings: `QWEN_CODE_SYSTEM_SETTINGS_PATH` names the system settings
//!   file; its hooks load "regardless of folder trust" and need no
//!   approval, beside the user's and project's own hooks
//!   (`packages/settings/src/config/hook-settings.ts`,
//!   <https://github.com/QwenLM/qwen-code/blob/main/docs/users/configuration/settings.md>).
//! - MCP: `--mcp-config <file>` (`{"mcpServers":{…}}`, top tier, never
//!   approval-gated); tools are named `mcp__<server>__<tool>`
//!   (`packages/core/src/tools/mcp-tool.ts`). If the user turned folder
//!   trust on and the folder is untrusted, MCP discovery is skipped (hooks
//!   still run).
//! - `--yolo`; `--append-system-prompt <text>`; `-m/--model`. Effort:
//!   `model.reasoningEffort` (none|low|medium|high|xhigh|max) in a settings
//!   file, here `QWEN_CODE_SYSTEM_DEFAULTS_PATH` (the lowest layer; an
//!   effort saved with `/effort` wins).
//! - Auth: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`,
//!   `QWENCLOUD_API_KEY`, … (`docs/users/configuration/auth.md`).
//!
//! UNVERIFIED: qwen is not installed where this was written.
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec,
    Strategy, Tools,
};
use crate::install::{shell_word, write_json};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "qwen";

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
    commands: &["qwen"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Magenta,
    skill_note: " You are a Qwen Code agent: the jonggrang tools are MCP tools named `mcp__jonggrang__<name>`.",
    launch_args,
    skill_prompt_flag: Some("--append-system-prompt"),
    trust_args: None,
    normalize,
    render,
    install,
    installed: |_| false,
    strategies: &[Strategy::Flags(launch_flags)],
    env_allow: &[
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "QWENCLOUD_API_KEY",
        "QWENCLOUD_TOKEN_PLAN_API_KEY",
        "BAILIAN_CODING_PLAN_API_KEY",
        "BAILIAN_TOKEN_PLAN_API_KEY",
        "OPENROUTER_API_KEY",
        "DASHSCOPE_API_KEY",
    ],
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

// ───────────────────────────── normalize ─────────────────────────────

pub fn qwen_tool(name: &str) -> Tool {
    match name {
        "run_shell_command" | "Bash" => Tool::Bash,
        "write_file" | "Write" => Tool::Write,
        "edit" | "replace" | "notebook_edit" | "Edit" => Tool::Edit,
        "read_file" | "Read" => Tool::Read,
        "glob" | "list_directory" | "Glob" => Tool::Glob,
        "grep_search" | "search_file_content" | "Grep" => Tool::Grep,
        "agent" | "task" | "Agent" | "Task" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        let tool = qwen_tool(&name);
        inp.pattern = match (&tool, name.as_str()) {
            (Tool::Grep, _) => field(ti, "glob"),
            (Tool::Glob, "list_directory") => None,
            (Tool::Glob, _) => field(ti, "pattern"),
            _ => None,
        };
        inp.file_path = field(ti, "file_path")
            .or_else(|| field(ti, "notebook_path"))
            .or_else(|| field(ti, "path"));
        if tool == Tool::Bash {
            inp.command = field(ti, "command");
        }
        inp.tool = Some(tool);
    }
    inp.output = v
        .get("tool_response")
        .filter(|r| !r.is_null())
        .map(|r| r.get("llmContent").filter(|c| !c.is_null()).unwrap_or(r))
        .or_else(|| v.get("error").filter(|r| !r.is_null()))
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

// ───────────────────────────── render ─────────────────────────────

fn event_name(e: HookEvent) -> &'static str {
    match e {
        HookEvent::PreTool => "PreToolUse",
        HookEvent::PostTool => "PostToolUse",
        HookEvent::PromptSubmit => "UserPromptSubmit",
        HookEvent::Stop => "Stop",
        HookEvent::SessionStart => "SessionStart",
    }
}

fn context(event: HookEvent, c: &str) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": event_name(event), "additionalContext": c } })
}

/// Claude-shaped answers (`hookSpecificOutput` must name its event).
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        (HookEvent::PreTool, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        }),
        (HookEvent::SessionStart, HookDecision::Block { reason }) => context(event, reason),
        (_, HookDecision::Block { reason }) => json!({ "decision": "block", "reason": reason }),
        (
            HookEvent::PostTool | HookEvent::PromptSubmit | HookEvent::SessionStart,
            HookDecision::Allow { context: Some(c) },
        ) if !c.is_empty() => context(event, c),
        (_, HookDecision::Allow { .. }) => {
            return HookOutput {
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
            }
        }
    };
    HookOutput {
        stdout: v.to_string(),
        stderr: String::new(),
        exit_code: 0,
    }
}

// ───────────────────────────── launch ─────────────────────────────

/// (Qwen event, universal event). No matcher: every tool.
const EVENTS: &[(&str, &str)] = &[
    ("PreToolUse", "pre_tool"),
    ("PostToolUse", "post_tool"),
    ("PostToolUseFailure", "post_tool"),
    ("UserPromptSubmit", "prompt_submit"),
    ("Stop", "stop"),
    ("SessionStart", "session_start"),
];
/// Seconds.
const HOOK_TIMEOUT: u64 = 60;
/// MCP request timeout (ms): `task_done` runs the gate (up to 600 s).
const MCP_TIMEOUT_MS: u64 = 900_000;

pub fn qwen_command(bin: &Path, event: &str) -> String {
    format!("{} hook {event} --agent qwen", shell_word(bin))
}

/// The system settings file: our hooks only.
pub fn settings(bin: &Path) -> Map<String, Value> {
    let mut hooks = Map::new();
    for (event, universal) in EVENTS {
        hooks.insert(
            event.to_string(),
            json!([{ "hooks": [{
                "type": "command",
                "name": "jonggrang",
                "command": qwen_command(bin, universal),
                "timeout": HOOK_TIMEOUT,
            }] }]),
        );
    }
    let mut m = Map::new();
    m.insert("hooks".into(), Value::Object(hooks));
    m
}

/// The `--mcp-config` file.
pub fn mcp_config(bin: &Path) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(
        "mcpServers".into(),
        json!({
            "jonggrang": {
                "command": bin.display().to_string(),
                "args": ["mcp"],
                "timeout": MCP_TIMEOUT_MS,
                "trust": true,
            }
        }),
    );
    m
}

/// `QWEN_CODE_SYSTEM_SETTINGS_PATH=<global>/settings.json` (hooks) and
/// `--mcp-config <global>/mcp.json`.
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let s = c.global.join("settings.json");
    write_json(&s, settings(c.bin))?;
    let mcp = c.global.join("mcp.json");
    write_json(&mcp, mcp_config(c.bin))?;
    Ok(Launch {
        args: vec!["--mcp-config".into(), mcp.display().to_string()],
        env: vec![(
            "QWEN_CODE_SYSTEM_SETTINGS_PATH".into(),
            s.display().to_string(),
        )],
        files: vec![s, mcp],
    })
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} takes jonggrang's hooks and tools at launch; there is nothing to install"
    )))
}

/// Qwen's `model.reasoningEffort` value for `e` (`off` = `none`; no
/// `minimal`).
fn reasoning(e: Effort) -> Option<&'static str> {
    match e {
        Effort::Off => Some("none"),
        Effort::Minimal => None,
        e => Some(e.as_str()),
    }
}

/// `--model <id>`; effort via `QWEN_CODE_SYSTEM_DEFAULTS_PATH` (a file in
/// the launch dir).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut l = Launch::default();
    if let Some(model) = m.model {
        l.args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        let Some(level) = reasoning(e) else {
            let ok: Vec<Effort> = Effort::ALL
                .iter()
                .copied()
                .filter(|x| reasoning(*x).is_some())
                .collect();
            return Err(effort_refused(NAME, e, &ok));
        };
        if let Some(dir) = m.dir {
            let p = dir.join("effort-defaults.json");
            let mut doc = Map::new();
            doc.insert("model".into(), json!({ "reasoningEffort": level }));
            write_json(&p, doc)?;
            l.env.push((
                "QWEN_CODE_SYSTEM_DEFAULTS_PATH".into(),
                p.display().to_string(),
            ));
            l.files.push(p);
        }
    }
    Ok(l)
}
