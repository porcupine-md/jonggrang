//! The picker's choice starts the project's team.
//!
//! A stopped project (or a browsed / new folder) gets a placeholder space at
//! once, focused, with a shell in the project directory. Over it the client
//! draws a loading screen ("Initializing <name>… (jonggrang up)", a spinner
//! and the tail of `up`'s output) while the server runs `jonggrang up
//! --session <this session> --no-interactive` in the project (no wizard: the
//! project's jonggrang.yaml, else the default team).
//!
//! When `up` succeeds the client focuses the space `up` built (named on its
//! `✔ workspace <id> (…)` line, else the space labelled `jonggrang:<name>`)
//! and closes the placeholder. The placeholder is closed rather than adopted:
//! `up` builds its own space (tabs, layout, board) from jonggrang.yaml, and
//! adopting an existing space would need a new `up` flag and protocol for
//! little gain. When `up` fails, the loading screen shows the error and
//! output with `r` retry, `s` shell (drop the screen: the placeholder's shell
//! is already in the project directory) and `esc` close.
//!
//! "Clone from git…" adds a first phase to the same loading space: it is
//! titled "Cloning <name>…" and shows git's progress lines while the server
//! runs `jonggrang --json projects clone <url>`; then `dir` becomes the
//! clone and `up` runs as above. A failed clone offers `r` retry, `e` edit
//! the URL (back to the picker) and `esc` close.

use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};
use crossterm::event::KeyModifiers;

/// Output lines the loading screen shows.
const TAIL_LINES: usize = 12;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const NOTICE_TITLE: &str = "Open project";

/// Where `up` stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum ProjectUpStatus {
    Running,
    /// `up` failed: the error (shown with `r` / `s` / `esc`).
    Failed(String),
    /// `up` succeeded before the placeholder's id arrived: close it then.
    Finished,
}

/// What the loading space is waiting for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum ProjectPhase {
    /// `projects clone <url>` (Clone from git…), then `up`.
    Cloning { url: String },
    /// `up`.
    Up,
}

/// The placeholder space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum Placeholder {
    Creating,
    Created(String),
    /// `workspace.create` failed: no loading screen, notices only.
    Failed,
}

/// A project the picker is starting.
#[derive(Debug, Clone)]
pub(in crate::client::shell) struct ProjectUp {
    pub(in crate::client::shell) id: u64,
    /// The project directory's name (`up` labels its space `jonggrang:<name>`).
    pub(in crate::client::shell) name: String,
    pub(in crate::client::shell) dir: String,
    /// The candi session `up` runs the team in: this client's.
    pub(in crate::client::shell) session: String,
    pub(in crate::client::shell) endpoint_id: ClientEndpointId,
    pub(in crate::client::shell) placeholder: Placeholder,
    /// Tail of `up`'s output so far.
    pub(in crate::client::shell) progress: String,
    pub(in crate::client::shell) status: ProjectUpStatus,
    pub(in crate::client::shell) started: std::time::Instant,
    pub(in crate::client::shell) phase: ProjectPhase,
}

/// `up --session SESSION --no-interactive` (the server adds `--root`).
pub(in crate::client::shell) fn up_args(session: &str) -> Vec<String> {
    ["up", "--session", session, "--no-interactive"]
        .map(str::to_owned)
        .to_vec()
}

/// The space `up` started the team in: its `✔ workspace <id> (label)` line.
pub(in crate::client::shell) fn up_workspace(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|line| {
        let rest = line
            .trim()
            .strip_prefix('✔')?
            .trim_start()
            .strip_prefix("workspace ")?;
        let id = rest.split_whitespace().next()?;
        (!id.is_empty()).then(|| id.to_owned())
    })
}

/// The spinner frame for `now`.
pub(in crate::client::shell) fn spinner_frame(now: std::time::Instant, up: &ProjectUp) -> usize {
    (now.saturating_duration_since(up.started).as_millis() / 100) as usize % SPINNER.len()
}

/// Last non-empty lines of `text`, at most `max`. A line git redraws with
/// `\r` (its progress counters) counts as its last state.
fn last_lines(text: &str, max: usize) -> Vec<&str> {
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|line| {
            line.split('\r')
                .map(str::trim_end)
                .rfind(|part| !part.trim().is_empty())
        })
        .collect();
    lines[lines.len().saturating_sub(max)..].to_vec()
}

fn project_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// The loading screen over `area` (the pane surface of the placeholder).
pub(in crate::client::shell) fn render_project_up(
    b: &mut Buffer,
    area: Rect,
    up: &ProjectUp,
    frame: usize,
    p: &Palette,
) {
    use crate::client::shell::render::put_text;
    let area = area.intersection(b.area);
    if area.is_empty() {
        return;
    }
    let bg = Style::default().fg(p.text).bg(p.panel_bg);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            b[(x, y)].reset();
            b[(x, y)].set_symbol(" ").set_style(bg);
        }
    }
    let title = bg.add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(p.overlay0).bg(p.panel_bg);
    let error = Style::default().fg(p.red).bg(p.panel_bg);
    let accent = Style::default().fg(p.accent).bg(p.panel_bg);
    // (text, style)
    let mut lines: Vec<(String, Style)> = Vec::new();
    let cloning = matches!(up.phase, ProjectPhase::Cloning { .. });
    match &up.status {
        ProjectUpStatus::Failed(message) if cloning => {
            lines.push((format!("✗ Could not clone {}", up.name), title));
            lines.push((up.dir.clone(), dim));
            lines.push((String::new(), bg));
            for line in last_lines(message, 6) {
                lines.push((line.to_owned(), error));
            }
            let tail = last_lines(&up.progress, TAIL_LINES);
            if !tail.is_empty() {
                lines.push((String::new(), bg));
                lines.extend(tail.into_iter().map(|line| (line.to_owned(), dim)));
            }
            lines.push((String::new(), bg));
            lines.push(("r retry   e edit URL   esc close".to_owned(), accent));
        }
        ProjectUpStatus::Failed(message) => {
            lines.push((
                format!("✗ Could not start {} (jonggrang up)", up.name),
                title,
            ));
            lines.push((up.dir.clone(), dim));
            lines.push((String::new(), bg));
            for line in last_lines(message, 6) {
                lines.push((line.to_owned(), error));
            }
            let tail = last_lines(&up.progress, TAIL_LINES);
            if !tail.is_empty() {
                lines.push((String::new(), bg));
                lines.extend(tail.into_iter().map(|line| (line.to_owned(), dim)));
            }
            lines.push((String::new(), bg));
            lines.push(("r retry   s shell   esc close".to_owned(), accent));
        }
        _ => {
            let doing = if cloning {
                format!("Cloning {}…", up.name)
            } else {
                format!("Initializing {}… (jonggrang up)", up.name)
            };
            lines.push((format!("{} {doing}", SPINNER[frame % SPINNER.len()]), title));
            lines.push((up.dir.clone(), dim));
            let tail = last_lines(&up.progress, TAIL_LINES);
            if !tail.is_empty() {
                lines.push((String::new(), bg));
                lines.extend(tail.into_iter().map(|line| (line.to_owned(), dim)));
            }
        }
    }
    let width = area.width.saturating_sub(4).min(100);
    let x = area.x + (area.width - width) / 2;
    let height = (lines.len() as u16).min(area.height);
    let top = area.y + (area.height - height) / 2;
    for (y, (text, style)) in (top..).zip(lines.iter().take(usize::from(height))) {
        let shown = crate::client::shell::sessions::truncate_middle(text, usize::from(width));
        put_text(b, x, y, width, &shown, *style);
    }
}

impl ClientShellState {
    /// Open a project: a placeholder space with the loading screen, and
    /// `jonggrang up` on the server (case c: a stopped project, Browse, New).
    pub(in crate::client::shell) fn start_project_up(
        &mut self,
        path: PathBuf,
        outcome: &mut ClientShellInput,
    ) {
        let dir = path.to_string_lossy().into_owned();
        let name = project_name(&path);
        let session = crate::client::session_switch::current_session_name();
        let exec = Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
            root: dir.clone(),
            args: up_args(&session),
        });
        let can_up = self.endpoint_is_online(&self.active_endpoint_id)
            && self.supports_endpoint_method(&exec);
        let create = Method::WorkspaceCreate(crate::api::schema::WorkspaceCreateParams {
            source_workspace_id: self.workspace_action_id(),
            cwd: Some(dir.clone()),
            focus: true,
            label: Some(name.clone()),
            env: Default::default(),
            worktree: false,
        });
        if !can_up {
            // No jonggrang on this server: a shell in the folder.
            self.push_endpoint_method(create, outcome);
            if self.endpoint_is_online(&self.active_endpoint_id) {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Info,
                    NOTICE_TITLE,
                    "This server cannot run jonggrang: opened a shell in the folder.",
                    6,
                );
            }
            outcome.repaint = true;
            return;
        }
        self.project_up_next = self.project_up_next.wrapping_add(1);
        let id = self.project_up_next;
        self.project_ups.push(ProjectUp {
            id,
            name,
            dir: dir.clone(),
            session: session.clone(),
            endpoint_id: self.active_endpoint_id.clone(),
            placeholder: Placeholder::Creating,
            progress: String::new(),
            status: ProjectUpStatus::Running,
            started: std::time::Instant::now(),
            phase: ProjectPhase::Up,
        });
        if !self.push_endpoint_method_with_kind(
            create,
            PendingEndpointKind::ProjectPlaceholder { id },
            outcome,
        ) {
            self.project_ups.retain(|up| up.id != id);
            return;
        }
        self.start_jonggrang(
            dir,
            up_args(&session),
            super::super::super::jonggrang::JonggrangPurpose::ProjectUp { id },
            outcome,
        );
        outcome.repaint = true;
    }

    /// Clone from git…: a placeholder space titled after the repository with
    /// the loading screen at once, and `projects clone <url>` on the server;
    /// [`Self::project_clone_finished`] then runs `up` in the clone.
    pub(in crate::client::shell) fn start_project_clone(
        &mut self,
        url: String,
        name: String,
        outcome: &mut ClientShellInput,
    ) {
        let args = super::clone_args(&url);
        let exec = Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
            root: "/".to_owned(),
            args: args.clone(),
        });
        outcome.repaint = true;
        if !self.endpoint_is_online(&self.active_endpoint_id)
            || !self.supports_endpoint_method(&exec)
        {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                "This server cannot run jonggrang: nothing was cloned.",
                6,
            );
            return;
        }
        let session = crate::client::session_switch::current_session_name();
        self.project_up_next = self.project_up_next.wrapping_add(1);
        let id = self.project_up_next;
        self.project_ups.push(ProjectUp {
            id,
            name: name.clone(),
            dir: url.clone(),
            session,
            endpoint_id: self.active_endpoint_id.clone(),
            placeholder: Placeholder::Creating,
            progress: String::new(),
            status: ProjectUpStatus::Running,
            started: std::time::Instant::now(),
            phase: ProjectPhase::Cloning { url },
        });
        // The clone does not exist yet: the placeholder's shell starts
        // where a new space would.
        let create = Method::WorkspaceCreate(crate::api::schema::WorkspaceCreateParams {
            source_workspace_id: self.workspace_action_id(),
            cwd: None,
            focus: true,
            label: Some(name),
            env: Default::default(),
            worktree: false,
        });
        if !self.push_endpoint_method_with_kind(
            create,
            PendingEndpointKind::ProjectPlaceholder { id },
            outcome,
        ) {
            self.project_ups.retain(|up| up.id != id);
            return;
        }
        self.start_jonggrang(
            "/".to_owned(),
            args,
            super::super::super::jonggrang::JonggrangPurpose::ProjectClone { id },
            outcome,
        );
    }

    /// `projects clone` ended: `Ok(outcome)` when it ran, `Err(text)` when
    /// it did not. Success moves the loading space on to `up` in the clone.
    pub(in crate::client::shell) fn project_clone_finished(
        &mut self,
        id: u64,
        result: Result<JonggrangExecOutcome, String>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Some(index) = self.project_up_index(id) else {
            return (false, Vec::new());
        };
        let mut outcome = ClientShellInput::default();
        let (error, output) = match result {
            Ok(done) if done.success => match super::parse_clone(&done.stdout) {
                Some(answer) => {
                    let up = &mut self.project_ups[index];
                    up.dir = answer.path.clone();
                    up.name = answer.name;
                    up.phase = ProjectPhase::Up;
                    up.progress.clear();
                    up.started = std::time::Instant::now();
                    let (dir, session) = (up.dir.clone(), up.session.clone());
                    if answer.existing {
                        self.jonggrang_notice_with(
                            ClientEndpointNoticeKind::Info,
                            NOTICE_TITLE,
                            &format!("Already cloned: opening {}", answer.path),
                            5,
                        );
                    }
                    self.start_jonggrang(
                        dir,
                        up_args(&session),
                        super::super::super::jonggrang::JonggrangPurpose::ProjectUp { id },
                        &mut outcome,
                    );
                    return (true, outcome.actions);
                }
                None => (
                    "the server gave an unexpected answer".to_owned(),
                    format!("{}\n{}", done.stdout, done.stderr),
                ),
            },
            Ok(done) => {
                let error = super::super::super::jonggrang::outcome_summary(&done)
                    .err()
                    .unwrap_or_else(|| "git clone failed".to_owned());
                (error, done.stderr)
            }
            Err(error) => (error, String::new()),
        };
        let up = &mut self.project_ups[index];
        if up.placeholder == Placeholder::Failed {
            let name = up.name.clone();
            self.project_ups.remove(index);
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &format!("Cloning {name} failed"),
                &error,
                12,
            );
            return (true, Vec::new());
        }
        if !output.trim().is_empty() {
            up.progress = output;
        }
        up.status = ProjectUpStatus::Failed(error);
        (true, Vec::new())
    }

    /// Case b, confirmed: `up --session X` focuses the team's space in X
    /// (it never starts a second team: `up` refuses a session other than
    /// the one the team runs in), then the client switches to X.
    pub(in crate::client::shell) fn switch_to_project_session(
        &mut self,
        session: String,
        path: PathBuf,
        outcome: &mut ClientShellInput,
    ) {
        outcome.repaint = true;
        if !self.active_endpoint_id.is_local() {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                NOTICE_TITLE,
                "Switching session works on the server this client was started for; switch back to it first.",
                8,
            );
            return;
        }
        let dir = path.to_string_lossy().into_owned();
        let exec = Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
            root: dir.clone(),
            args: up_args(&session),
        });
        if self.endpoint_is_online(&self.active_endpoint_id) && self.supports_endpoint_method(&exec)
        {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Info,
                NOTICE_TITLE,
                &format!("Opening {} in session {session}…", project_name(&path)),
                4,
            );
            self.start_jonggrang(
                dir,
                up_args(&session),
                super::super::super::jonggrang::JonggrangPurpose::ProjectSwitch { session },
                outcome,
            );
        } else {
            outcome.session_switch = Some(session);
        }
    }

    fn project_up_index(&self, id: u64) -> Option<usize> {
        self.project_ups.iter().position(|up| up.id == id)
    }

    fn focused_project_up_index(&self) -> Option<usize> {
        let focused = self.snapshot.as_deref()?.focused_workspace_id.as_deref()?;
        self.project_ups.iter().position(|up| {
            up.endpoint_id == self.active_endpoint_id
                && up.placeholder == Placeholder::Created(focused.to_owned())
                && up.status != ProjectUpStatus::Finished
        })
    }

    /// The project whose loading screen covers the focused space.
    pub(in crate::client::shell) fn focused_project_up(&self) -> Option<&ProjectUp> {
        self.focused_project_up_index()
            .map(|index| &self.project_ups[index])
    }

    fn workspace_exists(&self, workspace_id: &str) -> bool {
        self.snapshot.as_deref().is_some_and(|snapshot| {
            snapshot
                .workspaces
                .iter()
                .any(|workspace| workspace.workspace_id == workspace_id)
        })
    }

    fn close_workspace(&mut self, workspace_id: String, outcome: &mut ClientShellInput) {
        self.push_endpoint_method(
            Method::WorkspaceClose(crate::api::schema::WorkspaceCloseParams {
                workspace_id,
                close_group: false,
            }),
            outcome,
        );
    }

    /// Timer: a pending session switch, the spinner, and failed loading
    /// screens whose placeholder space is gone.
    pub(in crate::client::shell) fn tick_project_up(
        &mut self,
        now: std::time::Instant,
        outcome: &mut ClientShellInput,
    ) {
        if let Some(session) = self.pending_session_switch.take() {
            outcome.session_switch = Some(session);
        }
        if let Some(snapshot) = self.snapshot.as_deref() {
            let active = &self.active_endpoint_id;
            let before = self.project_ups.len();
            self.project_ups.retain(|up| {
                let Placeholder::Created(placeholder) = &up.placeholder else {
                    return true;
                };
                up.endpoint_id != *active
                    || !matches!(up.status, ProjectUpStatus::Failed(_))
                    || snapshot
                        .workspaces
                        .iter()
                        .any(|workspace| workspace.workspace_id == *placeholder)
            });
            outcome.repaint |= self.project_ups.len() != before;
        }
        let frame = self
            .focused_project_up()
            .filter(|up| up.status == ProjectUpStatus::Running)
            .map(|up| spinner_frame(now, up));
        if let Some(frame) = frame {
            if frame != self.project_up_frame {
                self.project_up_frame = frame;
                outcome.repaint = true;
            }
        }
    }

    /// A poll of the running `up` brought its output so far.
    pub(in crate::client::shell) fn project_up_progress(
        &mut self,
        id: u64,
        progress: String,
    ) -> bool {
        let Some(index) = self.project_up_index(id) else {
            return false;
        };
        let up = &mut self.project_ups[index];
        if up.progress == progress {
            return false;
        }
        up.progress = progress;
        true
    }

    /// The placeholder space was created (or not).
    pub(in crate::client::shell) fn project_placeholder_created(
        &mut self,
        id: u64,
        result: Result<ResponseResult, ClientShellEndpointError>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Some(index) = self.project_up_index(id) else {
            return (false, Vec::new());
        };
        let mut outcome = ClientShellInput::default();
        match result {
            Ok(ResponseResult::WorkspaceCreated { workspace, .. }) => {
                if self.project_ups[index].status == ProjectUpStatus::Finished {
                    // `up` already succeeded and focused the team's space.
                    self.project_ups.remove(index);
                    self.close_workspace(workspace.workspace_id, &mut outcome);
                } else {
                    self.project_ups[index].placeholder =
                        Placeholder::Created(workspace.workspace_id);
                }
            }
            _ => {
                let up = &mut self.project_ups[index];
                up.placeholder = Placeholder::Failed;
                match up.status.clone() {
                    ProjectUpStatus::Running => {}
                    ProjectUpStatus::Finished => {
                        self.project_ups.remove(index);
                    }
                    ProjectUpStatus::Failed(error) => {
                        let name = up.name.clone();
                        self.project_ups.remove(index);
                        self.project_up_failed_notice(&name, &error);
                    }
                }
            }
        }
        (true, outcome.actions)
    }

    fn project_up_failed_notice(&mut self, name: &str, error: &str) {
        self.jonggrang_notice_with(
            ClientEndpointNoticeKind::Rejected,
            &format!("Starting {name} failed"),
            error,
            12,
        );
    }

    /// `up` ended: `Ok(outcome)` when it ran, `Err(text)` when it did not.
    pub(in crate::client::shell) fn project_up_finished(
        &mut self,
        id: u64,
        result: Result<JonggrangExecOutcome, String>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Some(index) = self.project_up_index(id) else {
            return (false, Vec::new());
        };
        let mut outcome = ClientShellInput::default();
        let (error, output) = match result {
            Ok(done) if done.success => {
                let up = self.project_ups[index].clone();
                let placeholder = match &up.placeholder {
                    Placeholder::Created(placeholder) => Some(placeholder.as_str()),
                    _ => None,
                };
                let workspace = up_workspace(&done.stdout).or_else(|| {
                    let label = format!("jonggrang:{}", up.name);
                    self.snapshot.as_deref().and_then(|snapshot| {
                        snapshot
                            .workspaces
                            .iter()
                            .find(|w| {
                                w.label == label && Some(w.workspace_id.as_str()) != placeholder
                            })
                            .map(|w| w.workspace_id.clone())
                    })
                });
                let Some(workspace) = workspace else {
                    // The team runs, but its space is unknown: keep the
                    // placeholder as a plain shell.
                    self.project_ups.remove(index);
                    let summary = last_lines(&done.stdout, 2).join("\n");
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Info,
                        NOTICE_TITLE,
                        &format!("{} started. {summary}", up.name),
                        6,
                    );
                    return (true, Vec::new());
                };
                self.push_endpoint_method(
                    Method::WorkspaceFocus(crate::api::schema::WorkspaceTarget {
                        workspace_id: workspace.clone(),
                    }),
                    &mut outcome,
                );
                match up.placeholder {
                    Placeholder::Creating => {
                        self.project_ups[index].status = ProjectUpStatus::Finished;
                    }
                    Placeholder::Created(placeholder) => {
                        self.project_ups.remove(index);
                        if placeholder != workspace && self.workspace_exists(&placeholder) {
                            self.close_workspace(placeholder, &mut outcome);
                        }
                    }
                    Placeholder::Failed => {
                        self.project_ups.remove(index);
                    }
                }
                return (true, outcome.actions);
            }
            Ok(done) => {
                let error = super::super::super::jonggrang::outcome_summary(&done)
                    .err()
                    .unwrap_or_else(|| "jonggrang up failed".to_owned());
                (error, format!("{}\n{}", done.stdout, done.stderr))
            }
            Err(error) => (error, String::new()),
        };
        let up = &mut self.project_ups[index];
        if up.placeholder == Placeholder::Failed {
            let name = up.name.clone();
            self.project_ups.remove(index);
            self.project_up_failed_notice(&name, &error);
            return (true, Vec::new());
        }
        if !output.trim().is_empty() {
            up.progress = output;
        }
        up.status = ProjectUpStatus::Failed(error);
        (true, Vec::new())
    }

    /// A key while a loading screen covers the focused space: swallowed
    /// while `up` runs; `r` / `s` / `esc` once it failed. `false`: no
    /// loading screen there.
    pub(in crate::client::shell) fn route_project_up_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) -> bool {
        let Some(index) = self.focused_project_up_index() else {
            return false;
        };
        if key.kind == crossterm::event::KeyEventKind::Release
            || !matches!(self.project_ups[index].status, ProjectUpStatus::Failed(_))
            || key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return true;
        }
        if let ProjectPhase::Cloning { url } = self.project_ups[index].phase.clone() {
            match key.code {
                KeyCode::Char('r') => {
                    let up = &mut self.project_ups[index];
                    up.status = ProjectUpStatus::Running;
                    up.progress.clear();
                    up.started = std::time::Instant::now();
                    let id = up.id;
                    self.start_jonggrang(
                        "/".to_owned(),
                        super::clone_args(&url),
                        super::super::super::jonggrang::JonggrangPurpose::ProjectClone { id },
                        outcome,
                    );
                }
                KeyCode::Char('e') => {
                    let up = self.project_ups.remove(index);
                    if let Placeholder::Created(placeholder) = up.placeholder {
                        self.close_workspace(placeholder, outcome);
                    }
                    self.open_project_picker(outcome);
                    if let Some(ClientShellOverlay::ProjectPicker(picker)) = self.overlay.as_mut() {
                        picker.open_clone(&url);
                    }
                    self.tick_project_picker(std::time::Instant::now(), outcome);
                }
                KeyCode::Esc => {
                    let up = self.project_ups.remove(index);
                    if let Placeholder::Created(placeholder) = up.placeholder {
                        self.close_workspace(placeholder, outcome);
                    }
                }
                _ => return true,
            }
            outcome.repaint = true;
            return true;
        }
        match key.code {
            KeyCode::Char('r') => {
                let up = &mut self.project_ups[index];
                up.status = ProjectUpStatus::Running;
                up.progress.clear();
                up.started = std::time::Instant::now();
                let (id, dir, session) = (up.id, up.dir.clone(), up.session.clone());
                self.start_jonggrang(
                    dir,
                    up_args(&session),
                    super::super::super::jonggrang::JonggrangPurpose::ProjectUp { id },
                    outcome,
                );
            }
            KeyCode::Char('s') => {
                self.project_ups.remove(index);
            }
            KeyCode::Esc => {
                let up = self.project_ups.remove(index);
                if let Placeholder::Created(placeholder) = up.placeholder {
                    self.close_workspace(placeholder, outcome);
                }
            }
            _ => return true,
        }
        outcome.repaint = true;
        true
    }
}
