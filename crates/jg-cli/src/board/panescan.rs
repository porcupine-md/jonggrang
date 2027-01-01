//! The board's pane-scan round (docs/agents.md "Agent state"): read the
//! pane of each agent the hooks cannot describe fully, and fold what is on
//! screen into its state.
//!
//! - A permission prompt or question (`needs_input` from a hook) gets the
//!   options its pane shows, `{key, label}` per numbered row
//!   (`options_source: "pane"`), replacing the harness's usual keys
//!   (`"fallback"`): Claude Code's Bash prompt has four rows, not three.
//! - A blocking startup dialog comes before any hook: Claude Code's
//!   trust-folder question, its bypass-permissions warning, a new
//!   `.mcp.json` server. Found on the pane it is `needs_input` with `kind`
//!   `trust_folder` (or `question`) and `dialog`; gone again, the agent is
//!   back to `idle`.
use crate::project::Project;
use jg_core::agentstate::{AgentState, AgentStateRow, StateDetail};
use jg_hook::harness::state::{screen_dialog, screen_options, PromptOption, OPTIONS_PANE};
use jg_proto::*;
use std::collections::HashMap;

/// Lines read from the bottom of a pane.
pub const READ_LINES: usize = 40;

/// A hook state this recent is not replaced by a dialog on the pane
/// (seconds): the hooks know better than a screen scrape.
pub const HOOK_FRESH_SECS: i64 = 20;

/// What a pane read changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The question's options as the pane shows them.
    Options(Vec<PromptOption>),
    /// A startup dialog is on screen.
    Dialog(StateDetail),
    /// The startup dialog reported earlier is gone.
    Clear,
}

/// Whether the round reads `a`'s pane: no hook has reported it yet, it
/// waits on a question, or its terminal does not look busy (a restarted
/// agent shows the trust dialog under a stale state).
pub fn should_scan(a: &AgentInfo, state: Option<&AgentStateRow>, live: Option<&str>) -> bool {
    if a.status == "gone" || a.pane_id.as_deref().is_none_or(str::is_empty) {
        return false;
    }
    match state {
        None => true,
        Some(s) if s.state == AgentState::NeedsInput => true,
        Some(_) => live != Some("working"),
    }
}

/// What `screen` means for an agent in `state`.
pub fn decide(state: Option<&AgentStateRow>, screen: &str) -> Option<Action> {
    if let Some(d) = screen_dialog(screen) {
        let mut detail = StateDetail::question(d.kind, &d.text, d.options, Some(OPTIONS_PANE));
        detail.dialog = Some(d.dialog.to_string());
        if state.is_some_and(|s| s.state == AgentState::NeedsInput && s.detail == detail) {
            return None;
        }
        return Some(Action::Dialog(detail));
    }
    let s = state.filter(|s| s.state == AgentState::NeedsInput)?;
    if s.detail.dialog.is_some() {
        return Some(Action::Clear);
    }
    let options = screen_options(screen);
    (!options.is_empty() && options != s.detail.options).then_some(Action::Options(options))
}

/// One round over `agents` (`live`: candi's status per agent id). Returns
/// lines for the board's log.
pub fn tick(
    p: &Project,
    read: &dyn Fn(&str) -> Option<String>,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
) -> Vec<String> {
    let mut log = Vec::new();
    for a in agents {
        let state = p.ledger.agent_state(&a.id).ok().flatten();
        if !should_scan(a, state.as_ref(), live.get(&a.id).map(String::as_str)) {
            continue;
        }
        let Some(pane) = a.pane_id.as_deref() else {
            continue;
        };
        let Some(screen) = read(pane) else {
            continue;
        };
        let r = match decide(state.as_ref(), &screen) {
            None => continue,
            Some(Action::Options(o)) => p.ledger.set_pane_options(&a.id, o),
            Some(Action::Dialog(d)) => {
                let what = d.dialog.clone().unwrap_or_default();
                let r = p.ledger.set_screen_dialog(&a.id, Some(d), HOOK_FRESH_SECS);
                if matches!(r, Ok(Some(_))) {
                    log.push(format!("{}: waits on its {what} dialog", a.name));
                }
                r
            }
            Some(Action::Clear) => p.ledger.set_screen_dialog(&a.id, None, HOOK_FRESH_SECS),
        };
        if let Err(e) = r {
            log.push(format!("pane scan of {}: {e}", a.name));
        }
    }
    log
}

#[cfg(test)]
mod tests;
