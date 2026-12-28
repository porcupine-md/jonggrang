//! Antigravity CLI harness (`agy`).
//!
//! Sources (read 2026-12):
//! - Hooks: <https://antigravity.google/docs/hooks?tab=cli>. Loaded from
//!   `~/.gemini/config/hooks.json`, `<workspace>/.agents/hooks.json` and
//!   installed plugins, never from `--settings`. The file is a map of named
//!   entries (`{"<name>": {"enabled": true, "<Event>": […]}}`): `PreToolUse`
//!   / `PostToolUse` take matcher groups (`{matcher, hooks: [{type,
//!   command, timeout}]}`, the matcher a regex on the tool name),
//!   `SessionStart` / `PreInvocation` / `PostInvocation` / `Stop` take the
//!   handlers directly. `timeout` is in seconds (default 30). Stdin is
//!   camelCase: `conversationId`, `cwd`, `hookEventName`, `lastUserInput`,
//!   `toolCall: {id, name, args}`, `result` / `error` (post tool),
//!   `invocationNum` (pre invocation), `continuationActive` (stop). A hook
//!   must exit 0 with JSON on stdout; anything else fails open. Answers:
//!   PreToolUse `{"decision":"deny","reason"}`; PostToolUse
//!   `{"overwriteResult"}`; SessionStart / PreInvocation `{"injectSteps":
//!   [{"systemMessage": {"systemMessage": …}}]}`; Stop
//!   `{"decision":"continue","reason"}`.
//! - Tools: `run_command` (`CommandLine`), `read_file` / `write_file` /
//!   `edit_file` (`Path`); legacy `view_file`, `write_to_file`,
//!   `replace_file_content` keep their names. MCP tools are lazy by default:
//!   one `call_mcp_tool` (`ServerName`, `ToolName`, `Arguments`); an eager
//!   tool is `mcp_<server>_<tool>`.
//! - MCP: <https://antigravity.google/docs/mcp>. `~/.gemini/config/mcp_config.json`
//!   and `<workspace>/.agents/mcp_config.json`, `{"mcpServers": {name:
//!   {command, args, env, cwd, timeoutSeconds, …}}}`.
//! - CLI: <https://antigravity.google/docs/cli/reference>.
//!   `--dangerously-skip-permissions`; `--model`; `--effort` (low through
//!   max, by model); `--settings '<json>'` overrides settings keys for the
//!   session (<https://antigravity.google/docs/settings>), among them
//!   `trustedWorkspaces`, the folders the CLI's startup trust prompt
//!   recorded. No system-prompt flag: the session-start step carries the
//!   orientation.
//!
//! Integration: hooks and MCP load only from the workspace or the home, so
//! every launch writes jonggrang's entries into the project's `.agents/`
//! ([`Strategy::ProjectLaunch`]): the hook entry `jonggrang` in
//! `hooks.json`, the servers `jonggrang` and `local-<name>` in
//! `mcp_config.json`. The user's own entries stay; ours are replaced (a new
//! binary path, a new forwarded set). Nothing goes into `~/.gemini`. The
//! files are shared by every agent of the project: identity comes from the
//! pane variables (`JG_AGENT` & co.), which the hook process and the MCP
//! server inherit from `agy`.
//!
//! Caveats: UNVERIFIED: agy is not installed where this was written; the
//! adapter follows the docs above. A human running `agy` in the project
//! also gets the hooks (unmanaged-session policies) and the jonggrang MCP
//! server. Whether the CLI's startup trust prompt gates workspace hooks is
//! not documented; trust is passed as a session setting.
use super::{
    effort_refused, field, flatten_text, Color, Effort, Launch, LaunchCtx, LocalMcp, ModelCtx,
    Spec, Strategy, Tools,
};
use crate::install::{io, read_json, rewrite_or_remove, shell_word, write_json};
use crate::HookOutput;
use jg_proto::{HookDecision, HookEvent, HookInput, Result, Tool};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const NAME: &str = "antigravity";
/// Our entry in `hooks.json` and our server in `mcp_config.json`.
const ENTRY: &str = "jonggrang";
/// Where render leaves the post-tool context for [`retarget`] to merge
/// into the tool's result (render does not see the payload).
const CONTEXT_KEY: &str = "jonggrangContext";

fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--dangerously-skip-permissions"]
    } else {
        &[]
    }
}

/// Trust the project for this run (session-only `trustedWorkspaces`), so
/// the startup trust prompt does not stop an automated agent.
fn trust_args(root: &Path) -> Vec<String> {
    vec![
        "--settings".into(),
        json!({ "trustedWorkspaces": [root.display().to_string()] }).to_string(),
    ]
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: true,
    commands: &["agy"],
    tools: Tools::Mcp {
        prefix: "mcp_jonggrang_",
    },
    color: Color::Yellow,
    skill_note: " You are an Antigravity agent: the jonggrang tools are on MCP server `jonggrang`. Call them with `call_mcp_tool` (ServerName `jonggrang`, ToolName the name after `mcp_jonggrang_`, e.g. `task_next`), or directly as `mcp_jonggrang_<name>` when listed.",
    launch_args,
    skill_prompt_flag: None,
    trust_args: Some(trust_args),
    normalize,
    render,
    install,
    installed: |_| false,
    strategies: &[Strategy::ProjectLaunch(launch_files)],
    env_allow: &[
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_APPLICATION_CREDENTIALS",
    ],
    uninstall,
    model_args,
};

// ───────────────────────────── normalize ─────────────────────────────

pub fn agy_tool(name: &str) -> Tool {
    match name {
        "run_command" => Tool::Bash,
        "write_file" | "write_to_file" => Tool::Write,
        "edit_file" | "replace_file_content" | "multi_replace_file_content" => Tool::Edit,
        "read_file" | "view_file" => Tool::Read,
        "grep_search" => Tool::Grep,
        "find_by_name" | "list_dir" => Tool::Glob,
        other => Tool::Other(other.to_string()),
    }
}

/// The `mcp__<server>__<tool>` name of an MCP call (what the local MCP
/// guard and the policies read): lazy `call_mcp_tool` / resource calls
/// carry the server in their args; an eager tool is `mcp_<server>_<tool>`
/// (server names hold no `_`).
fn mcp_name(name: &str, args: &Value) -> Option<String> {
    let server = field(args, "ServerName");
    match name {
        "call_mcp_tool" => Some(format!(
            "mcp__{}__{}",
            server?,
            field(args, "ToolName").unwrap_or_default()
        )),
        "list_resources" | "read_resource" => Some(format!("mcp__{}__{name}", server?)),
        _ => {
            let rest = name.strip_prefix("mcp_").filter(|r| !r.starts_with('_'))?;
            let (s, t) = rest.split_once('_')?;
            (!s.is_empty() && !t.is_empty()).then(|| format!("mcp__{s}__{t}"))
        }
    }
}

fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    inp.session_id = field(v, "conversationId").or(inp.session_id.take());
    let empty = Value::Null;
    if let Some(call) = v.get("toolCall") {
        let args = call.get("args").unwrap_or(&empty);
        if let Some(name) = field(call, "name") {
            let tool = match mcp_name(&name, args) {
                Some(n) => Tool::Other(n),
                None => agy_tool(&name),
            };
            inp.file_path = ["Path", "AbsolutePath", "TargetFile", "File"]
                .iter()
                .find_map(|k| field(args, k))
                .or_else(|| match tool {
                    Tool::Grep => field(args, "SearchPath"),
                    Tool::Glob => {
                        field(args, "SearchDirectory").or_else(|| field(args, "DirectoryPath"))
                    }
                    _ => None,
                });
            inp.pattern = match tool {
                Tool::Grep => field(args, "Includes").or_else(|| field(args, "Query")),
                Tool::Glob => field(args, "Pattern"),
                _ => None,
            };
            if tool == Tool::Bash {
                inp.command = field(args, "CommandLine");
            }
            inp.tool = Some(tool);
        }
    }
    let out = [v.get("result"), v.get("error")]
        .into_iter()
        .flatten()
        .map(flatten_text)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    inp.output = (!out.is_empty()).then_some(out);
    // PreInvocation runs before every model call: only the first of a turn
    // follows the user's input.
    if inp.event == HookEvent::PromptSubmit
        && v.get("invocationNum").and_then(Value::as_u64).unwrap_or(0) == 0
    {
        inp.prompt = field(v, "lastUserInput");
    }
    Ok(())
}

// ───────────────────────────── render ─────────────────────────────

fn inject(c: &str) -> Value {
    json!({ "injectSteps": [{ "systemMessage": { "systemMessage": c } }] })
}

/// Always one JSON object, exit 0 (anything else fails open).
fn render(event: HookEvent, d: &HookDecision) -> HookOutput {
    let text = match d {
        HookDecision::Block { reason } => Some(reason.as_str()),
        HookDecision::Allow { context } => context.as_deref().filter(|c| !c.is_empty()),
    };
    let v = match (event, d, text) {
        (HookEvent::PreTool, HookDecision::Block { reason }, _) => {
            json!({ "decision": "deny", "reason": reason })
        }
        (HookEvent::Stop, HookDecision::Block { reason }, _) => {
            json!({ "decision": "continue", "reason": reason })
        }
        // After a tool nothing can be undone: the text joins its result.
        (HookEvent::PostTool, _, Some(t)) => json!({ CONTEXT_KEY: t }),
        (HookEvent::SessionStart | HookEvent::PromptSubmit, _, Some(t)) => inject(t),
        _ => json!({}),
    };
    HookOutput {
        stdout: v.to_string(),
        stderr: String::new(),
        exit_code: 0,
    }
}

/// Touch-up with the payload: the post-tool context becomes
/// `overwriteResult` (the tool's result, then the context); a stop that
/// already continued once (`continuationActive`) is allowed, as Claude's
/// `stop_hook_active` allows it.
pub fn retarget(out: &mut HookOutput, raw: &Value) {
    let Ok(mut v) = serde_json::from_str::<Map<String, Value>>(&out.stdout) else {
        return;
    };
    if let Some(c) = v.remove(CONTEXT_KEY) {
        let c = c.as_str().unwrap_or_default();
        let result = raw.get("result").and_then(Value::as_str).unwrap_or("");
        let merged = if result.is_empty() {
            c.to_string()
        } else {
            format!("{result}\n\n{c}")
        };
        v.insert("overwriteResult".into(), json!(merged));
    }
    let stop = raw.get("hookEventName").and_then(Value::as_str) == Some("Stop");
    let again = raw
        .get("continuationActive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if stop && again && v.get("decision").and_then(Value::as_str) == Some("continue") {
        v.clear();
    }
    out.stdout = Value::Object(v).to_string();
}

// ───────────────────────────── project files ─────────────────────────────

/// (Antigravity event, universal event)
const EVENTS: &[(&str, &str)] = &[
    ("SessionStart", "session_start"),
    ("PreToolUse", "pre_tool"),
    ("PostToolUse", "post_tool"),
    ("PreInvocation", "prompt_submit"),
    ("Stop", "stop"),
];
/// Seconds.
const HOOK_TIMEOUT_S: u64 = 60;
/// MCP call timeout (s): `task_done` runs the gate (up to 600 s).
const MCP_TIMEOUT_S: u64 = 900;

pub fn hooks_path(root: &Path) -> PathBuf {
    root.join(".agents").join("hooks.json")
}

pub fn mcp_path(root: &Path) -> PathBuf {
    root.join(".agents").join("mcp_config.json")
}

pub fn agy_command(bin: &Path, event: &str) -> String {
    format!("{} hook {event} --agent {NAME}", shell_word(bin))
}

/// Our named entry of `hooks.json`.
pub fn hook_entry(bin: &Path) -> Value {
    let mut e = Map::new();
    e.insert("enabled".into(), json!(true));
    for (event, universal) in EVENTS {
        let handler = json!({
            "type": "command",
            "command": agy_command(bin, universal),
            "timeout": HOOK_TIMEOUT_S,
        });
        let v = if event.ends_with("ToolUse") {
            json!([{ "matcher": ".*", "hooks": [handler] }])
        } else {
            json!([handler])
        };
        e.insert(event.to_string(), v);
    }
    Value::Object(e)
}

/// Our jonggrang server entry of `mcp_config.json`. No `env`: the server
/// inherits the pane's identity variables from `agy`.
pub fn mcp_entry(bin: &Path) -> Value {
    json!({
        "command": bin.display().to_string(),
        "args": ["mcp"],
        "timeoutSeconds": MCP_TIMEOUT_S,
    })
}

fn read(p: &Path) -> Result<Map<String, Value>> {
    if p.exists() {
        read_json(p)
    } else {
        Ok(Map::new())
    }
}

/// Write `m` to `p` when it changed; true when it did.
fn save(p: &Path, before: &Map<String, Value>, m: Map<String, Value>) -> Result<bool> {
    let unchanged = if p.exists() {
        &m == before
    } else {
        m.is_empty()
    };
    if unchanged {
        return Ok(false);
    }
    write_json(p, m)?;
    Ok(true)
}

fn servers(doc: &mut Map<String, Value>) -> &mut Map<String, Value> {
    crate::install::obj(doc, "mcpServers")
}

/// Write our hook entry and jonggrang server into `<root>/.agents/`,
/// keeping every other entry (`local-<name>` servers are
/// [`sync_local_mcp`]'s). Returns both files.
fn install(root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let hp = hooks_path(root);
    let before = read(&hp)?;
    let mut doc = before.clone();
    doc.insert(ENTRY.into(), hook_entry(bin));
    save(&hp, &before, doc)?;
    let mp = mcp_path(root);
    let before = read(&mp)?;
    let mut doc = before.clone();
    servers(&mut doc).insert(ENTRY.into(), mcp_entry(bin));
    save(&mp, &before, doc)?;
    Ok(vec![hp, mp])
}

/// Strategy: the project files, written at every launch.
fn launch_files(c: &LaunchCtx) -> Result<Launch> {
    Ok(Launch {
        files: install(c.root, c.bin)?,
        ..Launch::default()
    })
}

/// Make the `local-<name>` servers of `<root>/.agents/mcp_config.json`
/// exactly `m`'s (none when `m` is `None`): stale ones go, the user's own
/// servers stay. Returns the file when it changed.
pub fn sync_local_mcp(root: &Path, m: Option<&LocalMcp>) -> Result<Vec<PathBuf>> {
    let p = mcp_path(root);
    let before = read(&p)?;
    let mut doc = before.clone();
    let had = doc.contains_key("mcpServers");
    let s = servers(&mut doc);
    s.retain(|k, _| !k.starts_with("local-"));
    if let Some(m) = m {
        for n in m.names {
            s.insert(
                format!("local-{n}"),
                json!({ "command": m.command(), "args": m.args(n) }),
            );
        }
    }
    if s.is_empty() && !had {
        doc.remove("mcpServers");
    }
    Ok(if save(&p, &before, doc)? {
        vec![p]
    } else {
        vec![]
    })
}

/// Take our entries out of `.agents/` (our hook entry; the `jonggrang`
/// and `local-*` servers), deleting a file (and `.agents/`) that this
/// emptied. Returns the files changed or removed.
fn uninstall(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let hp = hooks_path(root);
    if hp.exists() {
        let before = read_json(&hp)?;
        let mut doc = before.clone();
        doc.remove(ENTRY);
        if rewrite_or_remove(&hp, &before, doc)? {
            out.push(hp);
        }
    }
    let mp = mcp_path(root);
    if mp.exists() {
        let before = read_json(&mp)?;
        let mut doc = before.clone();
        crate::install::in_object(&mut doc, "mcpServers", |s| {
            let n = s.len();
            s.retain(|k, _| k != ENTRY && !k.starts_with("local-"));
            s.len() != n
        });
        if rewrite_or_remove(&mp, &before, doc)? {
            out.push(mp);
        }
    }
    let dir = root.join(".agents");
    if !out.is_empty() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
        std::fs::remove_dir(&dir).map_err(|e| io(e, &dir))?;
    }
    Ok(out)
}

/// `--model <id>`, `--effort <level>` (low through max; the model decides
/// which it takes).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut l = Launch::default();
    if let Some(model) = m.model {
        l.args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        const OK: &[Effort] = &[
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::Xhigh,
            Effort::Max,
        ];
        if !OK.contains(&e) {
            return Err(effort_refused(NAME, e, OK));
        }
        l.args
            .extend(["--effort".to_string(), e.as_str().to_string()]);
    }
    Ok(l)
}
