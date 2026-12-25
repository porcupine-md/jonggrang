//! The Git view (`3 Git`): a lazygit-style panel column (status, files,
//! branches, stash, log) and a preview of the focused item, with hunk and
//! line staging, commits, branches, stashes and network commands.
//!
//! This is the one part of the viewer that writes: every command goes
//! through [`crate::gitdata::run_steps`]; destructive ones only after a
//! confirm dialog; network ones (and commits, whose hooks may be slow) on a
//! background thread with a spinner.
use crate::app::{App, Flow, Mode};
use crate::diffview::{DiffDoc, DiffView, Outcome, Row as DiffRow, SPLIT_MIN};
use crate::gitdata::{
    git_step, network_hint, read, read_or_empty, run_steps, Branch, Entry, LogRow, RepoDirs,
    Section, Stash, Status, Step,
};
use crate::patch::FileDiff;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Instant, SystemTime};

/// Focusable panels, top to bottom, then the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Status,
    Files,
    Branches,
    Stash,
    Log,
    Preview,
}

/// The left column, in order (Tab / h / l cycle; Alt+1…5 jump).
pub const LEFT: [Panel; 5] = [
    Panel::Status,
    Panel::Files,
    Panel::Branches,
    Panel::Stash,
    Panel::Log,
];

impl Panel {
    pub fn title(self) -> &'static str {
        match self {
            Panel::Status => "Status",
            Panel::Files => "Files",
            Panel::Branches => "Branches",
            Panel::Stash => "Stash",
            Panel::Log => "Log",
            Panel::Preview => "Preview",
        }
    }
}

/// A row of the files panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Header(Section, usize),
    Dir {
        section: Section,
        path: String,
        depth: usize,
    },
    File {
        section: Section,
        idx: usize,
        depth: usize,
    },
}

impl Row {
    pub fn section(&self) -> Section {
        match self {
            Row::Header(s, _) => *s,
            Row::Dir { section, .. } | Row::File { section, .. } => *section,
        }
    }
}

/// Files panel rows: per non-empty section a header, then its files (flat
/// paths, or a tree with a row per folder).
pub fn build_rows(st: &Status, tree: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for sec in [
        Section::Conflicts,
        Section::Staged,
        Section::Changes,
        Section::Untracked,
    ] {
        let es = st.section(sec);
        if es.is_empty() {
            continue;
        }
        rows.push(Row::Header(sec, es.len()));
        let mut open: Vec<&str> = Vec::new();
        for (i, e) in es.iter().enumerate() {
            if !tree {
                rows.push(Row::File {
                    section: sec,
                    idx: i,
                    depth: 0,
                });
                continue;
            }
            let comps: Vec<&str> = e.path.split('/').collect();
            let dirs = &comps[..comps.len() - 1];
            let k = open
                .iter()
                .zip(dirs.iter())
                .take_while(|(a, b)| a == b)
                .count();
            open.truncate(k);
            for j in k..dirs.len() {
                open.push(dirs[j]);
                rows.push(Row::Dir {
                    section: sec,
                    path: dirs[..=j].join("/"),
                    depth: j,
                });
            }
            rows.push(Row::File {
                section: sec,
                idx: i,
                depth: dirs.len(),
            });
        }
    }
    rows
}

/// Line mode inside one hunk: a cursor on a `+`/`-` line and an optional
/// range anchor (`v`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSel {
    /// Index into the selected hunk's lines.
    pub cursor: usize,
    pub anchor: Option<usize>,
}

/// A file's diff in the preview, with hunk selection.
#[derive(Debug, Clone)]
pub struct HunkView {
    pub section: Section,
    pub path: String,
    pub fd: FileDiff,
    pub sel: usize,
    pub lines: Option<LineSel>,
    /// Set when only the whole file can be staged (new, deleted, renamed,
    /// binary, untracked).
    pub whole: Option<&'static str>,
    /// `fd` for the shared diff renderer, and its rows.
    pub doc: DiffDoc,
    pub rows: Vec<DiffRow>,
    /// `rows` are split (side-by-side) rows.
    pub split_on: bool,
}

impl HunkView {
    pub fn new(
        section: Section,
        path: String,
        fd: FileDiff,
        whole: Option<&'static str>,
        split_on: bool,
    ) -> HunkView {
        let doc = DiffDoc::single(fd.clone(), &path);
        let rows = crate::diffview::layout(&doc, &BTreeSet::new(), split_on);
        HunkView {
            section,
            path,
            fd,
            sel: 0,
            lines: None,
            whole,
            doc,
            rows,
            split_on,
        }
    }

    /// Lay the rows out unified or split.
    pub fn relayout(&mut self, split_on: bool) {
        if split_on != self.split_on {
            self.split_on = split_on;
            self.rows = crate::diffview::layout(&self.doc, &BTreeSet::new(), split_on);
        }
    }

    /// Row range `[a, b)` to keep in view: the selected hunk, or the line
    /// cursor's row in line mode (the file header too for the first hunk).
    pub fn focus_rows(&self) -> Option<(usize, usize)> {
        self.fd.hunks.get(self.sel)?;
        let in_h = |r: &DiffRow| r.hunk() == Some((0, self.sel));
        let (a, b) = match &self.lines {
            Some(ls) => {
                let i = self
                    .rows
                    .iter()
                    .position(|r| in_h(r) && r.shows(ls.cursor))?;
                (i, i + 1)
            }
            None => {
                let a = self.rows.iter().position(in_h)?;
                let b = self.rows.iter().rposition(in_h)?;
                (a, b + 1)
            }
        };
        let a = if a == 1 && self.lines.is_none() { 0 } else { a };
        Some((a, b))
    }

    /// Picked lines of the selected hunk in line mode (range or cursor).
    pub fn picked(&self) -> Option<BTreeSet<usize>> {
        let ls = self.lines.as_ref()?;
        let h = self.fd.hunks.get(self.sel)?;
        let (a, b) = match ls.anchor {
            Some(an) => (an.min(ls.cursor), an.max(ls.cursor)),
            None => (ls.cursor, ls.cursor),
        };
        Some(
            h.changes()
                .into_iter()
                .filter(|i| *i >= a && *i <= b)
                .collect(),
        )
    }
}

#[derive(Debug, Clone)]
pub enum PreviewKind {
    /// Plain text with diff colors (`git show`, `git status`, stash diffs).
    Text(Vec<String>),
    /// A file's diff with hunks.
    Diff(Box<HunkView>),
    /// A commit graph (branch log).
    Log(Vec<LogRow>),
    /// A multi-file patch (`git show`, `git stash show -p`, a folder's
    /// diff) in the shared diff view, which scrolls on its own.
    Patch(Box<DiffView>),
}

#[derive(Debug, Clone)]
pub struct Preview {
    pub title: String,
    pub right: String,
    pub kind: PreviewKind,
    pub scroll: usize,
    /// What is shown (keeps scroll/hunk across refreshes of the same item).
    pub key: String,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            title: String::new(),
            right: String::new(),
            kind: PreviewKind::Text(vec![]),
            scroll: 0,
            key: String::new(),
        }
    }
}

impl Preview {
    pub fn len(&self) -> usize {
        match &self.kind {
            PreviewKind::Text(t) => t.len(),
            PreviewKind::Diff(h) => h.rows.len(),
            PreviewKind::Log(r) => r.len(),
            PreviewKind::Patch(d) => d.rows.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What happens when an operation fails in a way the user can choose about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    None,
    /// Rejected push → offer force-with-lease.
    Push {
        remote: String,
        branch: String,
    },
    /// `pull --ff-only` failed → offer rebase / merge.
    Pull,
    /// `pull --rebase` refused because of local changes → offer autostash.
    Rebase,
    /// `pull --rebase --autostash` finished; a conflicted re-apply is a note,
    /// not a failed rebase.
    Autostash,
    /// `branch -d` refused (unmerged) → offer `-D`.
    DeleteBranch(String),
}

/// A git operation: steps run in order.
#[derive(Debug, Clone)]
pub struct Op {
    pub label: String,
    pub steps: Vec<Step>,
    /// Run on a background thread (network, commits).
    pub bg: bool,
    pub network: bool,
    pub follow: Follow,
    /// Flash message on success.
    pub done: String,
}

impl Op {
    fn local(label: impl Into<String>, steps: Vec<Step>, done: impl Into<String>) -> Op {
        Op {
            label: label.into(),
            steps,
            bg: false,
            network: false,
            follow: Follow::None,
            done: done.into(),
        }
    }

    fn network(label: impl Into<String>, args: &[&str], follow: Follow, done: &str) -> Op {
        Op {
            label: label.into(),
            steps: vec![git_step(args)],
            bg: true,
            network: true,
            follow,
            done: done.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptThen {
    NewBranch,
    Rename(String),
    Stash,
}

/// The commit message editor.
#[derive(Debug, Clone, Default)]
pub struct Editor {
    pub lines: Vec<String>,
    pub row: usize,
    /// Cursor column, in chars.
    pub col: usize,
    pub amend: bool,
    /// Amending a commit the upstream already has.
    pub pushed: bool,
    /// Recent subjects, newest first.
    pub history: Vec<String>,
    /// Index into history being shown.
    pub hidx: Option<usize>,
}

impl Editor {
    pub fn text(&self) -> String {
        let mut s = self
            .lines
            .iter()
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\n");
        while s.ends_with('\n') {
            s.pop();
        }
        s.trim_start_matches('\n').to_string()
    }

    fn is_empty(&self) -> bool {
        self.lines.iter().all(|l| l.is_empty())
    }

    fn set(&mut self, text: &str) {
        self.lines = text.split('\n').map(String::from).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.row = 0;
        self.col = self.lines[0].chars().count();
    }

    fn byte(&self) -> usize {
        let l = &self.lines[self.row];
        l.char_indices().nth(self.col).map_or(l.len(), |(b, _)| b)
    }
}

#[derive(Debug, Clone)]
pub enum Modal {
    Confirm {
        title: String,
        body: Vec<String>,
        op: Op,
    },
    /// Keyed options; Esc cancels.
    Choice {
        title: String,
        body: Vec<String>,
        options: Vec<(char, String, Op)>,
    },
    Prompt {
        title: String,
        text: String,
        then: PromptThen,
    },
    Commit(Editor),
    /// Result text (errors); any of Esc/Enter/q dismisses.
    Message {
        title: String,
        body: Vec<String>,
        error: bool,
        scroll: usize,
    },
}

/// A background operation.
pub struct Job {
    pub op: Op,
    pub started: Instant,
    rx: Receiver<Result<String, String>>,
}

/// Screen rects of the last frame's panels.
#[derive(Debug, Clone, Default)]
pub struct GitAreas {
    pub panels: Vec<(Panel, Rect)>,
}

pub struct GitView {
    pub dirs: Option<RepoDirs>,
    pub loaded: bool,
    pub panel: Panel,
    /// The left panel the preview belongs to.
    pub last_left: Panel,
    pub status: Status,
    pub tree: bool,
    pub rows: Vec<Row>,
    pub fsel: usize,
    pub branches: Vec<Branch>,
    pub bsel: usize,
    pub stashes: Vec<Stash>,
    pub ssel: usize,
    pub log: Vec<LogRow>,
    /// Index into `log` (always a commit row).
    pub lsel: usize,
    /// Scroll offsets per panel.
    pub scrolls: HashMap<Panel, usize>,
    pub preview: Preview,
    pub prev_h: usize,
    /// Width of the preview body (diff rows).
    pub prev_w: usize,
    /// The split diff view is asked for (`s` in the preview).
    pub split: bool,
    pub modal: Option<Modal>,
    pub job: Option<Job>,
    pub help: bool,
    stamps: Vec<Option<SystemTime>>,
    /// jonggrang task id → agent that did it.
    pub agents: HashMap<String, String>,
    pub areas: GitAreas,
    started: bool,
}

const LOG_LIMIT: usize = 300;
pub const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

impl GitView {
    /// The preview shows an item of the Files panel.
    pub fn preview_from_files(&self) -> bool {
        self.last_left == Panel::Files
    }

    pub fn new(agents: HashMap<String, String>) -> GitView {
        GitView {
            dirs: None,
            loaded: false,
            panel: Panel::Files,
            last_left: Panel::Files,
            status: Status::default(),
            tree: true,
            rows: vec![],
            fsel: 0,
            branches: vec![],
            bsel: 0,
            stashes: vec![],
            ssel: 0,
            log: vec![],
            lsel: 0,
            scrolls: HashMap::new(),
            preview: Preview::default(),
            prev_h: 20,
            prev_w: 80,
            split: false,
            modal: None,
            job: None,
            help: false,
            stamps: vec![],
            agents,
            areas: GitAreas::default(),
            started: false,
        }
    }

    pub fn top(&self) -> Option<PathBuf> {
        self.dirs.as_ref().map(|d| d.top.clone())
    }

    fn stamp(&self) -> Vec<Option<SystemTime>> {
        self.dirs
            .as_ref()
            .map(|d| {
                d.stamp_paths()
                    .iter()
                    .map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The entry a file row points at.
    pub fn entry(&self, r: &Row) -> Option<&Entry> {
        match r {
            Row::File { section, idx, .. } => self.status.section(*section).get(*idx),
            _ => None,
        }
    }

    /// True exactly once: the first reload that finds changed files.
    fn status_loaded_once(&mut self) -> bool {
        !std::mem::replace(&mut self.started, true)
    }

    pub fn row(&self) -> Option<&Row> {
        self.rows.get(self.fsel)
    }

    fn row_key(&self, r: &Row) -> (Section, String, u8) {
        match r {
            Row::Header(s, _) => (*s, String::new(), 0),
            Row::Dir { section, path, .. } => (*section, path.clone(), 1),
            Row::File { section, .. } => (
                *section,
                self.entry(r).map(|e| e.path.clone()).unwrap_or_default(),
                2,
            ),
        }
    }

    /// Commit rows of the log.
    pub fn commit_rows(&self) -> Vec<usize> {
        self.log
            .iter()
            .enumerate()
            .filter(|(_, r)| r.commit.is_some())
            .map(|(i, _)| i)
            .collect()
    }

    /// Reload status (always) and, when `all`, branches, stashes and log.
    pub fn reload(&mut self, all: bool) {
        let Some(d) = self.dirs.clone() else {
            return;
        };
        let keep = self.row().cloned().map(|r| self.row_key(&r));
        self.status = d.status();
        self.rows = build_rows(&self.status, self.tree);
        if let Some(k) = keep {
            if let Some(i) =
                (0..self.rows.len()).find(|&i| self.row_key(&self.rows[i].clone()) == k)
            {
                self.fsel = i;
            } else if let Some(i) = (0..self.rows.len()).find(|&i| {
                let rk = self.row_key(&self.rows[i].clone());
                rk.1 == k.1 && rk.2 == k.2
            }) {
                // The file moved to another section (staged, unstaged).
                self.fsel = i;
            }
        }
        if !self.rows.is_empty() && self.status_loaded_once() {
            // First load: start on the first file, not a section header.
            self.fsel = self
                .rows
                .iter()
                .position(|r| matches!(r, Row::File { .. }))
                .unwrap_or(0);
        }
        self.fsel = self.fsel.min(self.rows.len().saturating_sub(1));
        if all {
            let bkeep = self.branches.get(self.bsel).map(|b| b.name.clone());
            self.branches = d.branches();
            self.bsel = bkeep
                .and_then(|k| self.branches.iter().position(|b| b.name == k))
                .unwrap_or(self.bsel)
                .min(self.branches.len().saturating_sub(1));
            self.stashes = d.stashes();
            self.ssel = self.ssel.min(self.stashes.len().saturating_sub(1));
            let first = |log: &[LogRow]| {
                log.iter()
                    .find_map(|r| r.commit.as_ref().map(|c| c.sha.clone()))
            };
            let old_top = first(&self.log);
            let lkeep = self
                .log
                .get(self.lsel)
                .and_then(|r| r.commit.as_ref())
                .map(|c| c.sha.clone());
            self.log = d.log(None, LOG_LIMIT);
            // A new commit on top (commit, pull, switch): select it.
            let lkeep = lkeep.filter(|_| old_top == first(&self.log));
            let commits = self.commit_rows();
            self.lsel = lkeep
                .and_then(|k| {
                    commits
                        .iter()
                        .copied()
                        .find(|&i| self.log[i].commit.as_ref().is_some_and(|c| c.sha == k))
                })
                .or_else(|| commits.first().copied())
                .unwrap_or(0);
            self.stamps = self.stamp();
        }
    }
}

fn file_bytes_info(p: &std::path::Path) -> Option<&'static str> {
    let m = std::fs::symlink_metadata(p).ok()?;
    if m.is_dir() {
        return Some("folder");
    }
    if m.len() > crate::doc::MAX_SIZE {
        return Some("large file");
    }
    let b = std::fs::read(p).ok()?;
    b[..b.len().min(8192)].contains(&0).then_some("binary file")
}

fn s(v: &str) -> String {
    v.to_string()
}

impl App {
    pub fn enter_git(&mut self) {
        self.mode = Mode::Git;
        if !self.git.loaded {
            self.git.dirs = RepoDirs::discover(&self.root);
            self.git.loaded = true;
        }
        self.git.reload(true);
        self.git_preview();
    }

    /// Called every loop turn: finished background jobs, `.git` changes.
    pub fn poll(&mut self) {
        if self.mode != Mode::Git {
            return;
        }
        let done = match &self.git.job {
            Some(j) => j.rx.try_recv().ok(),
            None => None,
        };
        if let Some(res) = done {
            let job = self.git.job.take().expect("job");
            self.finish(job.op, res);
            return;
        }
        if self.git.dirs.is_some() && self.git.stamp() != self.git.stamps {
            self.git_refresh(true);
        }
    }

    /// Periodic refresh in the Git view (work tree edits do not touch .git).
    pub fn git_tick(&mut self) {
        self.git_refresh(false);
    }

    pub fn git_refresh(&mut self, all: bool) {
        self.git.reload(all);
        self.git_preview();
    }

    // ───────────────────────── preview ─────────────────────────

    fn preview_panel(&self) -> Panel {
        if self.git.panel == Panel::Preview {
            self.git.last_left
        } else {
            self.git.panel
        }
    }

    /// Recompute the preview for the focused item, keeping scroll and hunk
    /// selection when it is the same item.
    pub fn git_preview(&mut self) {
        let Some(top) = self.git.top() else {
            self.git.preview = Preview {
                title: s("not a git repository"),
                kind: PreviewKind::Text(vec![
                    s(""),
                    format!("  {} is not inside a git repository", self.root.display()),
                ]),
                ..Preview::default()
            };
            return;
        };
        let t = |args: &[&str]| -> Vec<String> {
            read_or_empty(&top, args)
                .split('\n')
                .map(|l| crate::text::sanitize(l.trim_end_matches('\r')))
                .collect()
        };
        let mut p = Preview::default();
        match self.preview_panel() {
            Panel::Status => {
                p.title = s("status");
                p.key = s("status");
                let mut lines = t(&["-c", "color.status=false", "status"]);
                while lines.last().is_some_and(|l| l.is_empty()) {
                    lines.pop();
                }
                p.kind = PreviewKind::Text(lines);
            }
            Panel::Files | Panel::Preview => match self.git.row().cloned() {
                None => {
                    p.title = s("working tree clean");
                    p.kind = PreviewKind::Text(vec![
                        s(""),
                        s("  nothing to commit, working tree clean"),
                    ]);
                }
                Some(Row::Header(sec, n)) => {
                    p.title = format!("{} ({n})", sec.title());
                    p.key = format!("h:{sec:?}");
                    let mut args = vec!["diff", "--stat", "--no-color"];
                    if sec == Section::Staged {
                        args.push("--cached");
                    }
                    p.kind = PreviewKind::Text(match sec {
                        Section::Untracked => self
                            .git
                            .status
                            .untracked
                            .iter()
                            .map(|e| format!(" {}", e.path))
                            .collect(),
                        Section::Conflicts => self
                            .git
                            .status
                            .conflicts
                            .iter()
                            .map(|e| format!(" {}", e.path))
                            .collect(),
                        _ => t(&args),
                    });
                }
                Some(Row::Dir { section, path, .. }) => {
                    p.title = format!("{path}/");
                    p.right = s(section.title());
                    p.key = format!("d:{section:?}:{path}");
                    let mut args = vec!["diff", "--no-color", "--no-ext-diff"];
                    if section == Section::Staged {
                        args.push("--cached");
                    }
                    args.extend(["--", &path]);
                    p.kind = PreviewKind::Text(if section == Section::Untracked {
                        self.git
                            .status
                            .untracked
                            .iter()
                            .filter(|e| e.path.starts_with(&format!("{path}/")))
                            .map(|e| format!("+ {}", e.path))
                            .collect()
                    } else {
                        t(&args)
                    });
                }
                Some(r @ Row::File { section, .. }) => {
                    let e = self.git.entry(&r).cloned().expect("entry");
                    p.title = match &e.orig {
                        Some(o) => format!("{o} → {}", e.path),
                        None => e.path.clone(),
                    };
                    p.key = format!("f:{section:?}:{}", e.path);
                    p.right = s(match section {
                        Section::Staged => "staged",
                        Section::Changes => "unstaged",
                        Section::Untracked => "untracked",
                        Section::Conflicts => "conflict",
                    });
                    p.kind = self.file_preview(&top, section, &e);
                }
            },
            Panel::Branches => {
                if let Some(b) = self.git.branches.get(self.git.bsel).cloned() {
                    p.title = b.name.clone();
                    p.right = s("log");
                    p.key = format!("b:{}", b.name);
                    let d = self.git.dirs.clone().expect("dirs");
                    p.kind = PreviewKind::Log(d.log(Some(&b.name), LOG_LIMIT));
                } else {
                    p.title = s("no branches");
                }
            }
            Panel::Stash => {
                if let Some(st) = self.git.stashes.get(self.git.ssel).cloned() {
                    p.title = st.name.clone();
                    p.right = st.subject.clone();
                    p.key = format!("s:{}", st.name);
                    p.kind = PreviewKind::Text(t(&[
                        "stash",
                        "show",
                        "--no-color",
                        "--stat",
                        "-p",
                        &st.name,
                    ]));
                } else {
                    p.title = s("no stashes");
                    p.kind =
                        PreviewKind::Text(vec![s(""), s("  s stashes the working tree changes")]);
                }
            }
            Panel::Log => {
                if let Some(c) = self
                    .git
                    .log
                    .get(self.git.lsel)
                    .and_then(|r| r.commit.clone())
                {
                    p.title = format!("{} {}", c.short, c.subject);
                    p.key = format!("c:{}", c.sha);
                    p.kind = PreviewKind::Text(t(&[
                        "show",
                        "--no-color",
                        "--stat",
                        "--patch",
                        "--format=fuller",
                        &c.sha,
                    ]));
                } else {
                    p.title = s("no commits yet");
                }
            }
        }
        if let PreviewKind::Text(t) = &p.kind {
            if t.iter().any(|l| l.starts_with("diff --git ")) {
                let mut dv = DiffView::parse(&t.join("\n"));
                dv.split = self.git.split;
                p.kind = PreviewKind::Patch(Box::new(dv));
            }
        }
        let mut old = std::mem::take(&mut self.git.preview);
        if old.key == p.key && !p.key.is_empty() {
            p.scroll = old.scroll;
            if let (PreviewKind::Diff(new), PreviewKind::Diff(o)) = (&mut p.kind, &old.kind) {
                new.sel = o.sel.min(new.fd.hunks.len().saturating_sub(1));
                new.lines = o.lines.clone();
                fix_lines(new);
            }
            if let (PreviewKind::Patch(new), PreviewKind::Patch(o)) = (&mut p.kind, &mut old.kind) {
                let doc = std::mem::take(&mut new.doc);
                o.set_doc(doc);
                std::mem::swap(new, o);
            }
        }
        self.git.preview = p;
        if let PreviewKind::Diff(h) = &self.git.preview.kind {
            if h.fd.hunks.is_empty() && self.git.panel == Panel::Preview && h.whole.is_none() {
                // Nothing left to stage here.
                self.git.panel = self.git.last_left;
            }
        }
        self.clamp_preview();
    }

    fn file_preview(&self, top: &std::path::Path, section: Section, e: &Entry) -> PreviewKind {
        match section {
            Section::Untracked => {
                let abs = top.join(&e.path);
                if let Some(what) = file_bytes_info(&abs) {
                    return PreviewKind::Text(vec![
                        s(""),
                        format!("  untracked {what} · Space stages it whole"),
                    ]);
                }
                let text = std::fs::read_to_string(&abs).unwrap_or_default();
                let mut fd = FileDiff::parse(&crate::git::added_diff(&e.path, &text));
                fd.new_file = true;
                PreviewKind::Diff(Box::new(HunkView::new(
                    section,
                    e.path.clone(),
                    fd,
                    Some("untracked file"),
                    self.split_fits(),
                )))
            }
            Section::Conflicts => {
                let out =
                    read_or_empty(top, &["diff", "--no-color", "--no-ext-diff", "--", &e.path]);
                PreviewKind::Text(
                    out.split('\n')
                        .map(|l| crate::text::sanitize(l.trim_end_matches('\r')))
                        .collect(),
                )
            }
            Section::Staged | Section::Changes => {
                let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-U3"];
                if section == Section::Staged {
                    args.push("--cached");
                    args.push("-M");
                } else {
                    args.push("--no-renames");
                }
                args.push("--");
                if let (Section::Staged, Some(o)) = (section, &e.orig) {
                    args.push(o);
                }
                args.push(&e.path);
                let out = read_or_empty(top, &args);
                let fd = FileDiff::parse(&out);
                let mut whole = fd.whole_file_only();
                if e.code == 'T' {
                    whole = Some("type change");
                }
                if whole == Some("no hunks") && !fd.raw.is_empty() {
                    whole = Some("mode change");
                }
                PreviewKind::Diff(Box::new(HunkView::new(
                    section,
                    e.path.clone(),
                    fd,
                    whole,
                    self.split_fits(),
                )))
            }
        }
    }

    /// The split view is asked for and the preview is wide enough.
    pub fn split_fits(&self) -> bool {
        self.git.split && self.git.prev_w >= SPLIT_MIN
    }

    /// Size the preview's diff for the last frame (split or unified).
    pub fn fit_preview(&mut self) {
        let on = self.split_fits();
        let (w, h) = (self.git.prev_w, self.git.prev_h);
        match &mut self.git.preview.kind {
            PreviewKind::Diff(hv) => hv.relayout(on),
            PreviewKind::Patch(dv) => {
                // The patch view has no selection markers: two more columns.
                dv.split = self.git.split;
                dv.prepare(w + 2, h);
            }
            _ => {}
        }
    }

    /// Keep the selected hunk (or line) in view.
    fn clamp_preview(&mut self) {
        let h = self.git.prev_h.max(1);
        let n = self.git.preview.len();
        let p = &mut self.git.preview;
        if let PreviewKind::Diff(hv) = &p.kind {
            if let Some((a, b)) = hv.focus_rows() {
                if a < p.scroll {
                    p.scroll = a;
                } else if b > p.scroll + h {
                    p.scroll = (b - h).min(a);
                }
            }
        }
        p.scroll = p.scroll.min(n.saturating_sub(h));
    }

    /// `]`/`[` in the preview: the next/previous file of the Files panel.
    fn preview_next_file(&mut self, d: isize) {
        let files: Vec<usize> = (0..self.git.rows.len())
            .filter(|&i| matches!(self.git.rows[i], Row::File { .. }))
            .collect();
        let cur = self.git.fsel;
        let to = if d > 0 {
            files.iter().copied().find(|&i| i > cur)
        } else {
            files.iter().rev().copied().find(|&i| i < cur)
        };
        match to {
            Some(i) => {
                self.git.fsel = i;
                self.git_preview();
                self.git.panel = Panel::Preview;
            }
            None => {
                self.flash = Some(if d > 0 {
                    "last file".into()
                } else {
                    "first file".into()
                })
            }
        }
    }

    // ───────────────────────── operations ─────────────────────────

    fn start(&mut self, op: Op) {
        let Some(top) = self.git.top() else {
            self.flash = Some("not a git repository".into());
            return;
        };
        if let Some(j) = &self.git.job {
            self.flash = Some(format!("busy: {}", j.op.label));
            return;
        }
        if op.bg {
            let (tx, rx) = channel();
            let steps = op.steps.clone();
            let net = op.network;
            std::thread::spawn(move || {
                let _ = tx.send(run_steps(&top, &steps, net));
            });
            self.git.job = Some(Job {
                op,
                started: Instant::now(),
                rx,
            });
        } else {
            let r = run_steps(&top, &op.steps, op.network);
            self.finish(op, r);
        }
    }

    /// Run an op and wait for it, also when it is a background one (tests).
    pub fn run_now(&mut self, mut op: Op) {
        op.bg = false;
        self.start(op);
    }

    fn finish(&mut self, op: Op, res: Result<String, String>) {
        self.git_refresh(true);
        match res {
            Ok(out) => {
                if op.follow == Follow::Autostash && self.autostash_conflicted(&out) {
                    self.git.modal = Some(Modal::Message {
                        title: s("stash re-apply conflicted"),
                        body: vec![
                            s("The rebase finished. Your local changes were stashed and re-applied, and that re-apply conflicted."),
                            s("The changes are still safe in the stash (autostash)."),
                            s("Conflicted files are in the work tree. Resolve them, or run git stash pop / git stash drop."),
                        ],
                        error: true,
                        scroll: 0,
                    });
                    return;
                }
                let last = out
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("");
                self.flash = Some(if op.network && !last.is_empty() {
                    format!("{}: {}", op.done, last.trim())
                } else {
                    op.done.clone()
                });
            }
            Err(err) => self.failed(op, err),
        }
    }

    fn failed(&mut self, op: Op, err: String) {
        let e = err.to_lowercase();
        match &op.follow {
            Follow::Push { remote, branch }
                if e.contains("[rejected]")
                    || e.contains("non-fast-forward")
                    || e.contains("fetch first") =>
            {
                let force = Op::network(
                    "push --force-with-lease",
                    &["push", "--force-with-lease", remote, branch],
                    Follow::None,
                    "pushed (force-with-lease)",
                );
                let pull = self.pull_op();
                let mut body = vec![
                    format!("the remote has commits {branch} does not have:"),
                    s(""),
                ];
                body.extend(
                    err.lines()
                        .map(String::from)
                        .filter(|l| !l.trim().is_empty() && !l.starts_with("hint:"))
                        .take(6),
                );
                body.push(s(""));
                body.push(s(
                    "p pulls first (recommended); f overwrites the remote branch",
                ));
                body.push(s(
                    "unless someone pushed since your last fetch (--force-with-lease).",
                ));
                self.git.modal = Some(Modal::Choice {
                    title: s("push rejected"),
                    body,
                    options: vec![
                        ('p', s("pull (--ff-only)"), pull),
                        ('f', s("force-with-lease"), force),
                    ],
                });
                return;
            }
            Follow::Pull
                if e.contains("not possible to fast-forward")
                    || e.contains("diverg")
                    || e.contains("--ff-only") =>
            {
                let mut body = vec![s("your branch and its upstream have diverged:"), s("")];
                body.extend(
                    err.lines()
                        .map(String::from)
                        .filter(|l| !l.trim().is_empty() && !l.starts_with("hint:"))
                        .take(6),
                );
                self.git.modal = Some(Modal::Choice {
                    title: s("pull: cannot fast-forward"),
                    body,
                    options: vec![
                        (
                            'r',
                            s("rebase onto upstream (pull --rebase)"),
                            Op::network(
                                "pull --rebase",
                                &["pull", "--rebase"],
                                Follow::Rebase,
                                "pulled (rebase)",
                            ),
                        ),
                        (
                            'm',
                            s("merge upstream (pull --no-rebase)"),
                            Op::network(
                                "pull --no-rebase",
                                &["pull", "--no-rebase", "--no-edit"],
                                Follow::None,
                                "pulled (merge)",
                            ),
                        ),
                    ],
                });
                return;
            }
            Follow::Rebase if e.contains("cannot pull with rebase") => {
                self.confirm(
                    s("stash local changes and rebase?"),
                    vec![
                        s("pull --rebase cannot run while you have local changes."),
                        s("pull --rebase --autostash stashes them, rebases onto upstream, then re-applies the stash."),
                        s("If the re-apply conflicts, the changes stay in the stash and the conflicted files are left in the work tree."),
                    ],
                    Op::network(
                        "pull --rebase --autostash",
                        &["pull", "--rebase", "--autostash"],
                        Follow::Autostash,
                        "pulled (rebase, autostash)",
                    ),
                );
                return;
            }
            Follow::DeleteBranch(b) if e.contains("not fully merged") => {
                self.git.modal = Some(Modal::Confirm {
                    title: format!("delete unmerged branch {b}?"),
                    body: vec![
                        format!("{b} has commits that are not merged anywhere."),
                        s("Deleting it with -D loses them (they stay in the reflog for a while)."),
                    ],
                    op: Op::local(
                        format!("branch -D {b}"),
                        vec![git_step(&["branch", "-D", b])],
                        format!("deleted {b}"),
                    ),
                });
                return;
            }
            _ => {}
        }
        let mut body: Vec<String> = err.lines().map(crate::text::sanitize).collect();
        if op.network {
            if let Some(h) = network_hint(&err) {
                body.push(s(""));
                body.push(format!("hint: {h}"));
            }
        }
        self.git.modal = Some(Modal::Message {
            title: format!("{} failed", op.label),
            body,
            error: true,
            scroll: 0,
        });
    }

    /// Rebase landed, but putting the autostash back conflicted. Git still
    /// exits 0; the note is in the output and the work tree has conflicts.
    fn autostash_conflicted(&self, out: &str) -> bool {
        let e = out.to_lowercase();
        e.contains("autostash resulted in conflicts")
            || e.contains("could not apply") && e.contains("autostash")
            || !self.git.status.conflicts.is_empty()
    }

    fn confirm(&mut self, title: String, body: Vec<String>, op: Op) {
        self.git.modal = Some(Modal::Confirm { title, body, op });
    }

    fn has_head(&self) -> bool {
        self.git.status.head.oid.is_some()
    }

    fn unstage_steps(&self, paths: &[&str]) -> Vec<Step> {
        let mut args: Vec<&str> = if self.has_head() {
            vec!["reset", "-q", "--"]
        } else {
            vec!["rm", "--cached", "-r", "-q", "--"]
        };
        args.extend(paths);
        vec![git_step(&args)]
    }

    fn pull_op(&self) -> Op {
        Op::network("pull", &["pull", "--ff-only"], Follow::Pull, "pulled")
    }

    // ───────────────────────── files ─────────────────────────

    /// Space on a files row: stage / unstage it.
    fn toggle_row(&mut self) {
        let Some(r) = self.git.row().cloned() else {
            return;
        };
        let sec = r.section();
        let paths: Vec<String> = match &r {
            Row::Header(..) => vec![],
            Row::Dir { path, .. } => vec![path.clone()],
            Row::File { .. } => {
                let e = self.git.entry(&r).cloned().expect("entry");
                let mut v = vec![e.path.clone()];
                if sec == Section::Staged {
                    v.extend(e.orig.clone());
                }
                v
            }
        };
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let (steps, done) = match (sec, &r) {
            (Section::Staged, Row::Header(..)) => (self.unstage_steps(&["."]), s("unstaged all")),
            (Section::Staged, _) => (self.unstage_steps(&refs), format!("unstaged {}", paths[0])),
            (Section::Conflicts, Row::File { .. }) => {
                let abs = self.git.top().unwrap_or_default().join(&paths[0]);
                let text = std::fs::read_to_string(&abs).unwrap_or_default();
                let op = Op::local(
                    "add",
                    vec![git_step(&["add", "--", &paths[0]])],
                    format!("marked {} resolved", paths[0]),
                );
                if text
                    .lines()
                    .any(|l| l.starts_with("<<<<<<<") || l.starts_with(">>>>>>>"))
                {
                    self.confirm(
                        format!("mark {} resolved?", paths[0]),
                        vec![s(
                            "The file still contains conflict markers (<<<<<<< / >>>>>>>).",
                        )],
                        op,
                    );
                } else {
                    self.start(op);
                }
                return;
            }
            (Section::Conflicts, _) => {
                self.flash = Some(
                    "resolve conflicts one file at a time: o ours · t theirs · b both (edit)"
                        .into(),
                );
                return;
            }
            (Section::Changes | Section::Untracked, Row::Header(..)) => {
                let mut v = vec![s("add"), s("-A"), s("--")];
                v.extend(self.git.status.section(sec).iter().map(|e| e.path.clone()));
                (
                    vec![Step::Git(v, None)],
                    format!("staged {}", sec.title().to_lowercase()),
                )
            }
            _ => {
                let mut a = vec!["add", "-A", "--"];
                a.extend(&refs);
                (vec![git_step(&a)], format!("staged {}", paths[0]))
            }
        };
        self.start(Op::local("stage", steps, done));
    }

    fn stage_all(&mut self) {
        let st = &self.git.status;
        if !st.changes.is_empty() || !st.untracked.is_empty() {
            self.start(Op::local(
                "add -A",
                vec![git_step(&["add", "-A"])],
                "staged all changes",
            ));
        } else if !st.staged.is_empty() {
            let steps = self.unstage_steps(&["."]);
            self.start(Op::local("unstage all", steps, "unstaged all"));
        } else {
            self.flash = Some("nothing to stage".into());
        }
    }

    fn discard_row(&mut self) {
        let Some(r) = self.git.row().cloned() else {
            return;
        };
        let top = self.git.top().unwrap_or_default();
        match (&r, r.section()) {
            (Row::Header(..), _) => {
                self.flash = Some("d discards one file or folder: select it first".into())
            }
            (_, Section::Conflicts) => {
                self.flash = Some("conflicts: o ours · t theirs · b both (edit)".into())
            }
            (Row::Dir { path, .. }, Section::Changes) => self.confirm(
                format!("discard unstaged changes in {path}/?"),
                vec![s("Every unstaged change under this folder is lost.")],
                Op::local(
                    "checkout",
                    vec![git_step(&["checkout", "--", path])],
                    format!("discarded changes in {path}/"),
                ),
            ),
            (Row::Dir { path, .. }, Section::Untracked) => self.confirm(
                format!("delete untracked files in {path}/?"),
                vec![s(
                    "Untracked files under this folder are deleted (ignored files stay).",
                )],
                Op::local(
                    "clean",
                    vec![git_step(&["clean", "-f", "-d", "-q", "--", path])],
                    format!("deleted untracked files in {path}/"),
                ),
            ),
            (Row::Dir { .. }, _) => {
                self.flash = Some(
                    "staged folders: unstage (Space) first, or discard files one at a time".into(),
                )
            }
            (Row::File { .. }, sec) => {
                let e = self.git.entry(&r).cloned().expect("entry");
                let p = e.path.clone();
                let (title, body, steps) = match sec {
                    Section::Untracked => (
                        format!("delete untracked {p}?"),
                        vec![s("The file is not in git: it is gone for good.")],
                        vec![Step::Remove(top.join(&p))],
                    ),
                    Section::Changes => (
                        format!("discard unstaged changes to {p}?"),
                        vec![s(
                            "The working copy goes back to the staged (or committed) version.",
                        )],
                        vec![git_step(&["checkout", "--", &p])],
                    ),
                    _ => {
                        let in_head =
                            read(&top, &["cat-file", "-e", &format!("HEAD:{p}")]).is_some();
                        let mut steps = vec![];
                        if in_head {
                            steps.push(git_step(&["checkout", "HEAD", "--", &p]));
                        } else {
                            steps.push(git_step(&["rm", "-q", "-f", "--", &p]));
                        }
                        if let Some(o) = &e.orig {
                            steps.push(git_step(&["checkout", "HEAD", "--", o]));
                        }
                        (
                            format!("discard all changes to {p}?"),
                            vec![
                                s("Staged and unstaged changes are lost."),
                                if in_head {
                                    s("The file goes back to its last committed version.")
                                } else {
                                    s("The file is new: it is deleted.")
                                },
                            ],
                            steps,
                        )
                    }
                };
                self.confirm(
                    title,
                    body,
                    Op::local("discard", steps, format!("discarded {p}")),
                );
            }
        }
    }

    fn ignore_row(&mut self) {
        let Some(r) = self.git.row().cloned() else {
            return;
        };
        let line = match (&r, r.section()) {
            (Row::Dir { path, .. }, _) => format!("/{path}/"),
            (Row::File { .. }, _) => format!(
                "/{}",
                self.git
                    .entry(&r)
                    .map(|e| e.path.clone())
                    .unwrap_or_default()
            ),
            _ => {
                self.flash = Some("i adds a file or folder to .gitignore: select one".into());
                return;
            }
        };
        let top = self.git.top().unwrap_or_default();
        let mut body = vec![format!("Appends `{line}` to .gitignore.")];
        if r.section() != Section::Untracked {
            body.push(s(
                "It is tracked: git keeps tracking it until `git rm --cached`.",
            ));
        }
        self.confirm(
            format!("ignore {line}?"),
            body,
            Op::local(
                ".gitignore",
                vec![Step::Append(top.join(".gitignore"), line.clone())],
                format!("added {line} to .gitignore"),
            ),
        );
    }

    fn resolve(&mut self, side: char) {
        let Some(r) = self.git.row().cloned() else {
            return;
        };
        let Some(e) = self
            .git
            .entry(&r)
            .cloned()
            .filter(|_| r.section() == Section::Conflicts)
        else {
            return;
        };
        let p = e.path;
        match side {
            'b' => {
                // Both: edit by hand in the files view, at the first marker.
                let abs = self.git.top().unwrap_or_default().join(&p);
                let line = std::fs::read_to_string(&abs)
                    .ok()
                    .and_then(|t| t.lines().position(|l| l.starts_with("<<<<<<<")))
                    .map(|i| i + 1);
                self.set_mode(Mode::Files);
                self.tree.reveal(&abs);
                self.open(&abs, line);
                self.focus = crate::app::Focus::Viewer;
                self.flash = Some(format!(
                    "{p}: edit the conflict, then Space in 3 Git marks it resolved"
                ));
            }
            _ => {
                let (flag, name) = if side == 'o' {
                    ("--ours", "ours")
                } else {
                    ("--theirs", "theirs")
                };
                self.confirm(
                    format!("resolve {p} with {name}?"),
                    vec![format!(
                        "The file becomes the {name} version and is staged; edits in it are lost."
                    )],
                    Op::local(
                        format!("checkout {flag}"),
                        vec![
                            git_step(&["checkout", flag, "--", &p]),
                            git_step(&["add", "--", &p]),
                        ],
                        format!("{p}: resolved with {name}"),
                    ),
                );
            }
        }
    }

    // ───────────────────────── hunks ─────────────────────────

    /// Space in the preview: stage/unstage the hunk (or picked lines).
    fn apply_hunk(&mut self, discard: bool) {
        let PreviewKind::Diff(hv) = &self.git.preview.kind else {
            return;
        };
        let hv = hv.clone();
        if let Some(why) = hv.whole {
            if discard {
                self.flash = Some(format!("{why}: d in the files panel discards it whole"));
            } else {
                self.flash = Some(format!("{why}: staged as a whole"));
                self.toggle_row_for(&hv);
            }
            return;
        }
        let picked = hv.picked();
        let (reverse, cached, what) = match (hv.section, discard) {
            (Section::Changes, false) => (false, true, "staged"),
            (Section::Staged, false) => (true, true, "unstaged"),
            (Section::Changes, true) => (true, false, "discarded"),
            _ => {
                self.flash = Some("d discards unstaged hunks only: unstage it first".into());
                return;
            }
        };
        let Some(patch) = hv.fd.hunk_patch(hv.sel, picked.as_ref(), reverse) else {
            self.flash = Some("no changed line selected".into());
            return;
        };
        let mut args = vec![s("apply"), s("--whitespace=nowarn")];
        if cached {
            args.push(s("--cached"));
        }
        if reverse {
            args.push(s("--reverse"));
        }
        args.push(s("-"));
        let unit = if picked.is_some() { "lines" } else { "hunk" };
        let op = Op::local(
            format!("apply ({what} {unit})"),
            vec![Step::Git(args, Some(patch))],
            format!(
                "{what} {unit} {}/{} of {}",
                hv.sel + 1,
                hv.fd.hunks.len(),
                hv.path
            ),
        );
        if discard {
            self.confirm(
                format!("discard {unit} {} of {}?", hv.sel + 1, hv.path),
                vec![s("These unstaged changes are lost.")],
                op,
            );
        } else {
            if let PreviewKind::Diff(h) = &mut self.git.preview.kind {
                // After the patch the remaining lines shift; leave line mode
                // on the same hunk position.
                if let Some(ls) = &mut h.lines {
                    ls.anchor = None;
                }
            }
            self.start(op);
            self.fix_line_cursor();
        }
    }

    /// After staging lines the hunk changed: keep the cursor on a change.
    fn fix_line_cursor(&mut self) {
        if let PreviewKind::Diff(h) = &mut self.git.preview.kind {
            fix_lines(h);
        }
        self.clamp_preview();
    }

    fn toggle_row_for(&mut self, hv: &HunkView) {
        if let Some(i) = self.git.rows.iter().position(|r| {
            r.section() == hv.section && self.git.entry(r).is_some_and(|e| e.path == hv.path)
        }) {
            self.git.fsel = i;
            self.toggle_row();
        }
    }

    fn move_hunk(&mut self, d: isize) {
        if let PreviewKind::Diff(h) = &mut self.git.preview.kind {
            match &mut h.lines {
                Some(ls) => {
                    // Line mode: the next/previous change line, across hunks.
                    let mut flat: Vec<(usize, usize)> = vec![];
                    for (hi, hk) in h.fd.hunks.iter().enumerate() {
                        flat.extend(hk.changes().into_iter().map(|c| (hi, c)));
                    }
                    if let Some(pos) = flat.iter().position(|&x| x == (h.sel, ls.cursor)) {
                        let np = (pos as isize + d).clamp(0, flat.len() as isize - 1) as usize;
                        let (hi, c) = flat[np];
                        if hi != h.sel {
                            ls.anchor = None;
                        }
                        h.sel = hi;
                        ls.cursor = c;
                    }
                }
                None => {
                    let n = h.fd.hunks.len();
                    if n > 0 {
                        h.sel = (h.sel as isize + d).clamp(0, n as isize - 1) as usize;
                    }
                }
            }
        }
        self.clamp_preview();
    }

    fn toggle_line_mode(&mut self) {
        if let PreviewKind::Diff(h) = &mut self.git.preview.kind {
            if let Some(why) = h.whole {
                self.flash = Some(format!("{why}: no line staging"));
                return;
            }
            h.lines = match h.lines {
                Some(_) => None,
                None => {
                    h.fd.hunks
                        .get(h.sel)
                        .and_then(|x| x.changes().first().copied())
                        .map(|c| LineSel {
                            cursor: c,
                            anchor: None,
                        })
                }
            };
        }
        self.clamp_preview();
    }

    // ───────────────────────── branches / stash ─────────────────────────

    fn checkout_branch(&mut self) {
        let Some(b) = self.git.branches.get(self.git.bsel).cloned() else {
            return;
        };
        if b.head {
            self.flash = Some(format!("already on {}", b.name));
            return;
        }
        let steps = if b.remote {
            let local = b
                .name
                .split_once('/')
                .map_or(b.name.as_str(), |x| x.1)
                .to_string();
            if self
                .git
                .branches
                .iter()
                .any(|x| !x.remote && x.name == local)
            {
                vec![git_step(&["switch", &local])]
            } else {
                vec![git_step(&["switch", "--track", &b.name])]
            }
        } else {
            vec![git_step(&["switch", &b.name])]
        };
        self.start(Op::local(
            "switch",
            steps,
            format!("switched to {}", b.name),
        ));
    }

    fn delete_branch(&mut self) {
        let Some(b) = self.git.branches.get(self.git.bsel).cloned() else {
            return;
        };
        if b.remote {
            self.flash = Some(
                "remote branches are not deleted from here (git push <remote> --delete <branch>)"
                    .into(),
            );
            return;
        }
        if b.head {
            self.flash = Some(format!(
                "{} is checked out: switch to another branch first",
                b.name
            ));
            return;
        }
        let mut op = Op::local(
            format!("branch -d {}", b.name),
            vec![git_step(&["branch", "-d", &b.name])],
            format!("deleted {}", b.name),
        );
        op.follow = Follow::DeleteBranch(b.name.clone());
        self.confirm(
            format!("delete branch {}?", b.name),
            vec![s(
                "Uses `git branch -d` (refuses if unmerged; you can then force it).",
            )],
            op,
        );
    }

    fn merge_branch(&mut self) {
        let Some(b) = self.git.branches.get(self.git.bsel).cloned() else {
            return;
        };
        if b.head {
            self.flash = Some("cannot merge a branch into itself".into());
            return;
        }
        let cur = self
            .git
            .status
            .head
            .branch
            .clone()
            .unwrap_or_else(|| s("HEAD"));
        self.confirm(
            format!("merge {} into {cur}?", b.name),
            vec![s(
                "`git merge --no-edit`; conflicts show in Files → Conflicts.",
            )],
            Op::local(
                "merge",
                vec![git_step(&["merge", "--no-edit", &b.name])],
                format!("merged {} into {cur}", b.name),
            ),
        );
    }

    fn stash_op(&mut self, what: char) {
        let Some(st) = self.git.stashes.get(self.git.ssel).cloned() else {
            self.flash = Some("no stash".into());
            return;
        };
        match what {
            'a' => self.start(Op::local(
                "stash apply",
                vec![git_step(&["stash", "apply", &st.name])],
                format!("applied {}", st.name),
            )),
            'p' => self.start(Op::local(
                "stash pop",
                vec![git_step(&["stash", "pop", &st.name])],
                format!("popped {}", st.name),
            )),
            _ => self.confirm(
                format!("drop {}?", st.name),
                vec![st.subject.clone(), s("The stash is deleted.")],
                Op::local(
                    "stash drop",
                    vec![git_step(&["stash", "drop", &st.name])],
                    format!("dropped {}", st.name),
                ),
            ),
        }
    }

    // ───────────────────────── commit / network ─────────────────────────

    fn open_commit(&mut self, amend: bool) {
        let Some(top) = self.git.top() else {
            return;
        };
        let st = &self.git.status;
        if amend && !self.has_head() {
            self.flash = Some("nothing to amend: no commit yet".into());
            return;
        }
        if !amend && st.staged.is_empty() && st.head.state != Some("MERGING") {
            self.flash = Some(if st.changes.is_empty() && st.untracked.is_empty() {
                "nothing to commit".into()
            } else {
                "nothing staged: Space stages a file, a stages all".into()
            });
            return;
        }
        if !st.conflicts.is_empty() {
            self.flash = Some("resolve the conflicts first".into());
            return;
        }
        let history: Vec<String> = read_or_empty(&top, &["log", "-n", "50", "--format=%s"])
            .lines()
            .map(String::from)
            .collect();
        let mut ed = Editor {
            lines: vec![String::new()],
            amend,
            history,
            ..Editor::default()
        };
        if amend {
            let msg = read_or_empty(&top, &["log", "-1", "--format=%B"]);
            ed.set(msg.trim_end());
            ed.pushed = st.head.upstream.is_some() && st.head.ahead == 0;
        } else if st.head.state == Some("MERGING") {
            let m =
                std::fs::read_to_string(self.git.dirs.as_ref().unwrap().git_dir.join("MERGE_MSG"))
                    .unwrap_or_default();
            let m: Vec<&str> = m.lines().filter(|l| !l.starts_with('#')).collect();
            ed.set(m.join("\n").trim_end());
        }
        self.git.modal = Some(Modal::Commit(ed));
    }

    fn do_commit(&mut self, ed: &Editor) {
        let msg = ed.text();
        if msg.trim().is_empty() {
            self.flash = Some("empty message: commit cancelled".into());
            return;
        }
        let mut args = vec![s("commit")];
        if ed.amend {
            args.push(s("--amend"));
        }
        args.extend([s("-F"), s("-")]);
        let subject = msg.lines().next().unwrap_or("").to_string();
        self.start(Op {
            label: s(if ed.amend { "commit --amend" } else { "commit" }),
            steps: vec![Step::Git(args, Some(format!("{msg}\n")))],
            bg: true,
            network: false,
            follow: Follow::None,
            done: format!(
                "{}: {subject}",
                if ed.amend { "amended" } else { "committed" }
            ),
        });
    }

    fn push(&mut self) {
        let h = self.git.status.head.clone();
        let Some(branch) = h.branch else {
            self.flash = Some("detached HEAD: check out a branch to push".into());
            return;
        };
        let remotes = self
            .git
            .dirs
            .as_ref()
            .map(|d| d.remotes())
            .unwrap_or_default();
        if remotes.is_empty() {
            self.git.modal = Some(Modal::Message {
                title: s("no remote"),
                body: vec![
                    s("This repository has no remote to push to."),
                    s(""),
                    s("Add one: git remote add origin <url>"),
                ],
                error: true,
                scroll: 0,
            });
            return;
        }
        match h.upstream {
            Some(up) => {
                let remote = up.split_once('/').map_or(up.as_str(), |x| x.0).to_string();
                let op = Op::network(
                    format!("push {branch}"),
                    &["push"],
                    Follow::Push {
                        remote,
                        branch: branch.clone(),
                    },
                    "pushed",
                );
                self.start(op);
            }
            None => {
                let remote = if remotes.iter().any(|r| r == "origin") {
                    s("origin")
                } else {
                    remotes[0].clone()
                };
                let op = Op::network(
                    format!("push -u {remote} {branch}"),
                    &["push", "-u", &remote, &branch],
                    Follow::Push {
                        remote: remote.clone(),
                        branch: branch.clone(),
                    },
                    "pushed",
                );
                self.confirm(
                    format!("push {branch} to {remote}?"),
                    vec![format!(
                        "{branch} has no upstream yet: `git push -u {remote} {branch}` sets it."
                    )],
                    op,
                );
            }
        }
    }

    fn pull(&mut self) {
        if self.git.status.head.upstream.is_none() {
            self.flash = Some("no upstream to pull from: push with P first (sets it)".into());
            return;
        }
        let op = self.pull_op();
        self.start(op);
    }

    // ───────────────────────── input ─────────────────────────

    fn cycle(&mut self, d: isize) {
        let cur = self.git.panel;
        let order: Vec<Panel> = LEFT.iter().copied().chain([Panel::Preview]).collect();
        let i = order.iter().position(|p| *p == cur).unwrap_or(1);
        let mut n = (i as isize + d).rem_euclid(order.len() as isize) as usize;
        if cur == Panel::Preview && d < 0 {
            n = order
                .iter()
                .position(|p| *p == self.git.last_left)
                .unwrap_or(1);
        }
        self.focus_panel(order[n]);
    }

    pub fn focus_panel(&mut self, p: Panel) {
        if p != Panel::Preview {
            let changed = self.git.last_left != p;
            self.git.last_left = p;
            self.git.panel = p;
            if changed {
                self.git_preview();
            }
        } else {
            self.git.panel = p;
        }
    }

    fn list_move(&mut self, d: isize) {
        let page = |h: usize| h.max(1) as isize;
        let _ = page;
        match self.git.panel {
            Panel::Files => {
                let n = self.git.rows.len();
                self.git.fsel =
                    (self.git.fsel as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize;
            }
            Panel::Branches => {
                let n = self.git.branches.len();
                self.git.bsel =
                    (self.git.bsel as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize;
            }
            Panel::Stash => {
                let n = self.git.stashes.len();
                self.git.ssel =
                    (self.git.ssel as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize;
            }
            Panel::Log => {
                let c = self.git.commit_rows();
                if let Some(pos) = c.iter().position(|&i| i == self.git.lsel) {
                    let np = (pos as isize + d).clamp(0, c.len() as isize - 1) as usize;
                    self.git.lsel = c[np];
                }
            }
            _ => return,
        }
        self.git_preview();
    }

    fn panel_height(&self, p: Panel) -> usize {
        self.git
            .areas
            .panels
            .iter()
            .find(|x| x.0 == p)
            .map_or(5, |x| x.1.height.saturating_sub(1) as usize)
    }

    pub fn on_git_key(&mut self, k: KeyEvent) -> Flow {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        if self.git.help {
            self.git.help = false;
            return Flow::Continue;
        }
        if let Some(m) = self.git.modal.take() {
            self.on_modal_key(m, k);
            return Flow::Continue;
        }
        self.flash = None;
        if alt {
            if let KeyCode::Char(c @ '1'..='5') = k.code {
                self.focus_panel(LEFT[c as usize - '1' as usize]);
                return Flow::Continue;
            }
        }
        if self.git.dirs.is_none() {
            match k.code {
                KeyCode::Char('q') | KeyCode::Esc => return Flow::Quit,
                KeyCode::Char(c) if crate::app::VIEWS.iter().any(|v| v.1 == c) => {
                    if let Some(v) = crate::app::VIEWS.iter().find(|v| v.1 == c) {
                        self.set_mode(v.0);
                    }
                }
                KeyCode::Char('?') => self.git.help = true,
                _ => {}
            }
            return Flow::Continue;
        }
        let panel = self.git.panel;
        let conflict = panel == Panel::Files
            && self.git.row().is_some_and(|r| {
                r.section() == Section::Conflicts && matches!(r, Row::File { .. })
            });
        // Panel keys first.
        let handled = match panel {
            Panel::Preview => self.on_preview_key(k),
            Panel::Files => match k.code {
                KeyCode::Char(' ') => {
                    self.toggle_row();
                    true
                }
                KeyCode::Enter => {
                    if matches!(self.git.preview.kind, PreviewKind::Diff(_))
                        || !self.git.preview.is_empty()
                    {
                        self.git.panel = Panel::Preview;
                    }
                    true
                }
                KeyCode::Char('a') => {
                    self.stage_all();
                    true
                }
                KeyCode::Char('d') => {
                    self.discard_row();
                    true
                }
                KeyCode::Char('i') => {
                    self.ignore_row();
                    true
                }
                KeyCode::Char(c @ ('o' | 't' | 'b')) if conflict => {
                    self.resolve(c);
                    true
                }
                KeyCode::Char('t') => {
                    self.git.tree = !self.git.tree;
                    self.git_refresh(false);
                    self.flash = Some(if self.git.tree {
                        "tree view".into()
                    } else {
                        "flat list".into()
                    });
                    true
                }
                KeyCode::Char('s') => {
                    self.git.modal = Some(Modal::Prompt {
                        title: s("stash message (optional)"),
                        text: String::new(),
                        then: PromptThen::Stash,
                    });
                    true
                }
                _ => false,
            },
            Panel::Branches => match k.code {
                KeyCode::Char(' ') | KeyCode::Enter => {
                    self.checkout_branch();
                    true
                }
                KeyCode::Char('n') => {
                    self.git.modal = Some(Modal::Prompt {
                        title: format!(
                            "new branch from {}",
                            self.git
                                .status
                                .head
                                .branch
                                .clone()
                                .unwrap_or_else(|| s("HEAD"))
                        ),
                        text: String::new(),
                        then: PromptThen::NewBranch,
                    });
                    true
                }
                KeyCode::Char('D') => {
                    self.delete_branch();
                    true
                }
                KeyCode::Char('M') => {
                    self.merge_branch();
                    true
                }
                KeyCode::Char('R') => {
                    match self.git.branches.get(self.git.bsel).cloned() {
                        Some(b) if !b.remote => {
                            self.git.modal = Some(Modal::Prompt {
                                title: format!("rename {}", b.name),
                                text: b.name.clone(),
                                then: PromptThen::Rename(b.name),
                            })
                        }
                        Some(_) => {
                            self.flash = Some("remote branches are not renamed from here".into())
                        }
                        None => {}
                    }
                    true
                }
                _ => false,
            },
            Panel::Stash => match k.code {
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.stash_op('a');
                    true
                }
                KeyCode::Char('g') => {
                    self.stash_op('p');
                    true
                }
                KeyCode::Char('D') => {
                    self.stash_op('d');
                    true
                }
                KeyCode::Char('s') => {
                    self.git.modal = Some(Modal::Prompt {
                        title: s("stash message (optional)"),
                        text: String::new(),
                        then: PromptThen::Stash,
                    });
                    true
                }
                _ => false,
            },
            Panel::Log | Panel::Status => match k.code {
                KeyCode::Enter => {
                    self.git.panel = Panel::Preview;
                    true
                }
                _ => false,
            },
        };
        if handled {
            return Flow::Continue;
        }
        let lh = self.panel_height(panel) as isize;
        match k.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Char('c') if ctrl => return Flow::Quit,
            KeyCode::Esc => {}
            KeyCode::Char('?') => self.git.help = true,
            KeyCode::Char(c) if crate::app::VIEWS.iter().any(|v| v.1 == c) => {
                if let Some(v) = crate::app::VIEWS.iter().find(|v| v.1 == c) {
                    self.set_mode(v.0);
                }
            }
            KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => self.cycle(1),
            KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => self.cycle(-1),
            KeyCode::Char('j') | KeyCode::Down => self.list_move(1),
            KeyCode::Char('k') | KeyCode::Up => self.list_move(-1),
            KeyCode::PageDown => self.list_move(lh),
            KeyCode::PageUp => self.list_move(-lh),
            KeyCode::Char('g') | KeyCode::Home => self.list_move(-1_000_000),
            KeyCode::Char('G') | KeyCode::End => self.list_move(1_000_000),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.git_refresh(true);
                self.flash = Some("refreshed".into());
            }
            KeyCode::Char('c') => self.open_commit(false),
            KeyCode::Char('A') => self.open_commit(true),
            KeyCode::Char('P') => self.push(),
            KeyCode::Char('p') => self.pull(),
            KeyCode::Char('f') => self.start(Op::network(
                "fetch",
                &["fetch", "--all"],
                Follow::None,
                "fetched",
            )),
            _ => {}
        }
        Flow::Continue
    }

    /// Preview keys; false when the key is not the preview's.
    fn on_preview_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let h = self.git.prev_h.max(1) as isize;
        let is_diff = matches!(&self.git.preview.kind, PreviewKind::Diff(hv) if hv.whole.is_none() && !hv.fd.hunks.is_empty());
        let in_lines =
            matches!(&self.git.preview.kind, PreviewKind::Diff(hv) if hv.lines.is_some());
        if let PreviewKind::Patch(dv) = &mut self.git.preview.kind {
            if dv.jump.is_none()
                && matches!(k.code, KeyCode::Esc | KeyCode::Char('h') | KeyCode::Left)
            {
                self.focus_panel(self.git.last_left);
                return true;
            }
            let used = dv.on_key(k) == Outcome::Handled;
            if let Some(m) = dv.flash.take() {
                self.flash = Some(m);
            }
            if k.code == KeyCode::Char('s') {
                self.git.split = dv.split;
            }
            return used;
        }
        let file_diff = matches!(self.git.preview.kind, PreviewKind::Diff(_));
        if file_diff && self.git.preview_from_files() {
            match k.code {
                KeyCode::Char(']') => {
                    self.preview_next_file(1);
                    return true;
                }
                KeyCode::Char('[') => {
                    self.preview_next_file(-1);
                    return true;
                }
                KeyCode::Char('f') => {
                    self.focus_panel(Panel::Files);
                    return true;
                }
                _ => {}
            }
        }
        if file_diff && k.code == KeyCode::Char('s') {
            self.git.split = !self.git.split;
            self.flash = Some(if self.git.split && self.git.prev_w < SPLIT_MIN {
                format!("split view needs {SPLIT_MIN} columns: showing unified")
            } else if self.git.split {
                "split view".into()
            } else {
                "unified view".into()
            });
            self.fit_preview();
            self.clamp_preview();
            return true;
        }
        let scroll = |app: &mut App, d: isize| {
            let n = app.git.preview.len();
            let max = n.saturating_sub(app.git.prev_h.max(1));
            app.git.preview.scroll =
                (app.git.preview.scroll as isize + d).clamp(0, max as isize) as usize;
        };
        match k.code {
            KeyCode::Esc if in_lines => self.toggle_line_mode(),
            KeyCode::Esc | KeyCode::Char('h') | KeyCode::Left => {
                self.focus_panel(self.git.last_left)
            }
            KeyCode::Char('j') | KeyCode::Down if is_diff => self.move_hunk(1),
            KeyCode::Char('k') | KeyCode::Up if is_diff => self.move_hunk(-1),
            KeyCode::Char('n') if is_diff && !in_lines => self.move_hunk(1),
            KeyCode::Char('N') if is_diff && !in_lines => self.move_hunk(-1),
            KeyCode::Char('j') | KeyCode::Down => scroll(self, 1),
            KeyCode::Char('k') | KeyCode::Up => scroll(self, -1),
            KeyCode::Char('d') if ctrl => scroll(self, h / 2),
            KeyCode::Char('u') if ctrl => scroll(self, -h / 2),
            KeyCode::PageDown => scroll(self, h),
            KeyCode::PageUp => scroll(self, -h),
            KeyCode::Char('g') | KeyCode::Home if is_diff => self.move_hunk(-1_000_000),
            KeyCode::Char('G') | KeyCode::End if is_diff => self.move_hunk(1_000_000),
            KeyCode::Char('g') | KeyCode::Home => self.git.preview.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => scroll(self, 1_000_000),
            KeyCode::Char(' ') if matches!(self.git.preview.kind, PreviewKind::Diff(_)) => {
                self.apply_hunk(false)
            }
            KeyCode::Char('d') if matches!(self.git.preview.kind, PreviewKind::Diff(_)) => {
                self.apply_hunk(true)
            }
            KeyCode::Enter | KeyCode::Char('v') if !is_diff => {
                if let PreviewKind::Diff(hv) = &self.git.preview.kind {
                    self.flash = Some(format!(
                        "{}: no line staging",
                        hv.whole.unwrap_or("no hunks")
                    ));
                }
            }
            KeyCode::Enter => self.toggle_line_mode(),
            KeyCode::Char('v') => {
                if !in_lines {
                    self.toggle_line_mode();
                }
                if let PreviewKind::Diff(hv) = &mut self.git.preview.kind {
                    if let Some(ls) = &mut hv.lines {
                        ls.anchor = match ls.anchor {
                            Some(_) => None,
                            None => Some(ls.cursor),
                        };
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn on_modal_key(&mut self, m: Modal, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match m {
            Modal::Confirm { title, body, op } => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.start(op),
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
                    self.flash = Some("cancelled".into())
                }
                _ => self.git.modal = Some(Modal::Confirm { title, body, op }),
            },
            Modal::Choice {
                title,
                body,
                options,
            } => match k.code {
                KeyCode::Esc | KeyCode::Char('q') => self.flash = Some("cancelled".into()),
                KeyCode::Char(c) if options.iter().any(|o| o.0 == c) => {
                    let op = options.into_iter().find(|o| o.0 == c).expect("option").2;
                    self.start(op);
                }
                _ => {
                    self.git.modal = Some(Modal::Choice {
                        title,
                        body,
                        options,
                    })
                }
            },
            Modal::Message {
                title,
                body,
                error,
                mut scroll,
            } => match k.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    scroll = (scroll + 1).min(body.len().saturating_sub(1));
                    self.git.modal = Some(Modal::Message {
                        title,
                        body,
                        error,
                        scroll,
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    scroll = scroll.saturating_sub(1);
                    self.git.modal = Some(Modal::Message {
                        title,
                        body,
                        error,
                        scroll,
                    });
                }
                _ => {}
            },
            Modal::Prompt {
                title,
                mut text,
                then,
            } => match k.code {
                KeyCode::Esc => self.flash = Some("cancelled".into()),
                KeyCode::Enter => self.prompt_done(then, text.trim().to_string()),
                KeyCode::Backspace => {
                    text.pop();
                    self.git.modal = Some(Modal::Prompt { title, text, then });
                }
                KeyCode::Char(c) if !ctrl => {
                    text.push(c);
                    self.git.modal = Some(Modal::Prompt { title, text, then });
                }
                _ => self.git.modal = Some(Modal::Prompt { title, text, then }),
            },
            Modal::Commit(mut ed) => {
                let commit = match k.code {
                    KeyCode::Esc => {
                        self.flash = Some("commit cancelled".into());
                        return;
                    }
                    KeyCode::Char('s') if ctrl => true,
                    KeyCode::Enter if alt => {
                        newline(&mut ed);
                        false
                    }
                    KeyCode::Char('j') if ctrl => {
                        newline(&mut ed);
                        false
                    }
                    KeyCode::Enter => {
                        if ed.lines[ed.row].trim().is_empty() && !ed.is_empty() {
                            true
                        } else {
                            newline(&mut ed);
                            false
                        }
                    }
                    KeyCode::Up | KeyCode::Down if ed.is_empty() || ed.hidx.is_some() => {
                        let n = ed.history.len();
                        if n > 0 {
                            let i = match (ed.hidx, k.code) {
                                (None, KeyCode::Up) => Some(0),
                                (None, _) => None,
                                (Some(i), KeyCode::Up) => Some((i + 1).min(n - 1)),
                                (Some(0), _) => None,
                                (Some(i), _) => Some(i - 1),
                            };
                            ed.hidx = i;
                            let t = i.map(|i| ed.history[i].clone()).unwrap_or_default();
                            ed.set(&t);
                        }
                        false
                    }
                    KeyCode::Up => {
                        if ed.row > 0 {
                            ed.row -= 1;
                            ed.col = ed.col.min(ed.lines[ed.row].chars().count());
                        }
                        false
                    }
                    KeyCode::Down => {
                        if ed.row + 1 < ed.lines.len() {
                            ed.row += 1;
                            ed.col = ed.col.min(ed.lines[ed.row].chars().count());
                        }
                        false
                    }
                    KeyCode::Left => {
                        if ed.col > 0 {
                            ed.col -= 1;
                        } else if ed.row > 0 {
                            ed.row -= 1;
                            ed.col = ed.lines[ed.row].chars().count();
                        }
                        false
                    }
                    KeyCode::Right => {
                        if ed.col < ed.lines[ed.row].chars().count() {
                            ed.col += 1;
                        } else if ed.row + 1 < ed.lines.len() {
                            ed.row += 1;
                            ed.col = 0;
                        }
                        false
                    }
                    KeyCode::Home => {
                        ed.col = 0;
                        false
                    }
                    KeyCode::End => {
                        ed.col = ed.lines[ed.row].chars().count();
                        false
                    }
                    KeyCode::Backspace => {
                        ed.hidx = None;
                        if ed.col > 0 {
                            let b = ed.byte();
                            let prev = ed.lines[ed.row][..b]
                                .char_indices()
                                .last()
                                .map_or(0, |x| x.0);
                            ed.lines[ed.row].replace_range(prev..b, "");
                            ed.col -= 1;
                        } else if ed.row > 0 {
                            let cur = ed.lines.remove(ed.row);
                            ed.row -= 1;
                            ed.col = ed.lines[ed.row].chars().count();
                            ed.lines[ed.row].push_str(&cur);
                        }
                        false
                    }
                    KeyCode::Delete => {
                        let b = ed.byte();
                        if b < ed.lines[ed.row].len() {
                            let next = ed.lines[ed.row][b..]
                                .chars()
                                .next()
                                .map_or(0, char::len_utf8);
                            ed.lines[ed.row].replace_range(b..b + next, "");
                        } else if ed.row + 1 < ed.lines.len() {
                            let nx = ed.lines.remove(ed.row + 1);
                            ed.lines[ed.row].push_str(&nx);
                        }
                        false
                    }
                    KeyCode::Char(c) if !ctrl => {
                        ed.hidx = None;
                        let b = ed.byte();
                        ed.lines[ed.row].insert(b, c);
                        ed.col += 1;
                        false
                    }
                    _ => false,
                };
                if commit {
                    self.do_commit(&ed);
                } else {
                    self.git.modal = Some(Modal::Commit(ed));
                }
            }
        }
    }

    fn prompt_done(&mut self, then: PromptThen, text: String) {
        match then {
            PromptThen::NewBranch => {
                if text.is_empty() {
                    self.flash = Some("no name: cancelled".into());
                    return;
                }
                self.start(Op::local(
                    "switch -c",
                    vec![git_step(&["switch", "-c", &text])],
                    format!("created and switched to {text}"),
                ));
            }
            PromptThen::Rename(old) => {
                if text.is_empty() || text == old {
                    self.flash = Some("unchanged".into());
                    return;
                }
                self.start(Op::local(
                    "branch -m",
                    vec![git_step(&["branch", "-m", &old, &text])],
                    format!("renamed {old} to {text}"),
                ));
            }
            PromptThen::Stash => {
                let mut args = vec!["stash", "push"];
                if !text.is_empty() {
                    args.extend(["-m", &text]);
                }
                self.start(Op::local(
                    "stash",
                    vec![git_step(&args)],
                    s("stashed the working tree changes"),
                ));
            }
        }
    }

    pub fn on_git_mouse(&mut self, m: MouseEvent) {
        if self.git.modal.is_some() || self.git.help {
            return;
        }
        let inside = |r: Rect| {
            m.column >= r.x && m.column < r.x + r.width && m.row >= r.y && m.row < r.y + r.height
        };
        let hit = self
            .git
            .areas
            .panels
            .iter()
            .find(|(_, r)| inside(*r))
            .cloned();
        let preview = self.areas.viewer.filter(|r| inside(*r));
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let d: isize = if m.kind == MouseEventKind::ScrollDown {
                    3
                } else {
                    -3
                };
                if let (true, PreviewKind::Patch(dv)) =
                    (preview.is_some(), &mut self.git.preview.kind)
                {
                    dv.scroll_by(d);
                } else if preview.is_some() {
                    let max = self
                        .git
                        .preview
                        .len()
                        .saturating_sub(self.git.prev_h.max(1));
                    self.git.preview.scroll =
                        (self.git.preview.scroll as isize + d).clamp(0, max as isize) as usize;
                } else if let Some((p, _)) = hit {
                    self.focus_panel(p);
                    self.list_move(d.signum());
                }
            }
            MouseEventKind::Down(_) => {
                if preview.is_some() {
                    self.git.panel = Panel::Preview;
                } else if let Some((p, r)) = hit {
                    self.focus_panel(p);
                    if m.row > r.y {
                        let i = self.git.scrolls.get(&p).copied().unwrap_or(0)
                            + (m.row - r.y - 1) as usize;
                        match p {
                            Panel::Files if i < self.git.rows.len() => self.git.fsel = i,
                            Panel::Branches if i < self.git.branches.len() => self.git.bsel = i,
                            Panel::Stash if i < self.git.stashes.len() => self.git.ssel = i,
                            Panel::Log
                                if self.git.log.get(i).is_some_and(|r| r.commit.is_some()) =>
                            {
                                self.git.lsel = i
                            }
                            _ => return,
                        }
                        self.git_preview();
                    }
                }
            }
            _ => {}
        }
    }

    /// Scroll offsets that keep each panel's selection visible (prepare).
    pub fn git_fit(&mut self) {
        self.fit_preview();
        let sels = [
            (Panel::Files, self.git.fsel, self.git.rows.len()),
            (Panel::Branches, self.git.bsel, self.git.branches.len()),
            (Panel::Stash, self.git.ssel, self.git.stashes.len()),
            (Panel::Log, self.git.lsel, self.git.log.len()),
        ];
        for (p, sel, n) in sels {
            let h = self.panel_height(p).max(1);
            let sc = self.git.scrolls.entry(p).or_insert(0);
            if sel < *sc {
                *sc = sel;
            } else if sel >= *sc + h {
                *sc = sel + 1 - h;
            }
            *sc = (*sc).min(n.saturating_sub(h));
        }
        self.clamp_preview();
    }
}

/// Line mode survives a reload only on a change line of the selected hunk.
fn fix_lines(h: &mut HunkView) {
    let ch =
        h.fd.hunks
            .get(h.sel)
            .map(|x| x.changes())
            .unwrap_or_default();
    if h.whole.is_some() || ch.is_empty() {
        h.lines = None;
    } else if let Some(ls) = &mut h.lines {
        if !ch.contains(&ls.cursor) {
            ls.cursor = ch
                .iter()
                .copied()
                .find(|&c| c >= ls.cursor)
                .unwrap_or(ch[ch.len() - 1]);
        }
        ls.anchor = ls.anchor.filter(|a| *a < h.fd.hunks[h.sel].lines.len());
    }
}

fn newline(ed: &mut Editor) {
    ed.hidx = None;
    let b = ed.byte();
    let rest = ed.lines[ed.row].split_off(b);
    ed.lines.insert(ed.row + 1, rest);
    ed.row += 1;
    ed.col = 0;
}
