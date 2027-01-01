//! OpenAI Codex CLI harness.
//!
//! Codex hooks (`.codex/hooks.json`) speak a Claude-shaped protocol: stdin
//! has `hook_event_name`, `tool_name`, `tool_input`, `tool_response`,
//! `tool_use_id`, `prompt`, `stop_hook_active`; a PreToolUse deny is
//! `hookSpecificOutput.permissionDecision = "deny"`, other blocks are
//! `{"decision":"block","reason":…}` and context is
//! `hookSpecificOutput.additionalContext`.
//!
//! Tools: the shell is `Bash` (`exec_command` matches as Bash) with
//! `tool_input.command`; file edits are `apply_patch` with the patch text in
//! `tool_input.command`. The jg tools come from the `jonggrang` MCP server
//! (`mcp__jonggrang__<tool>`). At launch both the server and the hooks are
//! `-c` overrides ([`launch_overrides`], unverified); `jonggrang init`
//! writes them to `.codex/hooks.json` and `.codex/config.toml` instead.
//!
//! Project `.codex/` layers load only in a trusted project (Codex asks once
//! per directory; the answer lands in `~/.codex/config.toml`, which jonggrang
//! never writes). Hooks also need hook trust: launches pass
//! `--dangerously-bypass-hook-trust` so ours run without `/hooks` review.
use super::{field, flatten_text, Color, Launch, LaunchCtx, Spec, Strategy, Tools};
use crate::install::{io, obj, read_json, write, write_json};
use crate::HookOutput;
use jg_proto::{HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Ask mode (`up --ask`) uses `--ask-for-approval untrusted`: Codex asks
/// before every command outside its known-safe read-only set. Not
/// `on-request`, where the model itself decides when to ask and
/// `workspace-write` lets `mkdir` / `rm -rf` in the project run silently.
fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &[
            "--dangerously-bypass-approvals-and-sandbox",
            "--dangerously-bypass-hook-trust",
        ]
    } else {
        &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "untrusted",
            "--dangerously-bypass-hook-trust",
        ]
    }
}

/// `-c` args that mark `root` (and the git repository holding it, which
/// is the key Codex looks up first) trusted for this run only, so an
/// unattended agent never stops at the "trust this directory" dialog.
/// Nothing is written to `~/.codex/config.toml`.
///
/// The explicit approval/sandbox flags in [`launch_args`] do not make the
/// directory trusted. An untrusted project keeps its `.codex/` layers
/// (our hooks and MCP server) disabled. Codex merges `-c` overrides before
/// it decides trust, so an override here counts as a saved decision.
///
/// The override is one `projects=<inline table>` value, not
/// `projects."<path>".trust_level=…`. Codex splits `-c` keys on every `.`,
/// so a quoted path key (or a path with a dot in it) would break.
///
/// Trusting a folder lets its hooks and MCP servers run. Pass these only
/// when the human allowed that (`up` without `--ask`, i.e. `trust`).
///
/// [`Spec::trust_args`]: the launcher appends these (`launch_args` has no root).
pub fn trust_args(root: &Path) -> Vec<String> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut keys = vec![root.display().to_string()];
    if let Some(repo) = root.ancestors().find(|d| d.join(".git").exists()) {
        let r = repo.display().to_string();
        if !keys.contains(&r) {
            keys.push(r);
        }
    }
    let entries: Vec<String> = keys
        .iter()
        .map(|k| format!("{}={{trust_level=\"trusted\"}}", toml_str(k)))
        .collect();
    vec!["-c".into(), format!("projects={{{}}}", entries.join(","))]
}

pub const SPEC: Spec = Spec {
    name: "codex",
    available: true,
    commands: &["codex"],
    tools: Tools::Mcp {
        prefix: "mcp__jonggrang__",
    },
    color: Color::Green,
    skill_note: " You are a Codex agent: use the MCP tool names (`mcp__jonggrang__…`).",
    launch_args,
    // Codex has no append-system-prompt flag (only the `developer_instructions`
    // config key, which needs a `key=` prefix on the value): the skill pointer
    // reaches it through the SessionStart hook's additional context.
    skill_prompt_flag: None,
    trust_args: Some(trust_args),
    normalize,
    render,
    install,
    installed,
    uninstall,
    strategies: &[Strategy::Flags(launch_flags), Strategy::ProjectFiles],
    env_allow: &["OPENAI_API_KEY", "CODEX_API_KEY", "AZURE_OPENAI_API_KEY"],
    model_args,
};

/// Levels Codex's `model_reasoning_effort` takes (`off` is its `none`).
const EFFORTS: &[super::Effort] = &[
    super::Effort::Off,
    super::Effort::Minimal,
    super::Effort::Low,
    super::Effort::Medium,
    super::Effort::High,
    super::Effort::Xhigh,
];

/// `-m M -c model_reasoning_effort="E"`.
fn model_args(m: &super::ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["-m".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        if !EFFORTS.contains(&e) {
            return Err(super::effort_refused("codex", e, EFFORTS));
        }
        let v = match e {
            super::Effort::Off => "none",
            e => e.as_str(),
        };
        args.extend(["-c".to_string(), format!("model_reasoning_effort={v:?}")]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

// ───────────────────────────── normalize ─────────────────────────────

/// Codex tool name → universal tool. `apply_patch` is handled by
/// [`normalize`]: an Edit (a Write for a one-file Add) carrying every
/// patched path in `HookInput::file_paths`.
pub fn codex_tool(name: &str) -> Tool {
    match name {
        "Bash" | "exec_command" | "shell" | "local_shell" | "container.exec" => Tool::Bash,
        "spawn_agent" | "Agent" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

/// The shell command of a Bash-like call: a string, or an argv array
/// (`["bash", "-lc", "<script>"]` → the script; else the words joined).
fn shell_command(ti: &Value) -> Option<String> {
    let c = ti.get("command").or_else(|| ti.get("cmd"))?;
    match c {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(a) => {
            let words: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            match words.as_slice() {
                [sh, flag, script]
                    if is_shell(sh) && flag.starts_with('-') && flag.contains('c') =>
                {
                    Some((*script).to_string())
                }
                [] => None,
                w => Some(w.join(" ")),
            }
        }
        _ => None,
    }
}

fn is_shell(s: &str) -> bool {
    let base = s.rsplit('/').next().unwrap_or(s);
    matches!(base, "bash" | "sh" | "zsh" | "dash")
}

/// What an `apply_patch` does to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchOp {
    Add,
    Update,
    Delete,
    /// Destination of an `*** Update File:` with `*** Move to:`.
    MoveTo,
}

/// Every file a Codex patch touches, in order, without repeats:
/// `*** Add File:`, `*** Update File:`, `*** Delete File:` and
/// `*** Move to:` headers.
pub fn patch_paths(patch: &str) -> Vec<(PatchOp, String)> {
    let mut out: Vec<(PatchOp, String)> = Vec::new();
    for line in patch.lines() {
        let line = line.trim_end_matches('\r');
        let (op, rest) = if let Some(r) = line.strip_prefix("*** Add File:") {
            (PatchOp::Add, r)
        } else if let Some(r) = line.strip_prefix("*** Update File:") {
            (PatchOp::Update, r)
        } else if let Some(r) = line.strip_prefix("*** Delete File:") {
            (PatchOp::Delete, r)
        } else if let Some(r) = line.strip_prefix("*** Move to:") {
            (PatchOp::MoveTo, r)
        } else {
            continue;
        };
        let p = rest.trim();
        if !p.is_empty() && !out.iter().any(|(_, q)| q == p) {
            out.push((op, p.to_string()));
        }
    }
    out
}

/// The patch text of an `apply_patch` call (`tool_input.command`; older
/// builds used `input` / `patch`), or of a shell call that pipes a patch to
/// `apply_patch` (`apply_patch <<'EOF' … EOF`).
fn patch_text(tool: &str, ti: &Value) -> Option<String> {
    if tool == "apply_patch" {
        return ["command", "input", "patch"]
            .iter()
            .find_map(|k| match ti.get(*k) {
                Some(Value::String(s)) => Some(s.clone()),
                // argv form: ["apply_patch", "<patch>"]
                Some(Value::Array(a)) => a.iter().rev().find_map(Value::as_str).map(str::to_string),
                _ => None,
            })
            .or_else(|| ti.as_str().map(str::to_string));
    }
    let cmd = shell_command(ti)?;
    let first = cmd.split_whitespace().next()?;
    (matches!(first, "apply_patch" | "applypatch") && cmd.contains("*** Begin Patch"))
        .then_some(cmd)
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("tool_input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool_name") {
        match patch_text(&name, ti) {
            Some(patch) => {
                let files = patch_paths(&patch);
                // Every file the patch touches: the policies check them all
                // before it runs (lease, memory, lead guards).
                inp.file_paths = files.iter().map(|(_, p)| p.clone()).collect();
                if name == "apply_patch" {
                    // An edit tool, even for several files. A one-file Add is
                    // a Write. No header (malformed patch): no target.
                    inp.tool = Some(match files.as_slice() {
                        [(PatchOp::Add, _)] => Tool::Write,
                        _ => Tool::Edit,
                    });
                    inp.file_path = inp.file_paths.first().cloned();
                } else {
                    // A shell call piping a patch to `apply_patch`: still a
                    // shell command (its other words get the Bash guards),
                    // with the patch's files checked up front too.
                    inp.tool = Some(Tool::Bash);
                    inp.command = shell_command(ti);
                }
            }
            None => {
                let tool = codex_tool(&name);
                if tool == Tool::Bash {
                    inp.command = shell_command(ti);
                }
                inp.tool = Some(tool);
            }
        }
    }
    if inp.file_path.is_none() && inp.tool != Some(Tool::Bash) {
        inp.file_path = field(ti, "file_path").or_else(|| field(ti, "path"));
    }
    inp.output = v
        .get("tool_response")
        .filter(|r| !r.is_null())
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

fn out(stdout: String) -> HookOutput {
    HookOutput {
        stdout,
        stderr: String::new(),
        exit_code: 0,
    }
}

fn context(event: HookEvent, c: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": event_name(event),
            "additionalContext": c,
        }
    })
}

/// Decision → Codex hook stdout (always exit 0 with JSON or nothing).
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let v = match (event, d) {
        (HookEvent::PreTool, HookDecision::Block { reason }) => json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            }
        }),
        // SessionStart has no block: surface the reason as context.
        (HookEvent::SessionStart, HookDecision::Block { reason }) => context(event, reason),
        // PostToolUse: replaces the tool result with the reason. Stop: a
        // continuation prompt with the reason. UserPromptSubmit: rejects it.
        (_, HookDecision::Block { reason }) => json!({ "decision": "block", "reason": reason }),
        // Stop has no additionalContext; nothing to say on allow.
        (HookEvent::Stop, HookDecision::Allow { .. }) => return out(String::new()),
        (_, HookDecision::Allow { context: Some(c) }) if !c.is_empty() => context(event, c),
        (_, HookDecision::Allow { .. }) => return out(String::new()),
    };
    out(v.to_string())
}

// ───────────────────────────── install ─────────────────────────────

/// (Codex event, universal event, matcher)
const EVENTS: &[(&str, &str, Option<&str>)] = &[
    ("PreToolUse", "pre_tool", Some("*")),
    ("PostToolUse", "post_tool", Some("*")),
    ("UserPromptSubmit", "prompt_submit", None),
    ("Stop", "stop", None),
    ("SessionStart", "session_start", None),
];

/// Hook handler timeout (seconds). Hooks are quick; `task_done`'s gate runs
/// in the MCP server, not in a hook. A local MCP confirm (PreToolUse) waits
/// up to [`crate::localmcp::CONFIRM_SECS`] for the user, so this is above it.
const HOOK_TIMEOUT: u64 = 90;
/// MCP tool timeout (seconds): `task_done` runs the gate (up to 600 s).
const MCP_TOOL_TIMEOUT: u64 = 900;

/// Shell command Codex runs for `event`.
pub fn codex_command(bin: &Path, event: &str) -> String {
    let b = bin.display().to_string();
    if bin.components().count() == 1 && !b.contains(char::is_whitespace) {
        format!("{b} hook {event} --agent codex")
    } else {
        format!("\"{b}\" hook {event} --agent codex")
    }
}

fn is_ours(cmd: &str, bin: &str) -> bool {
    cmd.contains(" hook ") && (cmd.contains(bin) || cmd.contains("jonggrang"))
}

/// Drop previous jonggrang handlers (and groups left empty) from every event.
fn strip_ours(hooks: &mut Map<String, Value>, bin: &str) {
    for (_, v) in hooks.iter_mut() {
        let Some(groups) = v.as_array_mut() else {
            continue;
        };
        for g in groups.iter_mut() {
            if let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                hs.retain(|h| {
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
    hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
}

const BLOCK_BEGIN: &str =
    "# >>> jonggrang (written by `jonggrang init`; edits inside are replaced)";
const BLOCK_END: &str = "# <<< jonggrang";
/// Env the MCP server needs: Codex passes stdio servers only a minimal
/// environment plus the names listed in `env_vars`.
const MCP_ENV: &[&str] = &["JG_AGENT", "JG_ROLE", "JG_KIND", "JG_ROOT"];

/// A TOML basic string (JSON string escapes are valid TOML).
fn toml_str(s: &str) -> String {
    serde_json::to_string(s).expect("string")
}

/// The `[mcp_servers.jonggrang]` block for `.codex/config.toml`.
pub fn mcp_block(bin: &Path) -> String {
    let env: Vec<String> = MCP_ENV.iter().map(|k| toml_str(k)).collect();
    format!(
        "{BLOCK_BEGIN}\n[mcp_servers.jonggrang]\ncommand = {}\nargs = [\"mcp\"]\nenv_vars = [{}]\ntool_timeout_sec = {MCP_TOOL_TIMEOUT}\n{BLOCK_END}\n",
        toml_str(&bin.display().to_string()),
        env.join(", ")
    )
}

/// `config.toml` with our block replaced (or appended). Any other
/// `[mcp_servers.jonggrang]` table (and its sub-tables) is removed: TOML
/// refuses a table defined twice.
pub fn merge_config_toml(existing: &str, bin: &Path) -> String {
    let mut s = strip_config_toml(existing);
    if !s.is_empty() {
        s.push_str("\n\n");
    }
    s.push_str(&mcp_block(bin));
    s
}

/// `existing` without our block and `[mcp_servers.jonggrang]` tables,
/// trailing blank lines trimmed (no final newline).
fn strip_config_toml(existing: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut in_block = false;
    let mut in_ours = false;
    for line in existing.lines() {
        let t = line.trim();
        if t == BLOCK_BEGIN || (t.starts_with("# >>> jonggrang") && !in_block) {
            in_block = true;
            continue;
        }
        if in_block {
            if t == BLOCK_END {
                in_block = false;
            }
            continue;
        }
        if t.starts_with('[') {
            let name = t.trim_start_matches('[').trim_end_matches(']').trim();
            in_ours = name == "mcp_servers.jonggrang" || name.starts_with("mcp_servers.jonggrang.");
        }
        if !in_ours {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    kept.join("\n")
}

/// Our hooks out of `.codex/hooks.json`, our MCP server out of
/// `.codex/config.toml` (each deleted when nothing else is left).
fn uninstall(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let dir = root.join(".codex");
    let hooks_p = dir.join("hooks.json");
    if hooks_p.is_file() {
        let before = read_json(&hooks_p)?;
        let mut file = before.clone();
        crate::install::strip_hook_commands(&mut file, |c| is_ours(c, "--agent codex"));
        if crate::install::rewrite_or_remove(&hooks_p, &before, file)? {
            out.push(hooks_p);
        }
    }
    let cfg_p = dir.join("config.toml");
    if let Ok(existing) = std::fs::read_to_string(&cfg_p) {
        let stripped = strip_config_toml(&existing);
        if stripped.trim() != existing.trim() {
            if stripped.trim().is_empty() {
                std::fs::remove_file(&cfg_p).map_err(|e| io(e, &cfg_p))?;
            } else {
                write(&cfg_p, &(stripped + "\n"))?;
            }
            out.push(cfg_p);
        }
    }
    crate::install::remove_empty_dirs(&dir, root);
    Ok(out)
}

/// Strategy 1: two `-c` overrides, nothing written. The jonggrang MCP
/// server (`mcp_servers.jonggrang=<inline table>`, same fields as
/// [`mcp_block`]) and the hooks (`hooks=<inline table>`, the shape of
/// `.codex/hooks.json`). `-c` layers apply without project trust.
///
/// UNVERIFIED: Codex is not installed where this was written. Built from
/// the Codex config docs (`-c key=<TOML value>`, keys split on `.`; hooks
/// configurable inline in config.toml under `[hooks]`). If a Codex build
/// ignores inline `hooks`, the agent runs without guards: check with a
/// managed codex agent that a leased file is refused.
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    Ok(Launch {
        args: launch_overrides(c.bin),
        env: vec![],
        files: vec![],
    })
}

/// The `-c` pairs of [`launch_flags`].
pub fn launch_overrides(bin: &Path) -> Vec<String> {
    let env: Vec<String> = MCP_ENV.iter().map(|k| toml_str(k)).collect();
    let mcp = format!(
        "mcp_servers.jonggrang={{command={},args=[\"mcp\"],env_vars=[{}],tool_timeout_sec={MCP_TOOL_TIMEOUT}}}",
        toml_str(&bin.display().to_string()),
        env.join(",")
    );
    let events: Vec<String> = EVENTS
        .iter()
        .map(|(name, event, matcher)| {
            let handler = format!(
                "{{type=\"command\",command={},timeout={HOOK_TIMEOUT}}}",
                toml_str(&codex_command(bin, event))
            );
            let m = matcher.map_or(String::new(), |m| format!("matcher={},", toml_str(m)));
            format!("{name}=[{{{m}hooks=[{handler}]}}]")
        })
        .collect();
    let hooks = format!("hooks={{{}}}", events.join(","));
    vec!["-c".into(), mcp, "-c".into(), hooks]
}

/// The project has our hooks from `jonggrang init`.
fn installed(root: &Path) -> bool {
    std::fs::read_to_string(root.join(".codex").join("hooks.json"))
        .is_ok_and(|s| s.contains("--agent codex"))
}

/// Strategy 3 / `jonggrang init`: `.codex/hooks.json` and `.codex/config.toml`.
fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let bin_s = bin.display().to_string();
    let dir = root.join(".codex");

    let hooks_p = dir.join("hooks.json");
    let mut file = read_json(&hooks_p)?;
    {
        let hooks = obj(&mut file, "hooks");
        strip_ours(hooks, &bin_s);
        for (name, event, matcher) in EVENTS {
            let mut group = Map::new();
            if let Some(m) = matcher {
                group.insert("matcher".into(), json!(m));
            }
            group.insert(
                "hooks".into(),
                json!([{
                    "type": "command",
                    "command": codex_command(bin, event),
                    "timeout": HOOK_TIMEOUT,
                }]),
            );
            let v = hooks.entry(name.to_string()).or_insert_with(|| json!([]));
            if !v.is_array() {
                *v = json!([]);
            }
            v.as_array_mut().expect("array").push(Value::Object(group));
        }
    }
    write_json(&hooks_p, file)?;

    let cfg_p = dir.join("config.toml");
    let existing = match std::fs::read_to_string(&cfg_p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io(e, &cfg_p)),
    };
    write(&cfg_p, &merge_config_toml(&existing, bin))?;
    Ok(vec![hooks_p, cfg_p])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_patch_paths_cover_every_header() {
        let p = "*** Begin Patch\n*** Add File: a/new.rs\n+x\n*** Update File: b.rs\n*** Move to: c.rs\n@@\n-a\n+b\n*** Delete File: d.rs\n*** Update File: b.rs\n*** End Patch\n";
        assert_eq!(
            patch_paths(p),
            [
                (PatchOp::Add, "a/new.rs".into()),
                (PatchOp::Update, "b.rs".into()),
                (PatchOp::MoveTo, "c.rs".into()),
                (PatchOp::Delete, "d.rs".into()),
            ]
        );
    }

    #[test]
    fn codex_shell_command_forms() {
        assert_eq!(
            shell_command(&json!({"command": "ls -a"})).as_deref(),
            Some("ls -a")
        );
        assert_eq!(
            shell_command(&json!({"command": ["bash", "-lc", "echo hi > x"]})).as_deref(),
            Some("echo hi > x")
        );
        assert_eq!(
            shell_command(&json!({"command": ["git", "status"]})).as_deref(),
            Some("git status")
        );
        assert_eq!(
            shell_command(&json!({"cmd": "pwd"})).as_deref(),
            Some("pwd")
        );
    }

    #[test]
    fn codex_trust_args_cover_root_and_repo() {
        let d = tempfile::tempdir().unwrap();
        let repo = std::fs::canonicalize(d.path()).unwrap().join("my.repo");
        let sub = repo.join("sub \"dir\"");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&sub).unwrap();

        // Root is the repo: one entry.
        let a = trust_args(&repo);
        assert_eq!(a.len(), 2, "{a:?}");
        assert_eq!(a[0], "-c");
        assert_eq!(
            a[1],
            format!(
                "projects={{{}={{trust_level=\"trusted\"}}}}",
                toml_str(&repo.display().to_string())
            )
        );
        // A single `-c` key (`projects`): Codex splits keys on `.`, and the
        // path has a dot in it.
        let (key, value) = a[1].split_once('=').unwrap();
        assert_eq!(key, "projects");
        assert!(value.starts_with('{') && value.ends_with('}'), "{value}");

        // Root inside the repo: the root and the repo, quotes escaped.
        let b = trust_args(&sub);
        let root_key = toml_str(&sub.display().to_string());
        assert!(root_key.contains("\\\""), "{root_key}");
        assert_eq!(
            b[1],
            format!(
                "projects={{{root_key}={{trust_level=\"trusted\"}},{}={{trust_level=\"trusted\"}}}}",
                toml_str(&repo.display().to_string())
            )
        );

        // Not a launch arg by itself: launch_args stays root-free.
        for yolo in [true, false] {
            assert!(!launch_args(yolo).contains(&"-c"));
        }
    }

    #[test]
    fn codex_config_toml_merge_replaces_our_tables_only() {
        let bin = Path::new("/opt/jg/jonggrang");
        let first = merge_config_toml("model = \"o3\"\n\n[mcp_servers.jonggrang]\ncommand = \"old\"\n\n[mcp_servers.jonggrang.env]\nX = \"1\"\n\n[mcp_servers.other]\ncommand = \"o\"\n", bin);
        assert!(first.starts_with("model = \"o3\"\n"), "{first}");
        assert!(
            first.contains("[mcp_servers.other]\ncommand = \"o\""),
            "{first}"
        );
        assert!(
            !first.contains("\"old\"") && !first.contains("X = \"1\""),
            "{first}"
        );
        assert_eq!(
            first.matches("[mcp_servers.jonggrang]").count(),
            1,
            "{first}"
        );
        assert!(first.contains("command = \"/opt/jg/jonggrang\""), "{first}");
        // Idempotent, and a new bin replaces the block.
        assert_eq!(merge_config_toml(&first, bin), first);
        let second = merge_config_toml(&first, Path::new("jonggrang"));
        assert_eq!(second.matches(BLOCK_BEGIN).count(), 1, "{second}");
        assert!(second.contains("command = \"jonggrang\""), "{second}");
    }
}
