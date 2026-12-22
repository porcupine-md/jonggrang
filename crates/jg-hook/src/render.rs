//! `HookDecision` -> the agent's native hook output.
use crate::HookOutput;
use jg_proto::{HookDecision, HookEvent};
use serde_json::json;

fn out(stdout: String) -> HookOutput {
    HookOutput {
        stdout,
        stderr: String::new(),
        exit_code: 0,
    }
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

/// Render for `kind` ("claude" | "pi"). Always exit 0: Claude reads the JSON
/// decision on stdout; Pi's extension parses the serialized `HookDecision`.
pub fn render(kind: &str, event: HookEvent, d: &HookDecision) -> HookOutput {
    if kind != "claude" {
        return out(serde_json::to_string(d).unwrap_or_default());
    }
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
