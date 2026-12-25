//! Qoder CLI harness (`qoder`; older installs also ship `qodercli`).
//!
//! Qoder's hooks are a near copy of Claude Code's
//! (<https://docs.qoder.com/cli/hooks>): `settings.json` `hooks.<Event>` →
//! `[{matcher, hooks: [{type: "command", command, timeout}]}]`, the payload
//! on stdin with `hook_event_name`, `session_id`, `cwd`, `tool_name`,
//! `tool_input` (`Bash {command}`, `Write {file_path, content}`, `Edit
//! {file_path, …}`), and a PreToolUse deny as
//! `hookSpecificOutput.permissionDecision: "deny"` with a reason the model
//! sees; `additionalContext` adds context. Hooks from several settings
//! sources all run.
//!
//! Launch (nothing written into the project or `~/.qoder`;
//! <https://docs.qoder.com/cli/cli-reference>): `--settings <file>` (hooks,
//! highest precedence, additive) and `--mcp-config <file>` (the jonggrang
//! server; session-only, no approval prompt). Both files only embed the
//! binary path, so they live in jonggrang's shared config dir.
//! Model and effort: `--model`, `--reasoning-effort
//! off|low|medium|high|xhigh|max`.
//!
//! UNVERIFIED: Qoder is not installed where this was written. Built from
//! the docs above (hooks, cli-reference, settings-reference, mcp-reference).
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec,
    Strategy, Tools,
};
use crate::install::{shell_word, write_json};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "qodercli";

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
    commands: &["qoder", "qodercli"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Yellow,
    skill_note: " You are a Qoder agent: use the MCP tool names (`mcp__jonggrang__…`).",
    launch_args,
    // No documented system-prompt flag: the skill pointer comes with the
    // session_start context.
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render,
    install,
    installed: |_| false,
    uninstall: |_| Ok(Vec::new()),
    strategies: &[Strategy::Flags(launch_flags)],
    env_allow: &[],
    model_args,
};

/// Levels `qoder --reasoning-effort` takes (`off` passed as `off`).
const EFFORTS: &[Effort] = &[
    Effort::Off,
    Effort::Low,
    Effort::Medium,
    Effort::High,
    Effort::Xhigh,
    Effort::Max,
];

/// `--model M --reasoning-effort E`.
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        if !EFFORTS.contains(&e) {
            return Err(effort_refused(NAME, e, EFFORTS));
        }
        args.extend(["--reasoning-effort".to_string(), e.to_string()]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

/// Qoder tool name → universal tool (Claude's names).
fn qoder_tool(name: &str) -> Tool {
    match name {
        "Read" => Tool::Read,
        "Edit" | "MultiEdit" | "NotebookEdit" => Tool::Edit,
        "Write" => Tool::Write,
        "Bash" => Tool::Bash,
        "Grep" => Tool::Grep,
        "Glob" => Tool::Glob,
        "Task" | "Agent" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        let tool = qoder_tool(&name);
        inp.pattern = match tool {
            Tool::Grep => field(ti, "glob"),
            Tool::Glob => field(ti, "pattern"),
            _ => None,
        };
        inp.tool = Some(tool);
    }
    inp.file_path = field(ti, "file_path")
        .or_else(|| field(ti, "notebook_path"))
        .or_else(|| field(ti, "path"));
    inp.command = field(ti, "command");
    inp.output = v
        .get("tool_response")
        .filter(|r| !r.is_null())
        .or_else(|| v.get("error").filter(|r| !r.is_null()))
        .map(flatten_text);
    inp.prompt = field(v, "prompt");
    Ok(())
}

fn event_name(e: HookEvent) -> &'static str {
    match e {
        HookEvent::PreTool => "PreToolUse",
        HookEvent::PostTool => "PostToolUse",
        HookEvent::PromptSubmit => "UserPromptSubmit",
        HookEvent::Stop => "Stop",
        HookEvent::SessionStart => "SessionStart",
    }
}

/// Claude's output protocol, which Qoder reads as is.
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        (HookEvent::PreTool, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        }),
        (HookEvent::SessionStart, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": reason }
        }),
        (_, HookDecision::Block { reason }) => json!({ "decision": "block", "reason": reason }),
        (
            HookEvent::PostTool | HookEvent::PromptSubmit | HookEvent::SessionStart,
            HookDecision::Allow { context: Some(c) },
        ) => json!({
            "hookSpecificOutput": { "hookEventName": event_name(event), "additionalContext": c }
        }),
        (_, HookDecision::Allow { .. }) => Value::Null,
    };
    HookOutput {
        stdout: if v.is_null() {
            String::new()
        } else {
            v.to_string()
        },
        stderr: String::new(),
        exit_code: 0,
    }
}

/// (Qoder event, universal event, matcher)
const EVENTS: &[(&str, &str, Option<&str>)] = &[
    ("PreToolUse", "pre_tool", Some("*")),
    ("PostToolUse", "post_tool", Some("*")),
    ("PostToolUseFailure", "post_tool", Some("*")),
    ("UserPromptSubmit", "prompt_submit", None),
    ("Stop", "stop", None),
    ("SessionStart", "session_start", None),
];

/// Hooks may wait on the ledger: Qoder's default is 600 s, keep it short
/// but above a slow gate check.
const HOOK_TIMEOUT: u64 = 60;

/// The settings file: our hooks only.
pub fn settings(bin: &Path) -> Map<String, Value> {
    let mut hooks = Map::new();
    for (name, event, matcher) in EVENTS {
        let mut group = Map::new();
        if let Some(m) = matcher {
            group.insert("matcher".into(), json!(m));
        }
        group.insert(
            "hooks".into(),
            json!([{
                "type": "command",
                "command": format!("{} hook {event} --agent {NAME}", shell_word(bin)),
                "timeout": HOOK_TIMEOUT,
            }]),
        );
        hooks.insert(name.to_string(), json!([Value::Object(group)]));
    }
    let mut s = Map::new();
    s.insert("hooks".into(), Value::Object(hooks));
    s
}

/// `--settings <global>/settings.json --mcp-config <global>/mcp.json`.
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let settings_p = c.global.join("settings.json");
    write_json(&settings_p, settings(c.bin))?;
    let mut mcp = Map::new();
    mcp.insert(
        "mcpServers".into(),
        json!({ "jonggrang": { "command": c.bin.display().to_string(), "args": ["mcp"] } }),
    );
    let mcp_p = c.global.join("mcp.json");
    write_json(&mcp_p, mcp)?;
    Ok(Launch {
        args: vec![
            "--settings".into(),
            settings_p.display().to_string(),
            "--mcp-config".into(),
            mcp_p.display().to_string(),
        ],
        env: vec![],
        files: vec![settings_p, mcp_p],
    })
}

/// Launch flags only: never project files.
fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} gets its hooks at launch; there are no project files to install"
    )))
}
