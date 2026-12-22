//! Native payload -> `HookInput`. Dispatches to the harness registry.
use crate::harness::{self, field};
use jg_proto::{Error, HookEvent, HookInput, Result};
use serde_json::Value;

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
    let spec = harness::require(kind)?;
    let mut inp = HookInput {
        event,
        kind: kind.to_string(),
        tool: None,
        file_path: None,
        file_paths: Vec::new(),
        pattern: None,
        command: None,
        output: None,
        prompt: None,
        cwd: field(&v, "cwd"),
        session_id: field(&v, "session_id"),
        raw: Value::Null,
    };
    (spec.normalize)(&v, &mut inp)?;
    inp.raw = v;
    Ok(inp)
}
