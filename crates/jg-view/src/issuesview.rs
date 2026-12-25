//! The Issues view of the viewer ([`Mode::Issues`]): the repository's open
//! issues on the left ([`crate::issues`]), the selected issue's body and
//! comments on the right, rendered as markdown.
//!
//! `p` picks an issue up (a branch team whose lead plans it), `o` opens a
//! pull request for a picked-up issue whose tasks are done. Both ask `y`
//! first and run `jonggrang issues pickup|pr N` in the background.
use crate::app::{App, Flow, Focus, Mode, VIEWS};
use crate::changes::age;
use crate::draw::{heading, sel_style};
use crate::hints::{accent, dim, Hint};
use crate::issues::{Action, Detail, Msg, Row};
use crate::keys::{b, h, Bind, DOWN, ENTER, ESC, K, LEFT, PGDN, PGUP, RIGHT, TAB, UP};
use crate::text::{truncate, width, Spans};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

const JK: &[K] = &[K::Ch('j'), K::Ch('k'), DOWN, UP];
const VIEWS_KEYS: &[K] = &[K::Ch('1'), K::Ch('2'), K::Ch('3'), K::Ch('4'), K::Ch('5')];

/// The issue list.
pub(crate) const ISSUES_LIST_KEYS: &[Bind] = &[
    b(JK, "j/k", "select", "select"),
    b(&[ENTER, K::Ch('l')], "⏎/l", "read the issue", "read"),
    b(&[K::Ch('p')], "p", "pick up", "pickup"),
    b(&[K::Ch('o')], "o", "open pull request", "PR"),
    b(&[K::Ch('/')], "/", "search", "search"),
    b(&[K::Ch('r')], "r", "refresh", "refresh"),
    h(&[PGUP, PGDN], "PgUp/PgDn", "page"),
    h(&[K::Ch('g'), K::Ch('G')], "g/G", "first/last issue"),
    h(VIEWS_KEYS, "1-5", "views"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
/// The issue's body and comments.
pub(crate) const ISSUE_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(&[PGUP, PGDN], "PgUp/PgDn", "page", "page"),
    b(&[K::Ch('g'), K::Ch('G')], "g/G", "top/end", "top/end"),
    b(&[K::Ch('p')], "p", "pick up", "pickup"),
    b(&[K::Ch('o')], "o", "open pull request", "PR"),
    b(&[TAB, K::Ch('h'), LEFT], "Tab/h", "list", "list"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const SEARCH_HINTS: &[Hint] = &[
    ("type", "to filter", "filter"),
    ("⏎", "keep", "keep"),
    ("Esc", "cancel", "cancel"),
];
const CONFIRM_HINTS: &[Hint] = &[("y", "yes", "yes"), ("any key", "cancel", "cancel")];
/// Keys of the `/` filter and the `y` prompt (help only).
pub(crate) const ISSUES_INPUT_KEYS: &[Bind] = &[
    h(&[ESC], "Esc", "clear the filter / cancel"),
    h(&[K::Ch('y')], "y", "confirm pickup or pull request"),
    h(&[RIGHT], "→", "read the issue"),
];

/// The binding table of the Issues screen in focus.
pub(crate) fn screen_keys(app: &App) -> &'static [Bind] {
    match app.focus {
        Focus::Tree => ISSUES_LIST_KEYS,
        Focus::Viewer => ISSUE_KEYS,
    }
}

/// The hint bar of the Issues view.
pub(crate) fn hint_set(app: &App) -> Vec<Hint> {
    if app.issues.input.is_some() {
        return SEARCH_HINTS.to_vec();
    }
    if app.issues.confirm.is_some() {
        return CONFIRM_HINTS.to_vec();
    }
    crate::keys::bar(screen_keys(app), false)
}

impl App {
    /// Switch to the Issues view: read the list unless it is fresh.
    pub fn enter_issues(&mut self) {
        self.mode = Mode::Issues;
        self.focus = Focus::Tree;
        if self.issues.stale() {
            self.issues.fetch_list();
        }
        self.issues_want_detail();
    }

    /// The refresh tick in the Issues view: the list every
    /// [`crate::issues::REFRESH_SECS`].
    pub fn issues_tick(&mut self) {
        if self.issues.stale() {
            self.issues.fetch_list();
        }
    }

    /// Take the replies of background calls (cheap when there are none).
    pub fn poll_issues(&mut self) {
        for m in self.issues.drain() {
            match m {
                Msg::List(r) => {
                    self.issues.set_list(r);
                    let h = self.left_h;
                    self.issues.follow(h);
                    if self.mode == Mode::Issues {
                        self.issues_want_detail();
                    }
                }
                Msg::Show(n, res) => {
                    self.issues.fetching.remove(&n);
                    match res {
                        Ok(mut d) => {
                            // The list knows best what is picked up.
                            if let Some(r) = self.issues.rows.iter().find(|r| r.number == n) {
                                d.picked = d.picked.or(r.picked.clone());
                            }
                            self.issues.detail_errors.remove(&n);
                            self.issues.details.insert(n, d);
                        }
                        Err(e) => {
                            self.issues.detail_errors.insert(n, e);
                        }
                    }
                    self.issues.dlines = None;
                }
                Msg::Done(r) => {
                    self.issues.busy = None;
                    self.flash = Some(r.message);
                    if r.ok {
                        // The picked mark and the issue's new comment.
                        self.issues.details.clear();
                        self.issues.fetched_at = None;
                        self.issues.fetch_list();
                    }
                }
            }
        }
    }

    /// Read the selected issue when it is not cached.
    fn issues_want_detail(&mut self) {
        if let Some(n) = self.issues.selected().map(|r| r.number) {
            self.issues.fetch_detail(n, false);
        }
    }

    /// Lay out the detail pane for this frame's width.
    pub fn issues_prepare(&mut self) {
        let h = self.left_h;
        self.issues.follow(h);
        let w = self.view_w.max(10);
        let n = self.issues.selected().map(|r| r.number).unwrap_or(0);
        let fresh = matches!(&self.issues.dlines, Some((dw, dn, _)) if *dw == w && *dn == n);
        if !fresh {
            let lines = detail_lines(self, w);
            self.issues.dlines = Some((w, n, lines));
        }
        let total = self.issues.dlines.as_ref().map_or(0, |d| d.2.len());
        let max = total.saturating_sub(self.view_h.max(1));
        self.issues.dscroll = self.issues.dscroll.min(max);
    }

    fn issues_select(&mut self, i: usize) {
        let n = self.issues.visible().len();
        let i = i.min(n.saturating_sub(1));
        if i != self.issues.sel {
            self.issues.sel = i;
            self.issues.dscroll = 0;
            self.issues.dlines = None;
        }
        let h = self.left_h;
        self.issues.follow(h);
        self.issues_want_detail();
    }

    /// Keys of the Issues view (all of them: it has its own `/` and `y`).
    pub fn on_issues_key(&mut self, k: KeyEvent) -> Flow {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(mut q) = self.issues.input.take() {
            match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.issues.filter = q.trim().to_string(),
                KeyCode::Backspace => {
                    q.pop();
                    self.issues.input = Some(q);
                }
                KeyCode::Char(c) if !ctrl => {
                    q.push(c);
                    self.issues.input = Some(q);
                }
                _ => self.issues.input = Some(q),
            }
            self.issues.sel = 0;
            self.issues.scroll = 0;
            self.issues.dlines = None;
            self.issues_want_detail();
            return Flow::Continue;
        }
        if let Some(a) = self.issues.confirm.take() {
            if k.code == KeyCode::Char('y') {
                self.issues.run(a);
                self.flash = None;
            } else {
                self.flash = Some("cancelled".into());
            }
            return Flow::Continue;
        }
        self.flash = None;
        let page = |h: usize| h.max(1) as isize;
        match k.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Esc => {
                if self.issues.filter.is_empty() {
                    return Flow::Quit;
                }
                self.issues.filter.clear();
                self.issues.dlines = None;
            }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Tree => Focus::Viewer,
                    Focus::Viewer => Focus::Tree,
                }
            }
            KeyCode::Char(c) if VIEWS.iter().any(|v| v.1 == c) => {
                if let Some(v) = VIEWS.iter().find(|v| v.1 == c) {
                    self.set_mode(v.0);
                }
            }
            KeyCode::Char('r') => {
                self.issues.fetch_list();
                if let Some(n) = self.issues.selected().map(|r| r.number) {
                    self.issues.fetch_detail(n, true);
                }
                self.flash = Some(if self.issues.source.is_some() {
                    "refreshing issues…".into()
                } else {
                    "no issue source".into()
                });
            }
            KeyCode::Char('/') => self.issues.input = Some(self.issues.filter.clone()),
            KeyCode::Char('p') => self.ask_pickup(),
            KeyCode::Char('o') => self.ask_pr(),
            _ => match self.focus {
                Focus::Tree => {
                    let s = self.issues.sel as isize;
                    let n = self.issues.visible().len() as isize;
                    let to = match k.code {
                        KeyCode::Char('j') | KeyCode::Down => Some(s + 1),
                        KeyCode::Char('k') | KeyCode::Up => Some(s - 1),
                        KeyCode::PageDown => Some(s + page(self.left_h)),
                        KeyCode::PageUp => Some(s - page(self.left_h)),
                        KeyCode::Char('g') | KeyCode::Home => Some(0),
                        KeyCode::Char('G') | KeyCode::End => Some(n - 1),
                        KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                            self.focus = Focus::Viewer;
                            None
                        }
                        _ => None,
                    };
                    if let Some(i) = to {
                        self.issues_select(i.max(0) as usize);
                    }
                }
                Focus::Viewer => {
                    let d = self.issues.dscroll as isize;
                    let to = match k.code {
                        KeyCode::Char('j') | KeyCode::Down => Some(d + 1),
                        KeyCode::Char('k') | KeyCode::Up => Some(d - 1),
                        KeyCode::PageDown | KeyCode::Char(' ') => Some(d + page(self.view_h)),
                        KeyCode::PageUp | KeyCode::Char('b') => Some(d - page(self.view_h)),
                        KeyCode::Char('g') | KeyCode::Home => Some(0),
                        KeyCode::Char('G') | KeyCode::End => Some(isize::MAX / 2),
                        KeyCode::Char('h') | KeyCode::Left => {
                            self.focus = Focus::Tree;
                            None
                        }
                        _ => None,
                    };
                    if let Some(i) = to {
                        self.issues.dscroll = i.max(0) as usize;
                        // issues_prepare clamps it to the end.
                    }
                }
            },
        }
        Flow::Continue
    }

    /// `p`: ask before picking the selected issue up.
    fn ask_pickup(&mut self) {
        if self.issues.busy.is_some() {
            self.flash = Some("wait: the last pickup or pull request is still running".into());
            return;
        }
        let Some(r) = self.issues.selected().cloned() else {
            self.flash = Some("no issue selected".into());
            return;
        };
        if let Some(p) = &r.picked {
            self.flash = Some(format!("#{} is already picked up ({p})", r.number));
            return;
        }
        self.issues.confirm = Some(Action::Pickup(r.number));
    }

    /// `o`: ask before opening a pull request for the selected issue.
    fn ask_pr(&mut self) {
        if self.issues.busy.is_some() {
            self.flash = Some("wait: the last pickup or pull request is still running".into());
            return;
        }
        let Some(r) = self.issues.selected().cloned() else {
            self.flash = Some("no issue selected".into());
            return;
        };
        if r.picked.is_none() {
            self.flash = Some(format!(
                "#{} is not picked up: p picks it up first",
                r.number
            ));
            return;
        }
        self.issues.confirm = Some(Action::Pr(r.number));
    }

    /// Mouse in the Issues view (header clicks are handled before).
    pub fn on_issues_mouse(&mut self, m: MouseEvent) {
        if self.help || self.issues.input.is_some() || self.issues.confirm.is_some() {
            return;
        }
        let inside = |r: Option<Rect>| {
            r.is_some_and(|r| {
                m.column >= r.x
                    && m.column < r.x + r.width
                    && m.row >= r.y
                    && m.row < r.y + r.height
            })
        };
        let (left, viewer) = (self.areas.left, self.areas.viewer);
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let d: isize = if m.kind == MouseEventKind::ScrollDown {
                    3
                } else {
                    -3
                };
                if inside(viewer) {
                    self.issues.dscroll = (self.issues.dscroll as isize + d).max(0) as usize;
                } else if inside(left) {
                    let n = self.issues.visible().len();
                    let max = n.saturating_sub(self.left_h);
                    self.issues.scroll =
                        (self.issues.scroll as isize + d).clamp(0, max as isize) as usize;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if inside(viewer) {
                    self.focus = Focus::Viewer;
                } else if let (true, Some(r)) = (inside(left), left) {
                    self.focus = Focus::Tree;
                    if m.row > r.y {
                        let i = self.issues.scroll + (m.row - r.y - 1) as usize;
                        if i < self.issues.visible().len() {
                            self.issues_select(i);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn now(app: &App) -> i64 {
    app.issues.clock.unwrap_or_else(crate::changes::now)
}

/// One list row: picked mark, number, title, labels; assignee, age,
/// comments on the right.
fn row(r: &Row, w: usize, now: i64) -> Line<'static> {
    let mut left: Spans = vec![if r.picked.is_some() {
        Span::styled(" ▶", Style::new().fg(Color::Green).bold())
    } else {
        Span::raw("  ")
    }];
    left.push(Span::styled(
        format!("#{} ", r.number),
        Style::new().fg(Color::Cyan).bold(),
    ));
    left.push(Span::raw(r.title.clone()));
    if !r.labels.is_empty() {
        left.push(Span::styled(
            format!(" [{}]", r.labels.join(", ")),
            Style::new().fg(Color::Magenta),
        ));
    }
    let mut right: Spans = vec![];
    if let Some(a) = r.assignees.first() {
        right.push(Span::styled(
            format!(" @{a}"),
            Style::new().fg(Color::Yellow),
        ));
    }
    right.push(Span::styled(
        format!(" {:>3}", age(now, r.created_at)),
        dim(),
    ));
    right.push(Span::styled(format!(" {:>2}c ", r.comments), dim()));
    let rw = width(&right);
    let mut spans = truncate(left, w.saturating_sub(rw));
    let pad = w.saturating_sub(width(&spans) + rw);
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(right);
    Line::from(crate::text::clip(spans, w))
}

/// Wrap `text` at `w` columns, word by word, into styled lines.
fn wrapped(text: &str, w: usize, style: Style) -> Vec<Line<'static>> {
    let mut out = vec![];
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let need = crate::text::str_width(&cur) + 1 + crate::text::str_width(word);
        if !cur.is_empty() && need > w.saturating_sub(1) {
            out.push(Line::styled(format!(" {cur}"), style));
            cur.clear();
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(Line::styled(format!(" {cur}"), style));
    }
    out
}

/// The list (left pane of the Issues view).
pub fn draw_list(f: &mut Frame, r: Rect, app: &App) {
    let s = &app.issues;
    let focused = app.focus == Focus::Tree;
    let vis = s.visible();
    let right = match (s.input.as_deref(), s.filter.is_empty()) {
        (Some(q), _) => format!("/{q} {}", vis.len()),
        (None, false) => format!("/{} {}/{}", s.filter, vis.len(), s.rows.len()),
        _ => format!("{}", s.rows.len()),
    };
    let mut lines = vec![heading("open issues", &right, r.width, focused)];
    let w = r.width as usize;
    let h = r.height.saturating_sub(1) as usize;
    if let Some(e) = &s.error {
        lines.push(Line::raw(""));
        lines.extend(wrapped(e, w, Style::new().fg(Color::Yellow)));
    } else if !s.loaded {
        lines.push(Line::styled(
            if s.source.is_some() {
                " reading issues…"
            } else {
                " no issue source"
            },
            dim(),
        ));
    } else if vis.is_empty() {
        lines.push(Line::styled(
            if s.rows.is_empty() {
                " no open issues"
            } else {
                " no issue matches the filter"
            },
            dim(),
        ));
    }
    let now = now(app);
    for (i, x) in vis.iter().enumerate().skip(s.scroll).take(h) {
        let mut l = row(x, w, now);
        if i == s.sel {
            l = l.patch_style(sel_style(focused));
        }
        lines.push(l);
    }
    f.render_widget(Paragraph::new(lines), r);
}

/// The detail pane's rows for content width `w`.
fn detail_lines(app: &App, w: usize) -> Vec<Line<'static>> {
    let s = &app.issues;
    let Some(r) = s.selected() else {
        return vec![];
    };
    let now = now(app);
    let mut out = vec![];
    let d: Option<&Detail> = s.details.get(&r.number);
    let (author, created, labels, assignees, state) = match d {
        Some(d) => (
            d.author.clone(),
            d.created_at,
            d.labels.clone(),
            d.assignees.clone(),
            d.state.clone(),
        ),
        None => (
            r.author.clone(),
            r.created_at,
            r.labels.clone(),
            r.assignees.clone(),
            "open".into(),
        ),
    };
    let mut meta: Spans = vec![Span::raw(" ")];
    if !author.is_empty() {
        meta.push(Span::styled(format!("@{author}"), accent()));
        meta.push(Span::styled(
            format!(" opened {} ago", age(now, created)),
            dim(),
        ));
    }
    if !state.is_empty() {
        meta.push(Span::styled(format!(" · {state}"), dim()));
    }
    out.push(Line::from(crate::text::clip(meta, w)));
    if !labels.is_empty() {
        out.push(Line::from(vec![
            Span::styled(" labels ", dim()),
            Span::styled(labels.join(", "), Style::new().fg(Color::Magenta)),
        ]));
    }
    if !assignees.is_empty() {
        let a: Vec<String> = assignees.iter().map(|a| format!("@{a}")).collect();
        out.push(Line::from(vec![
            Span::styled(" assigned ", dim()),
            Span::styled(a.join(", "), Style::new().fg(Color::Yellow)),
        ]));
    }
    if let Some(p) = d.and_then(|d| d.picked.clone()).or(r.picked.clone()) {
        out.push(Line::from(vec![
            Span::styled(" picked up ", dim()),
            Span::styled(p, Style::new().fg(Color::Green).bold()),
        ]));
    }
    if !r.url.is_empty() {
        out.push(Line::styled(format!(" {}", r.url), dim()));
    }
    out.push(Line::raw(""));
    let Some(d) = d else {
        let msg = match s.detail_errors.get(&r.number) {
            Some(e) => format!("could not read #{}: {e}", r.number),
            None if s.source.is_some() => format!("reading #{}…", r.number),
            None => "no issue source".into(),
        };
        out.extend(wrapped(&msg, w, dim()));
        return out;
    };
    if d.body.trim().is_empty() {
        out.push(Line::styled(" (no description)", dim()));
    } else {
        out.extend(crate::markdown::render(&d.body, w));
    }
    if d.comments.is_empty() {
        return out;
    }
    out.push(Line::raw(""));
    out.push(heading(
        "comments",
        &d.comments.len().to_string(),
        w as u16,
        false,
    ));
    for c in &d.comments {
        out.push(Line::raw(""));
        out.push(Line::from(vec![
            Span::raw(" "),
            Span::styled(format!("@{}", c.author), accent().bold()),
            Span::styled(format!(" · {} ago", age(now, c.created_at)), dim()),
        ]));
        out.extend(crate::markdown::render(&c.body, w));
    }
    out
}

/// The heading of the detail pane: `#12 Title`, and the forge.
fn detail_title(app: &App) -> (String, String) {
    match app.issues.selected() {
        Some(r) => (
            format!("#{} {}", r.number, r.title),
            app.issues.forge.clone(),
        ),
        None => ("issue".into(), String::new()),
    }
}

/// The detail pane (right side of the Issues view).
pub fn draw_detail(f: &mut Frame, r: Rect, app: &App) {
    let focused = app.focus == Focus::Viewer;
    let (title, right) = detail_title(app);
    f.render_widget(
        Paragraph::new(heading(&title, &right, r.width, focused)),
        Rect::new(r.x, r.y, r.width, 1),
    );
    let body = Rect::new(
        r.x + 1,
        r.y + 1,
        r.width.saturating_sub(1),
        r.height.saturating_sub(1),
    );
    let s = &app.issues;
    let lines: Vec<Line> = match &s.dlines {
        Some((_, _, l)) => l
            .iter()
            .skip(s.dscroll)
            .take(body.height as usize)
            .cloned()
            .collect(),
        None => vec![],
    };
    let lines = if lines.is_empty() && s.selected().is_none() {
        let msg = if s.error.is_some() {
            "Fix the line on the left, then press r."
        } else if s.loaded {
            "Nothing to show."
        } else {
            "Reading the repository's open issues."
        };
        vec![Line::raw(""), Line::styled(format!("  {msg}"), dim())]
    } else {
        lines
    };
    let lines: Vec<Line> = lines
        .into_iter()
        .map(|l| {
            let spans: Spans = l.spans.into_iter().collect();
            Line::from(crate::text::clip(spans, body.width as usize)).style(l.style)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), body);
}

/// The status line of the Issues view.
pub fn status_spans(app: &App) -> Spans {
    let s = &app.issues;
    let mut v: Spans = vec![Span::raw(" ")];
    if let Some(q) = &s.input {
        v.push(Span::styled("/", accent().bold()));
        v.push(Span::raw(q.clone()));
        v.push(Span::styled("▏", accent()));
        return v;
    }
    if let Some(a) = s.confirm {
        let q = match a {
            Action::Pickup(n) => format!(
                "Pick up #{n}? It makes branch team issue-{n}-…, comments on the issue and the lead plans it. y: yes"
            ),
            Action::Pr(n) => format!(
                "Open a pull request for #{n}? It pushes the branch and comments the link on the issue. y: yes"
            ),
        };
        v.push(Span::styled(q, Style::new().fg(Color::Yellow).bold()));
        return v;
    }
    if let Some(b) = &s.busy {
        v.push(Span::styled(b.clone(), accent()));
        return v;
    }
    if s.loading {
        v.push(Span::styled("reading… ", dim()));
    }
    if s.loaded && s.error.is_none() {
        let picked = s.rows.iter().filter(|r| r.picked.is_some()).count();
        v.push(Span::styled(
            format!("{} open · {} picked up", s.rows.len(), picked),
            dim(),
        ));
        if !s.forge.is_empty() {
            v.push(Span::styled(format!(" · {}", s.forge), dim()));
        }
    }
    v
}
