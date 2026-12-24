//! Kimi Code CLI harness (`kimi`, MoonshotAI/kimi-cli ≥ 1.28.0, hooks beta).
//!
//! Sources (kimi-cli v1.52.0, read 2026-12):
//! - Hooks: <https://moonshotai.github.io/kimi-cli/en/customization/hooks.html>
//!   and `src/kimi_cli/hooks/{config,runner,engine}.py` in
//!   <https://github.com/MoonshotAI/kimi-cli>. `[[hooks]] event/matcher/
//!   command/timeout` tables in `config.toml`; the matcher is an unanchored
//!   Python regex on the tool name. Stdin: `hook_event_name`, `session_id`,
//!   `cwd`, `tool_name`, `tool_input`, `tool_output` (post), `error`
//!   (`PostToolUseFailure`), `prompt`, `stop_hook_active`.
//! - Deny: exit 0 with `{"hookSpecificOutput":{"permissionDecision":"deny",
//!   "permissionDecisionReason":…}}` (`runner.py`; exit 2 + stderr also
//!   works, but the hook CLI's stderr carries notes). The same answer blocks
//!   a prompt (`UserPromptSubmit`) and a stop (`Stop`: one extra turn with
//!   the reason, re-triggered at most once). The hook runs before the
//!   approval step, so a deny holds under `--yolo`; it also covers
//!   subagents' tool calls.
//! - Context: the docs say exit-0 stdout "is added to context", but the
//!   1.52 source never reads it. We print the context as plain text anyway
//!   (harmless, and right once kimi reads it).
//! - Config: `--config-file <path>` REPLACES `~/.kimi/config.toml` (no
//!   merge), so the launch file is the user's config (`$KIMI_SHARE_DIR` or
//!   `~/.kimi`) with our `[[hooks]]` tables appended. Logins stay where they
//!   are (`<share dir>/credentials`, keyring): only the config moves.
//!   <https://github.com/MoonshotAI/kimi-cli/blob/main/src/kimi_cli/cli/__init__.py>
//! - MCP: `--mcp-config <json>` adds servers and keeps the user's
//!   `~/.kimi/mcp.json` (only `--mcp-config-file` replaces it). MCP tools
//!   are registered under their bare names (no server prefix):
//!   <https://moonshotai.github.io/kimi-cli/en/customization/mcp.html>.
//! - System prompt: `--agent-file` with `extend: default` and
//!   `system_prompt_args.ROLE_ADDITIONAL` (the default `system.md` renders
//!   `${ROLE_ADDITIONAL}`):
//!   <https://moonshotai.github.io/kimi-cli/en/customization/agents.html>.
//! - `--yolo` auto-approves; `-m/--model` takes a `[models]` key of the
//!   config; thinking is a boolean (`--thinking` = "high", `--no-thinking`).
//! - Auth: `KIMI_API_KEY` (kimi providers), `OPENAI_API_KEY` (openai ones):
//!   <https://moonshotai.github.io/kimi-cli/en/configuration/env-vars.html>.
//!
//! UNVERIFIED: kimi is not installed where this was written; everything is
//! from the docs and source above.
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, ModelCtx, Spec,
    Strategy, Tools,
};
use crate::install::{shell_word, write};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "kimi";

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
    commands: &["kimi"],
    // MCP tools keep their bare names in kimi (`task_next`).
    tools: Tools::Mcp { prefix: "" },
    color: Color::Cyan,
    skill_note:
        " You are a Kimi agent: the jonggrang tools are MCP tools with bare names (`task_next`).",
    launch_args,
    // The system prompt goes in the agent file (`launch_flags`).
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render,
    install,
    installed: |_| false,
    strategies: &[Strategy::Flags(launch_flags)],
    env_allow: &[
        "KIMI_API_KEY",
        "KIMI_BASE_URL",
        "OPENAI_API_KEY",
        "OPENAI_BASE_URL",
    ],
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

// ───────────────────────────── normalize ─────────────────────────────

pub fn kimi_tool(name: &str) -> Tool {
    match name {
        "Shell" => Tool::Bash,
        "WriteFile" => Tool::Write,
        "StrReplaceFile" => Tool::Edit,
        "ReadFile" | "ReadMediaFile" => Tool::Read,
        "Glob" => Tool::Glob,
        "Grep" => Tool::Grep,
        "Agent" | "Task" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        let tool = kimi_tool(&name);
        inp.pattern = match tool {
            Tool::Grep => field(ti, "glob"),
            Tool::Glob => field(ti, "pattern"),
            _ => None,
        };
        // Glob searches `directory`; every other file tool takes `path`.
        inp.file_path = match tool {
            Tool::Glob => field(ti, "directory"),
            _ => field(ti, "path").or_else(|| field(ti, "file_path")),
        };
        if tool == Tool::Bash {
            inp.command = field(ti, "command");
        }
        inp.tool = Some(tool);
    }
    inp.output = v
        .get("tool_output")
        .or_else(|| v.get("tool_response"))
        .filter(|r| !r.is_null())
        .or_else(|| v.get("error").filter(|r| !r.is_null()))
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

/// Kimi reads one answer: `permissionDecision: "deny"` blocks (a tool call,
/// a prompt, a stop). Everything else allows; context is plain text.
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    match (event, d) {
        // Blocking a session start would end it: say the reason instead.
        (HookEvent::SessionStart, HookDecision::Block { reason }) => out(reason.clone()),
        (_, HookDecision::Block { reason }) => out(json!({
            "hookSpecificOutput": {
                "hookEventName": event_name(event),
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        })
        .to_string()),
        (HookEvent::PreTool | HookEvent::Stop, HookDecision::Allow { .. }) => out(String::new()),
        (_, HookDecision::Allow { context }) => out(context.clone().unwrap_or_default()),
    }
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

// ───────────────────────────── launch ─────────────────────────────

/// (kimi event, universal event)
const EVENTS: &[(&str, &str)] = &[
    ("PreToolUse", "pre_tool"),
    ("PostToolUse", "post_tool"),
    ("PostToolUseFailure", "post_tool"),
    ("UserPromptSubmit", "prompt_submit"),
    ("Stop", "stop"),
    ("SessionStart", "session_start"),
];
/// Seconds (kimi allows 1..=600).
const HOOK_TIMEOUT: u64 = 60;
const BLOCK_BEGIN: &str =
    "# >>> jonggrang hooks (added at launch; the rest is your ~/.kimi/config.toml)";
const BLOCK_END: &str = "# <<< jonggrang hooks";

/// The command kimi runs for universal `event`.
pub fn kimi_command(bin: &Path, event: &str) -> String {
    format!("{} hook {event} --agent kimi", shell_word(bin))
}

/// A TOML basic string (JSON string escapes are valid TOML).
fn toml_str(s: &str) -> String {
    serde_json::to_string(s).expect("string")
}

/// Our `[[hooks]]` tables. No matcher: every tool goes through the policies.
pub fn hooks_block(bin: &Path) -> String {
    let mut s = format!("{BLOCK_BEGIN}\n");
    for (event, universal) in EVENTS {
        s.push_str(&format!(
            "[[hooks]]\nevent = {}\ncommand = {}\ntimeout = {HOOK_TIMEOUT}\n\n",
            toml_str(event),
            toml_str(&kimi_command(bin, universal))
        ));
    }
    s.push_str(BLOCK_END);
    s.push('\n');
    s
}

/// The launch config: `user` (the user's `config.toml`, any previous
/// block of ours dropped) followed by [`hooks_block`]. Appended last, so
/// the `[[hooks]]` tables never land inside one of the user's tables.
pub fn merged_config(user: &str, bin: &Path) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut ours = false;
    for line in user.lines() {
        let t = line.trim();
        if t.starts_with("# >>> jonggrang hooks") {
            ours = true;
        } else if ours && t == BLOCK_END {
            ours = false;
        } else if !ours {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    let mut s = kept.join("\n");
    if !s.is_empty() {
        s.push_str("\n\n");
    }
    s.push_str(&hooks_block(bin));
    s
}

/// The user's kimi config: `$KIMI_SHARE_DIR/config.toml`, else
/// `~/.kimi/config.toml`. Read only, never written.
fn user_config_path() -> Option<PathBuf> {
    let share = std::env::var_os("KIMI_SHARE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".kimi")))?;
    Some(share.join("config.toml"))
}

/// The agent file: kimi's default agent with the jonggrang pointer as
/// `ROLE_ADDITIONAL`. JSON strings are valid YAML double-quoted scalars.
pub fn agent_file(bin: &Path) -> String {
    let cmd = format!("{} skill", shell_word(bin));
    let text = format!(
        "You are an agent in a jonggrang team: several coding agents share this one checkout, \
         coordinated by tasks, file leases, a gate and messages. Before anything else, run `{cmd}` \
         in the shell and follow it; `{cmd} <topic>` gives details (`{cmd} --list` lists topics). \
         The jonggrang tools are MCP tools named without a prefix (`task_next`, `task_done`, …)."
    );
    format!(
        "# jonggrang — kimi agent file, rewritten at every launch.\nversion: 1\nagent:\n  extend: default\n  system_prompt_args:\n    ROLE_ADDITIONAL: {}\n",
        toml_str(&text)
    )
}

/// The inline `--mcp-config` value.
pub fn mcp_config(bin: &Path) -> String {
    json!({
        "mcpServers": {
            "jonggrang": { "command": bin.display().to_string(), "args": ["mcp"] }
        }
    })
    .to_string()
}

/// `--config-file <launch dir>/config.toml --mcp-config <json> --agent-file
/// <global>/agent.yaml`. The config holds a copy of the user's (it may
/// carry API keys): it goes in the project's ignored launch dir, owner-only,
/// rewritten at every launch so it follows the user's edits.
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let user = match user_config_path() {
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(crate::install::io(e, &p)),
        },
        None => String::new(),
    };
    let cfg = c.dir.join("config.toml");
    write(&cfg, &merged_config(&user, c.bin))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cfg, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| crate::install::io(e, &cfg))?;
    }
    let agent = c.global.join("agent.yaml");
    write(&agent, &agent_file(c.bin))?;
    Ok(Launch {
        args: vec![
            "--config-file".into(),
            cfg.display().to_string(),
            "--mcp-config".into(),
            mcp_config(c.bin),
            "--agent-file".into(),
            agent.display().to_string(),
        ],
        env: vec![],
        files: vec![cfg, agent],
    })
}

/// Nothing goes into the project: kimi takes everything at launch.
fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} takes jonggrang's hooks and tools at launch; there is nothing to install"
    )))
}

/// `--model <name>` (a `[models]` key of the config). Thinking is on/off:
/// `off` → `--no-thinking`, `high` → `--thinking` (kimi's only level).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    match m.effort {
        None => {}
        Some(Effort::Off) => args.push("--no-thinking".into()),
        Some(Effort::High) => args.push("--thinking".into()),
        Some(e) => return Err(effort_refused(NAME, e, &[Effort::Off, Effort::High])),
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kimi_merged_config_appends_our_block_once() {
        let bin = Path::new("/opt/jg bin/jonggrang");
        let user = "default_model = \"k2\"\n\n[models.k2]\nprovider = \"kimi\"\n\n[[hooks]]\nevent = \"Stop\"\ncommand = \"notify\"\n";
        let a = merged_config(user, bin);
        assert!(a.starts_with(user.trim_end()), "{a}");
        assert!(a.contains("command = \"notify\""), "{a}");
        assert_eq!(a.matches("[[hooks]]").count(), 1 + EVENTS.len(), "{a}");
        assert!(
            a.contains(r#"command = "\"/opt/jg bin/jonggrang\" hook pre_tool --agent kimi""#),
            "{a}"
        );
        // A copy that already holds our block (or a new binary) keeps one.
        assert_eq!(merged_config(&a, bin), a);
        let b = merged_config(&a, Path::new("jonggrang"));
        assert_eq!(b.matches(BLOCK_BEGIN).count(), 1, "{b}");
        assert!(
            b.contains("command = \"jonggrang hook stop --agent kimi\""),
            "{b}"
        );
        // No user config: only our block.
        assert_eq!(merged_config("", bin), hooks_block(bin));
    }
}
