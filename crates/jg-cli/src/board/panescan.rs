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
//! - A stalled agent: `working` with no hook activity for
//!   [`HOOK_FRESH_SECS`] (a permission prompt whose notification never
//!   came, or was overwritten by a parallel tool call's hook). Its pane is
//!   read at most once per [`STALL_SCAN_SECS`]; a prompt on screen
//!   ([`screen_prompt`]) makes it `needs_input` with `options_source`
//!   `pane`.
//! - A permission prompt whose tool calls the hooks track (`pending`) and
//!   that is no longer on screen was answered: back to `working`.
//! - A tool call in flight keeps an agent `working` however quiet its pane
//!   is (docs/agents.md "Tool calls in flight"). The safety cap: `working`
//!   with no hook activity for [`IN_FLIGHT_MAX_SECS`], a pane that does
//!   not look busy and no prompt on screen is `idle` with the text
//!   `no hook activity` (a crashed or hung harness).
use crate::project::Project;
use jg_core::agentstate::{AgentState, AgentStateRow, StateDetail, IN_FLIGHT_MAX_SECS};
use jg_hook::harness::state::{
    screen_dialog, screen_menu_at_bottom, screen_options, screen_prompt, PromptOption, OPTIONS_PANE,
};
use jg_proto::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Lines read from the bottom of a pane.
pub const READ_LINES: usize = 40;

/// A hook state this recent is not replaced by a dialog on the pane
/// (seconds): the hooks know better than a screen scrape.
pub const HOOK_FRESH_SECS: i64 = 20;

/// Least time between two stalled-agent reads of one pane (seconds).
pub const STALL_SCAN_SECS: i64 = 10;

/// When each stalled agent's pane was last read (agent id → unix seconds).
static STALL_SCANS: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);

/// What a pane read changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// The question's options as the pane shows them.
    Options(Vec<PromptOption>),
    /// A startup dialog is on screen.
    Dialog(StateDetail),
    /// The startup dialog reported earlier is gone.
    Clear,
    /// A stalled `working` agent shows a permission prompt or question.
    Prompt(StateDetail),
    /// The tracked permission prompt is no longer on screen.
    Resume,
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

/// Whether a `working` agent looks stalled: no hook activity for
/// `quiet` seconds ([`HOOK_FRESH_SECS`]) and its pane not read in the last
/// [`STALL_SCAN_SECS`] (`last_scan`).
pub fn stalled(
    state: Option<&AgentStateRow>,
    hook_at: Option<i64>,
    last_scan: Option<i64>,
    now: i64,
    quiet: i64,
) -> bool {
    state.is_some_and(|s| s.state == AgentState::Working)
        && hook_at.is_some_and(|h| now - h >= quiet)
        && last_scan.is_none_or(|l| now - l >= STALL_SCAN_SECS)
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
    if state.is_some_and(|s| s.state == AgentState::Working) {
        let p = screen_prompt(screen)?;
        return Some(Action::Prompt(StateDetail::question(
            p.kind,
            &p.text,
            p.options,
            Some(OPTIONS_PANE),
        )));
    }
    let s = state.filter(|s| s.state == AgentState::NeedsInput)?;
    if s.detail.dialog.is_some() {
        return Some(Action::Clear);
    }
    // A tracked permission prompt gone from the screen: answered.
    if s.detail.pending.is_some()
        && s.detail.kind.as_deref() == Some("permission")
        && screen_prompt(screen).is_none()
        && !screen_menu_at_bottom(screen)
    {
        return Some(Action::Resume);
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
    let mut guard = STALL_SCANS.lock().unwrap_or_else(|e| e.into_inner());
    let scans = guard.get_or_insert_with(HashMap::new);
    let mut log = tick_with(
        p,
        read,
        agents,
        live,
        scans,
        crate::style::now(),
        HOOK_FRESH_SECS,
    );
    // An interrupted turn fires no Stop hook: its transcript marker ends it.
    log.extend(super::interrupt::tick(p, agents));
    log
}

/// [`tick`] with the stalled-agent scan times (`scans`), the time and the
/// hook quiet time ([`HOOK_FRESH_SECS`]) given.
pub fn tick_with(
    p: &Project,
    read: &dyn Fn(&str) -> Option<String>,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    scans: &mut HashMap<String, i64>,
    now: i64,
    quiet: i64,
) -> Vec<String> {
    let mut log = Vec::new();
    scans.retain(|id, _| agents.iter().any(|a| &a.id == id));
    for a in agents {
        let state = p.ledger.agent_state(&a.id).ok().flatten();
        let scan = should_scan(a, state.as_ref(), live.get(&a.id).map(String::as_str));
        let stall = !scan
            && a.status != "gone"
            && stalled(
                state.as_ref(),
                p.ledger.agent_hook_at(&a.id).ok().flatten(),
                scans.get(&a.id).copied(),
                now,
                quiet,
            );
        if !scan && !stall {
            continue;
        }
        if stall {
            scans.insert(a.id.clone(), now);
        }
        let Some(pane) = a.pane_id.as_deref() else {
            continue;
        };
        let Some(screen) = read(pane) else {
            continue;
        };
        let r = match decide(state.as_ref(), &screen) {
            None => {
                // The safety cap: working, quiet past the in-flight limit,
                // a pane that does not look busy and no prompt on it.
                let quiet_working = scan
                    && state
                        .as_ref()
                        .is_some_and(|s| s.state == AgentState::Working)
                    && live.get(&a.id).map(String::as_str) != Some("working");
                if !quiet_working {
                    continue;
                }
                let r = p.ledger.set_quiet_idle(&a.id, now - IN_FLIGHT_MAX_SECS);
                if matches!(r, Ok(Some(_))) {
                    log.push(format!(
                        "{}: no hook activity for {} min and an idle pane: idle",
                        a.name,
                        IN_FLIGHT_MAX_SECS / 60
                    ));
                }
                r
            }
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
            Some(Action::Prompt(d)) => {
                let r = p.ledger.set_screen_prompt(&a.id, Some(d), quiet);
                if matches!(r, Ok(Some(_))) {
                    log.push(format!(
                        "{}: waits on a prompt its hooks did not report (pane scan)",
                        a.name
                    ));
                }
                r
            }
            Some(Action::Resume) => p.ledger.set_screen_prompt(&a.id, None, quiet),
        };
        if let Err(e) = r {
            log.push(format!("pane scan of {}: {e}", a.name));
        }
    }
    log
}

#[cfg(test)]
mod tests;
