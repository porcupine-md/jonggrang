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
use crate::ui::truncate_end;

fn text_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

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
    /// The stopped sessions are listed (Tab or the "○ N stopped…" row);
    /// remembered while the client runs.
    pub(crate) show_stopped: bool,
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
pub(super) const HINT: &str = " ↵ jump · s stop · d remove · r refresh · esc close";
pub(super) const HINT_LOADING: &str = " ↵ jump · s stop · d remove · refreshing… · esc close";
/// Widest name cell (the name and " ◂ here"); longer names end in "…".
const NAME_CAP: usize = 28;
const HERE: &str = " ◂ here";

/// Column widths of the session table, from every row (stopped ones too, so
/// folding them does not move the columns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SessionColumns {
    name: usize,
    spaces: usize,
    panes: usize,
}

impl SessionColumns {
    pub(crate) fn of(view: &SessionsView) -> Self {
        let mut columns = Self {
            name: text_width("session"),
            spaces: text_width("spaces"),
            panes: text_width("panes"),
        };
        for entry in &view.rows {
            columns.name = columns.name.max(text_width(&name_cell(entry)));
            columns.spaces = columns
                .spaces
                .max(text_width(&count_cell(entry.workspaces)));
            columns.panes = columns.panes.max(text_width(&count_cell(entry.panes)));
        }
        columns
    }
}

fn name_cell(entry: &SessionEntryInfo) -> String {
    if entry.current {
        let name = truncate_end(&entry.name, NAME_CAP - text_width(HERE));
        format!("{name}{HERE}")
    } else {
        truncate_end(&entry.name, NAME_CAP)
    }
}

fn count_cell(count: Option<u32>) -> String {
    count.map(|count| count.to_string()).unwrap_or_default()
}

/// Widest list of team names in the team column; longer lists end in "…".
const TEAMS_CAP: usize = 32;

/// `docs-site, demo-app 4 ag 0/0`: the session's team names (its
/// `jonggrang:<name>` workspaces, comma separated, cut to [`TEAMS_CAP`]),
/// then agents and tasks summed over its jonggrang projects. `—` for none,
/// blank for a stopped session.
pub(crate) fn team_cell(entry: &SessionEntryInfo) -> String {
    if !entry.running {
        return String::new();
    }
    let agents: Option<u32> = entry
        .projects
        .iter()
        .filter_map(|project| project.agents_live)
        .reduce(|a, b| a + b);
    let tasks = entry
        .projects
        .iter()
        .filter_map(|project| project.tasks_done.zip(project.tasks_total))
        .reduce(|(a, b), (c, d)| (a + c, b + d));
    let counts = match (agents, tasks) {
        (Some(agents), Some((done, total))) => format!("{agents} ag {done}/{total}"),
        (Some(agents), None) => format!("{agents} ag"),
        (None, Some((done, total))) => format!("{done}/{total}"),
        (None, None) => String::new(),
    };
    let names = truncate_end(&entry.teams.join(", "), TEAMS_CAP);
    match (names.is_empty(), counts.is_empty()) {
        (true, true) => "—".to_owned(),
        (true, false) => counts,
        (false, true) => names,
        (false, false) => format!("{names} {counts}"),
    }
}

fn pad_right(text: &str, width: usize) -> String {
    format!(
        "{text}{}",
        " ".repeat(width.saturating_sub(text_width(text)))
    )
}

fn pad_left(text: &str, width: usize) -> String {
    format!(
        "{}{text}",
        " ".repeat(width.saturating_sub(text_width(text)))
    )
}

/// The table's header line, aligned with [`session_row_label`].
pub(crate) fn session_table_header(columns: SessionColumns) -> String {
    format!(
        "   {}  {}  {}  team ",
        pad_right("session", columns.name),
        pad_left("spaces", columns.spaces),
        pad_left("panes", columns.panes),
    )
}

/// One table row: `● name ◂ here   2      7  5 ag 130/130`.
pub(crate) fn session_row_label(entry: &SessionEntryInfo, columns: SessionColumns) -> String {
    format!(
        " {} {}  {}  {}  {} ",
        if entry.running { "●" } else { "○" },
        pad_right(&name_cell(entry), columns.name),
        pad_left(&count_cell(entry.workspaces), columns.spaces),
        pad_left(&count_cell(entry.panes), columns.panes),
        team_cell(entry),
    )
    .trim_end()
    .to_owned()
        + " "
}

/// Indices into `view.rows`: running sessions (the current one first), then stopped ones.
fn ordered_rows(view: &SessionsView) -> (Vec<usize>, Vec<usize>) {
    let mut running: Vec<usize> = (0..view.rows.len())
        .filter(|&index| view.rows[index].running)
        .collect();
    running.sort_by_key(|&index| !view.rows[index].current);
    let stopped = (0..view.rows.len())
        .filter(|&index| !view.rows[index].running)
        .collect();
    (running, stopped)
}

/// Items of the session list: the running sessions, the "○ N stopped…" fold
/// row, the stopped sessions when unfolded, then loading / error lines. The
/// header, detail line and key hint are drawn around them, not items.
pub(super) fn session_menu_items(view: &SessionsView) -> Vec<ClientContextMenuItem> {
    use ClientContextMenuAction as Action;
    let columns = SessionColumns::of(view);
    let row = |index: usize| ClientContextMenuItem {
        label: session_row_label(&view.rows[index], columns).into(),
        action: Action::SessionRow(index),
    };
    let (running, stopped) = ordered_rows(view);
    let mut items: Vec<ClientContextMenuItem> = running.into_iter().map(row).collect();
    if !stopped.is_empty() {
        items.push(ClientContextMenuItem {
            label: if view.show_stopped {
                format!(" ○ {} stopped ▾  (tab: hide) ", stopped.len())
            } else {
                format!(" ○ {} stopped…  (tab: show) ", stopped.len())
            }
            .into(),
            action: Action::SessionsToggleStopped,
        });
        if view.show_stopped {
            items.extend(stopped.into_iter().map(row));
        }
    }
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
    items
}

/// The detail line for the highlighted item, at most `width` columns:
/// project paths (home shortened to `~`, middle-truncated) and the team, or
/// "stopped".
pub(crate) fn session_detail(
    view: &SessionsView,
    action: Option<ClientContextMenuAction>,
    width: usize,
) -> String {
    let entry = match action {
        Some(ClientContextMenuAction::SessionRow(index)) => view.rows.get(index),
        Some(ClientContextMenuAction::SessionsToggleStopped) => {
            let stopped = view.rows.iter().filter(|row| !row.running).count();
            let verb = if view.show_stopped { "hides" } else { "shows" };
            return truncate_end(
                &format!(
                    " {stopped} stopped session{}; tab {verb} them",
                    plural(stopped)
                ),
                width,
            );
        }
        _ => None,
    };
    let Some(entry) = entry else {
        return String::new();
    };
    if !entry.running {
        return truncate_end(&format!(" {} · stopped", entry.name), width);
    }
    if entry.projects.is_empty() {
        return truncate_end(" no jonggrang project", width);
    }
    let home = crate::worktree::expand_tilde_path("~");
    let paths = entry
        .projects
        .iter()
        .map(|project| shorten_home(&project.root, &home))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut team = String::new();
    if let [project] = entry.projects.as_slice() {
        if let Some(agents) = project.agents_live {
            team.push_str(&format!(" · {agents} agent{}", plural(agents as usize)));
        }
        if let (Some(done), Some(total)) = (project.tasks_done, project.tasks_total) {
            team.push_str(&format!(" · {done}/{total} tasks"));
        }
    }
    let room = width.saturating_sub(1 + text_width(&team));
    format!(" {}{team}", truncate_middle(&paths, room))
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

/// `root` with a leading `home` written as `~`.
pub(super) fn shorten_home(root: &str, home: &std::path::Path) -> String {
    let home = home.to_string_lossy();
    if home.len() > 1 && home != "~" {
        if root == home {
            return "~".to_owned();
        }
        if let Some(rest) = root.strip_prefix(home.as_ref()) {
            if rest.starts_with('/') {
                return format!("~{rest}");
            }
        }
    }
    root.to_owned()
}

/// `text` cut to `max` columns by replacing its middle with "…".
pub(super) fn truncate_middle(text: &str, max: usize) -> String {
    if text_width(text) <= max {
        return text.to_owned();
    }
    if max <= 1 {
        return "…".repeat(max);
    }
    let keep = max - 1;
    let head: String = take_width(text.chars(), keep - keep / 2);
    let tail: String = take_width(text.chars().rev(), keep / 2)
        .chars()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

fn take_width(chars: impl Iterator<Item = char>, max: usize) -> String {
    let mut out = String::new();
    let mut width = 0;
    for ch in chars {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if width + w > max {
            break;
        }
        out.push(ch);
        width += w;
    }
    out
}

/// The item of the session this client is attached to.
fn current_item(view: &SessionsView) -> Option<usize> {
    session_menu_items(view).iter().position(|item| {
        matches!(item.action, ClientContextMenuAction::SessionRow(index) if view.rows[index].current)
    })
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
        jonggrang_confirm: None,
        clipboard_write: None,
        open_url: None,
    }
}

impl ClientShellState {
    /// Open the session list, centered on the screen (however it was opened),
    /// showing the last known rows until the server answers.
    pub(super) fn open_sessions_overlay(&mut self, outcome: &mut ClientShellInput) {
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
            x: 0,
            y: 0,
            highlighted: 0,
        }));
        self.request_sessions(SessionIntent::List, outcome);
        if let Some(index) = self.open_sessions_view().and_then(current_item) {
            self.set_context_menu_highlight(index);
        }
        outcome.repaint = true;
    }

    /// Tab, or the "○ N stopped…" row: show or hide the stopped sessions,
    /// remembered for the next time the list opens.
    fn toggle_stopped_sessions(&mut self) {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() else {
            return;
        };
        let ClientContextMenuTarget::Sessions { view } = &mut menu.target else {
            return;
        };
        view.show_stopped = !view.show_stopped;
        let show = view.show_stopped;
        let items = session_menu_items(view);
        let fold = items
            .iter()
            .position(|item| item.action == ClientContextMenuAction::SessionsToggleStopped);
        if let (false, Some(fold)) = (show, fold) {
            // Hiding: a highlight on a stopped row moves to the fold row.
            menu.highlighted = menu.highlighted.min(fold);
        }
        menu.highlighted = menu.highlighted.min(items.len().saturating_sub(1));
        self.sessions_last
            .get_or_insert_with(SessionsView::default)
            .show_stopped = show;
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

    /// Refresh the session list (`session.list`) for "Move to session…".
    pub(super) fn request_session_list(&mut self, outcome: &mut ClientShellInput) {
        self.request_sessions(SessionIntent::List, outcome);
    }

    /// The open "Move to session…" list: stop loading; with `rows`, show them.
    fn update_move_list(&mut self, rows: Option<&[SessionEntryInfo]>) {
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            if let ClientContextMenuTarget::MoveToSession {
                sessions, loading, ..
            } = &mut menu.target
            {
                *loading = false;
                if let Some(rows) = rows {
                    *sessions = super::jonggrang::move_targets(rows);
                    menu.highlighted = 0;
                }
            }
        }
    }

    /// Reopen the list after a confirmation, refreshing it.
    fn reopen_sessions(&mut self, outcome: &mut ClientShellInput) {
        self.open_sessions_overlay(outcome);
    }

    /// The row the list's highlight is on.
    fn highlighted_session(&self) -> Option<SessionEntryInfo> {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_ref() else {
            return None;
        };
        let ClientContextMenuTarget::Sessions { view } = &menu.target else {
            return None;
        };
        match menu.items().get(menu.highlighted)?.action {
            ClientContextMenuAction::SessionRow(index) => view.rows.get(index).cloned(),
            _ => None,
        }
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
            KeyCode::Tab => self.toggle_stopped_sessions(),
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
            (ClientContextMenuTarget::Sessions { view }, Action::SessionsToggleStopped) => {
                let fold = session_menu_items(&view)
                    .iter()
                    .position(|item| item.action == Action::SessionsToggleStopped)
                    .unwrap_or(0);
                self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                    target: ClientContextMenuTarget::Sessions { view },
                    x,
                    y,
                    highlighted: fold,
                }));
                self.toggle_stopped_sessions();
            }
            (ClientContextMenuTarget::Sessions { view }, _) => {
                // Loading line, error line: nothing to do.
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
                self.open_sessions_overlay(outcome);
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
        self.update_move_list(None);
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
            show_stopped: self
                .sessions_last
                .as_ref()
                .is_some_and(|last| last.show_stopped),
        };
        self.sessions_last = Some(view.clone());
        if outcome.error.is_none() {
            self.update_move_list(Some(&view.rows));
        }
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            if let ClientContextMenuTarget::Sessions { view: open } = &mut menu.target {
                let first_load = open.rows.is_empty();
                // Keep the highlight on the same session if it is still listed.
                let highlighted_name = match session_menu_items(open)
                    .get(menu.highlighted)
                    .map(|item| item.action)
                {
                    Some(ClientContextMenuAction::SessionRow(index)) => {
                        open.rows.get(index).map(|row| row.name.clone())
                    }
                    _ => None,
                };
                let show_stopped = open.show_stopped;
                *open = SessionsView {
                    show_stopped,
                    ..view
                };
                let items = session_menu_items(open);
                let same = highlighted_name.and_then(|name| {
                    items.iter().position(|item| {
                        matches!(item.action, ClientContextMenuAction::SessionRow(index)
                            if open.rows[index].name == name)
                    })
                });
                menu.highlighted = match (current_item(open), same) {
                    // The first answer: start on the session the user is in.
                    (Some(current), _) if first_load => current,
                    (_, Some(same)) => same,
                    _ => menu.highlighted.min(items.len().saturating_sub(1)),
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
