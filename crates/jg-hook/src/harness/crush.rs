//! Crush (Charmbracelet) harness.
//!
//! Hooks (<https://crush.charm.land/integrations/hooks>,
//! <https://crush.charm.land/integrations/hooks/input-output>): `hook add
//! <Event> --name N --matcher RE --command CMD --timeout S` in a `crushrc`
//! (or `{"hooks": {"PreToolUse": [{name, matcher, command, timeout}]}}` in
//! the deprecated JSON). Events used: `PreToolUse`, `PostToolUse`,
//! `PostToolUseFailure`, `TurnStart` (a prompt), `TurnEnd` (the turn is
//! over), `SessionStart`. The payload on stdin: `hook_event_name`,
//! `session_id`, `cwd`, `tool_name`, `tool_input` (`bash {command}`, `edit
//! {file_path, old_string, new_string}`, `write {file_path, content}`). A
//! hook answers on stdout `{"version":1,"decision":"deny","reason":…}`
//! (shown to the model) or `{"version":1,"context":…}`; no opinion is
//! `{"version":1}`. Tool hooks fire inside subagents too.
//!
//! Launch (<https://crush.charm.land/reference/environment-variables>):
//! `CRUSH_GLOBAL_CONFIG=<dir>` moves the global config directory to
//! jonggrang's shared one. That replaces the user's global config, so the
//! generated `crushrc` first sources theirs
//! (`${XDG_CONFIG_HOME:-$HOME/.config}/crush/crushrc`) and then adds our
//! hooks and the `jonggrang` MCP server: the user's settings, providers and
//! the project's own config still apply. Credentials live in the data dir,
//! which does not move. Nothing is written into the project.
//!
//! Model and effort: the interactive `crush` takes no model flag (only the
//! crushrc's `model large …`, which is shared here), so they are refused.
//!
//! UNVERIFIED: Crush is not installed where this was written. Built from the
//! docs above and the source (`internal/cmd/root.go`,
//! `internal/agent/tools/*.go`); in particular whether a relocated global
//! crushrc may `source` another file.
use super::{
    field, flatten_text, model_not_supported, Color, Launch, LaunchCtx, ModelCtx, Spec, Strategy,
    Tools,
};
use crate::install::{shell_word, write};
use crate::HookOutput;
use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "crush";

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
    commands: &["crush"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Magenta,
    skill_note: " You are a Crush agent: use the jonggrang MCP tools (`mcp__jonggrang__…`).",
    launch_args,
    skill_prompt_flag: None,
    trust_args: None,
    normalize,
    render,
    install,
    installed: |_| false,
    uninstall: |_| Ok(Vec::new()),
    strategies: &[Strategy::Env(launch_env)],
    env_allow: super::PROVIDER_KEYS,
    model_args,
};

fn model_args(m: &ModelCtx) -> Result<Launch> {
    model_not_supported(NAME, m)
}

/// Crush tool name → universal tool.
fn crush_tool(name: &str) -> Tool {
    match name {
        "view" | "read" => Tool::Read,
        "edit" | "multiedit" | "lsp_rename" | "lsp_replace_symbol" => Tool::Edit,
        "write" | "download" => Tool::Write,
        "bash" | "terminal" => Tool::Bash,
        "grep" => Tool::Grep,
        "glob" | "ls" => Tool::Glob,
        "agent" | "agentic_fetch" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        let tool = crush_tool(&name);
        match tool {
            Tool::Bash => inp.command = field(ti, "command"),
            Tool::Grep => {
                inp.pattern = field(ti, "include");
                inp.file_path = field(ti, "path");
            }
            Tool::Glob => {
                inp.pattern = field(ti, "pattern");
                inp.file_path = field(ti, "path");
            }
            _ => inp.file_path = field(ti, "file_path").or_else(|| field(ti, "path")),
        }
        inp.tool = Some(tool);
    }
    inp.output = v
        .get("tool_response")
        .or_else(|| v.get("tool_output"))
        .or_else(|| v.get("error"))
        .filter(|r| !r.is_null())
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

/// Crush's hook output: a deny (with the reason the model sees) or context.
fn render(_event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match d {
        HookDecision::Block { reason } => {
            json!({ "version": 1, "decision": "deny", "reason": reason })
        }
        HookDecision::Allow { context: Some(c) } => json!({ "version": 1, "context": c }),
        HookDecision::Allow { context: None } => json!({ "version": 1 }),
    };
    HookOutput {
        stdout: v.to_string(),
        stderr: String::new(),
        exit_code: 0,
    }
}

/// (Crush event, universal event, matches tools)
const EVENTS: &[(&str, &str, bool)] = &[
    ("PreToolUse", "pre_tool", true),
    ("PostToolUse", "post_tool", true),
    ("PostToolUseFailure", "post_tool", true),
    ("TurnStart", "prompt_submit", false),
    ("TurnEnd", "stop", false),
    ("SessionStart", "session_start", false),
];

const HOOK_TIMEOUT: u64 = 60;

/// First line of the generated crushrc.
pub(crate) const HEADER: &str = "# jonggrang — crush config.";

/// Single-quote `s` for the crushrc (a shell script).
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The generated crushrc: the user's own global crushrc, then our hooks
/// and MCP server.
pub fn crushrc(bin: &Path) -> String {
    let mut s = format!(
        "{HEADER} Generated by jonggrang at launch\n\
         # (CRUSH_GLOBAL_CONFIG points here). Do not edit: it is rewritten.\n\
         \n\
         # The user's global config first: this directory replaces it.\n\
         jg_user_rc=\"${{XDG_CONFIG_HOME:-$HOME/.config}}/crush/crushrc\"\n\
         if [ -f \"$jg_user_rc\" ]; then\n  source \"$jg_user_rc\"\nfi\n\n"
    );
    for (event, ours, tools) in EVENTS {
        let cmd = format!("{} hook {ours} --agent {NAME}", shell_word(bin));
        s.push_str(&format!(
            "hook add {event} --name jonggrang-{ours}{} --command {} --timeout {HOOK_TIMEOUT}\n",
            if *tools { " --matcher '.*'" } else { "" },
            sq(&cmd),
        ));
    }
    s.push_str(&format!(
        "\nmcp add jonggrang --command {} --args mcp\n",
        sq(&bin.display().to_string())
    ));
    s
}

/// `CRUSH_GLOBAL_CONFIG=<global>` with `<global>/crushrc`.
fn launch_env(c: &LaunchCtx) -> Result<Launch> {
    let p = c.global.join("crushrc");
    write(&p, &crushrc(c.bin))?;
    Ok(Launch {
        args: vec![],
        env: vec![("CRUSH_GLOBAL_CONFIG".into(), c.global.display().to_string())],
        files: vec![p],
    })
}

/// Launch env only: never project files.
fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} gets its hooks at launch; there are no project files to install"
    )))
}
