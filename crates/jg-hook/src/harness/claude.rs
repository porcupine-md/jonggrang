//! Claude Code harness. Behaviour matches the previous match arms.
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec,
    Strategy, Tools,
};
use crate::install::{
    in_object, obj, read_json, remove_empty_dirs, remove_items, rewrite_or_remove, shell_word,
    strip_hook_commands, write_json,
};
use crate::HookOutput;
use jg_proto::{HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// `up --ask` runs Claude in its `default` permission mode, never
/// `acceptEdits`: current Claude Code's `acceptEdits` also auto-approves
/// filesystem Bash commands (`mkdir`, `touch`, `rm -rf`, `mv` …) in the
/// working directory, so an `--ask` agent ran them without a prompt.
fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--dangerously-skip-permissions"]
    } else {
        &["--permission-mode", "default"]
    }
}

/// `up --ask` allow rules, for this run only (nothing is written to any
/// settings file), as one `--allowedTools` flag (it is variadic):
/// - `mcp__jonggrang` (Claude's server-wide rule: every tool of our MCP
///   server) when `allow_jonggrang` (`ask.allow_jonggrang_tools`);
/// - `Edit(/<root>/**)`: file edits inside the project stay silent, as
///   `acceptEdits` kept them (`//` = an absolute path; Edit rules cover
///   Write, MultiEdit and NotebookEdit too). Claude still asks before
///   edits outside the project and in its protected paths (`.claude/`,
///   `.git/` …); jonggrang's lease hook still denies files outside the
///   task's lease.
///
/// Bash, other MCP servers, web fetches … still ask (Claude's own
/// read-only commands such as `ls`, `cat`, `date` excepted).
pub(super) fn ask_allow_args(root: &Path, allow_jonggrang: bool) -> Vec<String> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut args = vec!["--allowedTools".to_string()];
    if allow_jonggrang {
        args.push("mcp__jonggrang".into());
    }
    args.push(edit_rule(&root));
    args
}

/// Claude permission rule allowing edits anywhere under `root` (absolute).
pub fn edit_rule(root: &Path) -> String {
    let r = root.display().to_string();
    let r = r.trim_end_matches('/');
    format!("Edit(/{r}/**)")
}

pub const SPEC: Spec = Spec {
    name: "claude",
    available: true,
    commands: &["claude"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Blue,
    skill_note: " You are a Claude Code agent: use the MCP tool names (`mcp__jonggrang__…`).",
    launch_args,
    skill_prompt_flag: Some("--append-system-prompt"),
    trust_args: None,
    normalize,
    render,
    install,
    installed,
    uninstall,
    strategies: &[Strategy::Flags(launch_flags), Strategy::ProjectFiles],
    env_allow: &[
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ],
    model_args,
};

/// Levels `claude --effort` takes.
const EFFORTS: &[Effort] = &[
    Effort::Low,
    Effort::Medium,
    Effort::High,
    Effort::Xhigh,
    Effort::Max,
];

/// `--model M --effort E`.
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        if !EFFORTS.contains(&e) {
            return Err(effort_refused("claude", e, EFFORTS));
        }
        args.extend(["--effort".to_string(), e.to_string()]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

pub fn claude_tool(name: &str) -> Tool {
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
        let tool = claude_tool(&name);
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
    // PostToolUseFailure carries `error` in place of `tool_response`.
    inp.output = v
        .get("tool_response")
        .filter(|r| !r.is_null())
        .or_else(|| v.get("error").filter(|r| !r.is_null()))
        .map(flatten_text);
    inp.prompt = field(v, "prompt");
    Ok(())
}

fn claude_event_name(e: HookEvent) -> &'static str {
    match e {
        HookEvent::PreTool => "PreToolUse",
        HookEvent::PostTool => "PostToolUse",
        HookEvent::PromptSubmit => "UserPromptSubmit",
        HookEvent::Stop => "Stop",
        HookEvent::SessionStart => "SessionStart",
    }
}

fn out(stdout: String) -> HookOutput {
    HookOutput {
        stdout,
        stderr: String::new(),
        exit_code: 0,
    }
}

fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        (HookEvent::PreTool, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        }),
        // SessionStart cannot block: surface the reason as context instead.
        (HookEvent::SessionStart, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "additionalContext": reason,
            }
        }),
        (_, HookDecision::Block { reason }) => json!({ "decision": "block", "reason": reason }),
        (
            HookEvent::PostTool | HookEvent::PromptSubmit | HookEvent::SessionStart,
            HookDecision::Allow { context: Some(c) },
        ) => json!({
            "hookSpecificOutput": {
                "hookEventName": claude_event_name(event),
                "additionalContext": c,
            }
        }),
        // PreToolUse / Stop allow: Claude needs nothing.
        (_, HookDecision::Allow { .. }) => return out(String::new()),
    };
    out(v.to_string())
}

/// Claude reports a tool call that ended in an error (a Bash command with a
/// non-zero exit included) as `PostToolUseFailure`, never as `PostToolUse`.
/// It runs the same post_tool hook, else a failed command's file changes are
/// never attributed (bash-guard post half) and its snapshot is left behind.
/// The rendered `hookEventName` must then name that event: see [`retarget`].
pub const POST_TOOL_FAILURE: &str = "PostToolUseFailure";

/// Point a rendered post_tool output at the event Claude actually sent
/// (`hook_event_name` in `raw`), so a `PostToolUseFailure` answer is not
/// labelled `PostToolUse`.
pub fn retarget(out: &mut HookOutput, raw: &Value) {
    if raw.get("hook_event_name").and_then(Value::as_str) != Some(POST_TOOL_FAILURE) {
        return;
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&out.stdout) else {
        return;
    };
    let Some(name) = v.pointer_mut("/hookSpecificOutput/hookEventName") else {
        return;
    };
    *name = json!(POST_TOOL_FAILURE);
    out.stdout = v.to_string();
}

/// PreToolUse hook timeout (seconds): above Claude Code's 60 s default,
/// because a local MCP confirm waits up to
/// [`crate::localmcp::CONFIRM_SECS`] for the user's answer.
pub const PRE_TOOL_TIMEOUT: u64 = 90;

/// (Claude event name, universal event, matcher)
const CLAUDE_EVENTS: &[(&str, &str, Option<&str>)] = &[
    ("PreToolUse", "pre_tool", Some("*")),
    ("PostToolUse", "post_tool", Some("*")),
    (POST_TOOL_FAILURE, "post_tool", Some("*")),
    ("UserPromptSubmit", "prompt_submit", None),
    ("Stop", "stop", None),
    ("SessionStart", "session_start", None),
    // Agent state only (needs_input): permission / idle / elicitation prompts.
    ("Notification", "notification", None),
];

/// Shell command Claude runs for `event`. `bin` is an absolute path (quoted)
/// or the bare command `jonggrang` when that resolves to the same binary on
/// PATH (see `jonggrang init`).
pub fn claude_command(bin: &Path, event: &str) -> String {
    let b = bin.display().to_string();
    if bin.components().count() == 1 && !b.contains(char::is_whitespace) {
        format!("{b} hook {event} --agent claude")
    } else {
        format!("\"{b}\" hook {event} --agent claude")
    }
}

/// Claude permission rule that lets agents read the skill without a prompt
/// (matters with `jonggrang up --ask`).
pub fn skill_permission(bin: &Path) -> String {
    format!("Bash({} skill:*)", shell_word(bin))
}

fn is_ours(cmd: &str, bin: &str) -> bool {
    cmd.contains(" hook ") && (cmd.contains(bin) || cmd.contains("jonggrang"))
}

/// Remove previous jonggrang hook entries from one event's matcher groups.
fn strip_ours(groups: &mut Vec<Value>, bin: &str) {
    for g in groups.iter_mut() {
        if let Some(hooks) = g.get_mut("hooks").and_then(Value::as_array_mut) {
            hooks.retain(|h| {
                !h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| is_ours(c, bin))
            });
        }
    }
    groups.retain(|g| {
        g.get("hooks")
            .and_then(Value::as_array)
            .is_none_or(|h| !h.is_empty())
    });
}

/// Our hook groups and the skill permission, merged into `settings`
/// (stale jonggrang entries replaced, other entries kept).
fn add_hooks(settings: &mut Map<String, Value>, bin: &Path) {
    let bin_s = bin.display().to_string();
    {
        let hooks = obj(settings, "hooks");
        // Drop stale jonggrang entries under any event, then add ours.
        for (_, v) in hooks.iter_mut() {
            if let Some(groups) = v.as_array_mut() {
                strip_ours(groups, &bin_s);
            }
        }
        hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
        for (name, event, matcher) in CLAUDE_EVENTS {
            let mut group = Map::new();
            if let Some(m) = matcher {
                group.insert("matcher".into(), json!(m));
            }
            let mut hook = json!({ "type": "command", "command": claude_command(bin, event) });
            if *event == "pre_tool" {
                // A local MCP confirm waits up to 60 s for the user.
                hook["timeout"] = json!(PRE_TOOL_TIMEOUT);
            }
            group.insert("hooks".into(), json!([hook]));
            let v = hooks.entry(name.to_string()).or_insert_with(|| json!([]));
            if !v.is_array() {
                *v = json!([]);
            }
            v.as_array_mut().expect("array").push(Value::Object(group));
        }
    }
    // `jonggrang skill` is read-only: never ask before running it. Rules
    // for another binary path (an older init) are replaced.
    let allow = obj(settings, "permissions")
        .entry("allow")
        .or_insert_with(|| json!([]));
    if !allow.is_array() {
        *allow = json!([]);
    }
    let arr = allow.as_array_mut().expect("array");
    let rule = skill_permission(bin);
    arr.retain(|v| {
        v.as_str().is_none_or(|s| {
            s == rule
                || !(s.starts_with("Bash(") && s.ends_with(" skill:*)") && s.contains("jonggrang"))
        })
    });
    if !arr.iter().any(|v| v == rule.as_str()) {
        arr.push(json!(rule));
    }
}

/// `{"mcpServers": {"jonggrang": …}}` entry for `bin`.
fn add_mcp_server(mcp: &mut Map<String, Value>, bin: &Path) {
    obj(mcp, "mcpServers").insert(
        "jonggrang".into(),
        json!({ "command": bin.display().to_string(), "args": ["mcp"] }),
    );
}

/// Strategy 1: `--settings <global>/settings.json` (hooks, skill permission)
/// and `--mcp-config <global>/mcp.json` (the jonggrang server), shared by
/// every project (they only embed the binary path). Both are
/// additive: the user's and the project's own settings and MCP servers
/// still load. `--mcp-config` servers need no `.mcp.json` approval.
/// (`--mcp-config` takes several values: the launcher always follows it
/// with an option or nothing.)
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let mut settings = Map::new();
    add_hooks(&mut settings, c.bin);
    let settings_p = c.global.join("settings.json");
    write_json(&settings_p, settings)?;
    let mut mcp = Map::new();
    add_mcp_server(&mut mcp, c.bin);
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

/// The project has our hooks from `jonggrang init`.
fn installed(root: &Path) -> bool {
    std::fs::read_to_string(root.join(".claude").join("settings.json"))
        .is_ok_and(|s| s.contains(" hook pre_tool --agent claude"))
}

/// Take our hooks, skill permission and MCP approval out of
/// `.claude/settings.json`, and our server out of `.mcp.json` (each file
/// deleted when nothing else is left in it).
fn uninstall(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let settings_p = root.join(".claude").join("settings.json");
    if settings_p.is_file() {
        let before = read_json(&settings_p)?;
        let mut s = before.clone();
        strip_hook_commands(&mut s, |c| is_ours(c, "--agent claude"));
        in_object(&mut s, "permissions", |p| {
            remove_items(p, "allow", |v| {
                v.as_str().is_some_and(|s| {
                    s.starts_with("Bash(") && s.ends_with(" skill:*)") && s.contains("jonggrang")
                })
            })
        });
        remove_items(&mut s, "enabledMcpjsonServers", |v| v == "jonggrang");
        if rewrite_or_remove(&settings_p, &before, s)? {
            out.push(settings_p.clone());
        }
        remove_empty_dirs(&root.join(".claude"), root);
    }
    let mcp_p = root.join(".mcp.json");
    if mcp_p.is_file() {
        let before = read_json(&mcp_p)?;
        let mut m = before.clone();
        let ours = m
            .get("mcpServers")
            .and_then(|s| s.get("jonggrang"))
            .and_then(|j| j.get("args"))
            .is_some_and(|a| a == &json!(["mcp"]));
        if ours {
            in_object(&mut m, "mcpServers", |s| s.remove("jonggrang").is_some());
        }
        if rewrite_or_remove(&mcp_p, &before, m)? {
            out.push(mcp_p);
        }
    }
    Ok(out)
}

/// Strategy 3 / `jonggrang init`: `.claude/settings.json` and `.mcp.json`.
fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let settings_p = root.join(".claude").join("settings.json");
    let mut settings = read_json(&settings_p)?;
    add_hooks(&mut settings, bin);
    let enabled = settings
        .entry("enabledMcpjsonServers")
        .or_insert_with(|| json!([]));
    if !enabled.is_array() {
        *enabled = json!([]);
    }
    let arr = enabled.as_array_mut().expect("array");
    if !arr.iter().any(|v| v == "jonggrang") {
        arr.push(json!("jonggrang"));
    }
    write_json(&settings_p, settings)?;

    let mcp_p = root.join(".mcp.json");
    let mut mcp = read_json(&mcp_p)?;
    add_mcp_server(&mut mcp, bin);
    write_json(&mcp_p, mcp)?;
    Ok(vec![settings_p, mcp_p])
}
