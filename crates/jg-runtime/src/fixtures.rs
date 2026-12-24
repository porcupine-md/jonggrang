//! Real candi responses, captured from a scratch session (`result` objects,
//! or `error` bodies for the refusals). Tests here and the fake candi in
//! jg-cli build their replies from these, so parsing is checked against what
//! candi actually sends. Recapture when candi's protocol changes.

/// `pane.move` to `{"type":"new_tab"}`: the new tab is
/// `move_result.created_tab`.
pub const PANE_MOVE_NEW_TAB: &str = include_str!("fixtures/pane_move_new_tab.json");
/// `pane.move` into an existing tab (`{"type":"tab"}`); the emptied source
/// tab closed (`move_result.closed_tab_id`).
pub const PANE_MOVE_TAB: &str = include_str!("fixtures/pane_move_tab.json");
/// `pane.split`.
pub const PANE_SPLIT: &str = include_str!("fixtures/pane_split.json");
/// `tab.create`.
pub const TAB_CREATE: &str = include_str!("fixtures/tab_create.json");
/// `agent.rename` success (an `agent_info`, as `agent.get`).
pub const AGENT_RENAME_OK: &str = include_str!("fixtures/agent_rename_ok.json");
/// `agent.rename` error right after `agent.start`.
pub const AGENT_RENAME_LAUNCH_PENDING: &str =
    include_str!("fixtures/agent_rename_launch_pending.json");
/// `agent.rename` error for a pane without an agent.
pub const AGENT_RENAME_NOT_FOUND: &str = include_str!("fixtures/agent_rename_not_found.json");

/// Parse one fixture.
pub fn value(fixture: &str) -> serde_json::Value {
    serde_json::from_str(fixture).unwrap_or(serde_json::Value::Null)
}
