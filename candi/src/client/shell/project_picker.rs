//! "Open project": the picker a new workspace opens (`new_workspace_picker`).
//!
//! It lists the recent jonggrang projects (`jonggrang --json projects`, run
//! on the server through `jonggrang.exec` like every other jonggrang
//! command), then three fixed rows: "Browse folder…" (type a path, tab
//! completes directories), "New project…" (name + parent, creates the folder
//! and runs `git init`) and "Empty shell" (the old new-workspace behaviour).
//! The picker ends at a [`PickerAction`]; [`ClientShellState::run_picker_action`]
//! carries it out: a project starts its team with `jonggrang up` (`up.rs`).
//!
//! Recent and the new space's directory are on the server; Browse and New
//! project read and create folders on the client's own filesystem. When the
//! two differ (a client of `jonggrang attach --remote`, or another machine
//! picked in the sidebar) Browse and New project are hidden.

use super::*;
use std::path::{Path, PathBuf};

/// What the picker chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum PickerAction {
    /// A recent project or a browsed folder.
    OpenProject { path: PathBuf },
    /// A folder the picker just created (and ran `git init` in).
    NewProject { path: PathBuf },
    /// A recent project whose team runs in this candi session: its space.
    FocusWorkspace { workspace: String },
    /// A recent project whose team runs in another candi session, confirmed:
    /// switch this client to that session.
    SwitchSession { session: String, path: PathBuf },
    /// The same project, `m` "move it here": move its team from its session
    /// into this one (`jonggrang session move`, after the plan).
    MoveHere { path: PathBuf },
    /// Today's new workspace: a shell, after the name prompt when
    /// `prompt_new_workspace_name` is on.
    EmptyShell,
}

/// One row of `jonggrang --json projects`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct RecentProject {
    pub(in crate::client::shell) path: String,
    pub(in crate::client::shell) name: String,
    pub(in crate::client::shell) running: bool,
    /// The live candi session the project's team runs in.
    pub(in crate::client::shell) session: Option<String>,
    /// The workspace id of the running team in that session.
    pub(in crate::client::shell) workspace: Option<String>,
}

impl RecentProject {
    /// `running`, `running in session X`, or nothing.
    pub(in crate::client::shell) fn status(&self) -> Option<String> {
        if !self.running {
            return None;
        }
        Some(match self.session.as_deref() {
            Some(session) if !session.is_empty() => format!("running in session {session}"),
            _ => "running".to_owned(),
        })
    }

    /// [`Self::status`] in at most `max` columns: whole when it fits, else
    /// `running: <session>` with the session name cut in the middle, else
    /// `running` (always shown, even past `max`: the state must stay visible).
    pub(in crate::client::shell) fn status_fitted(&self, max: usize) -> Option<String> {
        let full = self.status()?;
        if width(&full) <= max {
            return Some(full);
        }
        let short = "running";
        if let Some(session) = self.session.as_deref().filter(|s| !s.is_empty()) {
            let prefix = "running: ";
            // Only worth it when a few columns of the name remain.
            if max >= width(prefix) + 4 {
                return Some(format!(
                    "{prefix}{}",
                    cut_middle(session, max - width(prefix))
                ));
            }
        }
        Some(short.to_owned())
    }
}

fn width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// The longest prefix (or, with `chars` reversed, suffix) of at most `max` columns.
fn take_width(chars: impl Iterator<Item = char>, max: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for ch in chars {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > max {
            break;
        }
        out.push(ch);
        used += w;
    }
    out
}

/// `text` in at most `max` columns, its middle replaced by "…".
fn cut_middle(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    if max <= 1 {
        return "…".repeat(max);
    }
    let keep = max - 1;
    let head = take_width(text.chars(), keep - keep / 2);
    let tail: String = take_width(text.chars().rev(), keep / 2)
        .chars()
        .rev()
        .collect();
    format!("{head}…{tail}")
}

/// A path in at most `max` columns: whole when it fits, else its middle
/// components replaced by "…" so the start (`~/`, `/srv`) and the last
/// components stay readable, e.g. `~/src/…/deep/project`. When not even the
/// first and last component fit, the text is cut in the middle instead.
pub(in crate::client::shell) fn truncate_path(path: &str, max: usize) -> String {
    if width(path) <= max {
        return path.to_owned();
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 3 {
        return cut_middle(path, max);
    }
    // parts[..head] + "…" + parts[tail..]; grow the tail first, then the head.
    let joined = |head: usize, tail: usize| {
        let mut shown: Vec<&str> = parts[..head].to_vec();
        shown.push("…");
        shown.extend_from_slice(&parts[tail..]);
        shown.join("/")
    };
    let (mut head, mut tail) = (1, parts.len() - 1);
    // An absolute path starts with an empty part: keep its first name too.
    if parts[0].is_empty() && head + 1 < tail {
        head += 1;
    }
    if width(&joined(head, tail)) > max {
        head = 1;
        if width(&joined(head, tail)) > max {
            return cut_middle(path, max);
        }
    }
    loop {
        let mut grew = false;
        if head < tail - 1 && width(&joined(head, tail - 1)) <= max {
            tail -= 1;
            grew = true;
        }
        if head + 1 < tail && width(&joined(head + 1, tail)) <= max {
            head += 1;
            grew = true;
        }
        if !grew {
            break;
        }
    }
    joined(head, tail)
}

/// Where the Recent list stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum RecentState {
    /// `jonggrang --json projects` is running.
    Loading,
    Loaded(Vec<RecentProject>),
    /// No jonggrang (plain candi, binary missing, command failed): no Recent.
    Unavailable,
}

/// The fixed rows under Recent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum FixedRow {
    Browse,
    NewProject,
    EmptyShell,
}

impl FixedRow {
    pub(in crate::client::shell) const ALL: [FixedRow; 3] =
        [FixedRow::Browse, FixedRow::NewProject, FixedRow::EmptyShell];

    pub(in crate::client::shell) fn label(self) -> &'static str {
        match self {
            FixedRow::Browse => "Browse folder…",
            FixedRow::NewProject => "New project…",
            FixedRow::EmptyShell => "Empty shell",
        }
    }
}

/// A selectable row of the list view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum PickerRow {
    /// Index into the loaded recent projects.
    Recent(usize),
    Fixed(FixedRow),
}

/// Which field of "New project…" has the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum NewField {
    Name,
    Parent,
}

#[derive(Debug)]
pub(in crate::client::shell) enum PickerView {
    List,
    Browse {
        input: TextEditor,
        /// Directories matching `input` (with a trailing `/`).
        matches: Vec<String>,
        /// A match picked with ↑↓ (`None`: ↵ takes the typed path).
        selected: Option<usize>,
    },
    New {
        name: TextEditor,
        parent: TextEditor,
        focus: NewField,
    },
    /// "<name> is already running in session X. Open it?"
    ConfirmSwitch {
        name: String,
        session: String,
        path: PathBuf,
    },
}

#[derive(Debug)]
pub(in crate::client::shell) struct ProjectPickerOverlay {
    pub(in crate::client::shell) filter: TextEditor,
    pub(in crate::client::shell) recent: RecentState,
    /// Index into [`Self::rows`].
    pub(in crate::client::shell) selected: usize,
    pub(in crate::client::shell) view: PickerView,
    /// The last error (bad path, folder exists…), shown under the input.
    pub(in crate::client::shell) error: Option<String>,
    /// Where Browse starts and `~` points.
    pub(in crate::client::shell) home: PathBuf,
    /// The candi session this client is in (case a / b of a running project).
    pub(in crate::client::shell) session: String,
    /// The client's filesystem is the server's: Browse and New project are
    /// offered.
    pub(in crate::client::shell) local_files: bool,
}

impl ProjectPickerOverlay {
    pub(in crate::client::shell) fn new(home: PathBuf, recent: RecentState) -> Self {
        Self {
            filter: TextEditor::default(),
            recent,
            selected: 0,
            view: PickerView::List,
            error: None,
            home,
            session: crate::session::DEFAULT_SESSION_NAME.to_owned(),
            local_files: true,
        }
    }

    fn recent_projects(&self) -> &[RecentProject] {
        match &self.recent {
            RecentState::Loaded(rows) => rows,
            _ => &[],
        }
    }

    /// The list view's rows: recent projects matching the filter, then the
    /// fixed rows (always shown; Browse and New project only when the
    /// client's files are the server's).
    pub(in crate::client::shell) fn rows(&self) -> Vec<PickerRow> {
        let mut rows: Vec<PickerRow> = filter_recent(self.recent_projects(), &self.filter)
            .into_iter()
            .map(PickerRow::Recent)
            .collect();
        rows.extend(
            FixedRow::ALL
                .into_iter()
                .filter(|row| self.local_files || *row == FixedRow::EmptyShell)
                .map(PickerRow::Fixed),
        );
        rows
    }

    /// ↵ on a recent project: focus its space (running here), ask before
    /// switching session (running in another one), or start it.
    fn choose_recent(&mut self, index: usize) -> KeyResult {
        let Some(project) = self.recent_row(index).cloned() else {
            return KeyResult::Ignored;
        };
        let path = PathBuf::from(&project.path);
        let session = project.session.filter(|s| !s.is_empty());
        match (project.running, session) {
            (true, Some(session)) if session == self.session => match project.workspace {
                Some(workspace) => KeyResult::Done(PickerAction::FocusWorkspace { workspace }),
                // `up` focuses the running team's space itself.
                None => KeyResult::Done(PickerAction::OpenProject { path }),
            },
            (true, Some(session)) => {
                self.view = PickerView::ConfirmSwitch {
                    name: project.name,
                    session,
                    path,
                };
                self.error = None;
                KeyResult::Repaint
            }
            _ => KeyResult::Done(PickerAction::OpenProject { path }),
        }
    }

    pub(in crate::client::shell) fn recent_row(&self, index: usize) -> Option<&RecentProject> {
        self.recent_projects().get(index)
    }

    fn clamp_selection(&mut self) {
        let len = self.rows().len();
        self.selected = self.selected.min(len.saturating_sub(1));
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.rows().len();
        if len == 0 {
            return;
        }
        self.selected = (self.selected as isize + delta).rem_euclid(len as isize) as usize;
    }

    /// The recent projects arrived (or jonggrang is not available).
    pub(in crate::client::shell) fn set_recent(&mut self, recent: RecentState) {
        let row = self.rows().get(self.selected).copied();
        self.recent = recent;
        // Keep the cursor on the fixed row it was on; otherwise the top row.
        self.selected = match row {
            Some(PickerRow::Fixed(fixed)) if self.selected != 0 => self
                .rows()
                .iter()
                .position(|r| *r == PickerRow::Fixed(fixed))
                .unwrap_or(0),
            _ => 0,
        };
    }

    fn open_browse(&mut self) {
        let start = with_trailing_slash(&self.home.to_string_lossy());
        let matches = dir_matches(&start, &self.home);
        self.view = PickerView::Browse {
            input: TextEditor::new(&start, false),
            matches,
            selected: None,
        };
        self.error = None;
    }

    fn open_new(&mut self) {
        let parent = default_parent(self.recent_projects(), &self.home);
        self.view = PickerView::New {
            name: TextEditor::default(),
            parent: TextEditor::new(&parent.to_string_lossy(), false),
            focus: NewField::Name,
        };
        self.error = None;
    }

    /// One key. `Some(action)`: the picker is done; `Err(())`: esc in the
    /// list view, cancel.
    pub(in crate::client::shell) fn handle_key(
        &mut self,
        key: &crate::input::TerminalKey,
    ) -> KeyResult {
        if key.kind == crossterm::event::KeyEventKind::Release {
            return KeyResult::Ignored;
        }
        match &mut self.view {
            PickerView::List => self.list_key(key),
            PickerView::Browse { .. } => self.browse_key(key),
            PickerView::New { .. } => self.new_key(key),
            PickerView::ConfirmSwitch { session, path, .. } => match key.code {
                KeyCode::Esc => {
                    self.view = PickerView::List;
                    KeyResult::Repaint
                }
                KeyCode::Enter => KeyResult::Done(PickerAction::SwitchSession {
                    session: session.clone(),
                    path: path.clone(),
                }),
                KeyCode::Char('m') => {
                    KeyResult::Done(PickerAction::MoveHere { path: path.clone() })
                }
                _ => KeyResult::Ignored,
            },
        }
    }

    fn list_key(&mut self, key: &crate::input::TerminalKey) -> KeyResult {
        match key.code {
            KeyCode::Esc => return KeyResult::Cancel,
            KeyCode::Up => {
                self.move_selection(-1);
                return KeyResult::Repaint;
            }
            KeyCode::Down | KeyCode::Tab => {
                self.move_selection(1);
                return KeyResult::Repaint;
            }
            KeyCode::BackTab => {
                self.move_selection(-1);
                return KeyResult::Repaint;
            }
            KeyCode::Enter => {
                return match self.rows().get(self.selected).copied() {
                    Some(PickerRow::Recent(index)) => self.choose_recent(index),
                    Some(PickerRow::Fixed(FixedRow::Browse)) => {
                        self.open_browse();
                        KeyResult::Repaint
                    }
                    Some(PickerRow::Fixed(FixedRow::NewProject)) => {
                        self.open_new();
                        KeyResult::Repaint
                    }
                    Some(PickerRow::Fixed(FixedRow::EmptyShell)) => {
                        KeyResult::Done(PickerAction::EmptyShell)
                    }
                    None => KeyResult::Ignored,
                };
            }
            _ => {}
        }
        if self.filter.handle_key(key) == Some(true) {
            self.selected = 0;
            self.clamp_selection();
        }
        KeyResult::Repaint
    }

    fn browse_key(&mut self, key: &crate::input::TerminalKey) -> KeyResult {
        let home = self.home.clone();
        let PickerView::Browse {
            input,
            matches,
            selected,
        } = &mut self.view
        else {
            return KeyResult::Ignored;
        };
        match key.code {
            KeyCode::Esc => {
                self.view = PickerView::List;
                self.error = None;
                return KeyResult::Repaint;
            }
            KeyCode::Up | KeyCode::Down => {
                if !matches.is_empty() {
                    let len = matches.len() as isize;
                    let delta = if key.code == KeyCode::Up { -1 } else { 1 };
                    *selected = Some(match *selected {
                        None if delta < 0 => matches.len() - 1,
                        None => 0,
                        Some(at) => (at as isize + delta).rem_euclid(len) as usize,
                    });
                }
                return KeyResult::Repaint;
            }
            KeyCode::Tab => {
                let typed = match selected.take() {
                    Some(at) => matches[at].clone(),
                    None => complete_dir(input.as_str(), matches),
                };
                *input = TextEditor::new(&typed, false);
                *matches = dir_matches(&typed, &home);
                self.error = None;
                return KeyResult::Repaint;
            }
            KeyCode::Enter => {
                let typed = match *selected {
                    Some(at) => matches[at].clone(),
                    None => input.as_str().to_owned(),
                };
                return match resolve_dir(&typed, &home) {
                    Ok(path) => KeyResult::Done(PickerAction::OpenProject { path }),
                    Err(error) => {
                        self.error = Some(error);
                        KeyResult::Repaint
                    }
                };
            }
            _ => {}
        }
        if input.handle_key(key) == Some(true) {
            *matches = dir_matches(input.as_str(), &home);
            *selected = None;
            self.error = None;
        }
        KeyResult::Repaint
    }

    fn new_key(&mut self, key: &crate::input::TerminalKey) -> KeyResult {
        let home = self.home.clone();
        let PickerView::New {
            name,
            parent,
            focus,
        } = &mut self.view
        else {
            return KeyResult::Ignored;
        };
        match key.code {
            KeyCode::Esc => {
                self.view = PickerView::List;
                self.error = None;
                return KeyResult::Repaint;
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                *focus = match focus {
                    NewField::Name => NewField::Parent,
                    NewField::Parent => NewField::Name,
                };
                return KeyResult::Repaint;
            }
            KeyCode::Enter => {
                let result = new_project_path(name.as_str(), parent.as_str(), &home)
                    .and_then(|path| create_project(&path).map(|()| path));
                return match result {
                    Ok(path) => KeyResult::Done(PickerAction::NewProject { path }),
                    Err(error) => {
                        self.error = Some(error);
                        KeyResult::Repaint
                    }
                };
            }
            _ => {}
        }
        let field = match focus {
            NewField::Name => name,
            NewField::Parent => parent,
        };
        if field.handle_key(key) == Some(true) {
            self.error = None;
        }
        KeyResult::Repaint
    }

    /// Pasted or composed text goes to the focused input.
    pub(in crate::client::shell) fn insert_text(&mut self, text: &str) {
        let home = self.home.clone();
        match &mut self.view {
            PickerView::List => {
                if self.filter.insert(text) {
                    self.selected = 0;
                }
            }
            PickerView::Browse {
                input,
                matches,
                selected,
            } => {
                if input.insert(text) {
                    *matches = dir_matches(input.as_str(), &home);
                    *selected = None;
                }
            }
            PickerView::New {
                name,
                parent,
                focus,
            } => {
                match focus {
                    NewField::Name => name.insert(text),
                    NewField::Parent => parent.insert(text),
                };
            }
            PickerView::ConfirmSwitch { .. } => {}
        }
        self.error = None;
    }
}

/// How a key ended in the picker.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::client::shell) enum KeyResult {
    Ignored,
    Repaint,
    Cancel,
    Done(PickerAction),
}

/// Indices of the recent projects whose name or path contains every word of
/// `filter` (case-insensitive), in their order.
pub(in crate::client::shell) fn filter_recent(
    projects: &[RecentProject],
    filter: &str,
) -> Vec<usize> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    projects
        .iter()
        .enumerate()
        .filter(|(_, project)| {
            let hay = format!("{} {}", project.name, project.path).to_lowercase();
            words.iter().all(|word| hay.contains(word.as_str()))
        })
        .map(|(index, _)| index)
        .collect()
}

/// `jonggrang --json projects`: `{"projects":[{path, name, running,
/// session, …}]}`, newest first. `None` when it is not that shape.
pub(in crate::client::shell) fn parse_projects(stdout: &str) -> Option<Vec<RecentProject>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let rows = value.get("projects")?.as_array()?;
    Some(
        rows.iter()
            .filter_map(|row| {
                let path = row.get("path")?.as_str()?.to_owned();
                if path.is_empty() {
                    return None;
                }
                let name = row
                    .get("name")
                    .and_then(|name| name.as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        Path::new(&path)
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.clone())
                    });
                Some(RecentProject {
                    name,
                    running: row
                        .get("running")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    session: row
                        .get("session")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                    workspace: row
                        .get("workspace")
                        .and_then(|v| v.as_str())
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned),
                    path,
                })
            })
            .collect(),
    )
}

/// The arguments of the Recent query (allowed by `jonggrang_exec_allowed`).
pub(in crate::client::shell) fn projects_args() -> Vec<String> {
    vec!["--json".to_owned(), "projects".to_owned()]
}

/// The client's home directory (`/` when `HOME` is unset).
pub(in crate::client::shell) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn with_trailing_slash(path: &str) -> String {
    if path.ends_with('/') {
        path.to_owned()
    } else {
        format!("{path}/")
    }
}

/// `~` and `~/…` written out with `home`.
pub(in crate::client::shell) fn expand_home(typed: &str, home: &Path) -> PathBuf {
    if typed == "~" {
        return home.to_path_buf();
    }
    match typed.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(typed),
    }
}

/// The directories a typed path can complete to: the subdirectories of its
/// parent part whose names start with its last part, sorted, each written
/// the way it was typed (a leading `~` stays) with a trailing `/`. Hidden
/// directories show only when the last part starts with `.`.
pub(in crate::client::shell) fn dir_matches(typed: &str, home: &Path) -> Vec<String> {
    let (dir_part, prefix) = match typed.rfind('/') {
        Some(at) => (&typed[..=at], &typed[at + 1..]),
        None if typed == "~" => return vec!["~/".to_owned()],
        None => return Vec::new(),
    };
    let dir = expand_home(dir_part, home);
    if !dir.is_absolute() {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(prefix))
        .filter(|name| prefix.starts_with('.') || !name.starts_with('.'))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| format!("{dir_part}{name}/"))
        .collect()
}

/// Tab: the longest common prefix of the matches (at least what was typed);
/// the typed text when nothing matches.
pub(in crate::client::shell) fn complete_dir(typed: &str, matches: &[String]) -> String {
    let Some(first) = matches.first() else {
        return typed.to_owned();
    };
    let mut common = first.as_str();
    for other in &matches[1..] {
        let shared = common
            .char_indices()
            .zip(other.chars())
            .take_while(|((_, a), b)| a == b)
            .last()
            .map(|((at, ch), _)| at + ch.len_utf8())
            .unwrap_or(0);
        common = &common[..shared];
    }
    if common.len() >= typed.len() {
        common.to_owned()
    } else {
        typed.to_owned()
    }
}

/// ↵ in Browse: the typed path, if it is an existing directory.
pub(in crate::client::shell) fn resolve_dir(typed: &str, home: &Path) -> Result<PathBuf, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("type a folder".to_owned());
    }
    let mut path = expand_home(typed, home);
    if !path.is_absolute() {
        path = home.join(path);
    }
    let path = normalize(&path);
    if path.is_dir() {
        Ok(path)
    } else {
        Err(format!("{} is not a folder", path.display()))
    }
}

/// `path` without `.` parts and trailing slashes (`..` is kept: the
/// filesystem resolves it).
fn normalize(path: &Path) -> PathBuf {
    path.components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .collect()
}

/// "New project…"'s default parent: the parent of the most recent project,
/// else `home`.
pub(in crate::client::shell) fn default_parent(recent: &[RecentProject], home: &Path) -> PathBuf {
    recent
        .first()
        .and_then(|project| Path::new(&project.path).parent())
        .filter(|parent| parent.is_absolute() && parent.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.to_path_buf())
}

/// "New project…": the folder `name` in `parent`, checked before anything
/// is created.
pub(in crate::client::shell) fn new_project_path(
    name: &str,
    parent: &str,
    home: &Path,
) -> Result<PathBuf, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("type a project name".to_owned());
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err("a project name is one folder name (no `/`)".to_owned());
    }
    if name.starts_with('-') {
        return Err("a project name cannot start with `-`".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Err("a project name cannot hold control characters".to_owned());
    }
    let parent = parent.trim();
    if parent.is_empty() {
        return Err("type the folder to create it in".to_owned());
    }
    let parent = expand_home(parent, home);
    if !parent.is_absolute() {
        return Err(format!("{} is not an absolute path", parent.display()));
    }
    let parent = normalize(&parent);
    if !parent.is_dir() {
        return Err(format!("{} is not a folder", parent.display()));
    }
    let path = parent.join(name);
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    Ok(path)
}

/// Create the project folder and run `git init` in it. A missing or failing
/// git leaves the folder (an error only when the folder itself fails).
pub(in crate::client::shell) fn create_project(path: &Path) -> Result<(), String> {
    std::fs::create_dir(path).map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    let _ = std::process::Command::new("git")
        .arg("init")
        .arg("--quiet")
        .current_dir(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Ok(())
}

impl ClientShellState {
    /// The new-workspace action: the picker, or (`new_workspace_picker =
    /// false`) the old behaviour.
    pub(in crate::client::shell) fn new_workspace(&mut self, outcome: &mut ClientShellInput) {
        if self.config.new_workspace_picker {
            self.open_project_picker(outcome);
        } else {
            self.new_empty_workspace(outcome);
        }
        outcome.repaint = true;
    }

    /// Exactly the new workspace candi always made: the name prompt when
    /// `prompt_new_workspace_name` is on, else a shell at once.
    pub(in crate::client::shell) fn new_empty_workspace(&mut self, outcome: &mut ClientShellInput) {
        if self.config.prompt_new_workspace_name {
            self.open_new_workspace_overlay();
        } else {
            self.push_endpoint_method(
                crate::api::schema::Method::WorkspaceCreate(
                    crate::api::schema::WorkspaceCreateParams {
                        source_workspace_id: self.workspace_action_id(),
                        cwd: None,
                        focus: true,
                        label: None,
                        env: Default::default(),
                        worktree: false,
                    },
                ),
                outcome,
            );
        }
        outcome.repaint = true;
    }

    /// Open the picker and ask the server for the recent projects.
    pub(in crate::client::shell) fn open_project_picker(&mut self, outcome: &mut ClientShellInput) {
        let method =
            crate::api::schema::Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
                root: "/".to_owned(),
                args: projects_args(),
            });
        // Another machine picked in the sidebar: this client's session means
        // nothing there, and its files are not the server's.
        let local_endpoint = self.active_endpoint_id.is_local();
        let can_ask = local_endpoint
            && self.endpoint_is_online(&self.active_endpoint_id)
            && self.supports_endpoint_method(&method);
        let recent = if can_ask {
            RecentState::Loading
        } else {
            RecentState::Unavailable
        };
        let mut picker = ProjectPickerOverlay::new(home_dir(), recent);
        picker.session = crate::client::session_switch::current_session_name();
        picker.local_files = local_endpoint && !self.remote_client;
        self.overlay = Some(ClientShellOverlay::ProjectPicker(Box::new(picker)));
        if can_ask {
            self.start_jonggrang(
                "/".to_owned(),
                projects_args(),
                super::super::jonggrang::JonggrangPurpose::Projects,
                outcome,
            );
        }
        outcome.repaint = true;
    }

    /// The Recent query ended: `Some(rows)`, or `None` when jonggrang is not
    /// available. Returns whether to repaint.
    pub(in crate::client::shell) fn store_recent_projects(
        &mut self,
        rows: Option<Vec<RecentProject>>,
    ) -> bool {
        let Some(ClientShellOverlay::ProjectPicker(picker)) = self.overlay.as_mut() else {
            return false;
        };
        if picker.recent != RecentState::Loading {
            return false;
        }
        picker.set_recent(match rows {
            Some(rows) => RecentState::Loaded(rows),
            None => RecentState::Unavailable,
        });
        true
    }

    /// A key while the picker is open.
    pub(in crate::client::shell) fn route_project_picker_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) {
        let Some(ClientShellOverlay::ProjectPicker(picker)) = self.overlay.as_mut() else {
            return;
        };
        match picker.handle_key(key) {
            KeyResult::Ignored => {}
            KeyResult::Repaint => outcome.repaint = true,
            KeyResult::Cancel => {
                self.overlay = None;
                outcome.repaint = true;
            }
            KeyResult::Done(action) => {
                self.overlay = None;
                self.run_picker_action(action, outcome);
            }
        }
    }

    /// Carry out what the picker chose.
    pub(in crate::client::shell) fn run_picker_action(
        &mut self,
        action: PickerAction,
        outcome: &mut ClientShellInput,
    ) {
        match action {
            PickerAction::OpenProject { path } | PickerAction::NewProject { path } => {
                self.start_project_up(path, outcome);
            }
            PickerAction::FocusWorkspace { workspace } => {
                self.push_endpoint_method(
                    crate::api::schema::Method::WorkspaceFocus(
                        crate::api::schema::WorkspaceTarget {
                            workspace_id: workspace,
                        },
                    ),
                    outcome,
                );
            }
            PickerAction::SwitchSession { session, path } => {
                self.switch_to_project_session(session, path, outcome);
            }
            PickerAction::MoveHere { path } => {
                let here = crate::client::session_switch::current_session_name();
                let root = path.to_string_lossy().into_owned();
                self.preview_move_session(root, &here, outcome);
            }
            PickerAction::EmptyShell => self.new_empty_workspace(outcome),
        }
        outcome.repaint = true;
    }
}

#[path = "project_picker/up.rs"]
pub(in crate::client::shell) mod up;

#[cfg(test)]
#[path = "project_picker/tests.rs"]
mod tests;
