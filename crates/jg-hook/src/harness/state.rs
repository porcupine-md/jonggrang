//! Agent state signals from harness hooks (see docs/architecture.md "Agent state").
//!
//! The hook path turns each hook it runs into a [`Signal`]; the ledger
//! (`jg_core::agentstate`) folds signals into one state per agent:
//! `working`, `needs_input`, `idle`, `blocked` or `failed`. This module is
//! pure (no ledger, no I/O) so every transition is testable per harness.
//!
//! Sources, per harness:
//! - every harness: PreToolUse / PostToolUse / UserPromptSubmit → working,
//!   Stop → stopped (with the last assistant message when the payload
//!   carries one: Claude Code and Codex send `last_assistant_message`),
//!   SessionStart → started.
//! - Claude Code: the `Notification` hook (`jonggrang hook notification`)
//!   → a prompt: `permission_prompt`, `idle_prompt` ("waiting for your
//!   input") or `elicitation_dialog` (an MCP server asks a question).
//!   The payload has no answer keys: a permission prompt gets the keys the
//!   current TUI shows (`1`/`2`/`3`), which [`screen_answer_keys`] can
//!   refine from the pane text when a caller has it.
//! - Codex: no approval or notification hook exists (its `notify` program
//!   only reports `agent-turn-complete`), so a Codex approval shows only on
//!   the pane: [`screen_answer_keys`] finds its `y`/`n` style keys there.
use jg_proto::HookEvent;
use serde_json::Value;

/// What kind of question a harness put to the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// A tool permission prompt (answer keys apply).
    Permission,
    /// The harness has been waiting for input for a while.
    Idle,
    /// An MCP server (or the harness) asks a free-form question.
    Elicitation,
}

/// One hook, reduced to what the agent's state needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// A prompt or tool call is in flight (answers any pending question).
    Working,
    /// The turn ended. `message`: the last assistant message, when known.
    Stopped { message: Option<String> },
    /// The session (re)started and waits for its first prompt.
    Started,
    /// The harness shows a question to the human.
    Prompt {
        kind: PromptKind,
        text: String,
        answer_keys: Vec<String>,
    },
}

/// Answer keys Claude Code's permission prompt shows (1 Yes, 2 Yes and
/// don't ask again, 3 No and tell Claude what to do). Claude Code numbers
/// its menu; the payload does not carry the options.
pub const CLAUDE_PERMISSION_KEYS: &[&str] = &["1", "2", "3"];

/// The signal of a universal hook event (`pre_tool`, `stop` …).
pub fn from_event(event: HookEvent, raw: &Value) -> Signal {
    match event {
        HookEvent::PreTool | HookEvent::PostTool | HookEvent::PromptSubmit => Signal::Working,
        HookEvent::SessionStart => Signal::Started,
        HookEvent::Stop => Signal::Stopped {
            message: str_field(raw, &["last_assistant_message", "last_message", "message"]),
        },
    }
}

/// The signal of a harness notification (`jonggrang hook notification
/// --agent <kind>`). `None`: not a question (e.g. Claude's `auth_success`),
/// or a harness without notifications.
pub fn from_notification(kind: &str, raw: &Value) -> Option<Signal> {
    match kind {
        "claude" => claude_notification(raw),
        _ => generic_notification(raw),
    }
}

/// Claude Code `Notification` payload:
/// `{message, notification_type?, title?, session_id, cwd, …}`. Older
/// versions send no `notification_type`: the message text decides.
fn claude_notification(raw: &Value) -> Option<Signal> {
    let text = str_field(raw, &["message", "title"]).unwrap_or_default();
    let ty = str_field(raw, &["notification_type"]).unwrap_or_default();
    let lower = text.to_ascii_lowercase();
    let kind = match ty.as_str() {
        "permission_prompt" => PromptKind::Permission,
        "idle_prompt" => PromptKind::Idle,
        "elicitation_dialog" => PromptKind::Elicitation,
        "" if lower.contains("permission") => PromptKind::Permission,
        "" if lower.contains("waiting for your input") => PromptKind::Idle,
        _ => return None,
    };
    let answer_keys = if kind == PromptKind::Permission {
        CLAUDE_PERMISSION_KEYS
            .iter()
            .map(|k| k.to_string())
            .collect()
    } else {
        Vec::new()
    };
    Some(Signal::Prompt {
        kind,
        text,
        answer_keys,
    })
}

/// Other harnesses that send a notification payload: a message is a
/// free-form question (no keys known).
fn generic_notification(raw: &Value) -> Option<Signal> {
    let text = str_field(raw, &["message", "title", "text"])?;
    Some(Signal::Prompt {
        kind: PromptKind::Elicitation,
        text,
        answer_keys: Vec::new(),
    })
}

/// The answer keys a question on screen offers, read from the bottom of
/// the pane text: a numbered menu (`❯ 1. Yes`, `2. No`) gives its numbers,
/// a `(y/n)` / `[y/N]` style hint its letters. Empty when neither shows.
pub fn screen_answer_keys(screen: &str) -> Vec<String> {
    let lines: Vec<&str> = screen.lines().rev().take(30).collect();
    // A numbered menu: the contiguous block of `N. text` lines nearest the
    // bottom, read top-down.
    let mut menu: Vec<String> = Vec::new();
    for l in &lines {
        match menu_number(l) {
            Some(n) => menu.push(n),
            None if !menu.is_empty() && !l.trim().is_empty() => break,
            None => {}
        }
    }
    if !menu.is_empty() {
        menu.reverse();
        menu.dedup();
        return menu;
    }
    for l in &lines {
        if let Some(keys) = letter_hint(l) {
            return keys;
        }
    }
    Vec::new()
}

/// `❯ 1. Yes`, `  2. No` → `1`, `2`.
fn menu_number(line: &str) -> Option<String> {
    let t = line
        .trim_start()
        .trim_start_matches(['❯', '>', '›', '│', '|', ' '])
        .trim_start();
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let rest = &t[digits.len()..];
    (rest.starts_with(". ") || rest.starts_with(") ")).then_some(digits)
}

/// `(y/n)`, `[Y/n]`, `(y/n/a)` → lowercase letters.
fn letter_hint(line: &str) -> Option<Vec<String>> {
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut rest = line;
        while let Some(i) = rest.find(open) {
            let after = &rest[i + open.len_utf8()..];
            let Some(j) = after.find(close) else { break };
            let inner = &after[..j];
            let parts: Vec<&str> = inner.split('/').collect();
            if parts.len() >= 2
                && parts
                    .iter()
                    .all(|p| p.len() == 1 && p.chars().all(|c| c.is_ascii_alphabetic()))
            {
                return Some(parts.iter().map(|p| p.to_ascii_lowercase()).collect());
            }
            rest = &after[j..];
        }
    }
    None
}

fn str_field(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        v.get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn state_events_map_for_every_harness() {
        // The universal events mean the same for every harness.
        let v = json!({});
        assert_eq!(from_event(HookEvent::PreTool, &v), Signal::Working);
        assert_eq!(from_event(HookEvent::PostTool, &v), Signal::Working);
        assert_eq!(from_event(HookEvent::PromptSubmit, &v), Signal::Working);
        assert_eq!(from_event(HookEvent::SessionStart, &v), Signal::Started);
        assert_eq!(
            from_event(HookEvent::Stop, &v),
            Signal::Stopped { message: None }
        );
    }

    #[test]
    fn state_stop_carries_last_message_claude_and_codex() {
        // Claude Code and Codex both send `last_assistant_message` on Stop.
        let v = json!({"hook_event_name": "Stop", "last_assistant_message": " Shall I push? "});
        assert_eq!(
            from_event(HookEvent::Stop, &v),
            Signal::Stopped {
                message: Some("Shall I push?".into())
            }
        );
    }

    #[test]
    fn state_claude_permission_notification_has_keys() {
        let v = json!({
            "hook_event_name": "Notification",
            "message": "Claude needs your permission to use Bash",
            "notification_type": "permission_prompt"
        });
        assert_eq!(
            from_notification("claude", &v),
            Some(Signal::Prompt {
                kind: PromptKind::Permission,
                text: "Claude needs your permission to use Bash".into(),
                answer_keys: vec!["1".into(), "2".into(), "3".into()],
            })
        );
        // Older Claude Code: no notification_type, the text decides.
        let old = json!({"message": "Claude needs your permission to use Write"});
        assert!(matches!(
            from_notification("claude", &old),
            Some(Signal::Prompt {
                kind: PromptKind::Permission,
                ..
            })
        ));
    }

    #[test]
    fn state_claude_idle_and_elicitation_have_no_keys() {
        let idle = json!({"message": "Claude is waiting for your input", "notification_type": "idle_prompt"});
        assert_eq!(
            from_notification("claude", &idle),
            Some(Signal::Prompt {
                kind: PromptKind::Idle,
                text: "Claude is waiting for your input".into(),
                answer_keys: vec![],
            })
        );
        let el = json!({"message": "Pick a region", "notification_type": "elicitation_dialog"});
        assert!(matches!(
            from_notification("claude", &el),
            Some(Signal::Prompt { kind: PromptKind::Elicitation, ref answer_keys, .. }) if answer_keys.is_empty()
        ));
        let auth = json!({"message": "Signed in", "notification_type": "auth_success"});
        assert_eq!(from_notification("claude", &auth), None);
    }

    #[test]
    fn state_other_harness_notification_is_free_form() {
        assert_eq!(from_notification("codex", &json!({})), None);
        assert!(matches!(
            from_notification("codex", &json!({"message": "Approve?"})),
            Some(Signal::Prompt {
                kind: PromptKind::Elicitation,
                ..
            })
        ));
    }

    #[test]
    fn state_screen_keys_claude_menu() {
        let screen = "Bash command\n  rm -rf build\nDo you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again for rm commands\n  3. No, and tell Claude what to do differently (esc)\n\n";
        assert_eq!(screen_answer_keys(screen), ["1", "2", "3"]);
    }

    #[test]
    fn state_screen_keys_codex_letters() {
        let screen = "Allow command?\n  git push\nApprove (y/n/a)\n";
        assert_eq!(screen_answer_keys(screen), ["y", "n", "a"]);
        assert_eq!(screen_answer_keys("Continue? [Y/n]"), ["y", "n"]);
        assert!(screen_answer_keys("just some output (a/bc) 2024").is_empty());
    }
}
