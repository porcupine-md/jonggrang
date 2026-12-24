//! Google Gemini CLI harness (`gemini`, google-gemini/gemini-cli).
//!
//! Sources (main at 0.76.0-nightly, read 2026-12):
//! - Hooks: <https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md>.
//!   Events `BeforeTool` / `AfterTool` / `BeforeAgent` (prompt) /
//!   `AfterAgent` (end of turn) / `SessionStart`; the matcher is an
//!   unanchored regex (`*` = all); `timeout` is in milliseconds. Stdin:
//!   `hook_event_name`, `session_id`, `cwd`, `tool_name`, `tool_input`,
//!   `tool_response` (`{llmContent, returnDisplay, error}`), `prompt`,
//!   `stop_hook_active`. Answer: `{"decision":"deny","reason":…}` denies a
//!   tool (reason to the model), rejects a prompt, and on `AfterAgent`
//!   sends the reason as a new prompt (continue);
//!   `hookSpecificOutput.additionalContext` adds context after a tool, to the
//!   prompt, and at session start. Hooks run before the approval step, so a
//!   deny holds under `--yolo` (`packages/core/src/scheduler/scheduler.ts`).
//! - Settings: `GEMINI_CLI_SYSTEM_SETTINGS_PATH` replaces the system
//!   settings file (`/etc/gemini-cli/settings.json`), the highest layer;
//!   hook arrays are concatenated across layers and `mcpServers` merge by
//!   name, so the user's own hooks and servers stay
//!   (`packages/cli/src/config/settings.ts`, `settingsSchema.ts`). There is
//!   no MCP flag: the server goes in that file. MCP tools are named
//!   `mcp_<server>_<tool>` (`packages/core/src/tools/mcp-tool.ts`).
//! - Trust: settings hooks and MCP servers load only in a trusted folder
//!   (`packages/core/src/hooks/hookRegistry.ts`); `--skip-trust` trusts the
//!   folder for one run (`packages/core/src/utils/trust.ts`,
//!   <https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/trusted-folders.md>).
//! - `--yolo`; `-m/--model`. No system-prompt append (`GEMINI_SYSTEM_MD`
//!   replaces the whole prompt): the session-start context carries the
//!   orientation. Effort has no flag: `modelConfigs.customOverrides` in a
//!   system-defaults file (`GEMINI_CLI_SYSTEM_DEFAULTS_PATH`) sets
//!   `thinkingLevel` (Gemini 3) and `thinkingBudget` (2.5):
//!   <https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/generation-settings.md>.
//! - Auth: `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_CLOUD_PROJECT`,
//!   `GOOGLE_APPLICATION_CREDENTIALS`, … (`docs/get-started/authentication.mdx`).
//!
//! Caveats: the launch's system settings file stands in for an admin's
//! `/etc/gemini-cli/settings.json` (rare on dev machines). Without
//! `--skip-trust` (an `--ask` launch) an untrusted folder runs without our
//! hooks and tools until the user trusts it. UNVERIFIED: gemini is not
//! installed where this was written.
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec,
    Strategy, Tools,
};
use crate::install::{shell_word, write_json};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "gemini";

fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--yolo"]
    } else {
        &[]
    }
}

/// `--skip-trust`: our hooks and MCP server load only in a trusted folder.
fn trust_args(_root: &Path) -> Vec<String> {
    vec!["--skip-trust".into()]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: true,
    commands: &["gemini"],
    tools: Tools::Mcp {
        prefix: "mcp_jonggrang_",
    },
    color: Color::Blue,
    skill_note:
        " You are a Gemini agent: the jonggrang tools are MCP tools named `mcp_jonggrang_<name>`.",
    launch_args,
    skill_prompt_flag: None,
    trust_args: Some(trust_args),
    normalize,
    render,
    install,
    installed: |_| false,
    strategies: &[Strategy::Env(launch_env)],
    env_allow: &[
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GOOGLE_GENAI_USE_GCA",
    ],
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

// ───────────────────────────── normalize ─────────────────────────────

pub fn gemini_tool(name: &str) -> Tool {
    match name {
        "run_shell_command" => Tool::Bash,
        "write_file" => Tool::Write,
        "replace" | "edit" => Tool::Edit,
        "read_file" | "read_many_files" => Tool::Read,
        "glob" | "list_directory" => Tool::Glob,
        "grep_search" | "search_file_content" => Tool::Grep,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        let tool = gemini_tool(&name);
        inp.pattern = match (&tool, name.as_str()) {
            (Tool::Grep, _) => field(ti, "include_pattern").or_else(|| field(ti, "include")),
            (Tool::Glob, "glob") => field(ti, "pattern"),
            _ => None,
        };
        inp.file_path = field(ti, "file_path")
            .or_else(|| field(ti, "dir_path"))
            .or_else(|| field(ti, "path"));
        if name == "read_many_files" {
            // `include`: paths or globs. Each is checked like a read.
            inp.file_paths = ti
                .get("include")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            inp.file_path = inp.file_paths.first().cloned();
        }
        if tool == Tool::Bash {
            inp.command = field(ti, "command");
        }
        inp.tool = Some(tool);
    }
    inp.output = v
        .get("tool_response")
        .filter(|r| !r.is_null())
        .map(|r| r.get("llmContent").filter(|c| !c.is_null()).unwrap_or(r))
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    // AfterAgent repeats the turn's prompt: only a prompt event has one.
    if inp.event == HookEvent::PromptSubmit {
        inp.prompt = field(v, "prompt");
    }
    Ok(())
}

// ───────────────────────────── render ─────────────────────────────

fn event_name(e: HookEvent) -> &'static str {
    match e {
        HookEvent::PreTool => "BeforeTool",
        HookEvent::PostTool => "AfterTool",
        HookEvent::PromptSubmit => "BeforeAgent",
        HookEvent::Stop => "AfterAgent",
        HookEvent::SessionStart => "SessionStart",
    }
}

fn context(event: HookEvent, c: &str) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": event_name(event), "additionalContext": c } })
}

/// Always one JSON object (non-JSON stdout is shown as a system message).
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        // BeforeTool: deny the call. BeforeAgent: reject the prompt.
        // AfterAgent: the reason becomes the next prompt (continue).
        (
            HookEvent::PreTool | HookEvent::PromptSubmit | HookEvent::Stop,
            HookDecision::Block { reason },
        ) => {
            json!({ "decision": "deny", "reason": reason })
        }
        // After a tool / at session start nothing can be undone: say why.
        (_, HookDecision::Block { reason }) => context(event, reason),
        (
            HookEvent::PostTool | HookEvent::PromptSubmit | HookEvent::SessionStart,
            HookDecision::Allow { context: Some(c) },
        ) if !c.is_empty() => context(event, c),
        (_, HookDecision::Allow { .. }) => json!({}),
    };
    HookOutput {
        stdout: v.to_string(),
        stderr: String::new(),
        exit_code: 0,
    }
}

// ───────────────────────────── launch ─────────────────────────────

/// (Gemini event, universal event)
const EVENTS: &[(&str, &str)] = &[
    ("BeforeTool", "pre_tool"),
    ("AfterTool", "post_tool"),
    ("BeforeAgent", "prompt_submit"),
    ("AfterAgent", "stop"),
    ("SessionStart", "session_start"),
];
/// Milliseconds.
const HOOK_TIMEOUT_MS: u64 = 60_000;
/// MCP request timeout (ms): `task_done` runs the gate (up to 600 s).
const MCP_TIMEOUT_MS: u64 = 900_000;
const MCP_ENV: &[&str] = &["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"];

pub fn gemini_command(bin: &Path, event: &str) -> String {
    format!("{} hook {event} --agent gemini", shell_word(bin))
}

/// The system settings file: our hooks (kept on even if a lower layer
/// turns hooks off) and the jonggrang MCP server.
pub fn settings(bin: &Path) -> Map<String, Value> {
    let mut hooks = Map::new();
    for (event, universal) in EVENTS {
        let mut group = Map::new();
        if event.ends_with("Tool") {
            group.insert("matcher".into(), json!("*"));
        }
        group.insert(
            "hooks".into(),
            json!([{
                "type": "command",
                "name": "jonggrang",
                "command": gemini_command(bin, universal),
                "timeout": HOOK_TIMEOUT_MS,
            }]),
        );
        hooks.insert(event.to_string(), json!([Value::Object(group)]));
    }
    let env: Map<String, Value> = MCP_ENV
        .iter()
        .map(|k| (k.to_string(), json!(format!("${{{k}}}"))))
        .collect();
    let mut m = Map::new();
    m.insert("hooksConfig".into(), json!({ "enabled": true }));
    m.insert("hooks".into(), Value::Object(hooks));
    m.insert(
        "mcpServers".into(),
        json!({
            "jonggrang": {
                "command": bin.display().to_string(),
                "args": ["mcp"],
                "env": env,
                "timeout": MCP_TIMEOUT_MS,
                // Our own server: no confirmation per call.
                "trust": true,
            }
        }),
    );
    m
}

/// Strategy: `GEMINI_CLI_SYSTEM_SETTINGS_PATH=<global>/settings.json`.
fn launch_env(c: &LaunchCtx) -> Result<Launch> {
    let p = c.global.join("settings.json");
    write_json(&p, settings(c.bin))?;
    Ok(Launch {
        args: vec![],
        env: vec![(
            "GEMINI_CLI_SYSTEM_SETTINGS_PATH".into(),
            p.display().to_string(),
        )],
        files: vec![p],
    })
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} takes jonggrang's hooks and tools at launch; there is nothing to install"
    )))
}

/// (Gemini 3 `thinkingLevel`, Gemini 2.5 `thinkingBudget`) for `e`.
/// `off` cannot be expressed on Gemini 3; `xhigh`/`max` have no level
/// above `HIGH`.
fn thinking(e: Effort) -> Option<(&'static str, u32)> {
    match e {
        Effort::Minimal => Some(("MINIMAL", 512)),
        Effort::Low => Some(("LOW", 2048)),
        Effort::Medium => Some(("MEDIUM", 8192)),
        Effort::High => Some(("HIGH", 24576)),
        Effort::Off | Effort::Xhigh | Effort::Max => None,
    }
}

/// The system-defaults file setting the thinking effort of every chat model.
pub fn effort_defaults(e: Effort) -> Option<Map<String, Value>> {
    let (level, budget) = thinking(e)?;
    let mut m = Map::new();
    m.insert(
        "modelConfigs".into(),
        json!({ "customOverrides": [
            { "match": { "model": "chat-base-3" },
              "modelConfig": { "generateContentConfig": { "thinkingConfig": { "thinkingLevel": level } } } },
            { "match": { "model": "chat-base-2.5" },
              "modelConfig": { "generateContentConfig": { "thinkingConfig": { "thinkingBudget": budget } } } },
        ] }),
    );
    Some(m)
}

/// `--model <id>`; effort through `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` (a file
/// in the launch dir, the lowest settings layer: a user's own
/// `modelConfigs` override wins).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut l = Launch::default();
    if let Some(model) = m.model {
        l.args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        let Some(doc) = effort_defaults(e) else {
            return Err(effort_refused(
                NAME,
                e,
                &[Effort::Minimal, Effort::Low, Effort::Medium, Effort::High],
            ));
        };
        if let Some(dir) = m.dir {
            let p = dir.join("effort-defaults.json");
            write_json(&p, doc)?;
            l.env.push((
                "GEMINI_CLI_SYSTEM_DEFAULTS_PATH".into(),
                p.display().to_string(),
            ));
            l.files.push(p);
        }
    }
    Ok(l)
}
