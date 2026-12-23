//! "Sessions…": the candi sessions of the server's machine, with their
//! status, and jump / stop / remove per session.
//!
//! Every list, stop and delete goes through the active server's API
//! (`session.list`, `session.stop`, `session.delete`, polled with
//! `session.job.result`), so a client under `jonggrang attach --remote` sees
//! and manages the remote machine's sessions. A jump detaches this client and
//! hands the session name to its launcher (`client::session_switch`).

use super::*;
use crate::api::schema::{Method, SessionEntryInfo, SessionJobOutcome, SessionNameParams};

/// What a session job was started for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionIntent {
    List,
    Stop { name: String, current: bool },
    Delete { name: String },
}

/// A session job running on the server, polled until it ends.
#[derive(Debug, Clone)]
pub(crate) struct SessionJob {
    pub(super) job: String,
    pub(super) intent: SessionIntent,
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) next_poll: std::time::Instant,
    pub(super) polling: bool,
}

/// The session list the overlay shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionsView {
    pub(crate) rows: Vec<SessionEntryInfo>,
    /// A list request is on its way.
    pub(crate) loading: bool,
    pub(crate) error: Option<String>,
}

/// A confirmation the "Sessions…" overlay asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionConfirm {
    /// Stop `name`. The current session asks twice (`second` is the last ask).
    Stop {
        name: String,
        current: bool,
        second: bool,
    },
    Delete {
        name: String,
    },
}

const NOTICE_TITLE: &str = "Sessions";
const HINT: &str = " ↵ jump · s stop · d remove · r refresh · esc close";
/// Where the overlay opens from the keyboard.
const KEYBOARD_ORIGIN: (u16, u16) = (2, 1);

/// One overlay row: `● name (current) · 2 spaces · 7 panes · /root: 3 agents, 4/9 tasks`.
pub(crate) fn session_row_label(entry: &SessionEntryInfo) -> String {
    let mut label = format!(" {} {}", if entry.running { "●" } else { "○" }, entry.name);
    if entry.current {
        label.push_str(" (current)");
    }
    if !entry.running {
        label.push_str(" · stopped");
    }
    if let Some(workspaces) = entry.workspaces {
        label.push_str(&format!(
            " · {workspaces} space{}",
            if workspaces == 1 { "" } else { "s" }
        ));
    }
    if let Some(panes) = entry.panes {
        label.push_str(&format!(
            " · {panes} pane{}",
            if panes == 1 { "" } else { "s" }
        ));
    }
    for project in &entry.projects {
        label.push_str(&format!(" · {}", project.root));
        let mut team = Vec::new();
        if let Some(agents) = project.agents_live {
            team.push(format!(
                "{agents} agent{}",
                if agents == 1 { "" } else { "s" }
            ));
        }
        if let (Some(done), Some(total)) = (project.tasks_done, project.tasks_total) {
            team.push(format!("{done}/{total} tasks"));
        }
        if !team.is_empty() {
            label.push_str(&format!(": {}", team.join(", ")));
        }
    }
    label.push(' ');
    label
}

/// Items of the session list: one row per session, then refresh and the key hint.
pub(super) fn session_menu_items(view: &SessionsView) -> Vec<ClientContextMenuItem> {
    use ClientContextMenuAction as Action;
    let mut items: Vec<ClientContextMenuItem> = view
        .rows
        .iter()
        .enumerate()
        .map(|(index, entry)| ClientContextMenuItem {
            label: session_row_label(entry).into(),
            action: Action::SessionRow(index),
        })
        .collect();
    if view.rows.is_empty() && view.loading {
        items.push(ClientContextMenuItem {
            label: " Loading sessions…".into(),
            action: Action::SessionsInfo,
        });
    }
    if let Some(error) = &view.error {
        items.push(ClientContextMenuItem {
            label: format!(" ⚠ {error}").into(),
            action: Action::SessionsInfo,
        });
    }
    items.push(ClientContextMenuItem {
        label: if view.loading {
            " Refreshing…".into()
        } else {
            " Refresh".into()
        },
        action: Action::SessionsRefresh,
    });
    items.push(ClientContextMenuItem {
        label: HINT.into(),
        action: Action::SessionsInfo,
    });
    items
}

/// Items of one session's action menu (a row clicked with the mouse).
pub(super) fn session_action_items(entry: &SessionEntryInfo) -> Vec<ClientContextMenuItem> {
    use ClientContextMenuAction as Action;
    let item = |label: String, action| ClientContextMenuItem {
        label: label.into(),
        action,
    };
    let mut items = Vec::new();
    if !entry.current {
        items.push(item(
            format!(" Jump to {}", entry.name),
            Action::SessionJump,
        ));
    }
    if entry.running {
        items.push(item(format!(" Stop {}…", entry.name), Action::SessionStop));
    } else if !entry.default {
        items.push(item(
            format!(" Remove {}…", entry.name),
            Action::SessionDelete,
        ));
    }
    items.push(item(" ‹ Back".to_owned(), Action::SessionsBack));
    items
}

/// Why `entry` cannot be removed, if it cannot.
pub(crate) fn delete_refusal(entry: &SessionEntryInfo) -> Option<String> {
    if entry.default {
        Some("The default session cannot be removed.".to_owned())
    } else if entry.running {
        Some(format!(
            "Session {} is running; stop it before removing it.",
            entry.name
        ))
    } else {
        None
    }
}

/// The confirmation dialog for `action`.
pub(crate) fn confirm_overlay(action: SessionConfirm) -> ClientConfirmCloseOverlay {
    let (title, detail) = match &action {
        SessionConfirm::Stop {
            name,
            current: false,
            ..
        } => (
            format!("Stop session {name}?"),
            "Every pane in it exits (agents too); its layout is kept.".to_owned(),
        ),
        SessionConfirm::Stop {
            name,
            current: true,
            second: false,
        } => (
            format!("Stop session {name}? You are in it."),
            "Every pane in this session exits, agents too.".to_owned(),
        ),
        SessionConfirm::Stop {
            name,
            current: true,
            second: true,
        } => (
            format!("Really stop {name}?"),
            "Last chance: its panes exit and this client detaches.".to_owned(),
        ),
        SessionConfirm::Delete { name } => (
            format!("Remove session {name}?"),
            "Deletes its saved layout and state; it cannot be undone.".to_owned(),
        ),
    };
    ClientConfirmCloseOverlay {
        workspace_id: String::new(),
        close_group: false,
        tab_target: None,
        title,
        detail,
        stop_agent: None,
        close_clone: None,
        session_action: Some(Box::new(action)),
    }
}

impl ClientShellState {
    /// The session list, opened by its key: at the top left.
    pub(super) fn open_sessions_overlay(&mut self, outcome: &mut ClientShellInput) {
        let (x, y) = KEYBOARD_ORIGIN;
        self.open_sessions_overlay_at(x, y, outcome);
    }

    /// Open the session list at (`x`, `y`), showing the last known rows until
    /// the server answers.
    pub(super) fn open_sessions_overlay_at(
        &mut self,
        x: u16,
        y: u16,
        outcome: &mut ClientShellInput,
    ) {
        let method = Method::SessionList(Default::default());
        if !self.supports_endpoint_method(&method) {
            self.overlay = None;
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                "This server's candi is too old to list sessions. Update it and restart the server.",
                8,
            );
            outcome.repaint = true;
            return;
        }
        let mut view = self.sessions_last.clone().unwrap_or_default();
        view.error = None;
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Sessions { view },
            x,
            y,
            highlighted: 0,
        }));
        self.request_sessions(SessionIntent::List, outcome);
        if let Some(index) = self
            .open_sessions_view()
            .and_then(|view| view.rows.iter().position(|row| row.current))
        {
            self.set_context_menu_highlight(index);
        }
        outcome.repaint = true;
    }

    fn open_sessions_view(&self) -> Option<&SessionsView> {
        match self.overlay.as_ref() {
            Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                target: ClientContextMenuTarget::Sessions { view },
                ..
            })) => Some(view),
            _ => None,
        }
    }

    fn open_sessions_view_mut(&mut self) -> Option<&mut SessionsView> {
        match self.overlay.as_mut() {
            Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                target: ClientContextMenuTarget::Sessions { view },
                ..
            })) => Some(view),
            _ => None,
        }
    }

    fn set_context_menu_highlight(&mut self, index: usize) {
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            menu.highlighted = index;
        }
    }

    /// Send `session.list` / `session.stop` / `session.delete`.
    fn request_sessions(&mut self, intent: SessionIntent, outcome: &mut ClientShellInput) {
        let method = match &intent {
            SessionIntent::List => Method::SessionList(Default::default()),
            SessionIntent::Stop { name, .. } => {
                Method::SessionStop(SessionNameParams { name: name.clone() })
            }
            SessionIntent::Delete { name } => {
                Method::SessionDelete(SessionNameParams { name: name.clone() })
            }
        };
        let sent = self.push_endpoint_method_with_kind(
            method,
            PendingEndpointKind::Jonggrang(super::jonggrang::JonggrangRequest::SessionStart {
                intent,
            }),
            outcome,
        );
        if let Some(view) = self.open_sessions_view_mut() {
            view.loading = sent;
            if !sent {
                view.error = Some("the server is not reachable".to_owned());
            }
        }
        outcome.repaint = true;
    }

    /// Reopen the list after a confirmation, refreshing it.
    fn reopen_sessions(&mut self, outcome: &mut ClientShellInput) {
        let (x, y) = KEYBOARD_ORIGIN;
        self.open_sessions_overlay_at(x, y, outcome);
    }

    /// The row the list's highlight is on.
    fn highlighted_session(&self) -> Option<SessionEntryInfo> {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_ref() else {
            return None;
        };
        let ClientContextMenuTarget::Sessions { view } = &menu.target else {
            return None;
        };
        view.rows.get(menu.highlighted).cloned()
    }

    /// Keys of the open session list. Returns whether the key was taken.
    pub(super) fn route_sessions_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        if self.open_sessions_view().is_none()
            || key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return false;
        }
        match key.code {
            KeyCode::Enter => {
                if let Some(entry) = self.highlighted_session() {
                    self.jump_to_session(&entry, outcome);
                } else {
                    let highlighted = match self.overlay.as_ref() {
                        Some(ClientShellOverlay::ContextMenu(menu)) => menu.highlighted,
                        _ => return true,
                    };
                    self.activate_context_menu_item(highlighted, outcome);
                }
            }
            KeyCode::Char('s') => {
                if let Some(entry) = self.highlighted_session() {
                    self.ask_stop_session(&entry);
                }
            }
            KeyCode::Char('d') => {
                if let Some(entry) = self.highlighted_session() {
                    self.ask_delete_session(&entry);
                }
            }
            KeyCode::Char('r') => self.request_sessions(SessionIntent::List, outcome),
            KeyCode::Char('j') => self.move_context_menu_selection(1),
            KeyCode::Char('k') => self.move_context_menu_selection(-1),
            _ => return false,
        }
        outcome.repaint = true;
        true
    }

    /// An item of the session list or of a session's action menu was
    /// activated (Enter on a non-row item, or a click).
    pub(super) fn activate_sessions_action(
        &mut self,
        target: ClientContextMenuTarget,
        (x, y): (u16, u16),
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use ClientContextMenuAction as Action;
        match (target, action) {
            (ClientContextMenuTarget::Sessions { view }, Action::SessionRow(index)) => {
                if let Some(entry) = view.rows.get(index).cloned() {
                    self.overlay =
                        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                            target: ClientContextMenuTarget::SessionActions { entry },
                            x,
                            y,
                            highlighted: 0,
                        }));
                }
            }
            (ClientContextMenuTarget::Sessions { view }, Action::SessionsRefresh) => {
                self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                    target: ClientContextMenuTarget::Sessions { view },
                    x,
                    y,
                    highlighted: 0,
                }));
                self.request_sessions(SessionIntent::List, outcome);
            }
            (ClientContextMenuTarget::Sessions { view }, _) => {
                // Loading line, error line, key hint: nothing to do.
                self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                    target: ClientContextMenuTarget::Sessions { view },
                    x,
                    y,
                    highlighted: 0,
                }));
            }
            (ClientContextMenuTarget::SessionActions { entry }, Action::SessionJump) => {
                self.jump_to_session(&entry, outcome);
            }
            (ClientContextMenuTarget::SessionActions { entry }, Action::SessionStop) => {
                self.ask_stop_session(&entry);
            }
            (ClientContextMenuTarget::SessionActions { entry }, Action::SessionDelete) => {
                self.ask_delete_session(&entry);
            }
            (ClientContextMenuTarget::SessionActions { .. }, _) => {
                self.open_sessions_overlay_at(x, y, outcome);
            }
            _ => {}
        }
        outcome.repaint = true;
    }

    /// Enter / "Jump to": detach and attach to `entry`'s session.
    pub(super) fn jump_to_session(
        &mut self,
        entry: &SessionEntryInfo,
        outcome: &mut ClientShellInput,
    ) {
        outcome.repaint = true;
        if entry.current {
            self.overlay = None;
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Info,
                NOTICE_TITLE,
                &format!("You are already in session {}.", entry.name),
                4,
            );
            return;
        }
        if !self.active_endpoint_id.is_local() {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                "Jumping works on the server this client was started for; switch back to it first.",
                8,
            );
            return;
        }
        self.overlay = None;
        outcome.session_switch = Some(entry.name.clone());
    }

    fn ask_stop_session(&mut self, entry: &SessionEntryInfo) {
        if !entry.running {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                &format!("Session {} is not running.", entry.name),
                6,
            );
            return;
        }
        self.overlay = Some(ClientShellOverlay::ConfirmClose(confirm_overlay(
            SessionConfirm::Stop {
                name: entry.name.clone(),
                current: entry.current,
                second: false,
            },
        )));
    }

    fn ask_delete_session(&mut self, entry: &SessionEntryInfo) {
        if let Some(refusal) = delete_refusal(entry) {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                &refusal,
                6,
            );
            return;
        }
        self.overlay = Some(ClientShellOverlay::ConfirmClose(confirm_overlay(
            SessionConfirm::Delete {
                name: entry.name.clone(),
            },
        )));
    }

    /// The user confirmed a session dialog.
    pub(super) fn accept_session_confirm(
        &mut self,
        action: SessionConfirm,
        outcome: &mut ClientShellInput,
    ) {
        outcome.repaint = true;
        match action {
            SessionConfirm::Stop {
                name,
                current: true,
                second: false,
            } => {
                self.overlay = Some(ClientShellOverlay::ConfirmClose(confirm_overlay(
                    SessionConfirm::Stop {
                        name,
                        current: true,
                        second: true,
                    },
                )));
            }
            SessionConfirm::Stop { name, current, .. } => {
                self.reopen_sessions(outcome);
                self.request_sessions(SessionIntent::Stop { name, current }, outcome);
            }
            SessionConfirm::Delete { name } => {
                self.reopen_sessions(outcome);
                self.request_sessions(SessionIntent::Delete { name }, outcome);
            }
        }
    }

    /// The user cancelled a session dialog: back to the list.
    pub(super) fn cancel_session_confirm(&mut self, outcome: &mut ClientShellInput) {
        self.reopen_sessions(outcome);
    }

    /// Timer tick: poll due session jobs; detach once the current session stops.
    pub(crate) fn tick_sessions(
        &mut self,
        now: std::time::Instant,
        outcome: &mut ClientShellInput,
    ) {
        if std::mem::take(&mut self.session_detach_requested) {
            outcome.detach = true;
            return;
        }
        let due: Vec<String> = self
            .session_jobs
            .iter()
            .filter(|job| {
                (!job.polling || !self.session_poll_pending(&job.job))
                    && now >= job.next_poll
                    && self.endpoint_is_active(&job.endpoint_id)
            })
            .map(|job| job.job.clone())
            .collect();
        for job in due {
            let sent = self.push_endpoint_method_with_kind(
                Method::SessionJobResult(crate::api::schema::SessionJobParams { job: job.clone() }),
                PendingEndpointKind::Jonggrang(super::jonggrang::JonggrangRequest::SessionPoll {
                    job: job.clone(),
                }),
                outcome,
            );
            if let Some(entry) = self.session_jobs.iter_mut().find(|entry| entry.job == job) {
                if sent {
                    entry.polling = true;
                } else {
                    entry.next_poll = now + super::jonggrang::JONGGRANG_POLL_INTERVAL;
                }
            }
        }
    }

    fn session_poll_pending(&self, job: &str) -> bool {
        self.pending_requests.values().any(|pending| {
            matches!(
                &pending.kind,
                PendingEndpointKind::Jonggrang(super::jonggrang::JonggrangRequest::SessionPoll { job: polled })
                    if polled == job
            )
        })
    }

    /// `session.list` / `session.stop` / `session.delete` answered.
    pub(super) fn complete_session_start(
        &mut self,
        intent: SessionIntent,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> (bool, Vec<ClientShellAction>) {
        match result {
            Ok(crate::api::schema::ResponseResult::SessionJobStarted { job }) => {
                self.session_jobs.push(SessionJob {
                    job,
                    intent,
                    endpoint_id: self.active_endpoint_id.clone(),
                    next_poll: std::time::Instant::now()
                        + super::jonggrang::JONGGRANG_POLL_INTERVAL,
                    polling: false,
                });
                (false, Vec::new())
            }
            Ok(_) => (
                self.session_failed(&intent, "the server returned an unexpected result"),
                Vec::new(),
            ),
            Err(error) => (self.session_failed(&intent, &error.message), Vec::new()),
        }
    }

    /// A `session.job.result` poll answered.
    pub(super) fn complete_session_poll(
        &mut self,
        job: String,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Some(index) = self.session_jobs.iter().position(|entry| entry.job == job) else {
            return (false, Vec::new());
        };
        match result {
            Ok(crate::api::schema::ResponseResult::SessionJobResult { outcome: None, .. }) => {
                let entry = &mut self.session_jobs[index];
                entry.polling = false;
                entry.next_poll =
                    std::time::Instant::now() + super::jonggrang::JONGGRANG_POLL_INTERVAL;
                (false, Vec::new())
            }
            Ok(crate::api::schema::ResponseResult::SessionJobResult {
                outcome: Some(outcome),
                ..
            }) => {
                let entry = self.session_jobs.remove(index);
                (self.finish_session_job(&entry.intent, outcome), Vec::new())
            }
            Ok(_) => {
                let entry = self.session_jobs.remove(index);
                (
                    self.session_failed(&entry.intent, "the server returned an unexpected result"),
                    Vec::new(),
                )
            }
            Err(error) => {
                let entry = self.session_jobs.remove(index);
                (
                    self.session_failed(&entry.intent, &error.message),
                    Vec::new(),
                )
            }
        }
    }

    /// Show a failed request in the list and as a notice. Returns whether to repaint.
    fn session_failed(&mut self, intent: &SessionIntent, message: &str) -> bool {
        if let Some(view) = self.open_sessions_view_mut() {
            view.loading = false;
            view.error = Some(message.to_owned());
        }
        let title = match intent {
            SessionIntent::List => "Listing sessions failed".to_owned(),
            SessionIntent::Stop { name, .. } => format!("Stopping {name} failed"),
            SessionIntent::Delete { name } => format!("Removing {name} failed"),
        };
        self.jonggrang_notice_with(ClientEndpointNoticeKind::Rejected, &title, message, 10);
        true
    }

    /// A job ended: show its list, report a stop or delete. Returns whether to repaint.
    pub(super) fn finish_session_job(
        &mut self,
        intent: &SessionIntent,
        outcome: SessionJobOutcome,
    ) -> bool {
        let view = SessionsView {
            rows: outcome.sessions,
            loading: false,
            error: None,
        };
        self.sessions_last = Some(view.clone());
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            if let ClientContextMenuTarget::Sessions { view: open } = &mut menu.target {
                let first_load = open.rows.is_empty();
                *open = view;
                let items = session_menu_items(open).len();
                menu.highlighted = match open.rows.iter().position(|row| row.current) {
                    // The first answer: start on the session the user is in.
                    Some(current) if first_load => current,
                    _ => menu.highlighted.min(items.saturating_sub(1)),
                };
            }
        }
        match (intent, outcome.error) {
            (_, Some(error)) => {
                let _ = self.session_failed(intent, &error);
            }
            (SessionIntent::List, None) => {}
            (SessionIntent::Stop { name, .. }, None) => {
                if outcome.stopping_current {
                    self.overlay = None;
                    self.session_detach_requested = true;
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Info,
                        NOTICE_TITLE,
                        &format!("Stopping session {name}; detaching."),
                        4,
                    );
                } else {
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Info,
                        NOTICE_TITLE,
                        &format!("Stopped session {name}."),
                        5,
                    );
                }
            }
            (SessionIntent::Delete { name }, None) => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Info,
                    NOTICE_TITLE,
                    &format!("Removed session {name}."),
                    5,
                );
            }
        }
        true
    }
}
