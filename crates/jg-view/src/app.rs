//! Viewer state and input handling. Drawing lives in [`crate::draw`]; it
//! reads an [`App`] that [`App::prepare`] has brought up to date for the
//! frame size, so rendering itself is pure and testable.
use crate::diffview::{DiffDoc, DiffView, Outcome};
use crate::doc::{Doc, Kind};
use crate::git::{added_diff, folder_marks, parse_hunks, Gutter, Mark, Repo};
use crate::gitview::GitView;
use crate::highlight::{syntax_for, Highlighter, MAX_LINES};
use crate::target::parse_target;
use crate::text::{find_all, plain, wrap_rows};
use crate::tree::{all_files, Tree};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::text::Line;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What to open: the project root, an optional `path[:LINE]`, diffs mode.
#[derive(Debug, Clone)]
pub struct Opts {
    pub root: PathBuf,
    pub target: Option<String>,
    pub diffs: bool,
    /// Open on the Git view.
    pub git: bool,
    /// Relative targets resolve against this.
    pub cwd: PathBuf,
    /// jonggrang task id → the agent that did it (labels agent commits in
    /// the Git view's log).
    pub agents: HashMap<String, String>,
    /// Sends diff review comments to the lead; `None` turns review off.
    pub review: Option<crate::review::ReviewSink>,
    /// Open on the Changes view (task commits).
    pub changes: bool,
    /// Select this task's commit in the Changes view.
    pub task: Option<String>,
    /// A file the board writes a task id into to show it in the Changes
    /// view (read and removed by the viewer).
    pub select_file: Option<PathBuf>,
    /// Open on the Issues view.
    pub issues: bool,
    /// The jonggrang binary the Issues view asks for issue data
    /// (`jonggrang issues list|show|pickup|pr --json`); `None`: no data.
    pub jonggrang: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Tree,
    Viewer,
}

/// Top-level views, shown as numbered tabs in the header and switched
/// with their number key. A new view is a variant here, an entry in
/// [`VIEWS`], a left/right renderer in `draw.rs` and a key handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Files,
    /// Changed files with their diffs against HEAD (read-only).
    Diffs,
    /// lazygit-style Git view (`crate::gitview`).
    Git,
    /// Recent task commits and the uncommitted diff
    /// (`crate::changesview`).
    Changes,
    /// The repository's open issues (`crate::issuesview`).
    Issues,
}

/// Header tabs: (mode, key, label), in order.
pub const VIEWS: &[(Mode, char, &str)] = &[
    (Mode::Files, '1', "Files"),
    (Mode::Diffs, '2', "Uncommitted"),
    (Mode::Git, '3', "Git"),
    (Mode::Changes, '4', "Changes"),
    (Mode::Issues, '5', "Issues"),
];

/// How the viewer shows the open file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    Source,
    Rendered,
    Diff,
}

#[derive(Debug, Clone, Default)]
pub struct Search {
    pub query: String,
    /// (line, char start, char end).
    pub hits: Vec<(usize, usize, usize)>,
    pub cur: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Finder {
    pub query: String,
    pub files: Vec<String>,
    /// (index into files, matched char positions).
    pub hits: Vec<(usize, Vec<usize>)>,
    pub sel: usize,
}

#[derive(Debug, Clone)]
pub enum Input {
    Search(String),
    Finder(Finder),
    /// The Save as line (`crate::filesel`).
    Save(crate::filesel::SaveAs),
}

/// Screen regions of the last frame (mouse hit-testing, paging).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Areas {
    pub header: Rect,
    /// The left pane (tree or changed files), heading row included.
    pub left: Option<Rect>,
    /// The viewer, heading row included.
    pub viewer: Option<Rect>,
    pub status: Rect,
    pub hints: Rect,
}

/// Below this width only one pane shows; Tab switches.
pub const NARROW: u16 = 90;
const FINDER_LIMIT: usize = 200;
const FILES_LIMIT: usize = 100_000;

pub struct App {
    pub root: PathBuf,
    pub repo: Option<Repo>,
    pub branch: Option<String>,
    pub status: HashMap<PathBuf, Mark>,
    pub folders: HashMap<PathBuf, Mark>,
    pub tree: Tree,
    /// Changed files (diffs mode), sorted by path.
    pub changed: Vec<(PathBuf, Mark)>,
    pub csel: usize,
    pub cscroll: usize,
    pub mode: Mode,
    pub focus: Focus,
    pub show: Show,
    pub doc: Option<Doc>,
    pub hl: Option<Highlighter>,
    pub gutter: BTreeMap<usize, Gutter>,
    /// Diff of the open file (vs HEAD), computed when shown.
    pub dv: Option<DiffView>,
    /// Rendered markdown for a content width.
    pub md: Option<(usize, Vec<Line<'static>>)>,
    pub wrap: bool,
    /// First logical line (row for rendered markdown) at the top.
    pub scroll: usize,
    /// Wrapped rows of line `scroll` hidden above the top (soft wrap only),
    /// so a line taller than the screen can be scrolled through.
    pub skip: usize,
    pub hscroll: usize,
    /// The line `path:LINE` asked for (highlighted number).
    pub mark_line: Option<usize>,
    jump: Option<usize>,
    pub search: Option<Search>,
    pub input: Option<Input>,
    pub help: bool,
    pub flash: Option<String>,
    /// Where diff review comments go (from [`Opts::review`]).
    pub review: Option<crate::review::ReviewSink>,
    /// Review comments queued while the diff view was closed or replaced.
    pub review_queue: Vec<crate::review::Comment>,
    /// The Changes view's list.
    pub changes: crate::changes::Changes,
    /// See [`Opts::select_file`].
    pub select_file: Option<PathBuf>,
    pub areas: Areas,
    /// Viewer body size of the last frame.
    pub view_h: usize,
    pub view_w: usize,
    pub(crate) left_h: usize,
    files: Option<Vec<String>>,
    /// Scroll the tree to its selection at the next frame.
    follow: bool,
    /// The Git view's state.
    pub git: GitView,
    /// The Issues view's state.
    pub issues: crate::issues::Issues,
    /// The Files view's selection, menu and copy state.
    pub fsel: crate::filesel::FileSel,
}

pub enum Flow {
    Continue,
    Quit,
}

impl App {
    pub fn new(o: Opts) -> App {
        let mut root = o.root.canonicalize().unwrap_or(o.root.clone());
        let target = o
            .target
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(|t| parse_target(t, &o.cwd));
        let target = target.map(|mut t| {
            t.path = t.path.canonicalize().unwrap_or(t.path);
            t
        });
        if let Some(t) = &target {
            if !t.path.starts_with(&root) {
                root = if t.path.is_dir() {
                    t.path.clone()
                } else {
                    t.path.parent().map(Path::to_path_buf).unwrap_or(root)
                };
            }
        }
        let repo = Repo::discover(&root);
        let mut app = App {
            branch: repo.as_ref().and_then(Repo::branch),
            repo,
            tree: Tree::new(&root, false),
            root,
            status: HashMap::new(),
            folders: HashMap::new(),
            changed: Vec::new(),
            csel: 0,
            cscroll: 0,
            mode: Mode::Files,
            focus: Focus::Tree,
            show: Show::Source,
            doc: None,
            hl: None,
            gutter: BTreeMap::new(),
            dv: None,
            md: None,
            wrap: false,
            scroll: 0,
            skip: 0,
            hscroll: 0,
            mark_line: None,
            jump: None,
            search: None,
            input: None,
            help: false,
            flash: None,
            review: o.review.clone(),
            review_queue: vec![],
            changes: Default::default(),
            select_file: o.select_file.clone(),
            areas: Areas::default(),
            view_h: 20,
            view_w: 80,
            left_h: 20,
            files: None,
            follow: false,
            git: GitView::new(o.agents.clone()),
            issues: crate::issues::Issues::with_source(o.jonggrang.clone().map(|exe| {
                crate::issues::Source {
                    exe,
                    root: o.root.clone(),
                }
            })),
            fsel: Default::default(),
        };
        app.refresh_status();
        match target {
            Some(t) if t.path.is_dir() => {
                if t.path != app.root {
                    app.follow = true;
                    app.tree.reveal(&t.path);
                    app.tree.expand();
                }
            }
            Some(t) => {
                app.follow = true;
                app.tree.reveal(&t.path);
                app.open(&t.path, t.line);
                app.focus = Focus::Viewer;
            }
            None => {
                if let Some(readme) = ["README.md", "readme.md", "README.markdown", "README"]
                    .iter()
                    .map(|n| app.root.join(n))
                    .find(|p| p.is_file())
                {
                    app.follow = true;
                    app.tree.reveal(&readme);
                    app.open(&readme, None);
                }
            }
        }
        if o.git {
            app.enter_git();
        } else if o.diffs {
            app.enter_diffs();
        } else if o.changes || o.task.is_some() {
            app.enter_changes();
        } else if o.issues {
            app.enter_issues();
        }
        if let Some(t) = &o.task {
            app.show_task(t);
        }
        app
    }

    pub fn rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root)
            .unwrap_or(p)
            .display()
            .to_string()
    }

    /// Re-read git status (tree marks, changed list).
    pub fn refresh_status(&mut self) {
        let Some(repo) = &self.repo else {
            return;
        };
        let st = repo.status();
        self.folders = folder_marks(&st, &self.root);
        let mut ch: Vec<(PathBuf, Mark)> = st
            .iter()
            .filter(|(p, _)| p.starts_with(&self.root))
            .map(|(p, m)| (p.clone(), *m))
            .collect();
        ch.sort_by(|a, b| a.0.cmp(&b.0));
        let keep = self.changed.get(self.csel).map(|c| c.0.clone());
        self.changed = ch;
        if let Some(k) = keep {
            if let Some(i) = self.changed.iter().position(|c| c.0 == k) {
                self.csel = i;
            }
        }
        self.csel = self.csel.min(self.changed.len().saturating_sub(1));
        self.status = st;
    }

    /// Periodic refresh: git status, tree listings, the open file if it
    /// changed on disk.
    pub fn tick(&mut self) {
        if self.mode == Mode::Git {
            self.git_tick();
        }
        if self.mode == Mode::Issues {
            self.issues_tick();
        }
        let before = self.status.clone();
        self.refresh_status();
        self.tree.refresh();
        let changed = before != self.status;
        if self.mode == Mode::Changes {
            self.changes_tick(changed);
            return;
        }
        if let Some(d) = &self.doc {
            let now = std::fs::metadata(&d.path)
                .ok()
                .and_then(|m| m.modified().ok());
            if now != d.mtime || changed {
                self.reload();
            }
        }
    }

    /// Open `path` in the viewer (default view for its kind).
    pub fn open(&mut self, path: &Path, line: Option<usize>) {
        if self.doc.as_ref().is_some_and(|d| d.path == path) && line.is_none() {
            return;
        }
        let doc = Doc::load(path);
        self.show = match (self.mode, &doc.kind) {
            (Mode::Diffs, _) => Show::Diff,
            (_, Kind::Markdown) if line.is_none() => Show::Rendered,
            _ => Show::Source,
        };
        self.doc = Some(doc);
        self.drop_dv();
        self.fsel_clear();
        self.scroll = 0;
        self.skip = 0;
        self.hscroll = 0;
        self.mark_line = line;
        self.jump = line;
        self.search = None;
        self.load_derived();
    }

    /// Re-read the open file, keeping the view and scroll position.
    pub fn reload(&mut self) {
        if let Some(d) = &self.doc {
            let p = d.path.clone();
            self.doc = Some(Doc::load(&p));
            self.load_derived();
            if let Some(s) = self.search.take() {
                self.run_search(&s.query, false);
            }
        }
    }

    fn load_derived(&mut self) {
        self.md = None;
        self.hl = None;
        self.gutter.clear();
        let Some(d) = &self.doc else {
            return;
        };
        if d.is_text() && d.lines.len() <= MAX_LINES {
            self.hl = syntax_for(&d.path, d.lines.first().map_or("", |s| s.as_str()))
                .map(Highlighter::new);
        }
        let mark = self.status.get(&d.path).copied();
        match (mark, &self.repo) {
            (Some(Mark::Untracked), _) => {
                self.gutter = (1..=d.lines.len()).map(|n| (n, Gutter::Added)).collect();
            }
            (Some(_), Some(repo)) if d.is_text() => {
                self.gutter = parse_hunks(&repo.diff(&d.path, 0));
            }
            _ => {}
        }
        if self.show == Show::Diff {
            self.load_diff();
        }
    }

    fn load_diff(&mut self) {
        let Some(d) = &self.doc else {
            return;
        };
        let rel = self.rel(&d.path);
        let text = match (self.status.get(&d.path), &self.repo) {
            (Some(Mark::Untracked), _) if d.is_text() => added_diff(&rel, &d.lines.join("\n")),
            (Some(Mark::Untracked), _) => format!("untracked file {rel} (not text)\n"),
            (Some(_), Some(repo)) => repo.diff(&d.path, 3),
            (None, Some(_)) => String::new(),
            (_, None) => "not a git repository\n".into(),
        };
        let doc = DiffDoc::parse(&text);
        match &mut self.dv {
            Some(dv) => dv.set_doc(doc),
            None => {
                let mut dv = DiffView::new(doc);
                if let Some(sink) = &self.review {
                    dv.enable_review(None, sink.clone());
                    if let Some(r) = &mut dv.review {
                        r.queue = std::mem::take(&mut self.review_queue);
                    }
                }
                self.dv = Some(dv);
            }
        }
    }

    /// Close the diff view, keeping its queued review comments.
    pub(crate) fn drop_dv(&mut self) {
        if let Some(mut dv) = self.dv.take() {
            self.review_queue.extend(dv.take_queue());
        }
    }

    pub(crate) fn default_show(&self) -> Show {
        match self.doc.as_ref().map(|d| &d.kind) {
            Some(Kind::Markdown) => Show::Rendered,
            _ => Show::Source,
        }
    }

    pub(crate) fn set_show(&mut self, s: Show) {
        if self.show == s {
            return;
        }
        self.show = s;
        self.fsel_clear();
        self.scroll = 0;
        self.skip = 0;
        self.hscroll = 0;
        self.search = None;
        if s == Show::Diff && self.dv.is_none() {
            self.load_diff();
        }
    }

    pub fn enter_diffs(&mut self) {
        self.mode = Mode::Diffs;
        self.refresh_status();
        let cur = self.doc.as_ref().map(|d| d.path.clone());
        if let Some(i) = cur.and_then(|c| self.changed.iter().position(|x| x.0 == c)) {
            self.csel = i;
        } else {
            self.csel = 0;
        }
        self.cscroll = 0;
        self.open_changed();
        self.set_show(Show::Diff);
    }

    /// Switch the top-level view.
    pub fn set_mode(&mut self, m: Mode) {
        if self.mode == m {
            return;
        }
        if self.mode == Mode::Diffs {
            self.leave_diffs();
        }
        if self.mode == Mode::Changes {
            self.leave_changes();
        }
        self.fsel_clear();
        match m {
            Mode::Files => {
                self.mode = Mode::Files;
                self.focus = Focus::Tree;
            }
            Mode::Diffs => self.enter_diffs(),
            Mode::Git => self.enter_git(),
            Mode::Changes => self.enter_changes(),
            Mode::Issues => self.enter_issues(),
        }
    }

    pub fn leave_diffs(&mut self) {
        self.mode = Mode::Files;
        if let Some(p) = self.doc.as_ref().map(|d| d.path.clone()) {
            self.tree.reveal(&p);
            self.follow = true;
        }
        let s = self.default_show();
        self.set_show(s);
    }

    fn open_changed(&mut self) {
        if let Some((p, _)) = self.changed.get(self.csel).cloned() {
            self.open(&p, None);
            self.set_show(Show::Diff);
        } else {
            self.doc = None;
            self.drop_dv();
        }
    }

    /// Open what the tree selects (files only).
    fn preview_selected(&mut self) {
        if let Some(r) = self.tree.selected().cloned() {
            if !r.is_dir {
                self.open(&r.path, None);
            }
        }
    }

    // ───────────────────────── viewer content ─────────────────────────

    /// Logical lines in the current view.
    pub fn line_count(&self) -> usize {
        match (self.show, &self.doc) {
            // The diff view scrolls and searches on its own.
            (Show::Diff, _) => 0,
            (Show::Rendered, Some(_)) => self.md.as_ref().map_or(0, |m| m.1.len()),
            (Show::Source, Some(d)) if d.is_text() => d.lines.len(),
            _ => 0,
        }
    }

    /// Plain text of logical line `i` (search).
    pub fn line_text(&self, i: usize) -> String {
        match (self.show, &self.doc) {
            (Show::Diff, _) => String::new(),
            (Show::Rendered, _) => self
                .md
                .as_ref()
                .and_then(|m| m.1.get(i))
                .map(|l| plain(&l.spans))
                .unwrap_or_default(),
            (Show::Source, Some(d)) => d.lines.get(i).cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Width of the line-number gutter (source view).
    pub fn gutter_width(&self) -> usize {
        match (self.show, &self.doc) {
            (Show::Source, Some(d)) if d.is_text() => d.lines.len().to_string().len().max(3) + 3,
            _ => 0,
        }
    }

    /// Soft wrap applies (rendered markdown is laid out already).
    fn wrapping(&self) -> bool {
        self.wrap && self.show != Show::Rendered
    }

    /// Width of the text column (viewer minus gutter).
    fn content_w(&self) -> usize {
        self.view_w.saturating_sub(self.gutter_width()).max(1)
    }

    /// Rows logical line `i` takes on screen (1 unless wrapping).
    fn rows_of(&self, i: usize) -> usize {
        if !self.wrapping() {
            return 1;
        }
        wrap_rows(&self.line_text(i), self.content_w(), None).0
    }

    /// The lowest top position, as (line, skipped rows): the last screenful.
    fn max_pos(&self) -> (usize, usize) {
        let n = self.line_count();
        let h = self.view_h.max(1);
        if !self.wrapping() {
            return (n.saturating_sub(h), 0);
        }
        let mut rows = 0;
        let mut i = n;
        while i > 0 {
            let r = self.rows_of(i - 1);
            if rows + r > h {
                return (i - 1, rows + r - h);
            }
            rows += r;
            i -= 1;
        }
        (0, 0)
    }

    /// First line at the top when scrolled to the end.
    pub fn max_scroll(&self) -> usize {
        self.max_pos().0
    }

    /// Keep the top position inside the document and the skip inside its line.
    fn clamp_scroll(&mut self) {
        if !self.wrapping() {
            self.skip = 0;
        }
        let max = self.max_pos();
        if (self.scroll, self.skip) > max {
            (self.scroll, self.skip) = max;
        }
        self.skip = self.skip.min(self.rows_of(self.scroll).saturating_sub(1));
    }

    /// Scroll by `d` screen rows (logical lines when not wrapping).
    pub(crate) fn scroll_by(&mut self, d: isize) {
        if !self.wrapping() {
            self.skip = 0;
            let max = self.max_scroll() as isize;
            self.scroll = (self.scroll as isize + d).clamp(0, max.max(0)) as usize;
            return;
        }
        let n = self.line_count();
        let mut left = d.unsigned_abs();
        if d > 0 {
            let max = self.max_pos();
            while left > 0 && (self.scroll, self.skip) < max && self.scroll < n {
                let rest = self.rows_of(self.scroll) - self.skip;
                if left < rest {
                    self.skip += left;
                    left = 0;
                } else {
                    left -= rest;
                    self.scroll += 1;
                    self.skip = 0;
                }
            }
        } else {
            while left > 0 && (self.scroll, self.skip) > (0, 0) {
                if left <= self.skip {
                    self.skip -= left;
                    left = 0;
                } else {
                    left -= self.skip + 1;
                    self.scroll -= 1;
                    self.skip = self.rows_of(self.scroll) - 1;
                }
            }
        }
        self.clamp_scroll();
    }

    /// Put row `row` of line `line` about a third down the screen.
    fn scroll_to(&mut self, line: usize, row: usize) {
        self.scroll = line;
        self.skip = if self.wrapping() { row } else { 0 };
        if self.wrapping() {
            self.scroll_by(-((self.view_h / 3) as isize));
        } else {
            self.scroll = line.saturating_sub(self.view_h / 3);
        }
        self.clamp_scroll();
    }

    /// Is row `row` of line `line` on screen?
    fn row_visible(&self, line: usize, row: usize) -> bool {
        let h = self.view_h.max(1);
        if (line, row) < (self.scroll, self.skip) {
            return false;
        }
        let mut off = 0;
        let mut i = self.scroll;
        let mut skip = self.skip;
        while i < line {
            off += self.rows_of(i) - skip;
            skip = 0;
            if off >= h {
                return false;
            }
            i += 1;
        }
        off + row - skip < h
    }

    /// Bring the app up to date for a `w`×`h` frame: layout, rendered
    /// markdown for the width, highlighted lines in view, clamped scrolling.
    pub fn prepare(&mut self, w: u16, h: u16) {
        self.areas = crate::draw::layout(self, Rect::new(0, 0, w, h));
        if let Some(v) = self.areas.viewer {
            self.view_h = v.height.saturating_sub(1) as usize;
            self.view_w = v.width.saturating_sub(1) as usize;
        }
        if let Some(l) = self.areas.left {
            self.left_h = l.height.saturating_sub(1) as usize;
        }
        if self.mode == Mode::Issues {
            self.issues_prepare();
            return;
        }
        if self.mode == Mode::Git {
            self.git.areas.panels = self
                .areas
                .left
                .map(|l| crate::gitdraw::panel_rects(self, l))
                .unwrap_or_default();
            if let Some(v) = self.areas.viewer {
                self.git.prev_h = v.height.saturating_sub(1) as usize;
                // Two columns of hunk/line markers left of the diff.
                self.git.prev_w = v.width.saturating_sub(2) as usize;
            }
            self.git_fit();
            return;
        }
        if self.show == Show::Rendered {
            let cw = self.view_w;
            if self.md.as_ref().is_none_or(|m| m.0 != cw) {
                if let Some(d) = &self.doc {
                    let src = d.lines.join("\n");
                    self.md = Some((cw, crate::markdown::render(&src, cw)));
                    if let Some(s) = self.search.take() {
                        self.run_search(&s.query, false);
                    }
                }
            }
        }
        if self.show == Show::Diff {
            if let Some(dv) = &mut self.dv {
                dv.prepare(self.view_w, self.view_h);
            }
        }
        if let Some(l) = self.jump.take() {
            self.scroll_to(l.saturating_sub(1), 0);
        }
        self.clamp_scroll();
        if self.show == Show::Source {
            if let (Some(hl), Some(d)) = (&mut self.hl, &self.doc) {
                hl.ensure(&d.lines, self.scroll + self.view_h + 1);
            }
        }
        let lh = self.left_h;
        if std::mem::take(&mut self.follow) {
            self.tree.follow(lh);
        }
        self.tree.scroll = self
            .tree
            .scroll
            .min(self.tree.rows.len().saturating_sub(lh));
        self.cscroll = self.cscroll.min(self.changed.len().saturating_sub(lh));
    }

    // ─────────────────────────── search ───────────────────────────

    fn run_search(&mut self, q: &str, jump: bool) {
        let mut s = Search {
            query: q.to_string(),
            ..Search::default()
        };
        for i in 0..self.line_count() {
            for (a, b) in find_all(&self.line_text(i), q) {
                s.hits.push((i, a, b));
            }
        }
        // First hit at or below the top line.
        s.cur = s.hits.iter().position(|h| h.0 >= self.scroll).unwrap_or(0);
        let n = s.hits.len();
        self.search = Some(s);
        if jump {
            if n == 0 {
                self.flash = Some(format!("not found: {q}"));
            } else {
                self.show_hit();
            }
        }
    }

    fn show_hit(&mut self) {
        let Some(s) = &self.search else {
            return;
        };
        let Some(&(line, col, _)) = s.hits.get(s.cur) else {
            return;
        };
        let msg = format!("match {}/{}", s.cur + 1, s.hits.len());
        let row = if self.wrapping() {
            wrap_rows(&self.line_text(line), self.content_w(), Some(col))
                .1
                .unwrap_or(0)
        } else {
            0
        };
        if !self.row_visible(line, row) {
            self.scroll_to(line, row);
        }
        let cw = self.view_w.saturating_sub(self.gutter_width());
        if !self.wrap && (col < self.hscroll || col >= self.hscroll + cw) {
            self.hscroll = col.saturating_sub(cw / 3);
        }
        self.clamp_scroll();
        self.flash = Some(msg);
    }

    fn next_hit(&mut self, d: isize) {
        let Some(s) = &mut self.search else {
            self.flash = Some("no search: / to search".into());
            return;
        };
        let n = s.hits.len();
        if n == 0 {
            self.flash = Some(format!("not found: {}", s.query));
            return;
        }
        s.cur = (s.cur as isize + d).rem_euclid(n as isize) as usize;
        self.show_hit();
    }

    // ─────────────────────────── finder ───────────────────────────

    fn open_finder(&mut self) {
        let files = self
            .files
            .get_or_insert_with(|| all_files(&self.root, self.tree.show_all, FILES_LIMIT))
            .clone();
        let mut f = Finder {
            files,
            ..Finder::default()
        };
        f.hits = crate::fuzzy::rank("", &f.files, FINDER_LIMIT);
        self.input = Some(Input::Finder(f));
    }

    fn finder_pick(&mut self, rel: &str) {
        let p = self.root.join(rel);
        if self.mode == Mode::Diffs {
            self.leave_diffs();
        }
        self.tree.reveal(&p);
        self.tree.follow(self.left_h);
        self.open(&p, None);
        self.focus = Focus::Viewer;
    }

    // ─────────────────────────── input ───────────────────────────

    pub fn on_key(&mut self, k: KeyEvent) -> Flow {
        // `[viewer.keys]`: a rebound key arrives as its action's default.
        let Some(k) = crate::keys::remap_app(self, k) else {
            return Flow::Continue;
        };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if self.mode == Mode::Git {
            if ctrl && k.code == KeyCode::Char('c') && self.git.modal.take().is_some() {
                self.flash = Some("cancelled".into());
                return Flow::Continue;
            }
            return self.on_git_key(k);
        }
        if ctrl && k.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        if self.help {
            self.help = false;
            return Flow::Continue;
        }
        if self.mode == Mode::Issues {
            return self.on_issues_key(k);
        }
        if let Some(inp) = self.input.take() {
            self.on_input(inp, k);
            return Flow::Continue;
        }
        self.flash = None;
        if self.fsel_captures() {
            self.on_fsel_key(k);
            return Flow::Continue;
        }
        if self.diff_focused() && self.dv.as_ref().is_some_and(|d| d.captures_keys()) {
            self.on_diff_key(k);
            return Flow::Continue;
        }
        if ctrl && k.code == KeyCode::Char('p') {
            self.open_finder();
            return Flow::Continue;
        }
        match k.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Esc => {
                if self.search.is_some() {
                    self.search = None;
                } else {
                    return Flow::Quit;
                }
            }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Tree => Focus::Viewer,
                    Focus::Viewer => Focus::Tree,
                }
            }
            KeyCode::Char('D') => self.set_mode(if self.mode == Mode::Diffs {
                Mode::Files
            } else {
                Mode::Diffs
            }),
            KeyCode::Char(c) if VIEWS.iter().any(|v| v.1 == c) => {
                if let Some(v) = VIEWS.iter().find(|v| v.1 == c) {
                    self.set_mode(v.0);
                }
            }
            KeyCode::Char('.') => {
                let on = !self.tree.show_all;
                self.tree.set_show_all(on);
                self.files = None;
                self.flash = Some(if on {
                    "showing hidden and ignored files".into()
                } else {
                    "hiding hidden and ignored files".into()
                });
            }
            KeyCode::Char('r') => {
                self.files = None;
                self.tick();
                self.flash = Some("refreshed".into());
            }
            _ => match self.focus {
                Focus::Tree => self.on_left_key(k),
                Focus::Viewer => self.on_viewer_key(k),
            },
        }
        Flow::Continue
    }

    fn on_input(&mut self, inp: Input, k: KeyEvent) {
        match inp {
            Input::Save(s) => self.on_save_key(s, k),
            Input::Search(mut q) => match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    if q.is_empty() {
                        self.search = None;
                    } else {
                        self.run_search(&q, true);
                    }
                }
                KeyCode::Backspace => {
                    q.pop();
                    self.input = Some(Input::Search(q));
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    q.push(c);
                    self.input = Some(Input::Search(q));
                }
                _ => self.input = Some(Input::Search(q)),
            },
            Input::Finder(mut f) => {
                let mut requery = false;
                match k.code {
                    KeyCode::Esc => return,
                    KeyCode::Enter => {
                        if let Some((i, _)) = f.hits.get(f.sel) {
                            let rel = f.files[*i].clone();
                            self.finder_pick(&rel);
                        }
                        return;
                    }
                    KeyCode::Up => f.sel = f.sel.saturating_sub(1),
                    KeyCode::Down => f.sel = (f.sel + 1).min(f.hits.len().saturating_sub(1)),
                    KeyCode::Char('p') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        f.sel = f.sel.saturating_sub(1)
                    }
                    KeyCode::Char('n') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        f.sel = (f.sel + 1).min(f.hits.len().saturating_sub(1))
                    }
                    KeyCode::Backspace => {
                        f.query.pop();
                        requery = true;
                    }
                    KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                        f.query.push(c);
                        requery = true;
                    }
                    _ => {}
                }
                if requery {
                    f.hits = crate::fuzzy::rank(&f.query, &f.files, FINDER_LIMIT);
                    f.sel = 0;
                }
                self.input = Some(Input::Finder(f));
            }
        }
    }

    fn on_left_key(&mut self, k: KeyEvent) {
        if self.mode == Mode::Changes {
            return self.on_changes_list_key(k);
        }
        let page = self.left_h.max(1) as isize;
        if self.mode == Mode::Diffs {
            let n = self.changed.len();
            let before = self.csel;
            let mv = |s: usize, d: isize| {
                (s as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize
            };
            match k.code {
                KeyCode::Char('j') | KeyCode::Down => self.csel = mv(self.csel, 1),
                KeyCode::Char('k') | KeyCode::Up => self.csel = mv(self.csel, -1),
                KeyCode::PageDown => self.csel = mv(self.csel, page),
                KeyCode::PageUp => self.csel = mv(self.csel, -page),
                KeyCode::Char('g') | KeyCode::Home => self.csel = 0,
                KeyCode::Char('G') | KeyCode::End => self.csel = n.saturating_sub(1),
                KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.focus = Focus::Viewer,
                KeyCode::Char('/') => self.open_finder(),
                _ => {}
            }
            if self.csel != before {
                self.open_changed();
            }
            let h = self.left_h.max(1);
            if self.csel < self.cscroll {
                self.cscroll = self.csel;
            } else if self.csel >= self.cscroll + h {
                self.cscroll = self.csel + 1 - h;
            }
            return;
        }
        let before = self.tree.sel;
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.tree.move_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.tree.move_by(-1),
            KeyCode::PageDown => self.tree.move_by(page),
            KeyCode::PageUp => self.tree.move_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.tree.sel = 0,
            KeyCode::Char('G') | KeyCode::End => self.tree.move_by(isize::MAX / 2),
            KeyCode::Char('h') | KeyCode::Left => self.tree.collapse_or_parent(),
            KeyCode::Char('l') | KeyCode::Right => {
                if self.tree.selected().is_some_and(|r| r.is_dir) {
                    self.tree.expand();
                } else {
                    self.focus = Focus::Viewer;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if self.tree.selected().is_some_and(|r| r.is_dir) {
                    self.tree.toggle();
                } else {
                    self.preview_selected();
                    self.focus = Focus::Viewer;
                }
            }
            KeyCode::Char('/') => self.open_finder(),
            KeyCode::Char('S') => self.save_as(None),
            KeyCode::Char('o') => self.open_external(None, false),
            KeyCode::Char('O') => self.open_external(None, true),
            _ => {}
        }
        if self.tree.sel != before {
            self.preview_selected();
        }
        self.tree.follow(self.left_h);
    }

    /// The diff view has the keyboard.
    fn diff_focused(&self) -> bool {
        self.focus == Focus::Viewer && self.show == Show::Diff && self.dv.is_some()
    }

    /// Keys of the diff view (`crate::diffview`), plus `]`/`[` across the
    /// changed files and `f` to the file list in the Changes view.
    fn on_diff_key(&mut self, k: KeyEvent) {
        let jump_open = self.dv.as_ref().is_some_and(|d| d.captures_keys());
        if self.mode == Mode::Diffs && !jump_open {
            let n = self.changed.len();
            let to = match k.code {
                KeyCode::Char(']') if self.csel + 1 < n => Some(self.csel + 1),
                KeyCode::Char('[') if self.csel > 0 => Some(self.csel - 1),
                KeyCode::Char(']') => {
                    self.flash = Some("last changed file".into());
                    return;
                }
                KeyCode::Char('[') => {
                    self.flash = Some("first changed file".into());
                    return;
                }
                KeyCode::Char('f') => {
                    self.focus = Focus::Tree;
                    return;
                }
                _ => None,
            };
            if let Some(i) = to {
                self.csel = i;
                self.open_changed();
                let h = self.left_h.max(1);
                if self.csel < self.cscroll {
                    self.cscroll = self.csel;
                } else if self.csel >= self.cscroll + h {
                    self.cscroll = self.csel + 1 - h;
                }
                return;
            }
        }
        let Some(dv) = &mut self.dv else {
            return;
        };
        if dv.on_key(k) == Outcome::Ignored && k.code == KeyCode::Char('/') {
            self.flash = Some("/ searches files, not diffs".into());
        }
        if let Some(m) = dv.flash.take() {
            self.flash = Some(m);
        }
    }

    fn on_viewer_key(&mut self, k: KeyEvent) {
        if self.diff_focused() && !(k.code == KeyCode::Char('d') && self.mode == Mode::Files) {
            return self.on_diff_key(k);
        }
        let page = self.view_h.max(1) as isize;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::Char('d') if ctrl => self.scroll_by(page / 2),
            KeyCode::Char('u') if ctrl => self.scroll_by(-page / 2),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp | KeyCode::Char('b') => self.scroll_by(-page),
            KeyCode::Char('g') | KeyCode::Home => (self.scroll, self.skip) = (0, 0),
            KeyCode::Char('G') | KeyCode::End => (self.scroll, self.skip) = self.max_pos(),
            KeyCode::Char('h') | KeyCode::Left if !self.wrap => {
                self.hscroll = self.hscroll.saturating_sub(8)
            }
            KeyCode::Char('l') | KeyCode::Right if !self.wrap => self.hscroll += 8,
            KeyCode::Char('w') => {
                self.wrap = !self.wrap;
                self.hscroll = 0;
                self.skip = 0;
                self.flash = Some(format!(
                    "soft wrap {}",
                    if self.wrap { "on" } else { "off" }
                ));
            }
            KeyCode::Char('m') => match self.doc.as_ref().map(|d| &d.kind) {
                Some(Kind::Markdown) if self.mode == Mode::Files => {
                    let s = if self.show == Show::Rendered {
                        Show::Source
                    } else {
                        Show::Rendered
                    };
                    self.set_show(s);
                }
                _ => self.flash = Some("m: markdown files only".into()),
            },
            KeyCode::Char('d') if self.mode == Mode::Files => {
                if self.doc.is_some() {
                    let s = if self.show == Show::Diff {
                        self.default_show()
                    } else {
                        Show::Diff
                    };
                    self.set_show(s);
                }
            }
            KeyCode::Char('/') => self.input = Some(Input::Search(String::new())),
            KeyCode::Char('n') => self.next_hit(1),
            KeyCode::Char('N') => self.next_hit(-1),
            KeyCode::Char('v') if self.mode == Mode::Files => self.fsel_start(),
            KeyCode::Char('y') if self.mode == Mode::Files => self.fsel_copy(),
            KeyCode::Char('Y') if self.mode == Mode::Files => self.fsel_copy_all(),
            KeyCode::Char('S') if self.mode == Mode::Files => self.save_as(None),
            KeyCode::Char('o') if self.mode == Mode::Files => self.open_external(None, false),
            KeyCode::Char('O') if self.mode == Mode::Files => self.open_external(None, true),
            _ => {}
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        // A click on a header tab switches to it, in every view.
        if let MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left) = m.kind {
            if let Some(to) = crate::draw::header_hit(self, m.column, m.row) {
                let busy = self.input.is_some()
                    || self.help
                    || (self.mode == Mode::Git && self.git.modal.is_some());
                if !busy {
                    self.set_mode(to);
                }
                return;
            }
        }
        if self.mode == Mode::Git {
            return self.on_git_mouse(m);
        }
        if self.mode == Mode::Issues {
            return self.on_issues_mouse(m);
        }
        if self.help || self.input.is_some() {
            return;
        }
        if self.mode == Mode::Files && self.show != Show::Diff && self.on_fsel_mouse(m) {
            return;
        }
        if self.show == Show::Diff {
            if let Some(dv) = self.dv.as_mut() {
                let wheel = matches!(
                    m.kind,
                    MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
                );
                if !wheel && dv.on_mouse(m) {
                    self.focus = Focus::Viewer;
                    if let Some(f) = dv.flash.take() {
                        self.flash = Some(f);
                    }
                    return;
                }
            }
        }
        let inside = |r: Option<Rect>| {
            r.is_some_and(|r| {
                m.column >= r.x
                    && m.column < r.x + r.width
                    && m.row >= r.y
                    && m.row < r.y + r.height
            })
        };
        let left = self.areas.left;
        let viewer = self.areas.viewer;
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let d: isize = if m.kind == MouseEventKind::ScrollDown {
                    3
                } else {
                    -3
                };
                if let (true, true, Some(dv)) =
                    (inside(viewer), self.show == Show::Diff, self.dv.as_mut())
                {
                    dv.scroll_by(d);
                } else if inside(viewer) {
                    self.scroll_by(d);
                } else if inside(left) {
                    if self.mode == Mode::Changes {
                        self.scroll_changes(d);
                    } else if self.mode == Mode::Diffs {
                        let max = self.changed.len().saturating_sub(self.left_h);
                        self.cscroll = (self.cscroll as isize + d).clamp(0, max as isize) as usize;
                    } else {
                        let max = self.tree.rows.len().saturating_sub(self.left_h);
                        self.tree.scroll =
                            (self.tree.scroll as isize + d).clamp(0, max as isize) as usize;
                    }
                }
            }
            MouseEventKind::Down(_) => {
                if inside(viewer) {
                    self.focus = Focus::Viewer;
                } else if let (true, Some(r)) = (inside(left), left) {
                    self.focus = Focus::Tree;
                    if m.row <= r.y {
                        return;
                    }
                    let off = (m.row - r.y - 1) as usize;
                    if self.mode == Mode::Changes {
                        self.click_changes(off);
                    } else if self.mode == Mode::Diffs {
                        let i = self.cscroll + off;
                        if i < self.changed.len() && i != self.csel {
                            self.csel = i;
                            self.open_changed();
                        }
                    } else {
                        let i = self.tree.scroll + off;
                        if i < self.tree.rows.len() {
                            let was = self.tree.sel == i;
                            self.tree.sel = i;
                            if self.tree.rows[i].is_dir {
                                self.tree.toggle();
                            } else if !was {
                                self.preview_selected();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
