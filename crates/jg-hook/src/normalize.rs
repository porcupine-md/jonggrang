//! Native payload -> `HookInput`.
use jg_proto::{Error, HookEvent, HookInput, Result, Tool};
use serde_json::Value;

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Flatten a tool response (string, content blocks, or arbitrary JSON) into
/// text: every string leaf, newline separated.
pub fn flatten_text(v: &Value) -> String {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, &mut out);
    out.join("\n")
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

pub fn pi_tool(name: &str) -> Tool {
    match name {
        "read" => Tool::Read,
        "edit" => Tool::Edit,
        "write" => Tool::Write,
        "bash" => Tool::Bash,
        "grep" => Tool::Grep,
        // find takes a file glob; ls lists a directory: both are listings.
        "find" | "ls" => Tool::Glob,
        other => Tool::Other(other.to_string()),
    }
}

/// Parse the agent's native hook payload.
///
/// Claude: the documented hook stdin JSON. Pi: the payload written by the
/// jonggrang Pi extension:
/// `{event, tool, input:{path, command, pattern, glob, content, ...}, output,
///   prompt, cwd, context_used, stop_hook_active}`.
pub fn normalize(kind: &str, event: HookEvent, raw: &str) -> Result<HookInput> {
    let v: Value = if raw.trim().is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(raw).map_err(|e| Error::Invalid(format!("hook payload: {e}")))?
    };
    let empty = Value::Null;
    let mut inp = HookInput {
        event,
        kind: kind.to_string(),
        tool: None,
        file_path: None,
        pattern: None,
        command: None,
        output: None,
        prompt: None,
        cwd: s(&v, "cwd"),
        session_id: s(&v, "session_id"),
        raw: Value::Null,
    };
    match kind {
        "claude" => {
            let ti = v.get("tool_input").unwrap_or(&empty);
            if let Some(name) = s(&v, "tool_name") {
                let tool = claude_tool(&name);
                inp.pattern = match tool {
                    Tool::Grep => s(ti, "glob"),
                    Tool::Glob => s(ti, "pattern"),
                    _ => None,
                };
                inp.tool = Some(tool);
            }
            inp.file_path = s(ti, "file_path")
                .or_else(|| s(ti, "notebook_path"))
                .or_else(|| s(ti, "path"));
            inp.command = s(ti, "command");
            inp.output = v
                .get("tool_response")
                .filter(|r| !r.is_null())
                .map(flatten_text);
            inp.prompt = s(&v, "prompt");
        }
        "pi" => {
            let ti = v.get("input").unwrap_or(&empty);
            if let Some(name) = s(&v, "tool") {
                let tool = pi_tool(&name);
                inp.pattern = match (&tool, name.as_str()) {
                    (Tool::Grep, _) => s(ti, "glob"),
                    (Tool::Glob, "find") => s(ti, "pattern"),
                    _ => None,
                };
                inp.tool = Some(tool);
            }
            // Pi tools accept an `@` prefix on paths.
            inp.file_path = s(ti, "path")
                .or_else(|| s(ti, "file_path"))
                .map(|p| p.strip_prefix('@').map(str::to_string).unwrap_or(p));
            inp.command = s(ti, "command");
            inp.output = v
                .get("output")
                .filter(|r| !r.is_null())
                .map(flatten_text)
                .filter(|s| !s.is_empty());
            inp.prompt = s(&v, "prompt");
        }
        other => return Err(Error::Invalid(format!("unknown agent kind: {other}"))),
    }
    inp.raw = v;
    Ok(inp)
}
