//! "Open project": the picker a new workspace opens (`new_workspace_picker`).
//!
//! It lists the recent jonggrang projects (`jonggrang --json projects`, run
//! on the server through `jonggrang.exec` like every other jonggrang
//! command), then three fixed rows: "Browse folder…" (type a path, tab
//! completes directories), "New project…" (name + parent, creates the folder
//! and runs `git init`), "Clone from git…" (a repository URL, cloned into the
//! clone folder on the server, then started like a stopped project) and
//! "Empty shell" (the old new-workspace behaviour).
//! The picker ends at a [`PickerAction`]; [`ClientShellState::run_picker_action`]
//! carries it out: a project starts its team with `jonggrang up` (`up.rs`).
//!
//! Everything happens on the server, where the team runs, for a local client
//! and a client of `jonggrang attach --remote` alike: Browse's completion
//! asks `jonggrang --json projects ls <dir> [--prefix=…]` (debounced while
//! typing, answers reused while the typed name only grows) and ↵ checks the
//! folder the same way; New project asks `jonggrang --json projects dir`
//! (the server's projects folder, ~/workspaces unless set: the parent it
//! shows) and runs `jonggrang --json projects new [<parent>] <name>`, which
//! creates the folder and runs `git init` (no parent: in that folder). Paths are
//! typed as the server sees them (`~` is the server's home). Browse and New
//! project are hidden only when the endpoint cannot run jonggrang (another
//! machine picked in the sidebar, an old server, the Recent query failed).

use super::*;
use std::path::{Path, PathBuf};

/// What the picker chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum PickerAction {
    /// A recent project or a browsed folder.
    OpenProject { path: PathBuf },
    /// A folder the picker just created (and ran `git init` in).
    NewProject { path: PathBuf },
    /// "Clone from git…": clone `url` on the server (`projects clone`),
    /// then start it; `name` is the expected folder name (the title of the
    /// loading space until the server names it).
    CloneRepo { url: String, name: String },
    /// "Clone from git…" for a repository already cloned in the clone
    /// folder: open that clone (with a one-line notice).
    OpenExistingClone { path: PathBuf },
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
    Clone,
    EmptyShell,
}

impl FixedRow {
    pub(in crate::client::shell) const ALL: [FixedRow; 4] = [
        FixedRow::Browse,
        FixedRow::NewProject,
        FixedRow::Clone,
        FixedRow::EmptyShell,
    ];

    pub(in crate::client::shell) fn label(self) -> &'static str {
        match self {
            FixedRow::Browse => "Browse folder…",
            FixedRow::NewProject => "New project…",
            FixedRow::Clone => "Clone from git…",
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
        /// The last `projects ls` answer the matches come from.
        listing: Option<Listing>,
    },
    New {
        name: TextEditor,
        parent: TextEditor,
        focus: NewField,
        /// The parent was typed in: ↵ sends it. Untouched, it shows the
        /// server's projects folder and ↵ leaves it out (the server picks
        /// that folder and creates it when missing).
        parent_edited: bool,
    },
    /// "Clone from git…": the repository URL, and where the server says it
    /// would land (`projects clone --dry-run`, asked while typing).
    Clone {
        input: TextEditor,
        /// The server's plan for the URL typed when it was asked.
        plan: Option<ClonePlan>,
    },
    /// "<name> is already running in session X. Open it?"
    ConfirmSwitch {
        name: String,
        session: String,
        path: PathBuf,
    },
}

/// One `jonggrang --json projects ls` answer: the folders of `dir_part`
/// (as typed, with its trailing `/`) whose names start with `prefix`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct Listing {
    pub(in crate::client::shell) dir_part: String,
    pub(in crate::client::shell) prefix: String,
    pub(in crate::client::shell) names: Vec<String>,
    /// The server cut the list: a longer prefix must ask again.
    pub(in crate::client::shell) truncated: bool,
}

/// `projects clone URL --dry-run`'s answer for the URL `url` (as typed,
/// trimmed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct ClonePlan {
    pub(in crate::client::shell) url: String,
    /// The folder it would clone into (or the clone already there).
    pub(in crate::client::shell) path: String,
    pub(in crate::client::shell) name: String,
    /// A clone of the same remote is already there: ↵ opens it.
    pub(in crate::client::shell) existing: bool,
}

/// A `projects ls|new` request of the picker (`JonggrangPurpose::PickerFiles`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FilesQuery {
    /// Browse's completion for the folder `dir_part` and name `prefix`.
    List {
        seq: u64,
        dir_part: String,
        prefix: String,
    },
    /// ↵ in Browse: is the typed path a folder? Then open it.
    Open { seq: u64 },
    /// ↵ in New project: create the folder.
    Create { seq: u64 },
    /// Clone from git: where would `url` land (`projects clone --dry-run`).
    ClonePlan { seq: u64, url: String },
    /// New project: the server's projects folder (`projects dir`).
    ProjectsDir { seq: u64 },
}

impl FilesQuery {
    fn seq(&self) -> u64 {
        match self {
            FilesQuery::List { seq, .. }
            | FilesQuery::Open { seq }
            | FilesQuery::Create { seq }
            | FilesQuery::ProjectsDir { seq }
            | FilesQuery::ClonePlan { seq, .. } => *seq,
        }
    }
}

/// Typing in Browse waits this long before asking the server again.
pub(in crate::client::shell) const BROWSE_DEBOUNCE: std::time::Duration =
    std::time::Duration::from_millis(150);

#[derive(Debug)]
pub(in crate::client::shell) struct ProjectPickerOverlay {
    pub(in crate::client::shell) filter: TextEditor,
    pub(in crate::client::shell) recent: RecentState,
    /// Index into [`Self::rows`].
    pub(in crate::client::shell) selected: usize,
    pub(in crate::client::shell) view: PickerView,
    /// The last error (bad path, folder exists…), shown under the input.
    pub(in crate::client::shell) error: Option<String>,
    /// The home directory paths are shortened with: the client's until a
    /// `projects ls` answer names the server's.
    pub(in crate::client::shell) home: PathBuf,
    /// The candi session this client is in (case a / b of a running project).
    pub(in crate::client::shell) session: String,
    /// The next `projects ls|new` to send (its args) and when.
    pub(in crate::client::shell) outbox: Option<(FilesQuery, Vec<String>, std::time::Instant)>,
    /// The `projects ls|new` sent and not answered yet (older answers are
    /// dropped).
    pub(in crate::client::shell) pending: Option<FilesQuery>,
    /// "Opening…" / "Creating…" while ↵ waits for the server.
    pub(in crate::client::shell) busy: Option<&'static str>,
    /// The server's projects folder (clone and New project), from the last
    /// `projects dir` or `projects clone --dry-run`.
    pub(in crate::client::shell) clone_dir: Option<String>,
    /// The server's host name, from the same answer.
    pub(in crate::client::shell) host: Option<String>,
    /// This client is `jonggrang attach --remote`: the server is another
    /// machine (Clone from git… names its host).
    pub(in crate::client::shell) remote_client: bool,
    next_seq: u64,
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
            outbox: None,
            pending: None,
            busy: None,
            clone_dir: None,
            host: None,
            remote_client: false,
            next_seq: 0,
        }
    }

    fn seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    /// Browse and New project run `jonggrang projects ls|new` on the server:
    /// offered unless jonggrang is unavailable there.
    pub(in crate::client::shell) fn can_browse(&self) -> bool {
        self.recent != RecentState::Unavailable
    }

    fn recent_projects(&self) -> &[RecentProject] {
        match &self.recent {
            RecentState::Loaded(rows) => rows,
            _ => &[],
        }
    }

    /// The list view's rows: recent projects matching the filter, then the
    /// fixed rows (always shown; Browse and New project only when
    /// [`Self::can_browse`]).
    pub(in crate::client::shell) fn rows(&self) -> Vec<PickerRow> {
        let mut rows: Vec<PickerRow> = filter_recent(self.recent_projects(), &self.filter)
            .into_iter()
            .map(PickerRow::Recent)
            .collect();
        rows.extend(
            FixedRow::ALL
                .into_iter()
                .filter(|row| self.can_browse() || *row == FixedRow::EmptyShell)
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

    /// Browse starts in the server's home (`~/`, expanded there).
    fn open_browse(&mut self) {
        self.view = PickerView::Browse {
            input: TextEditor::new("~/", false),
            matches: Vec::new(),
            selected: None,
            listing: None,
        };
        self.error = None;
        self.busy = None;
        self.browse_changed(std::time::Duration::ZERO);
    }

    /// "New project…": the parent shows the server's projects folder (the
    /// last one known, else `~/workspaces`) and asks the server for it.
    fn open_new(&mut self) {
        let parent = self.projects_dir_shown();
        self.view = PickerView::New {
            name: TextEditor::default(),
            parent: TextEditor::new(&parent, false),
            focus: NewField::Name,
            parent_edited: false,
        };
        self.error = None;
        self.busy = None;
        let query = FilesQuery::ProjectsDir { seq: self.seq() };
        self.outbox = Some((query, projects_dir_args(), std::time::Instant::now()));
    }

    /// The server's projects folder, `~` for its home (`~/workspaces`
    /// until the server names it).
    fn projects_dir_shown(&self) -> String {
        self.clone_dir
            .as_deref()
            .map(|dir| crate::client::shell::sessions::shorten_home(dir, &self.home))
            .unwrap_or_else(|| "~/workspaces".to_owned())
    }

    /// `projects dir` answered: show the server's folder unless the parent
    /// was typed in.
    pub(in crate::client::shell) fn set_projects_dir(&mut self, answer: ProjectsDirAnswer) {
        if let Some(home) = answer.home.filter(|h| !h.is_empty()) {
            self.home = PathBuf::from(home);
        }
        if answer.host.is_some() {
            self.host = answer.host;
        }
        self.clone_dir = Some(answer.dir);
        let shown = self.projects_dir_shown();
        if let PickerView::New {
            parent,
            parent_edited: false,
            ..
        } = &mut self.view
        {
            *parent = TextEditor::new(&shown, false);
        }
    }

    /// Where the server is, for the dim lines: this machine, or (a client
    /// of `attach --remote`) its host name.
    fn place(&self) -> String {
        match (self.remote_client, self.host.as_deref()) {
            (false, _) => "this machine".to_owned(),
            (true, Some(host)) if !host.is_empty() => host.to_owned(),
            (true, _) => "the server".to_owned(),
        }
    }

    /// New project's dim line: `creates ~/workspaces/<name> on this machine`.
    pub(in crate::client::shell) fn new_hint(&self) -> String {
        let PickerView::New { name, parent, .. } = &self.view else {
            return String::new();
        };
        let name = match name.as_str().trim() {
            "" => "<name>",
            typed => typed,
        };
        let parent = parent.as_str().trim();
        let parent = match parent.trim_end_matches('/') {
            "" if parent.starts_with('/') => "",
            trimmed => trimmed,
        };
        format!("creates {parent}/{name} on {}", self.place())
    }

    /// "Clone from git…": the URL input, prefilled with `url` (`e` edit
    /// from a failed clone).
    pub(in crate::client::shell) fn open_clone(&mut self, url: &str) {
        self.view = PickerView::Clone {
            input: TextEditor::new(url, false),
            plan: None,
        };
        self.error = None;
        self.busy = None;
        self.clone_changed(std::time::Duration::ZERO);
    }

    /// The clone URL changed: ask the server where it would land after
    /// `delay` (nothing to ask for a URL the allowlist refuses).
    fn clone_changed(&mut self, delay: std::time::Duration) {
        let PickerView::Clone { input, .. } = &self.view else {
            return;
        };
        let url = input.as_str().trim().to_owned();
        let args = clone_plan_args(&url);
        if url.is_empty() || !crate::api::schema::jonggrang_exec_allowed(&args) {
            self.outbox = None;
            return;
        }
        let query = FilesQuery::ClonePlan {
            seq: self.seq(),
            url,
        };
        self.outbox = Some((query, args, std::time::Instant::now() + delay));
    }

    /// Where the typed URL would land, for the dim line under the input:
    /// `clones into ~/workspaces/<name> on this machine`.
    pub(in crate::client::shell) fn clone_hint(&self) -> String {
        let PickerView::Clone { input, plan } = &self.view else {
            return String::new();
        };
        let short = |path: &str| crate::client::shell::sessions::shorten_home(path, &self.home);
        let place = self.place();
        let url = input.as_str().trim();
        if let Some(plan) = plan.as_ref().filter(|plan| plan.url == url) {
            if plan.existing {
                return format!(
                    "already cloned in {} on {place}: ↵ opens it",
                    short(&plan.path)
                );
            }
            return format!("clones into {} on {place}", short(&plan.path));
        }
        let dir = self.projects_dir_shown();
        let name = if url.is_empty() {
            "<name>".to_owned()
        } else {
            repo_name(url)
        };
        format!("clones into {dir}/{name} on {place}")
    }

    fn clone_key(&mut self, key: &crate::input::TerminalKey) -> KeyResult {
        let PickerView::Clone { input, plan } = &mut self.view else {
            return KeyResult::Ignored;
        };
        match key.code {
            KeyCode::Esc => {
                self.view = PickerView::List;
                self.error = None;
                self.busy = None;
                self.outbox = None;
                self.pending = None;
                return KeyResult::Repaint;
            }
            KeyCode::Enter => {
                let url = input.as_str().trim().to_owned();
                if url.is_empty() {
                    self.error = Some("type a repository URL or owner/repo".to_owned());
                    return KeyResult::Repaint;
                }
                if !crate::api::schema::jonggrang_exec_allowed(&clone_args(&url)) {
                    self.error = Some(
                        "not a git URL: use https://…, ssh://…, git@host:owner/repo, \
                         file://…, an absolute path or owner/repo"
                            .to_owned(),
                    );
                    return KeyResult::Repaint;
                }
                return match plan.as_ref().filter(|plan| plan.url == url) {
                    Some(plan) if plan.existing => {
                        KeyResult::Done(PickerAction::OpenExistingClone {
                            path: PathBuf::from(&plan.path),
                        })
                    }
                    Some(plan) => KeyResult::Done(PickerAction::CloneRepo {
                        name: plan.name.clone(),
                        url,
                    }),
                    None => KeyResult::Done(PickerAction::CloneRepo {
                        name: repo_name(&url),
                        url,
                    }),
                };
            }
            _ => {}
        }
        if input.handle_key(key) == Some(true) {
            self.error = None;
            self.clone_changed(BROWSE_DEBOUNCE);
        }
        KeyResult::Repaint
    }

    /// The Browse input changed: matches from the last answer when it still
    /// covers the typed text, else ask the server after `delay`.
    fn browse_changed(&mut self, delay: std::time::Duration) {
        let PickerView::Browse {
            input,
            matches,
            selected,
            listing,
        } = &mut self.view
        else {
            return;
        };
        *selected = None;
        let typed = input.as_str().to_owned();
        if typed == "~" {
            *matches = vec!["~/".to_owned()];
            return;
        }
        if let Some(found) = listing.as_ref().and_then(|l| listing_matches(l, &typed)) {
            *matches = found;
            return;
        }
        *matches = Vec::new();
        let Some((dir_part, prefix)) = split_typed(&typed) else {
            return;
        };
        let args = ls_args(dir_part, prefix);
        if !crate::api::schema::jonggrang_exec_allowed(&args) {
            return;
        }
        let query = FilesQuery::List {
            seq: self.seq(),
            dir_part: dir_part.to_owned(),
            prefix: prefix.to_owned(),
        };
        self.outbox = Some((query, args, std::time::Instant::now() + delay));
    }

    /// The request to send now, if one is due.
    pub(in crate::client::shell) fn take_due(
        &mut self,
        now: std::time::Instant,
    ) -> Option<(FilesQuery, Vec<String>)> {
        if self.outbox.as_ref().is_some_and(|(_, _, due)| *due <= now) {
            let (query, args, _) = self.outbox.take()?;
            self.pending = Some(query.clone());
            return Some((query, args));
        }
        None
    }

    /// ↵ waits for the server: send `query` at once.
    fn send_now(&mut self, query: FilesQuery, args: Vec<String>, busy: &'static str) {
        self.outbox = Some((query, args, std::time::Instant::now()));
        self.busy = Some(busy);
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
            PickerView::Clone { .. } => self.clone_key(key),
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
                    Some(PickerRow::Fixed(FixedRow::Clone)) => {
                        self.open_clone("");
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
        if self.busy.is_some() && key.code != KeyCode::Esc {
            return KeyResult::Ignored;
        }
        let PickerView::Browse {
            input,
            matches,
            selected,
            ..
        } = &mut self.view
        else {
            return KeyResult::Ignored;
        };
        match key.code {
            KeyCode::Esc => {
                self.view = PickerView::List;
                self.error = None;
                self.busy = None;
                self.outbox = None;
                self.pending = None;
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
                self.error = None;
                self.browse_changed(std::time::Duration::ZERO);
                return KeyResult::Repaint;
            }
            KeyCode::Enter => {
                let typed = match *selected {
                    Some(at) => matches[at].clone(),
                    None => input.as_str().to_owned(),
                };
                match open_args(&typed) {
                    Ok(args) => {
                        let query = FilesQuery::Open { seq: self.seq() };
                        self.send_now(query, args, "Opening…");
                    }
                    Err(error) => self.error = Some(error),
                }
                return KeyResult::Repaint;
            }
            _ => {}
        }
        if input.handle_key(key) == Some(true) {
            self.error = None;
            self.browse_changed(BROWSE_DEBOUNCE);
        }
        KeyResult::Repaint
    }

    fn new_key(&mut self, key: &crate::input::TerminalKey) -> KeyResult {
        if self.busy.is_some() && key.code != KeyCode::Esc {
            return KeyResult::Ignored;
        }
        let PickerView::New {
            name,
            parent,
            focus,
            parent_edited,
        } = &mut self.view
        else {
            return KeyResult::Ignored;
        };
        match key.code {
            KeyCode::Esc => {
                self.view = PickerView::List;
                self.error = None;
                self.busy = None;
                self.outbox = None;
                self.pending = None;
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
                let parent = parent_edited.then_some(parent.as_str());
                match new_args(name.as_str(), parent) {
                    Ok(args) => {
                        let query = FilesQuery::Create { seq: self.seq() };
                        self.send_now(query, args, "Creating…");
                    }
                    Err(error) => self.error = Some(error),
                }
                return KeyResult::Repaint;
            }
            _ => {}
        }
        let field = match focus {
            NewField::Name => name,
            NewField::Parent => parent,
        };
        if field.handle_key(key) == Some(true) {
            self.error = None;
            *parent_edited |= *focus == NewField::Parent;
        }
        KeyResult::Repaint
    }

    /// Pasted or composed text goes to the focused input.
    pub(in crate::client::shell) fn insert_text(&mut self, text: &str) {
        if self.busy.is_some() {
            return;
        }
        match &mut self.view {
            PickerView::List => {
                if self.filter.insert(text) {
                    self.selected = 0;
                }
            }
            PickerView::Browse { input, .. } => {
                if input.insert(text) {
                    self.browse_changed(BROWSE_DEBOUNCE);
                }
            }
            PickerView::New {
                name,
                parent,
                focus,
                parent_edited,
            } => {
                match focus {
                    NewField::Name => name.insert(text),
                    NewField::Parent => {
                        let changed = parent.insert(text);
                        *parent_edited |= changed;
                        changed
                    }
                };
            }
            PickerView::Clone { input, .. } => {
                if input.insert(text) {
                    self.clone_changed(BROWSE_DEBOUNCE);
                }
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

/// A typed Browse path split into its folder part (with the trailing `/`)
/// and the name being typed. `None` for a path the server cannot take
/// (relative, `~user`).
pub(in crate::client::shell) fn split_typed(typed: &str) -> Option<(&str, &str)> {
    let at = typed.rfind('/')?;
    let (dir_part, prefix) = (&typed[..=at], &typed[at + 1..]);
    (dir_part.starts_with('/') || dir_part.starts_with("~/")).then_some((dir_part, prefix))
}

/// `--json projects ls <dir_part> [--prefix=<prefix>]`.
pub(in crate::client::shell) fn ls_args(dir_part: &str, prefix: &str) -> Vec<String> {
    let mut args: Vec<String> = ["--json", "projects", "ls", dir_part]
        .map(str::to_owned)
        .to_vec();
    if !prefix.is_empty() {
        args.push(format!("--prefix={prefix}"));
    }
    args
}

/// The matches for `typed` from `listing`, when it covers it: the same
/// folder, a name that only grew (and the server did not cut the list), and
/// hidden folders only when the listing asked for them.
pub(in crate::client::shell) fn listing_matches(
    listing: &Listing,
    typed: &str,
) -> Option<Vec<String>> {
    let (dir_part, prefix) = split_typed(typed)?;
    let covers = listing.dir_part == dir_part
        && prefix.starts_with(listing.prefix.as_str())
        && (prefix == listing.prefix || !listing.truncated)
        && (!prefix.starts_with('.') || listing.prefix.starts_with('.'));
    covers.then(|| {
        listing
            .names
            .iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| format!("{dir_part}{name}/"))
            .collect()
    })
}

/// `projects ls`'s answer: (the server's home, the canonical folder, the
/// listing's names, truncated).
pub(in crate::client::shell) fn parse_ls(
    stdout: &str,
) -> Option<(String, String, Vec<String>, bool)> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let names = v
        .get("entries")?
        .as_array()?
        .iter()
        .filter_map(|row| row.get("name")?.as_str().map(str::to_owned))
        .collect();
    Some((
        v.get("home")?.as_str()?.to_owned(),
        v.get("dir")?.as_str()?.to_owned(),
        names,
        v.get("truncated")
            .and_then(|t| t.as_bool())
            .unwrap_or(false),
    ))
}

/// `projects new`'s answer: the created folder.
pub(in crate::client::shell) fn parse_new(stdout: &str) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let path = v.get("path")?.as_str()?;
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// ↵ in Browse: `--json projects ls <path>`, which fails unless the path is
/// a folder on the server. A relative path is taken from `~`.
pub(in crate::client::shell) fn open_args(typed: &str) -> Result<Vec<String>, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("type a folder".to_owned());
    }
    let path = if typed.starts_with('/') || typed == "~" || typed.starts_with("~/") {
        typed.to_owned()
    } else {
        format!("~/{typed}")
    };
    let args: Vec<String> = ["--json", "projects", "ls", &path]
        .map(str::to_owned)
        .to_vec();
    if crate::api::schema::jonggrang_exec_allowed(&args) {
        Ok(args)
    } else {
        Err(format!("{path} is not a folder path"))
    }
}

/// ↵ in New project: `--json projects new [<parent>] <name>`, the name and
/// parent checked first (the server checks again and creates the folder).
/// No parent: the server's projects folder.
pub(in crate::client::shell) fn new_args(
    name: &str,
    parent: Option<&str>,
) -> Result<Vec<String>, String> {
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
    if name.starts_with('~') && parent.is_none() {
        return Err("a project name cannot start with `~`".to_owned());
    }
    let Some(parent) = parent.map(str::trim) else {
        return Ok(["--json", "projects", "new", name]
            .map(str::to_owned)
            .to_vec());
    };
    if parent.is_empty() {
        return Err("type the folder to create it in".to_owned());
    }
    let args: Vec<String> = ["--json", "projects", "new", parent, name]
        .map(str::to_owned)
        .to_vec();
    if crate::api::schema::jonggrang_exec_allowed(&args) {
        Ok(args)
    } else {
        Err(format!("{parent} is not an absolute path (or ~/…)"))
    }
}

/// `--json projects clone <url>` (the clone itself).
pub(in crate::client::shell) fn clone_args(url: &str) -> Vec<String> {
    ["--json", "projects", "clone", url]
        .map(str::to_owned)
        .to_vec()
}

/// `--json projects clone <url> --dry-run` (where it would land).
pub(in crate::client::shell) fn clone_plan_args(url: &str) -> Vec<String> {
    let mut args = clone_args(url);
    args.push("--dry-run".to_owned());
    args
}

/// `projects clone [--dry-run]`'s answer: `{path, name, existing, …}`
/// (with `--dry-run` also `clone_dir` and `host`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct CloneAnswer {
    pub(in crate::client::shell) path: String,
    pub(in crate::client::shell) name: String,
    pub(in crate::client::shell) existing: bool,
    pub(in crate::client::shell) clone_dir: Option<String>,
    pub(in crate::client::shell) host: Option<String>,
}

pub(in crate::client::shell) fn parse_clone(stdout: &str) -> Option<CloneAnswer> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let path = v.get("path")?.as_str()?.to_owned();
    if path.is_empty() {
        return None;
    }
    let text = |key: &str| v.get(key).and_then(|x| x.as_str()).map(str::to_owned);
    Some(CloneAnswer {
        name: text("name")
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| repo_name(&path)),
        existing: v.get("existing").and_then(|x| x.as_bool()).unwrap_or(false),
        clone_dir: text("clone_dir"),
        host: text("host"),
        path,
    })
}

/// The folder name the server gives a clone of `url` (a guess until it
/// answers): its last path segment, `.git` stripped, other characters than
/// `[A-Za-z0-9._-]` turned into `-` (crates/jg-cli/src/projects/clone.rs
/// `repo_name`).
pub(in crate::client::shell) fn repo_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let last = trimmed.rsplit(['/', ':']).next().unwrap_or(trimmed);
    let last = last.strip_suffix(".git").unwrap_or(last);
    let name: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_start_matches(['.', '-']);
    if name.is_empty() {
        "repo".to_owned()
    } else {
        name.to_owned()
    }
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

/// `--json projects dir` (New project's default folder).
pub(in crate::client::shell) fn projects_dir_args() -> Vec<String> {
    ["--json", "projects", "dir"].map(str::to_owned).to_vec()
}

/// `projects dir`'s answer: `{dir, home, host, exists}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct ProjectsDirAnswer {
    pub(in crate::client::shell) dir: String,
    pub(in crate::client::shell) home: Option<String>,
    pub(in crate::client::shell) host: Option<String>,
}

pub(in crate::client::shell) fn parse_projects_dir(stdout: &str) -> Option<ProjectsDirAnswer> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let dir = v.get("dir")?.as_str()?.to_owned();
    if dir.is_empty() {
        return None;
    }
    let text = |key: &str| v.get(key).and_then(|x| x.as_str()).map(str::to_owned);
    Some(ProjectsDirAnswer {
        dir,
        home: text("home"),
        host: text("host"),
    })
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
        // nothing there. Without the Recent query there is no jonggrang to
        // browse with either.
        let local_endpoint = self.active_endpoint_id.is_local();
        let can_ask = local_endpoint
            && self.endpoint_is_online(&self.active_endpoint_id)
            && self.supports_endpoint_method(&method);
        let recent = if can_ask {
            RecentState::Loading
        } else {
            RecentState::Unavailable
        };
        // A remote client's home is not the server's: shorten nothing until
        // a `projects ls` answer names the server's home.
        let home = if self.remote_client {
            PathBuf::new()
        } else {
            home_dir()
        };
        let mut picker = ProjectPickerOverlay::new(home, recent);
        picker.remote_client = self.remote_client;
        picker.session = crate::client::session_switch::current_session_name();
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

    /// Send the picker's due `projects ls|new` (debounced Browse typing, ↵).
    pub(in crate::client::shell) fn tick_project_picker(
        &mut self,
        now: std::time::Instant,
        outcome: &mut ClientShellInput,
    ) {
        let Some(ClientShellOverlay::ProjectPicker(picker)) = self.overlay.as_mut() else {
            return;
        };
        let Some((query, args)) = picker.take_due(now) else {
            return;
        };
        self.start_jonggrang(
            "/".to_owned(),
            args,
            super::super::jonggrang::JonggrangPurpose::PickerFiles { query },
            outcome,
        );
    }

    /// A `projects ls|new` of the picker ended. `result` is the job's
    /// summary (`Err`: it failed or did not run), `stdout` its output.
    pub(in crate::client::shell) fn picker_files_finished(
        &mut self,
        query: &FilesQuery,
        result: Result<String, String>,
        stdout: Option<String>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Some(ClientShellOverlay::ProjectPicker(picker)) = self.overlay.as_mut() else {
            return (false, Vec::new());
        };
        if picker.pending.as_ref().map(FilesQuery::seq) != Some(query.seq()) {
            return (false, Vec::new());
        }
        picker.pending = None;
        picker.busy = None;
        let stdout = result.as_ref().ok().and(stdout);
        let error = |result: Result<String, String>| {
            result
                .err()
                .map(|e| e.trim().trim_start_matches("error: ").to_owned())
                .unwrap_or_else(|| "the server gave an unexpected answer".to_owned())
        };
        let action = match query {
            FilesQuery::List {
                dir_part, prefix, ..
            } => {
                let parsed = stdout.as_deref().and_then(parse_ls);
                if let Some((home, ..)) = &parsed {
                    picker.home = PathBuf::from(home);
                }
                let (names, truncated) = parsed
                    .map(|(_, _, names, truncated)| (names, truncated))
                    .unwrap_or_default();
                if let PickerView::Browse { listing, .. } = &mut picker.view {
                    *listing = Some(Listing {
                        dir_part: dir_part.clone(),
                        prefix: prefix.clone(),
                        names,
                        truncated,
                    });
                }
                picker.browse_changed(std::time::Duration::ZERO);
                return (true, Vec::new());
            }
            FilesQuery::Open { .. } => match stdout.as_deref().and_then(parse_ls) {
                Some((_, dir, ..)) => PickerAction::OpenProject {
                    path: PathBuf::from(dir),
                },
                None => {
                    picker.error = Some(error(result));
                    return (true, Vec::new());
                }
            },
            FilesQuery::ClonePlan { url, .. } => {
                // A refused URL leaves the guess in place: errors show on ↵.
                if let Some(answer) = stdout.as_deref().and_then(parse_clone) {
                    if answer.clone_dir.is_some() {
                        picker.clone_dir = answer.clone_dir.clone();
                    }
                    if answer.host.is_some() {
                        picker.host = answer.host.clone();
                    }
                    if let PickerView::Clone { plan, .. } = &mut picker.view {
                        *plan = Some(ClonePlan {
                            url: url.clone(),
                            path: answer.path,
                            name: answer.name,
                            existing: answer.existing,
                        });
                    }
                }
                return (true, Vec::new());
            }
            FilesQuery::ProjectsDir { .. } => {
                // An old server or a failure keeps the guess (~/workspaces).
                if let Some(answer) = stdout.as_deref().and_then(parse_projects_dir) {
                    picker.set_projects_dir(answer);
                }
                return (true, Vec::new());
            }
            FilesQuery::Create { .. } => match stdout.as_deref().and_then(parse_new) {
                Some(path) => PickerAction::NewProject { path },
                None => {
                    picker.error = Some(error(result));
                    return (true, Vec::new());
                }
            },
        };
        self.overlay = None;
        let mut outcome = ClientShellInput::default();
        self.run_picker_action(action, &mut outcome);
        (true, outcome.actions)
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
            KeyResult::Repaint => {
                outcome.repaint = true;
                self.tick_project_picker(std::time::Instant::now(), outcome);
            }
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
            PickerAction::CloneRepo { url, name } => {
                self.start_project_clone(url, name, outcome);
            }
            PickerAction::OpenExistingClone { path } => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Info,
                    "Open project",
                    &format!("Already cloned: opening {}", path.display()),
                    5,
                );
                self.start_project_up(path, outcome);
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
