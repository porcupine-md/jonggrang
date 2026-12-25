//! The Changes view of the viewer ([`Mode::Changes`]): the task-commit list
//! on the left ([`crate::changes`]), the selected entry's diff on the right
//! in the shared diff view (`App::dv`, so review, mouse and keys are the
//! same as everywhere else).
use crate::app::{App, Focus, Mode, Show};
use crate::changes::{self, Entry};
use crate::diffview::{DiffDoc, DiffView};
use crate::draw::{heading, sel_style};
use crate::hints::dim;
use crate::text::{truncate, width, Spans};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

impl App {
    /// Switch to the Changes view: read the list, show the selected entry.
    pub fn enter_changes(&mut self) {
        self.mode = Mode::Changes;
        self.focus = Focus::Tree;
        self.changes.shown = None;
        self.drop_dv();
        // The dirty flag decides whether Uncommitted is listed.
        self.refresh_status();
        self.changes_reload();
    }

    /// Leave the Changes view: its diff goes, the open file shows again.
    pub fn leave_changes(&mut self) {
        self.mode = Mode::Files;
        self.drop_dv();
        self.changes.shown = None;
        self.show = Show::Source;
        let s = self.default_show();
        self.set_show(s);
    }

    /// Read the commit list again and show the selection.
    pub fn changes_reload(&mut self) {
        let Some(repo) = &self.repo else {
            self.changes.loaded = true;
            return;
        };
        let top = repo.top.clone();
        let commits = changes::load(&top);
        let dirty = !self.status.is_empty();
        self.changes.set(commits, dirty, changes::head(&top));
        let h = self.left_h;
        self.changes.follow(h);
        self.open_entry(false);
    }

    /// Show the selected entry's diff (`refresh`: read it again even when
    /// it is already shown, keeping the position).
    pub fn open_entry(&mut self, refresh: bool) {
        let Some(top) = self.repo.as_ref().map(|r| r.top.clone()) else {
            return;
        };
        let Some(e) = self.changes.selected().cloned() else {
            self.drop_dv();
            self.changes.shown = None;
            self.show = Show::Diff;
            return;
        };
        let key = e.key().to_string();
        let same = self.changes.shown.as_deref() == Some(key.as_str());
        if same && !refresh {
            return;
        }
        let (text, task) = match &e {
            Entry::Uncommitted => (changes::uncommitted_diff(&top), None),
            Entry::Commit(c) => (changes::commit_diff(&top, c), Some(c.task.clone())),
        };
        let doc = DiffDoc::parse(&text);
        match (&mut self.dv, same) {
            (Some(dv), true) => dv.set_doc(doc),
            _ => {
                self.drop_dv();
                let mut dv = DiffView::new(doc);
                if let Some(sink) = &self.review {
                    dv.enable_review(task, sink.clone());
                    if let Some(r) = &mut dv.review {
                        r.queue = std::mem::take(&mut self.review_queue);
                    }
                }
                self.dv = Some(dv);
            }
        }
        self.changes.shown = Some(key);
        self.show = Show::Diff;
    }

    /// The refresh tick in the Changes view: a new HEAD or a tree that got
    /// dirty or clean re-reads the list; a changed tree re-reads the
    /// Uncommitted diff when it shows.
    pub fn changes_tick(&mut self, status_changed: bool) {
        let Some(top) = self.repo.as_ref().map(|r| r.top.clone()) else {
            return;
        };
        let head = changes::head(&top);
        let dirty = !self.status.is_empty();
        if head != self.changes.head || dirty != self.changes.dirty {
            self.changes_reload();
        } else if status_changed && self.changes.shown.as_deref() == Some("") {
            self.open_entry(true);
        }
    }

    /// A task the board asked to show (`d`): the request file holds its
    /// id. Checked often; cheap when there is no file.
    pub fn poll_changes_request(&mut self) {
        let Some(p) = self.select_file.clone() else {
            return;
        };
        let Ok(t) = std::fs::read_to_string(&p) else {
            return;
        };
        let _ = std::fs::remove_file(&p);
        let task = t.trim().to_string();
        if task.is_empty() {
            return;
        }
        self.show_task(&task);
    }

    /// Open the Changes view on `task`'s newest commit.
    pub fn show_task(&mut self, task: &str) {
        if self.mode != Mode::Changes {
            self.set_mode(Mode::Changes);
        } else {
            self.changes_reload();
        }
        if self.changes.select_task(task) {
            self.changes.want = None;
            let h = self.left_h;
            self.changes.follow(h);
            self.open_entry(false);
            self.flash = Some(format!("showing {task}"));
        } else {
            self.changes.want = Some(task.to_string());
            self.flash = Some(format!(
                "{task} has no commit yet: its work is under Uncommitted"
            ));
        }
    }

    /// Keys of the commit list.
    pub fn on_changes_list_key(&mut self, k: KeyEvent) {
        let n = self.changes.entries.len();
        let page = self.left_h.max(1) as isize;
        let before = self.changes.sel;
        let mv =
            |s: usize, d: isize| (s as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize;
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.changes.sel = mv(before, 1),
            KeyCode::Char('k') | KeyCode::Up => self.changes.sel = mv(before, -1),
            KeyCode::PageDown => self.changes.sel = mv(before, page),
            KeyCode::PageUp => self.changes.sel = mv(before, -page),
            KeyCode::Char('g') | KeyCode::Home => self.changes.sel = 0,
            KeyCode::Char('G') | KeyCode::End => self.changes.sel = n.saturating_sub(1),
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                self.open_entry(false);
                if self.dv.is_some() {
                    self.focus = Focus::Viewer;
                }
            }
            _ => {}
        }
        let h = self.left_h;
        self.changes.follow(h);
        if self.changes.sel != before {
            self.open_entry(false);
        }
    }

    /// A click on list row `off` (below the heading).
    pub fn click_changes(&mut self, off: usize) {
        let i = self.changes.scroll + off;
        if i < self.changes.entries.len() {
            self.changes.sel = i;
            self.open_entry(false);
        }
    }

    pub fn scroll_changes(&mut self, d: isize) {
        let max = self.changes.entries.len().saturating_sub(self.left_h);
        self.changes.scroll = (self.changes.scroll as isize + d).clamp(0, max as isize) as usize;
    }

    /// The viewer heading: what the diff shows.
    pub fn changes_title(&self) -> (String, String) {
        match self.changes.selected() {
            Some(Entry::Uncommitted) => (
                "Uncommitted".into(),
                format!("{} changed · diff vs HEAD", self.changed.len()),
            ),
            Some(Entry::Commit(c)) => (
                format!("{} · {}", c.task, c.title),
                format!("{} · +{} −{}", c.short, c.added, c.removed),
            ),
            None => (String::new(), String::new()),
        }
    }

    /// The empty state of the diff side, when there is nothing to show.
    pub fn changes_empty(&self) -> Vec<Line<'static>> {
        let msg = if self.repo.is_none() {
            "not a git repository"
        } else if !self.changes.loaded {
            "reading commits…"
        } else {
            "No task commits yet and no uncommitted changes. Task commits show here as agents finish."
        };
        vec![Line::raw(""), Line::styled(format!("  {msg}"), dim())]
    }
}

/// One list row: task id, title, agent, age, +/-.
fn row(e: &Entry, w: usize, now: i64, changed: usize) -> Line<'static> {
    let (left, right): (Spans, Spans) = match e {
        Entry::Uncommitted => (
            vec![
                Span::styled(" ● ", Style::new().fg(Color::Yellow).bold()),
                Span::styled("Uncommitted", Style::new().fg(Color::Yellow).bold()),
            ],
            vec![Span::styled(
                format!("{changed} file{} ", if changed == 1 { "" } else { "s" }),
                dim(),
            )],
        ),
        Entry::Commit(c) => {
            let mut l: Spans = vec![
                Span::styled(format!(" {} ", c.task), Style::new().fg(Color::Cyan).bold()),
                Span::raw(c.title.clone()),
            ];
            if let Some(a) = &c.agent {
                l.push(Span::styled(format!("  {a}"), dim()));
            }
            (
                l,
                vec![
                    Span::styled(format!(" +{}", c.added), Style::new().fg(Color::Green)),
                    Span::styled(format!(" −{}", c.removed), Style::new().fg(Color::Red)),
                    Span::styled(format!(" {:>3} ", changes::age(now, c.time)), dim()),
                ],
            )
        }
    };
    let rw = width(&right);
    let mut spans = truncate(left, w.saturating_sub(rw));
    let pad = w.saturating_sub(width(&spans) + rw);
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(right);
    Line::from(crate::text::clip(spans, w))
}

/// The commit list (left pane of the Changes view).
pub fn draw_list(f: &mut Frame, r: Rect, app: &App) {
    let now = app.changes.clock.unwrap_or_else(changes::now);
    let focused = app.focus == Focus::Tree;
    let c = &app.changes;
    let n = c
        .entries
        .iter()
        .filter(|e| matches!(e, Entry::Commit(_)))
        .count();
    let mut lines = vec![heading("task commits", &format!("{n}"), r.width, focused)];
    let h = r.height.saturating_sub(1) as usize;
    let w = r.width as usize;
    if app.repo.is_none() {
        lines.push(Line::styled(" not a git repository", dim()));
    } else if c.loaded && c.entries.is_empty() {
        lines.push(Line::styled(" no task commits yet", dim()));
    }
    for (i, e) in c.entries.iter().enumerate().skip(c.scroll).take(h) {
        let mut l = row(e, w, now, app.changed.len());
        if i == c.sel {
            l = l.patch_style(sel_style(focused));
        }
        lines.push(l);
    }
    f.render_widget(Paragraph::new(lines), r);
}
