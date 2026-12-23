//! candi control inside the team's own space: `pane_list`, `pane_read`,
//! `pane_wait_output`, `pane_send`, `pane_keys`, `agent_prompt`,
//! `pane_split`, `pane_close`, `pane_move`, `pane_focus`, `pane_run`,
//! `tab_create`, `tab_close`, `tab_rename`.
//!
//! Each runs `jonggrang pane … --json` with `JG_AGENT` = the caller. That
//! command resolves every target against the team's workspace (runtime.json)
//! and checks the caller's role, so the rules live in one place for MCP, Pi
//! and the human: the lead may do everything in its space; workers and the
//! reviewer may list, read and wait anywhere in it, and send / keys only on
//! their own agent pane. `pane_run` is lead only: its plain shell runs
//! outside the hooks' bash and lease guards.
use crate::{opt_str, req_str, str_list, tool, Server, ToolOut};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    let pane = json!({"type": "string", "description": "Pane id (from pane_list, e.g. \"w1:p3\") in your team's space. Give pane or agent."});
    let agent =
        json!({"type": "string", "description": "Agent name or id of your team, instead of pane."});
    let target = |extra: Value| {
        let mut p = json!({"pane": pane, "agent": agent});
        if let (Some(p), Value::Object(e)) = (p.as_object_mut(), extra) {
            p.extend(e);
        }
        p
    };
    let force = json!({"type": "boolean", "description": "Required to close the lead's pane or the board. Default false."});
    let tab = json!({"type": "string", "description": "Tab id or label in your team's space."});
    vec![
        tool(
            "pane_list",
            "List the panes and tabs of your team's space (its candi workspace): pane id, tab, agent name, role, status, title, cwd, hidden, board and who created it. Other spaces in the session are never shown.",
            json!({}),
            &[],
        ),
        tool(
            "pane_read",
            "Read a pane's screen text (or, with scrollback, its recent output). Any pane of your team's space.",
            target(json!({
                "lines": {"type": "integer", "description": "Last N lines. With scrollback the default is 200."},
                "scrollback": {"type": "boolean", "description": "Read recent output including scrollback, not just the screen."}
            })),
            &[],
        ),
        tool(
            "pane_wait_output",
            "Wait until a pane's recent output contains match (or matches regex), up to timeout seconds. Any pane of your team's space.",
            target(json!({
                "match": {"type": "string", "description": "Text to wait for. Give match or regex."},
                "regex": {"type": "string", "description": "Regular expression to wait for, instead of match."},
                "timeout": {"type": "integer", "description": "Seconds before giving up. Default 30, at most 600."}
            })),
            &[],
        ),
        tool(
            "pane_send",
            "Type text into a pane, then Enter (unless enter: false). Lead: any pane of the space. Others: only their own agent pane.",
            target(json!({
                "text": {"type": "string", "description": "Text to type."},
                "enter": {"type": "boolean", "description": "Press Enter after the text. Default true."}
            })),
            &["text"],
        ),
        tool(
            "pane_keys",
            "Send keys to a pane: ctrl+c, esc, enter, up, down, tab, … Same rights as pane_send.",
            target(json!({
                "keys": {"type": "array", "items": {"type": "string"}, "description": "Keys in order, e.g. [\"ctrl+c\"] or [\"esc\", \"enter\"]."}
            })),
            &["keys"],
        ),
        tool(
            "agent_prompt",
            "Send a prompt to an agent of your team. Works while its launch is still pending (the text is typed once it waits idle at its prompt); never typed into a dialog, a busy agent or a bare shell. Lead only.",
            json!({
                "agent": {"type": "string", "description": "Agent name or id (or its pane id)."},
                "text": {"type": "string", "description": "The prompt."},
                "wait": {"type": "integer", "description": "Seconds to wait for a starting agent. Default 20."}
            }),
            &["agent", "text"],
        ),
        tool(
            "pane_split",
            "Split a pane of your space: a new shell beside it. Lead only.",
            target(json!({
                "direction": {"type": "string", "enum": ["right", "down"], "description": "Where the new pane goes. Default right."}
            })),
            &[],
        ),
        tool(
            "pane_close",
            "Close a pane of your space. Lead only. The lead's own pane and the board need force: true.",
            target(json!({"force": force})),
            &[],
        ),
        tool(
            "pane_move",
            "Move a pane into another tab of your space. Lead only.",
            target(json!({"tab": tab})),
            &["tab"],
        ),
        tool(
            "pane_focus",
            "Focus a pane of your space. Lead only.",
            target(json!({})),
            &[],
        ),
        tool(
            "pane_run",
            "Run a shell command in a new pane (a new tab) of your space; read it with pane_read. Lead only: its plain shell is outside the agents' bash and lease guards.",
            json!({
                "command": {"type": "string", "description": "Shell command line."},
                "tab": {"type": "string", "description": "Label of the new tab. Default run."}
            }),
            &["command"],
        ),
        tool(
            "tab_create",
            "Create a tab in your space (with one shell pane). Lead only.",
            json!({"label": {"type": "string", "description": "Tab label."}}),
            &["label"],
        ),
        tool(
            "tab_close",
            "Close a tab of your space and its panes. Lead only. A tab holding the lead's pane or the board needs force: true.",
            json!({"tab": tab, "force": force}),
            &["tab"],
        ),
        tool(
            "tab_rename",
            "Rename a tab of your space. Lead only.",
            json!({"tab": tab, "label": {"type": "string", "description": "New label."}}),
            &["tab", "label"],
        ),
    ]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    let argv = match argv(name, args)? {
        Ok(a) => a,
        Err(e) => return Some(Err(e)),
    };
    Some(srv.me().and_then(|me| run_as(me, &argv)))
}

/// Tests never spawn a binary for these tools (the tools/list test calls
/// every tool; the real `jonggrang` would reach a live candi): the argv is
/// the answer.
#[cfg(test)]
fn run_as(me: &str, argv: &[String]) -> ToolOut {
    Ok(format!("JG_AGENT={me} jonggrang {}", argv.join(" ")))
}

fn opt_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

fn opt_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-negative integer")),
    }
}

/// `pane` or `agent`: exactly one.
fn target(args: &Map<String, Value>) -> Result<String, String> {
    let pane = opt_str(args, "pane")?.filter(|s| !s.trim().is_empty());
    let agent = opt_str(args, "agent")?.filter(|s| !s.trim().is_empty());
    match (pane, agent) {
        (Some(p), None) => Ok(p),
        (None, Some(a)) => Ok(a),
        (Some(_), Some(_)) => Err("pass pane or agent, not both".into()),
        (None, None) => Err("pass pane (a pane id from pane_list) or agent".into()),
    }
}

/// The `jonggrang` argv for tool `name`, `None` if not ours. Flags first,
/// then `--` and the positionals, so text starting with `-` stays text.
pub(crate) fn argv(name: &str, args: &Map<String, Value>) -> Option<Result<Vec<String>, String>> {
    let sub = match name {
        "pane_list" => "list",
        "pane_read" => "read",
        "pane_wait_output" => "wait",
        "pane_send" => "send",
        "pane_keys" => "keys",
        "agent_prompt" => "prompt",
        "pane_split" => "split",
        "pane_close" => "close",
        "pane_move" => "move",
        "pane_focus" => "focus",
        "pane_run" => "run",
        "tab_create" => "tab-create",
        "tab_close" => "tab-close",
        "tab_rename" => "tab-rename",
        _ => return None,
    };
    Some((|| {
        let mut flags: Vec<String> = vec!["pane".into(), sub.into(), "--json".into()];
        let mut pos: Vec<String> = Vec::new();
        let mut flag = |cond: bool, f: &str| {
            if cond {
                flags.push(f.into());
            }
        };
        match name {
            "pane_list" => {}
            "pane_read" => {
                pos.push(target(args)?);
                flag(opt_bool(args, "scrollback")? == Some(true), "--scrollback");
                if let Some(n) = opt_u64(args, "lines")? {
                    flags.push(format!("--lines={n}"));
                }
            }
            "pane_wait_output" => {
                pos.push(target(args)?);
                let m = opt_str(args, "match")?.filter(|s| !s.is_empty());
                let r = opt_str(args, "regex")?.filter(|s| !s.is_empty());
                let (pat, regex) = match (m, r) {
                    (Some(m), None) => (m, false),
                    (None, Some(r)) => (r, true),
                    _ => return Err("pass match or regex (exactly one)".into()),
                };
                flag(regex, "--regex");
                if let Some(t) = opt_u64(args, "timeout")? {
                    flags.push(format!("--timeout={t}"));
                }
                pos.push(pat);
            }
            "pane_send" => {
                pos.push(target(args)?);
                pos.push(req_str(args, "text")?);
                flag(opt_bool(args, "enter")? == Some(false), "--no-enter");
            }
            "pane_keys" => {
                pos.push(target(args)?);
                let keys = str_list(args, "keys")?;
                if keys.is_empty() {
                    return Err("keys must name at least one key".into());
                }
                pos.extend(keys);
            }
            "agent_prompt" => {
                pos.push(req_str(args, "agent")?);
                pos.push(req_str(args, "text")?);
                if let Some(w) = opt_u64(args, "wait")? {
                    flags.push(format!("--wait={w}"));
                }
            }
            "pane_split" => {
                pos.push(target(args)?);
                match opt_str(args, "direction")?.as_deref() {
                    None | Some("right") => {}
                    Some("down") => flags.push("--down".into()),
                    Some(d) => return Err(format!("direction must be right or down, not {d:?}")),
                }
            }
            "pane_close" => {
                pos.push(target(args)?);
                flag(opt_bool(args, "force")? == Some(true), "--force");
            }
            "pane_move" => {
                pos.push(target(args)?);
                pos.push(req_str(args, "tab")?);
            }
            "pane_focus" => pos.push(target(args)?),
            "pane_run" => {
                pos.push(req_str(args, "command")?);
                if let Some(t) = opt_str(args, "tab")?.filter(|s| !s.is_empty()) {
                    flags.push(format!("--tab={t}"));
                }
            }
            "tab_create" => pos.push(req_str(args, "label")?),
            "tab_close" => {
                pos.push(req_str(args, "tab")?);
                flag(opt_bool(args, "force")? == Some(true), "--force");
            }
            "tab_rename" => {
                pos.push(req_str(args, "tab")?);
                pos.push(req_str(args, "label")?);
            }
            _ => unreachable!(),
        }
        if !pos.is_empty() {
            flags.push("--".into());
            flags.extend(pos);
        }
        Ok(flags)
    })())
}

/// `jonggrang <argv>` as agent `me` (its `JG_AGENT`, so the CLI checks the
/// caller's rights, whatever this server's environment says).
#[cfg(not(test))]
fn run_as(me: &str, argv: &[String]) -> ToolOut {
    let out = std::process::Command::new(crate::jonggrang_exe())
        .args(argv)
        .env("JG_AGENT", me)
        .output()
        .map_err(|e| format!("jonggrang: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if stdout.is_empty() {
            "(ok)".into()
        } else {
            stdout
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}
