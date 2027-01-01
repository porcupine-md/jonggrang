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
//!   The payload names neither the options nor the tool call: a
//!   permission prompt gets Claude's usual keys ([`claude_fallback_options`])
//!   and the tool its text names; the ledger adds the pending tool call
//!   ([`pending_tool`], recorded on PreToolUse) and the board replaces the
//!   options with the rows on the pane ([`screen_options`]).
//! - Codex: no approval or notification hook exists (its `notify` program
//!   only reports `agent-turn-complete`), so a Codex approval shows only on
//!   the pane: [`screen_options`] finds its `y`/`n` style keys there.
//! - Startup dialogs (Claude's trust-folder question …) come before any
//!   hook: [`screen_dialog`] finds them on the pane.
use jg_proto::HookEvent;
use serde::{Deserialize, Serialize};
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

/// One answer a prompt offers: the key to press and the row's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptOption {
    pub key: String,
    pub label: String,
}

impl PromptOption {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> PromptOption {
        PromptOption {
            key: key.into(),
            label: label.into(),
        }
    }
}

/// Where a prompt's options come from: read from the agent's pane, or the
/// harness's usual keys because the pane could not be read (yet).
pub const OPTIONS_PANE: &str = "pane";
pub const OPTIONS_FALLBACK: &str = "fallback";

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
        /// The tool the prompt is about, when the payload names it (the
        /// ledger fills it from the pending PreToolUse otherwise).
        tool: Option<String>,
        /// The answers, with [`OPTIONS_FALLBACK`] keys for a permission
        /// prompt (the board refines them from the pane). Empty for
        /// free-form questions.
        options: Vec<PromptOption>,
    },
}

impl Signal {
    /// The keys of a prompt's options (the deprecated `answer_keys`).
    pub fn answer_keys(&self) -> Vec<String> {
        match self {
            Signal::Prompt { options, .. } => keys_of(options),
            _ => Vec::new(),
        }
    }
}

/// The keys of `options`, in order.
pub fn keys_of(options: &[PromptOption]) -> Vec<String> {
    options.iter().map(|o| o.key.clone()).collect()
}

/// Answer keys Claude Code's permission prompt shows (1 Yes, 2 Yes and
/// don't ask again, 3 No and tell Claude what to do). Claude Code numbers
/// its menu; the payload does not carry the options. Only a fallback: the
/// current prompt may have more rows (Bash: 4), read from the pane.
pub const CLAUDE_PERMISSION_KEYS: &[&str] = &["1", "2", "3"];

/// [`CLAUDE_PERMISSION_KEYS`] with their usual labels.
pub fn claude_fallback_options() -> Vec<PromptOption> {
    vec![
        PromptOption::new("1", "Yes"),
        PromptOption::new("2", "Yes, and don't ask again"),
        PromptOption::new("3", "No, and tell Claude what to do differently"),
    ]
}

/// Longest `target` kept (chars).
pub const TARGET_MAX_CHARS: usize = 200;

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

/// The tool a PreToolUse payload is about and its target: the command's
/// first line (Bash), else the file path, URL or pattern. Redacted and
/// capped at [`TARGET_MAX_CHARS`]. `None` without a tool name.
pub fn pending_tool(raw: &Value) -> Option<(String, Option<String>)> {
    let tool = str_field(raw, &["tool_name", "toolName", "tool"])?;
    let input = raw
        .get("tool_input")
        .or_else(|| raw.get("toolInput"))
        .or_else(|| raw.get("input"))
        .unwrap_or(&Value::Null);
    let target = str_field(
        input,
        &[
            "command",
            "cmd",
            "file_path",
            "filePath",
            "notebook_path",
            "path",
            "url",
            "pattern",
            "query",
        ],
    )
    .and_then(|t| {
        t.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(cap_target)
    });
    Some((tool, target))
}

/// Redacted, capped target text.
pub fn cap_target(text: &str) -> String {
    let r = crate::security::redact(text.trim());
    let mut s: String = r.chars().take(TARGET_MAX_CHARS).collect();
    if r.chars().count() > TARGET_MAX_CHARS {
        s.push('…');
    }
    s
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
    let (options, tool) = if kind == PromptKind::Permission {
        (claude_fallback_options(), tool_in_text(&text))
    } else {
        (Vec::new(), None)
    };
    Some(Signal::Prompt {
        kind,
        text,
        tool,
        options,
    })
}

/// "Claude needs your permission to use Bash" → `Bash`.
fn tool_in_text(text: &str) -> Option<String> {
    let (_, after) = text.rsplit_once(" to use ")?;
    let t: String = after
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
        .collect();
    let t = t.trim_end_matches('.').to_string();
    (!t.is_empty()).then_some(t)
}

/// Other harnesses that send a notification payload: a message is a
/// free-form question (no keys known).
fn generic_notification(raw: &Value) -> Option<Signal> {
    let text = str_field(raw, &["message", "title", "text"])?;
    Some(Signal::Prompt {
        kind: PromptKind::Elicitation,
        text,
        tool: None,
        options: Vec::new(),
    })
}

/// The answer keys a question on screen offers (see [`screen_options`]).
pub fn screen_answer_keys(screen: &str) -> Vec<String> {
    keys_of(&screen_options(screen))
}

/// How many lines from the bottom of the pane a prompt is looked for in.
const SCREEN_WINDOW: usize = 40;

/// The answers a question on screen offers, read from the bottom of the
/// pane text: the numbered menu nearest the bottom (`❯ 1. Yes`, `2. No`)
/// gives its numbers and row texts, a row wrapped over several lines read
/// as one; else a `(y/n)` / `[y/N]` style hint its letters. Empty when
/// neither shows.
pub fn screen_options(screen: &str) -> Vec<PromptOption> {
    let all: Vec<&str> = screen.lines().collect();
    let lines = &all[all.len().saturating_sub(SCREEN_WINDOW)..];
    let mut last: Vec<PromptOption> = Vec::new();
    let mut block: Vec<PromptOption> = Vec::new();
    // Column where the open row's text starts, while it may still wrap.
    let mut open: Option<usize> = None;
    for raw in lines {
        let line = strip_border(raw);
        if let Some((n, col, label)) = menu_row(line) {
            let follows = block
                .last()
                .and_then(|o| o.key.parse::<u32>().ok())
                .is_some_and(|k| k + 1 == n);
            if (n == 1 || !follows) && !block.is_empty() {
                last = std::mem::take(&mut block);
            }
            block.push(PromptOption::new(n.to_string(), label));
            open = Some(col);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            open = None;
            continue;
        }
        let indent = line.chars().take_while(|c| *c == ' ').count();
        match (open, block.last_mut()) {
            // A wrapped row: indented to (about) where its text starts.
            (Some(col), Some(o)) if indent > 0 && indent + 1 >= col => {
                o.label.push(' ');
                o.label.push_str(trimmed);
            }
            _ => {
                open = None;
                if !block.is_empty() {
                    last = std::mem::take(&mut block);
                }
            }
        }
    }
    if !block.is_empty() {
        last = block;
    }
    if !last.is_empty() {
        let mut seen = std::collections::HashSet::new();
        last.retain(|o| seen.insert(o.key.clone()));
        return last;
    }
    for l in lines.iter().rev() {
        if let Some(keys) = letter_hint(l) {
            return keys
                .into_iter()
                .map(|k| {
                    let label = match k.as_str() {
                        "y" => "Yes".to_string(),
                        "n" => "No".to_string(),
                        "a" => "Always".to_string(),
                        _ => k.clone(),
                    };
                    PromptOption::new(k, label)
                })
                .collect();
        }
    }
    Vec::new()
}

/// A line without a dialog box's side borders.
fn strip_border(line: &str) -> &str {
    let l = line.trim_end();
    let l = l
        .strip_prefix('│')
        .or_else(|| l.strip_prefix('|'))
        .unwrap_or(l);
    let l = l.trim_end();
    l.strip_suffix('│')
        .or_else(|| l.strip_suffix('|'))
        .unwrap_or(l)
}

/// `❯ 1. Yes`, `  2. No` → (number, column where the text starts, text).
fn menu_row(line: &str) -> Option<(u32, usize, String)> {
    let lead: usize = line
        .chars()
        .take_while(|c| matches!(c, ' ' | '❯' | '>' | '›' | '▶' | '→'))
        .count();
    let t: String = line.chars().skip(lead).collect();
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let rest = &t[digits.len()..];
    if !(rest.starts_with(". ") || rest.starts_with(") ")) {
        return None;
    }
    let text = rest[2..].trim_start();
    let pad = rest[2..].len() - text.len();
    let label = text.trim().to_string();
    if label.is_empty() {
        return None;
    }
    let col = lead + digits.len() + 2 + pad;
    Some((digits.parse().ok()?, col, label))
}

/// A blocking dialog the harness shows before (or instead of) its first
/// hook, found on the pane: Claude Code's trust-folder question, its
/// bypass-permissions warning, a new `.mcp.json` server to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenDialog {
    /// `trust_folder` or `question`.
    pub kind: &'static str,
    /// Which dialog: `trust`, `bypass` or `mcp`.
    pub dialog: &'static str,
    /// The dialog's question line.
    pub text: String,
    pub options: Vec<PromptOption>,
}

/// The startup dialog at the bottom of `screen`, if one shows: its
/// numbered menu must be the last thing on the pane (below it only a
/// border and a key hint such as "Enter to confirm · Esc to exit"), with
/// the dialog's question just above it. Text that merely quotes a dialog
/// (an agent's output, a file) above the harness's input box is not one.
pub fn screen_dialog(screen: &str) -> Option<ScreenDialog> {
    let all: Vec<&str> = screen.lines().collect();
    let lines = &all[all.len().saturating_sub(SCREEN_WINDOW)..];
    let menu_end = lines
        .iter()
        .rposition(|l| menu_row(strip_border(l)).is_some())?;
    let trailing: Vec<&str> = lines[menu_end + 1..]
        .iter()
        .map(|l| strip_border(l).trim())
        .filter(|l| !l.is_empty() && !is_rule(l))
        .collect();
    let hint = |l: &&str| {
        let l = l.to_lowercase();
        ["enter", "esc", "confirm", "cancel", "select"]
            .iter()
            .any(|w| l.contains(w))
    };
    if trailing.len() > 2 || !trailing.iter().all(hint) {
        return None;
    }
    let above = &lines[menu_end.saturating_sub(24)..=menu_end];
    let low = above.join("\n").to_lowercase();
    type Dialog = (&'static str, &'static str, &'static [&'static str]);
    let (dialog, kind, keys): Dialog = if low.contains("trust this folder")
        || low.contains("do you trust the files")
        || low.contains("one you trust")
    {
        (
            "trust",
            "trust_folder",
            &["trust the files", "one you trust", "trust this folder"],
        )
    } else if low.contains("bypass permissions mode") && low.contains("yes, i accept") {
        ("bypass", "question", &["bypass permissions mode"])
    } else if low.contains("new mcp server") && low.contains(".mcp.json") {
        ("mcp", "question", &["new mcp server"])
    } else {
        return None;
    };
    let text = keys
        .iter()
        .find_map(|k| {
            above
                .iter()
                .map(|l| strip_border(l).trim())
                .find(|l| l.to_lowercase().contains(k) && menu_row(l).is_none())
        })
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '?' && c != '.')
        .to_string();
    let options = screen_options(screen);
    if options.is_empty() {
        return None;
    }
    Some(ScreenDialog {
        kind,
        dialog,
        text,
        options,
    })
}

/// A box or rule line (`╭────╮`, `──────`).
fn is_rule(l: &str) -> bool {
    l.chars().all(|c| "─━═╭╮╰╯┌┐└┘-+ ".contains(c))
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
                tool: Some("Bash".into()),
                options: claude_fallback_options(),
            })
        );
        assert_eq!(
            from_notification("claude", &v).unwrap().answer_keys(),
            ["1", "2", "3"]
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
                tool: None,
                options: vec![],
            })
        );
        let el = json!({"message": "Pick a region", "notification_type": "elicitation_dialog"});
        assert!(matches!(
            from_notification("claude", &el),
            Some(Signal::Prompt { kind: PromptKind::Elicitation, ref options, .. }) if options.is_empty()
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

    /// Claude Code 2.x Bash permission prompt, as candi's pane read shows
    /// it (synthetic, same layout): four rows, the ❯ cursor on row 1, a
    /// footer hint below.
    const BASH_PROMPT: &str = "\
 ⏺ I'll clean the build folder.

────────────────────────────────────────────────────────────────────────────
 Bash command

   rm -rf build && cargo build -p jg-cli
   Clean and rebuild

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for rm and cargo build commands in
      /home/me/code/app
   3. Yes, and switch to auto mode
   4. No, and tell Claude what to do differently (esc)

 Esc to cancel · Tab to add additional instructions
";

    /// Claude Code's trust-folder dialog at startup (synthetic, same layout).
    const TRUST_PROMPT: &str = "\
me@host ~/code/app ❯ claude --mcp-config .mcp.json
╭──────────────────────────────────────────────────────────────────────────╮
│                                                                          │
│ Do you trust the files in this folder?                                   │
│                                                                          │
│ /home/me/code/app                                                        │
│                                                                          │
│ Claude Code may read, write, or execute files contained in this          │
│ directory. This can pose security risks, so only use files from trusted │
│ sources.                                                                 │
│                                                                          │
│ ❯ 1. Yes, proceed                                                        │
│   2. No, exit                                                            │
│                                                                          │
╰──────────────────────────────────────────────────────────────────────────╯
   Enter to confirm · Esc to exit
";

    #[test]
    fn state_screen_options_bash_four_rows() {
        let o = screen_options(BASH_PROMPT);
        assert_eq!(
            o,
            vec![
                PromptOption::new("1", "Yes"),
                PromptOption::new(
                    "2",
                    "Yes, and don't ask again for rm and cargo build commands in /home/me/code/app"
                ),
                PromptOption::new("3", "Yes, and switch to auto mode"),
                PromptOption::new("4", "No, and tell Claude what to do differently (esc)"),
            ]
        );
        assert_eq!(screen_answer_keys(BASH_PROMPT), ["1", "2", "3", "4"]);
        // No startup dialog here.
        assert_eq!(screen_dialog(BASH_PROMPT), None);
    }

    #[test]
    fn state_screen_options_takes_the_menu_nearest_the_bottom() {
        // An earlier numbered list in the agent's output is not the prompt.
        let screen = format!("Plan:\n1. read the code\n2. fix it\n\n{BASH_PROMPT}");
        assert_eq!(screen_answer_keys(&screen), ["1", "2", "3", "4"]);
        // The cursor on another row changes nothing.
        let moved = BASH_PROMPT
            .replace(" ❯ 1. Yes", "   1. Yes")
            .replace("   3. Yes, and", " ❯ 3. Yes, and");
        assert_eq!(
            screen_options(&moved)[2].label,
            "Yes, and switch to auto mode"
        );
    }

    #[test]
    fn state_screen_dialog_trust_folder() {
        let d = screen_dialog(TRUST_PROMPT).expect("trust dialog");
        assert_eq!(d.kind, "trust_folder");
        assert_eq!(d.dialog, "trust");
        assert_eq!(d.text, "Do you trust the files in this folder?");
        assert_eq!(
            d.options,
            vec![
                PromptOption::new("1", "Yes, proceed"),
                PromptOption::new("2", "No, exit"),
            ]
        );
        // The newer wording.
        let newer = "Quick safety check: Is this a project you created or one you trust?\n\n ❯ 1. Yes, I trust this folder\n   2. No, exit\n";
        let d = screen_dialog(newer).expect("trust dialog");
        assert_eq!(d.kind, "trust_folder");
        assert!(d.text.contains("one you trust"), "{}", d.text);
        assert_eq!(keys_of(&d.options), ["1", "2"]);
        let bypass = "WARNING: Claude Code running in Bypass Permissions mode\n ❯ 1. No, exit\n   2. Yes, I accept\n";
        let d = screen_dialog(bypass).expect("bypass dialog");
        assert_eq!((d.kind, d.dialog), ("question", "bypass"));
        assert_eq!(screen_dialog("$ ls\nsrc target\n"), None);
        // An idle agent whose output quotes the dialog: its input box is at
        // the bottom, not the menu.
        let quoted = format!(
            "{TRUST_PROMPT}\n⏺ Added the fixture above.\n╭────────╮\n│ >      │\n╰────────╯\n  ? for shortcuts\n"
        );
        assert_eq!(screen_dialog(&quoted), None);
    }

    #[test]
    fn state_pending_tool_target() {
        let bash = json!({"tool_name": "Bash", "tool_input": {"command": "\n  cargo test -p x\necho done"}});
        assert_eq!(
            pending_tool(&bash),
            Some(("Bash".into(), Some("cargo test -p x".into())))
        );
        let edit =
            json!({"tool_name": "Edit", "tool_input": {"file_path": "/a/b.rs", "old_string": "x"}});
        assert_eq!(
            pending_tool(&edit),
            Some(("Edit".into(), Some("/a/b.rs".into())))
        );
        let secret = ["postgres:", "//u:", "hunter2pw", "@db/x"].concat();
        let leak =
            json!({"tool_name": "Bash", "tool_input": {"command": format!("psql {secret}")}});
        let (_, t) = pending_tool(&leak).unwrap();
        assert!(!t.unwrap().contains("hunter2pw"));
        let long = json!({"tool_name": "Bash", "tool_input": {"command": "x".repeat(500)}});
        let (_, t) = pending_tool(&long).unwrap();
        assert_eq!(t.unwrap().chars().count(), TARGET_MAX_CHARS + 1);
        assert_eq!(pending_tool(&json!({})), None);
        let mcp = json!({"tool_name": "mcp__x__y", "tool_input": {"a": 1}});
        assert_eq!(pending_tool(&mcp), Some(("mcp__x__y".into(), None)));
    }
}
