//! The Activity view: every pane of the session that reports an OSC 7501
//! program status worth a look (blocked, working, or done/error and not yet
//! seen), across tabs and spaces. Enter focuses the pane (`pane.focus`).
//!
//! The rows come from `pane.program_status` (no pane id: every pane with
//! records). The view re-reads it every [`REFRESH`] while it is open.

use std::time::{Duration, Instant};

use crate::api::schema::{Method, PaneProgramStatus, PaneProgramStatusParams, PaneTarget};

use super::*;

/// How often the open view re-reads the records.
const REFRESH: Duration = Duration::from_secs(2);

pub(super) const HINT: &str = " ↵ focus pane · r refresh · esc close";

/// One pane that needs a look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivityRow {
    pub(crate) pane_id: String,
    /// blocked, error, working or done.
    pub(crate) state: String,
    /// `blocked: permission`, `working 42%`, `done`, …
    pub(crate) status: String,
    /// Agent name, pane label, title or app.
    pub(crate) name: String,
    /// `space › tab`.
    pub(crate) place: String,
    /// The record's title or message.
    pub(crate) detail: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ActivityView {
    pub(crate) rows: Vec<ActivityRow>,
    /// A request is on its way.
    pub(crate) loading: bool,
    /// The first answer arrived.
    pub(crate) loaded: bool,
    pub(crate) error: Option<String>,
    pub(crate) requested_at: Option<Instant>,
}

/// Lower is more urgent; `None`: the record needs no look.
fn urgency(state: &str, seen: bool) -> Option<u8> {
    match state {
        "blocked" => Some(0),
        "error" if !seen => Some(1),
        "working" => Some(2),
        "done" if !seen => Some(3),
        _ => None,
    }
}

fn status_text(record: &crate::api::schema::ProgramStatusRecordInfo) -> String {
    match record.state.as_str() {
        "blocked" => match record.kind.as_deref() {
            Some(kind) => format!("blocked: {kind}"),
            None => "blocked".to_owned(),
        },
        "working" => match record.progress {
            Some(progress) => format!("working {progress}%"),
            None => "working".to_owned(),
        },
        other => other.to_owned(),
    }
}

fn icon(state: &str) -> &'static str {
    match state {
        "blocked" => "!",
        "error" => "✗",
        "working" => "●",
        _ => "✓",
    }
}

/// The rows of the view: per pane its most urgent record that needs a look
/// (ties: the latest), most urgent panes first.
pub(crate) fn activity_rows(
    snapshot: &ClientShellSnapshot,
    panes: &[PaneProgramStatus],
) -> Vec<ActivityRow> {
    let mut ranked = Vec::new();
    for pane in panes {
        let Some((rank, record)) = pane
            .records
            .iter()
            .filter_map(|record| urgency(&record.state, record.seen).map(|rank| (rank, record)))
            .min_by_key(|(rank, record)| (*rank, std::cmp::Reverse(record.updated_at_ms)))
        else {
            continue;
        };
        let agent = snapshot
            .agents
            .iter()
            .find(|agent| agent.pane_id == pane.pane_id);
        let shell_pane = snapshot
            .panes
            .iter()
            .find(|candidate| candidate.pane_id == pane.pane_id);
        let name = agent
            .and_then(|agent| agent.name.clone().or_else(|| agent.display_agent.clone()))
            .or_else(|| shell_pane.and_then(|pane| pane.label.clone()))
            .or_else(|| shell_pane.and_then(|pane| pane.title.clone()))
            .or_else(|| record.app.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "pane".to_owned());
        let space = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == pane.workspace_id)
            .map(|workspace| super::agent_sidebar::space_header(&workspace.label).to_owned())
            .unwrap_or_default();
        let tab = snapshot
            .tabs
            .iter()
            .find(|tab| tab.tab_id == pane.tab_id)
            .map(|tab| tab.label.clone())
            .unwrap_or_default();
        let place = match (space.is_empty(), tab.is_empty()) {
            (false, false) => format!("{space} › {tab}"),
            (false, true) => space,
            _ => tab,
        };
        let detail = record
            .title
            .clone()
            .or_else(|| record.message.clone())
            .unwrap_or_default();
        ranked.push((
            rank,
            record.updated_at_ms,
            ActivityRow {
                pane_id: pane.pane_id.clone(),
                state: record.state.clone(),
                status: status_text(record),
                name,
                place,
                detail,
            },
        ));
    }
    ranked.sort_by_key(|(rank, updated, _)| (*rank, std::cmp::Reverse(*updated)));
    ranked.into_iter().map(|(_, _, row)| row).collect()
}

fn pad(text: &str, width: usize) -> String {
    let used = usize::from(super::render::display_width(text));
    format!("{text}{}", " ".repeat(width.saturating_sub(used)))
}

/// The menu items: a row per pane (columns aligned), or one info line.
pub(super) fn activity_menu_items(view: &ActivityView) -> Vec<ClientContextMenuItem> {
    if view.rows.is_empty() {
        let label = if let Some(error) = &view.error {
            format!("could not read program status: {error}")
        } else if !view.loaded {
            "loading…".to_owned()
        } else {
            "nothing needs you: no pane is blocked, working or finished unseen".to_owned()
        };
        return vec![ClientContextMenuItem {
            label: label.into(),
            action: ClientContextMenuAction::ActivityInfo,
        }];
    }
    let width = |f: fn(&ActivityRow) -> &str| {
        view.rows
            .iter()
            .map(|row| usize::from(super::render::display_width(f(row))))
            .max()
            .unwrap_or(0)
    };
    let status_w = width(|row| &row.status);
    let name_w = width(|row| &row.name);
    let place_w = width(|row| &row.place);
    view.rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let line = format!(
                "{} {}  {}  {}  {}",
                icon(&row.state),
                pad(&row.status, status_w),
                pad(&row.name, name_w),
                pad(&row.place, place_w),
                row.detail
            );
            ClientContextMenuItem {
                label: line.trim_end().to_owned().into(),
                action: ClientContextMenuAction::ActivityRow(index),
            }
        })
        .collect()
}

impl ClientShellState {
    pub(super) fn open_activity_view(&mut self) -> Option<&ActivityView> {
        match self.overlay.as_ref() {
            Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                target: ClientContextMenuTarget::Activity { view },
                ..
            })) => Some(view),
            _ => None,
        }
    }

    fn open_activity_view_mut(&mut self) -> Option<&mut ActivityView> {
        match self.overlay.as_mut() {
            Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                target: ClientContextMenuTarget::Activity { view },
                ..
            })) => Some(view),
            _ => None,
        }
    }

    /// `KeybindAction::Activity` / the menu entry: open the view and read
    /// the records.
    pub(super) fn open_activity_overlay(&mut self, outcome: &mut ClientShellInput) {
        let method = Method::PaneProgramStatus(PaneProgramStatusParams::default());
        if !self.supports_endpoint_method(&method) {
            self.overlay = None;
            self.push_endpoint_notice(
                ClientEndpointNoticeKind::Unsupported,
                "pane.program_status",
                "Activity unavailable",
                "This server's candi is too old to report program status. Update it and restart the server.",
            );
            outcome.repaint = true;
            return;
        }
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Activity {
                view: ActivityView::default(),
            },
            x: 0,
            y: 0,
            highlighted: 0,
        }));
        self.request_activity(outcome);
        outcome.repaint = true;
    }

    pub(super) fn request_activity(&mut self, outcome: &mut ClientShellInput) {
        let Some(view) = self.open_activity_view_mut() else {
            return;
        };
        view.loading = true;
        view.requested_at = Some(Instant::now());
        let sent = self.push_endpoint_method_with_kind(
            Method::PaneProgramStatus(PaneProgramStatusParams::default()),
            PendingEndpointKind::Activity,
            outcome,
        );
        if !sent {
            if let Some(view) = self.open_activity_view_mut() {
                view.loading = false;
            }
        }
    }

    /// Re-read the records every [`REFRESH`] while the view is open.
    pub(super) fn tick_activity(&mut self, now: Instant, outcome: &mut ClientShellInput) {
        let due = self.open_activity_view().is_some_and(|view| {
            !view.loading
                && view
                    .requested_at
                    .is_none_or(|at| now.saturating_duration_since(at) >= REFRESH)
        });
        if due {
            self.request_activity(outcome);
        }
    }

    pub(super) fn complete_activity(
        &mut self,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> bool {
        let snapshot = self.snapshot.clone();
        let Some(view) = self.open_activity_view_mut() else {
            return false;
        };
        view.loading = false;
        view.loaded = true;
        match result {
            Ok(crate::api::schema::ResponseResult::PaneProgramStatus { panes }) => {
                view.error = None;
                view.rows = snapshot
                    .as_deref()
                    .map(|snapshot| activity_rows(snapshot, &panes))
                    .unwrap_or_default();
            }
            Ok(_) => view.error = Some("unexpected answer".to_owned()),
            Err(error) => view.error = Some(error.message),
        }
        let count = view.rows.len().max(1);
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            menu.highlighted = menu.highlighted.min(count - 1);
        }
        true
    }

    /// Keys of the open Activity view beyond the menu's own: `r` refreshes,
    /// `j`/`k` move.
    pub(super) fn route_activity_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        if self.open_activity_view().is_none()
            || key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return false;
        }
        match key.code {
            KeyCode::Char('r') => self.request_activity(outcome),
            KeyCode::Char('j') => self.move_context_menu_selection(1),
            KeyCode::Char('k') => self.move_context_menu_selection(-1),
            _ => return false,
        }
        outcome.repaint = true;
        true
    }

    /// A row was activated: focus its pane (any tab or space).
    pub(super) fn activate_activity_action(
        &mut self,
        view: ActivityView,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        if let ClientContextMenuAction::ActivityRow(index) = action {
            if let Some(row) = view.rows.get(index) {
                self.push_endpoint_method(
                    Method::PaneFocus(PaneTarget {
                        pane_id: row.pane_id.clone(),
                    }),
                    outcome,
                );
            }
        }
        outcome.repaint = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::schema::ProgramStatusRecordInfo;

    fn record(id: &str, state: &str, seen: bool, at: u64) -> ProgramStatusRecordInfo {
        ProgramStatusRecordInfo {
            id: id.to_owned(),
            state: state.to_owned(),
            kind: None,
            app: Some("tool".to_owned()),
            progress: None,
            message: None,
            title: None,
            seen,
            updated_at_ms: at,
        }
    }

    fn pane(id: &str, records: Vec<ProgramStatusRecordInfo>) -> PaneProgramStatus {
        PaneProgramStatus {
            pane_id: id.to_owned(),
            workspace_id: "w1".to_owned(),
            tab_id: "t1".to_owned(),
            records,
        }
    }

    fn snapshot() -> ClientShellSnapshot {
        serde_json::from_value(serde_json::json!({
            "boot_id": "b", "revision": 1, "config_diagnostic": null,
            "server_keybindings_toml": null, "integration_updates_available": false,
            "worktree_directory": "", "focused_workspace_id": null, "focused_tab_id": null,
            "focused_pane_id": null, "tab_bar_right": [], "tab_bar_right_separator": "",
            "agent_view_label": null, "agent_order": [],
            "workspaces": [{
                "workspace_id": "w1", "active_tab_id": "t1", "new_workspace_cwd": "",
                "number": 1, "label": "jonggrang:proj", "custom_label": false, "branch": null,
                "git_ahead_behind": null, "tokens": [], "worktree": null, "focused": true,
                "agent_status": "idle"
            }],
            "tabs": [{
                "tab_id": "t1", "workspace_id": "w1", "number": 1, "label": "agents",
                "custom_label": false, "zoomed": false, "focused": true, "agent_status": "idle"
            }],
            "panes": [], "agents": [], "commands": []
        }))
        .expect("snapshot json")
    }

    #[test]
    fn rows_skip_seen_finished_and_idle_and_sort_by_urgency() {
        let mut blocked = record("", "blocked", true, 1);
        blocked.kind = Some("permission".to_owned());
        let mut working = record("", "working", true, 5);
        working.progress = Some(42);
        let panes = vec![
            pane("p-done-seen", vec![record("", "done", true, 9)]),
            pane("p-idle", vec![record("", "idle", false, 9)]),
            pane("p-working", vec![working]),
            pane("p-done", vec![record("", "done", false, 7)]),
            pane("p-blocked", vec![blocked, record("x", "working", true, 8)]),
            pane("p-error", vec![record("", "error", false, 2)]),
        ];
        let rows = activity_rows(&snapshot(), &panes);
        let ids: Vec<&str> = rows.iter().map(|row| row.pane_id.as_str()).collect();
        assert_eq!(ids, ["p-blocked", "p-error", "p-working", "p-done"]);
        assert_eq!(rows[0].status, "blocked: permission");
        assert_eq!(rows[2].status, "working 42%");
        assert_eq!(rows[0].place, "proj › agents");
        assert_eq!(rows[0].name, "tool");
    }

    #[test]
    fn empty_view_says_why() {
        let loading = activity_menu_items(&ActivityView::default());
        assert_eq!(loading[0].label, "loading…");
        let empty = activity_menu_items(&ActivityView {
            loaded: true,
            ..ActivityView::default()
        });
        assert!(empty[0].label.starts_with("nothing needs you"));
        assert_eq!(empty[0].action, ClientContextMenuAction::ActivityInfo);
    }
}
