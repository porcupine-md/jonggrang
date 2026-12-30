//! Review a diff: select lines (mouse drag, or `v` then j/k), write a
//! comment, and send it to the team's lead as a revision request.
//!
//! Selection lives in [`DiffView`] rows; [`Review`] holds the selection,
//! the comment box, the right-click menu and the queued comments. Sending
//! goes through a [`ReviewSink`] the surface provides (jg-cli posts to the
//! link bus), so this crate never touches the ledger.
use crate::diffview::{kind_of, DiffDoc, DiffView, Outcome, Row};
use crate::hints::{accent, dim, Hint};
use crate::keys::{b, bar, Bind, DOWN, ENTER, ESC, K, UP};
use crate::text::{clip, cw, str_width, Spans};
use crate::theme::t;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use std::fmt;
use std::sync::Arc;

/// Delivers a formatted review message; `Ok` is the toast to show.
type SendFn = dyn Fn(&str) -> Result<String, String> + Send + Sync;

/// Where review messages go (the surface's link-bus sender).
#[derive(Clone)]
pub struct ReviewSink(Arc<SendFn>);

impl ReviewSink {
    pub fn new(f: impl Fn(&str) -> Result<String, String> + Send + Sync + 'static) -> Self {
        ReviewSink(Arc::new(f))
    }
    pub fn send(&self, body: &str) -> Result<String, String> {
        (self.0)(body)
    }
}

impl fmt::Debug for ReviewSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewSink")
    }
}

impl PartialEq for ReviewSink {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// Which side of a split row a selection takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Old,
    New,
    Both,
}

/// Selected rows `anchor..=cursor` (either order), the side in split view,
/// and an optional column span inside one line (a mouse drag within it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub cursor: usize,
    pub side: Side,
    /// Code columns `[from, to)` of the anchor line (hscroll included).
    pub span: Option<(usize, usize)>,
    /// A mouse drag is in progress; `start` is its code column, if any.
    pub(crate) drag: Option<Option<usize>>,
    /// The drag started on a gutter (a click selects the line).
    pub(crate) on_gutter: bool,
}

impl Selection {
    pub fn lines(anchor: usize, cursor: usize, side: Side) -> Selection {
        Selection {
            anchor,
            cursor,
            side,
            span: None,
            drag: None,
            on_gutter: false,
        }
    }
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }
}

/// One quoted diff line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    /// `+`, `-` or ` `.
    pub sign: char,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

/// A review comment: the file, the quoted lines, the text selected inside
/// one line (if any) and what the user wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub file: String,
    pub lines: Vec<Quoted>,
    pub excerpt: Option<String>,
    pub body: String,
}

/// The comment box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    pub text: String,
    pub draft: Comment,
}

/// The right-click menu, at a body position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Menu {
    pub x: u16,
    pub y: u16,
    pub sel: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Comment,
    Copy,
    SendQueued,
    Cancel,
}

/// Review state a [`DiffView`] carries when its surface can send.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    /// The task the diff belongs to, if any.
    pub task: Option<String>,
    pub sink: ReviewSink,
    pub sel: Option<Selection>,
    pub editor: Option<Editor>,
    pub menu: Option<Menu>,
    /// Comments waiting to be sent together.
    pub queue: Vec<Comment>,
    /// The last text copied (tests read it; the terminal gets OSC 52).
    pub copied: Option<String>,
}

impl Review {
    pub fn new(task: Option<String>, sink: ReviewSink) -> Review {
        Review {
            task,
            sink,
            sel: None,
            editor: None,
            menu: None,
            queue: vec![],
            copied: None,
        }
    }
}

/// Keys while lines are selected.
pub const SEL_KEYS: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "extend",
        "extend",
    ),
    b(&[K::Ch('h'), K::Ch('l')], "h/l", "old/new side", "side"),
    b(&[K::Ch('c')], "c", "comment", "comment"),
    b(&[K::Ch('y')], "y", "copy", "copy"),
    b(&[ESC], "Esc", "cancel", "cancel"),
];
/// Keys of the comment box.
pub const EDIT_KEYS: &[Bind] = &[
    b(&[K::Ctrl('s')], "Ctrl+S", "send to lead", "send"),
    b(&[K::Ctrl('a')], "Ctrl+A", "add to review", "queue"),
    b(&[ENTER], "⏎", "new line", "newline"),
    b(&[ESC], "Esc", "cancel", "cancel"),
];
/// Keys of the right-click menu.
pub const MENU_KEYS: &[Bind] = &[
    b(&[K::Ch('j'), K::Ch('k'), DOWN, UP], "j/k", "select", "sel"),
    b(&[ENTER], "⏎", "choose", "choose"),
    b(&[ESC], "Esc", "close", "close"),
];
/// The review key of a diff with review on.
pub const REVIEW_KEYS: &[Bind] = &[b(&[K::Ch('v')], "v", "select lines", "select")];
/// Shown while comments are queued.
pub const QUEUE_KEYS: &[Bind] = &[b(&[K::Ch('S')], "S", "send review", "send")];

// ───────────────────────────── geometry ─────────────────────────────

/// Is `row` a line a review can quote?
fn selectable(doc: &DiffDoc, row: Row) -> bool {
    match row {
        Row::Line(f, h, l) => kind_of(doc, f, h, l) != '\\',
        Row::Pair(..) => true,
        _ => false,
    }
}

/// Code start column and gutter columns `[a, b)` of a side of a row.
fn code_x(numw: usize, w: usize, split: bool, side: Side) -> (usize, usize, usize) {
    if !split {
        return (2 * numw + 6, 0, 2 * numw + 3);
    }
    let half = w.saturating_sub(1) / 2;
    match side {
        Side::New => (half + 1 + numw + 4, half + 1, half + 1 + numw + 2),
        _ => (numw + 4, 0, numw + 2),
    }
}

/// The side a column of a split row is on.
fn side_at(w: usize, x: usize) -> Side {
    if x <= w.saturating_sub(1) / 2 {
        Side::Old
    } else {
        Side::New
    }
}

/// The selected `(hunk, line)` indexes of file `f`, in diff order.
fn picked(dv: &DiffView, sel: &Selection) -> Option<(usize, Vec<(usize, usize)>)> {
    let f = dv.rows.get(sel.anchor)?.file()?;
    let (lo, hi) = sel.range();
    let mut out = vec![];
    for r in dv.rows.iter().take(hi + 1).skip(lo) {
        match *r {
            Row::Line(rf, h, l) if rf == f && selectable(&dv.doc, *r) => out.push((h, l)),
            Row::Pair(rf, h, a, b) if rf == f => {
                let take = match sel.side {
                    Side::Old => [a, None],
                    Side::New => [b, None],
                    Side::Both => [a, b],
                };
                out.extend(take.into_iter().flatten().map(|l| (h, l)));
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    Some((f, out))
}

/// Chars of `text` whose columns fall in `[from, to)`.
pub fn cols_text(text: &str, from: usize, to: usize) -> String {
    let mut col = 0;
    let mut out = String::new();
    for c in text.chars() {
        let w = cw(c).max(1);
        if col + w > from && col < to {
            out.push(c);
        }
        col += w;
    }
    out
}

/// The comment draft for a selection (no body yet).
pub fn draft(dv: &DiffView, sel: &Selection) -> Option<Comment> {
    let (f, picks) = picked(dv, sel)?;
    if picks.is_empty() {
        return None;
    }
    let file = &dv.doc.files[f];
    let lines: Vec<Quoted> = picks
        .iter()
        .map(|&(h, l)| {
            let (old, new) = file.nums[h][l];
            Quoted {
                sign: kind_of(&dv.doc, f, h, l),
                old,
                new,
                text: file.text[h][l].clone(),
            }
        })
        .collect();
    let excerpt = match (sel.span, sel.anchor == sel.cursor, lines.len()) {
        (Some((a, b)), true, 1) if b > a => {
            Some(cols_text(&lines[0].text, a, b)).filter(|s| !s.trim().is_empty())
        }
        _ => None,
    };
    Some(Comment {
        file: file.path.clone(),
        lines,
        excerpt,
        body: String::new(),
    })
}

// ───────────────────────────── message ─────────────────────────────

fn range(ns: &[usize]) -> Option<String> {
    let (a, b) = (*ns.iter().min()?, *ns.iter().max()?);
    Some(if a == b {
        format!("{a}")
    } else {
        format!("{a}-{b}")
    })
}

/// `3-5` (new lines), or `old 3-4` when only old lines are quoted.
pub fn lines_label(c: &Comment) -> String {
    let new: Vec<usize> = c.lines.iter().filter_map(|q| q.new).collect();
    let old: Vec<usize> = c.lines.iter().filter_map(|q| q.old).collect();
    match (range(&new), range(&old)) {
        (Some(n), _) => n,
        (None, Some(o)) => format!("old {o}"),
        _ => "?".into(),
    }
}

/// `old 3-4, new 3-5`: both ranges, for the body.
fn both_ranges(c: &Comment) -> String {
    let new: Vec<usize> = c.lines.iter().filter_map(|q| q.new).collect();
    let old: Vec<usize> = c.lines.iter().filter_map(|q| q.old).collect();
    let mut parts = vec![];
    if let Some(o) = range(&old) {
        parts.push(format!("old {o}"));
    }
    if let Some(n) = range(&new) {
        parts.push(format!("new {n}"));
    }
    parts.join(", ")
}

/// A fence longer than any backtick run in the quoted lines.
fn fence(c: &Comment) -> String {
    let mut n = 3;
    for q in &c.lines {
        let mut run = 0;
        for ch in q.text.chars() {
            run = if ch == '`' { run + 1 } else { 0 };
            n = n.max(run + 1);
        }
    }
    "`".repeat(n)
}

/// The link-bus message for `comments` (at least one). It has the shape of
/// `jonggrang link quote` messages, so the lead handles both the same way:
/// `[quote] from the diff of task <task>: <file>:<lines>` (or `the
/// uncommitted diff`), a detail line, fenced blocks, then the comments.
pub fn format_message(task: Option<&str>, comments: &[Comment]) -> String {
    let Some(first) = comments.first() else {
        return String::new();
    };
    let mut head = match task {
        Some(t) => format!("[quote] from the diff of task {t}:"),
        None => "[quote] from the uncommitted diff:".into(),
    };
    head.push_str(&format!(" {}:{}", first.file, lines_label(first)));
    if comments.len() > 1 {
        head.push_str(&format!(" (+{} more)", comments.len() - 1));
    }
    let n = comments.len();
    let what = match task {
        Some(t) => format!("Review of task {t}"),
        None => "Review of the working tree diff".into(),
    };
    let mut out = format!(
        "{head}\n{what}: {n} comment{}. Fix exactly what is quoted.\n",
        if n == 1 { "" } else { "s" }
    );
    for (i, c) in comments.iter().enumerate() {
        let fe = fence(c);
        out.push_str(&format!(
            "\n## {}. {}:{} ({})\n{fe}diff\n",
            i + 1,
            c.file,
            lines_label(c),
            both_ranges(c)
        ));
        for q in &c.lines {
            out.push_str(&format!("{}{}\n", q.sign, q.text));
        }
        out.push_str(&format!("{fe}\n"));
        if let Some(e) = &c.excerpt {
            out.push_str(&format!("Selected text: `{e}`\n"));
        }
        out.push_str(c.body.trim_end());
        out.push('\n');
    }
    out
}

/// The quoted lines as plain diff text (what `y` copies).
pub fn copy_text(c: &Comment) -> String {
    if let Some(e) = &c.excerpt {
        return e.clone();
    }
    c.lines
        .iter()
        .map(|q| format!("{}{}\n", q.sign, q.text))
        .collect()
}

/// `s` as OSC 52 (set the clipboard through the terminal).
pub fn osc52(s: &str) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut enc = String::new();
    for c in s.as_bytes().chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= c.len() {
                enc.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                enc.push('=');
            }
        }
    }
    format!("\x1b]52;c;{enc}\x07")
}

/// Put `s` on the clipboard through the terminal (OSC 52).
pub(crate) fn clipboard(s: &str) {
    if cfg!(test) {
        return;
    }
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(osc52(s).as_bytes());
    let _ = out.flush();
}

// ───────────────────────────── the view ─────────────────────────────

impl DiffView {
    /// Turn on review (select, comment, send) for this view.
    pub fn enable_review(&mut self, task: Option<String>, sink: ReviewSink) {
        self.review = Some(Review::new(task, sink));
    }

    /// The view wants every key (jump list, selection, comment box, menu):
    /// the surface must not treat `q`/Esc as quit or back.
    pub fn captures_keys(&self) -> bool {
        self.jump.is_some()
            || self
                .review
                .as_ref()
                .is_some_and(|r| r.sel.is_some() || r.editor.is_some() || r.menu.is_some())
    }

    /// Queued comments (for a surface that rebuilds the view).
    pub fn take_queue(&mut self) -> Vec<Comment> {
        self.review
            .as_mut()
            .map(|r| std::mem::take(&mut r.queue))
            .unwrap_or_default()
    }

    /// Start a keyboard selection on the first line at or below the top.
    pub fn start_selection(&mut self) {
        let start = (self.scroll..self.rows.len())
            .find(|&i| selectable(&self.doc, self.rows[i]))
            .or_else(|| {
                (0..self.scroll.min(self.rows.len()))
                    .rev()
                    .find(|&i| selectable(&self.doc, self.rows[i]))
            });
        let Some(i) = start else {
            self.flash = Some("no lines to select".into());
            return;
        };
        if let Some(r) = &mut self.review {
            r.sel = Some(Selection::lines(i, i, Side::Both));
        }
        self.keep_visible(i);
    }

    /// Move the selection's cursor by `d` rows, inside the anchor's file.
    pub fn extend(&mut self, d: isize) {
        let Some(sel) = self.review.as_ref().and_then(|r| r.sel) else {
            return;
        };
        let f = self.rows.get(sel.anchor).and_then(Row::file);
        let mut c = sel.cursor as isize + d;
        // Skip over rows that quote nothing, but stay in the file.
        while c >= 0
            && (c as usize) < self.rows.len()
            && self.rows[c as usize].file() == f
            && !selectable(&self.doc, self.rows[c as usize])
        {
            c += d.signum();
        }
        if c < 0 || c as usize >= self.rows.len() || self.rows[c as usize].file() != f {
            return;
        }
        let c = c as usize;
        if let Some(s) = self.review.as_mut().and_then(|r| r.sel.as_mut()) {
            s.cursor = c;
            s.span = None;
        }
        self.keep_visible(c);
    }

    fn keep_visible(&mut self, row: usize) {
        // The pinned file header can take the first body row.
        let h = self.h.saturating_sub(1).max(1);
        if row < self.scroll + 1 {
            self.scroll = row.saturating_sub(1).min(self.max_scroll());
        } else if row >= self.scroll + h {
            self.scroll = (row + 1 - h).min(self.max_scroll());
        }
    }

    fn set_side(&mut self, s: Side) {
        if !self.split_on {
            return;
        }
        if let Some(sel) = self.review.as_mut().and_then(|r| r.sel.as_mut()) {
            sel.side = if sel.side == s { Side::Both } else { s };
            sel.span = None;
        }
    }

    /// Open the comment box for the selection.
    pub fn open_editor(&mut self) {
        let Some(sel) = self.review.as_ref().and_then(|r| r.sel) else {
            self.flash = Some("select lines first: v, or drag with the mouse".into());
            return;
        };
        match draft(self, &sel) {
            Some(d) => {
                if let Some(r) = &mut self.review {
                    r.editor = Some(Editor {
                        text: String::new(),
                        draft: d,
                    });
                    r.menu = None;
                }
            }
            None => self.flash = Some("nothing selected on this side".into()),
        }
    }

    /// Copy the selection (OSC 52).
    pub fn copy_selection(&mut self) {
        let Some(sel) = self.review.as_ref().and_then(|r| r.sel) else {
            return;
        };
        let Some(d) = draft(self, &sel) else {
            self.flash = Some("nothing selected on this side".into());
            return;
        };
        let t = copy_text(&d);
        clipboard(&t);
        let n = d.lines.len();
        if let Some(r) = &mut self.review {
            r.copied = Some(t);
        }
        self.flash = Some(format!("copied {n} line{}", if n == 1 { "" } else { "s" }));
    }

    /// Send the queued comments plus `extra`; on failure they stay queued.
    pub fn send_review(&mut self, extra: Option<Comment>) {
        let Some(r) = &mut self.review else {
            return;
        };
        let mut all = std::mem::take(&mut r.queue);
        all.extend(extra);
        if all.is_empty() {
            self.flash = Some("no comments to send".into());
            return;
        }
        let msg = format_message(r.task.as_deref(), &all);
        match r.sink.send(&msg) {
            Ok(toast) => {
                r.sel = None;
                self.flash = Some(toast);
            }
            Err(e) => {
                r.queue = all;
                self.flash = Some(format!("not sent: {e}"));
            }
        }
    }

    fn editor_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Some(r) = &mut self.review else {
            return;
        };
        let Some(ed) = &mut r.editor else {
            return;
        };
        match k.code {
            KeyCode::Esc => r.editor = None,
            KeyCode::Char('c') if ctrl => r.editor = None,
            KeyCode::Char('s') | KeyCode::Char('a') if ctrl => {
                if ed.text.trim().is_empty() {
                    self.flash = Some("write a comment first".into());
                    return;
                }
                let mut c = ed.draft.clone();
                c.body = ed.text.clone();
                r.editor = None;
                if k.code == KeyCode::Char('s') {
                    self.send_review(Some(c));
                } else {
                    r.queue.push(c);
                    r.sel = None;
                    let n = r.queue.len();
                    self.flash = Some(format!(
                        "{n} comment{} queued: S sends",
                        if n == 1 { "" } else { "s" }
                    ));
                }
            }
            KeyCode::Char('u') if ctrl => ed.text.clear(),
            KeyCode::Enter => ed.text.push('\n'),
            KeyCode::Tab => ed.text.push_str("    "),
            KeyCode::Backspace => {
                ed.text.pop();
            }
            KeyCode::Char(c) if !ctrl => ed.text.push(c),
            _ => {}
        }
    }

    /// Items of the right-click menu.
    pub fn menu_items(&self) -> Vec<(MenuItem, String)> {
        let mut v = vec![];
        let has_sel = self.review.as_ref().is_some_and(|r| r.sel.is_some());
        if has_sel {
            v.push((MenuItem::Comment, "Send to lead…".to_string()));
            v.push((MenuItem::Copy, "Copy".to_string()));
        }
        let q = self.review.as_ref().map_or(0, |r| r.queue.len());
        if q > 0 {
            v.push((
                MenuItem::SendQueued,
                format!("Send {q} comment{} to lead", if q == 1 { "" } else { "s" }),
            ));
        }
        v.push((MenuItem::Cancel, "Cancel".to_string()));
        v
    }

    fn choose(&mut self, item: MenuItem) {
        if let Some(r) = &mut self.review {
            r.menu = None;
        }
        match item {
            MenuItem::Comment => self.open_editor(),
            MenuItem::Copy => self.copy_selection(),
            MenuItem::SendQueued => self.send_review(None),
            MenuItem::Cancel => {}
        }
    }

    fn menu_key(&mut self, k: KeyEvent) {
        let items = self.menu_items();
        let Some(m) = self.review.as_mut().and_then(|r| r.menu.as_mut()) else {
            return;
        };
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => m.sel = (m.sel + 1).min(items.len() - 1),
            KeyCode::Char('k') | KeyCode::Up => m.sel = m.sel.saturating_sub(1),
            KeyCode::Enter => {
                let it = items[m.sel.min(items.len() - 1)].0;
                self.choose(it);
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                if let Some(r) = &mut self.review {
                    r.menu = None;
                }
            }
            _ => {}
        }
    }

    /// Review keys; `None` when the key is not review's.
    pub(crate) fn review_key(&mut self, k: KeyEvent) -> Option<Outcome> {
        let r = self.review.as_ref()?;
        if r.editor.is_some() {
            self.editor_key(k);
            return Some(Outcome::Handled);
        }
        if r.menu.is_some() {
            self.menu_key(k);
            return Some(Outcome::Handled);
        }
        if r.sel.is_some() {
            match k.code {
                KeyCode::Char('j') | KeyCode::Down => self.extend(1),
                KeyCode::Char('k') | KeyCode::Up => self.extend(-1),
                KeyCode::Char('h') => self.set_side(Side::Old),
                KeyCode::Char('l') => self.set_side(Side::New),
                KeyCode::Char('c') => self.open_editor(),
                KeyCode::Char('y') => self.copy_selection(),
                KeyCode::Char('v') | KeyCode::Esc => {
                    if let Some(r) = &mut self.review {
                        r.sel = None;
                    }
                }
                _ => {}
            }
            return Some(Outcome::Handled);
        }
        match k.code {
            KeyCode::Char('v') => self.start_selection(),
            KeyCode::Char('c') => self.open_editor(),
            KeyCode::Char('S') => self.send_review(None),
            _ => return None,
        }
        Some(Outcome::Handled)
    }

    /// The row index shown on body line `y` (the pinned header is none).
    pub fn row_at(&self, y: usize) -> Option<usize> {
        let top = *self.rows.get(self.scroll)?;
        let pinned = self.h > 1 && top.file().is_some() && !matches!(top, Row::File(_));
        let i = match (pinned, y) {
            (true, 0) => return None,
            (true, y) => self.scroll + y - 1,
            (false, y) => self.scroll + y,
        };
        (i < self.rows.len()).then_some(i)
    }

    fn menu_rect(&self, m: &Menu) -> Rect {
        let labels: Vec<String> = self.menu_items().into_iter().map(|i| i.1).collect();
        menu_rect(self.body.get(), m, &labels)
    }

    /// Mouse on the diff body: wheel scrolls, left drag selects lines (or
    /// text inside one line), right click opens the menu. False when the
    /// event is not the view's.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        let body = self.body.get();
        let inside = m.column >= body.x
            && m.column < body.x + body.width
            && m.row >= body.y
            && m.row < body.y + body.height;
        let dragging = self
            .review
            .as_ref()
            .and_then(|r| r.sel)
            .is_some_and(|s| s.drag.is_some());
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if inside || dragging => {
                let d = if m.kind == MouseEventKind::ScrollDown {
                    3
                } else {
                    -3
                };
                self.scroll_by(d);
                return true;
            }
            _ => {}
        }
        if self.review.is_none() || self.jump.is_some() {
            return false;
        }
        let x = m.column.saturating_sub(body.x) as usize;
        let y = m.row.saturating_sub(body.y) as usize;
        // The menu takes clicks first.
        if let Some(menu) = self.review.as_ref().and_then(|r| r.menu) {
            if let MouseEventKind::Down(_) = m.kind {
                let mr = self.menu_rect(&menu);
                if let Some(k) = menu_hit(mr, m.column, m.row) {
                    let items = self.menu_items();
                    if let Some(it) = items.get(k) {
                        self.choose(it.0);
                    }
                } else if let Some(r) = &mut self.review {
                    r.menu = None;
                }
                return true;
            }
            return inside;
        }
        if self.review.as_ref().is_some_and(|r| r.editor.is_some()) {
            return inside;
        }
        let (nw, w, split) = (self.doc.numw, self.w, self.split_on);
        let col_of = |row: Row, side: Side| -> Option<usize> {
            if !matches!(row, Row::Line(..) | Row::Pair(..)) {
                return None;
            }
            let (cx, _, _) = code_x(nw, w, split, side);
            (x >= cx).then(|| x - cx)
        };
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) if inside => {
                let Some(i) = self
                    .row_at(y)
                    .filter(|&i| selectable(&self.doc, self.rows[i]))
                else {
                    if let Some(r) = &mut self.review {
                        r.sel = None;
                    }
                    return true;
                };
                let side = if split { side_at(w, x) } else { Side::Both };
                let col = col_of(self.rows[i], side).map(|c| c + self.hscroll);
                let mut s = Selection::lines(i, i, side);
                s.drag = Some(col);
                s.on_gutter = col.is_none();
                if let Some(r) = &mut self.review {
                    r.sel = Some(s);
                }
                true
            }
            MouseEventKind::Drag(MouseButton::Left) if dragging => {
                let Some(s) = self.review.as_ref().and_then(|r| r.sel) else {
                    return true;
                };
                // Past the edges: scroll and extend.
                if m.row < body.y || (inside && y == 0) {
                    self.scroll_by(-1);
                } else if m.row >= body.y + body.height.saturating_sub(1) {
                    self.scroll_by(1);
                }
                let yy =
                    (m.row.clamp(body.y, body.y + body.height.saturating_sub(1)) - body.y) as usize;
                let f = self.rows.get(s.anchor).and_then(Row::file);
                let Some(i) = self.row_at(yy).or(Some(s.cursor)) else {
                    return true;
                };
                let i = if self.rows[i].file() == f {
                    i
                } else if i > s.anchor {
                    (s.anchor..i)
                        .rev()
                        .find(|&j| self.rows[j].file() == f)
                        .unwrap_or(s.anchor)
                } else {
                    (i..s.anchor)
                        .find(|&j| self.rows[j].file() == f)
                        .unwrap_or(s.anchor)
                };
                let span = match (i == s.anchor, s.drag.flatten()) {
                    (true, Some(start)) => col_of(self.rows[i], s.side)
                        .map(|c| c + self.hscroll)
                        .map(|c| (start.min(c), start.max(c) + 1)),
                    _ => None,
                };
                if let Some(sel) = self.review.as_mut().and_then(|r| r.sel.as_mut()) {
                    sel.cursor = i;
                    sel.span = span;
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) if dragging => {
                if let Some(r) = &mut self.review {
                    if let Some(s) = &mut r.sel {
                        s.drag = None;
                        // A plain click on code (no drag) selects nothing.
                        if s.anchor == s.cursor && s.span.is_none() && !s.on_gutter {
                            r.sel = None;
                        }
                    }
                }
                true
            }
            MouseEventKind::Down(MouseButton::Right) if inside => {
                if let Some(i) = self
                    .row_at(y)
                    .filter(|&i| selectable(&self.doc, self.rows[i]))
                {
                    let within = self
                        .review
                        .as_ref()
                        .and_then(|r| r.sel)
                        .is_some_and(|s| (s.range().0..=s.range().1).contains(&i));
                    if !within {
                        let side = if split { side_at(w, x) } else { Side::Both };
                        if let Some(r) = &mut self.review {
                            r.sel = Some(Selection::lines(i, i, side));
                        }
                    }
                }
                if let Some(r) = &mut self.review {
                    r.menu = Some(Menu {
                        x: x as u16,
                        y: y as u16,
                        sel: 0,
                    });
                }
                true
            }
            _ => inside,
        }
    }

    /// Hints while review owns the keys, if it does.
    pub fn review_hints(&self) -> Option<Vec<Hint>> {
        let r = self.review.as_ref()?;
        let t = if r.editor.is_some() {
            EDIT_KEYS
        } else if r.menu.is_some() {
            MENU_KEYS
        } else if r.sel.is_some() {
            SEL_KEYS
        } else {
            return None;
        };
        Some(bar(t, true))
    }

    /// `3 lines selected · 2 comments queued` for the status line.
    pub(crate) fn review_status(&self) -> Vec<String> {
        let Some(r) = &self.review else {
            return vec![];
        };
        let mut v = vec![];
        if let Some(sel) = r.sel {
            let n = picked(self, &sel).map_or(0, |p| p.1.len());
            v.push(format!(
                "{n} line{} selected",
                if n == 1 { "" } else { "s" }
            ));
        }
        let q = r.queue.len();
        if q > 0 {
            v.push(format!(
                "{q} comment{} queued (S: send {q} to lead)",
                if q == 1 { "" } else { "s" }
            ));
        }
        v
    }

    /// Paint the selection over body line `line` showing row `i`.
    pub(crate) fn paint_selection(&self, i: usize, line: Line<'static>) -> Line<'static> {
        let Some(sel) = self.review.as_ref().and_then(|r| r.sel) else {
            return line;
        };
        let (lo, hi) = sel.range();
        let f = self.rows.get(sel.anchor).and_then(Row::file);
        let row = self.rows[i];
        if i < lo || i > hi || row.file() != f || !selectable(&self.doc, row) {
            return line;
        }
        let (nw, w, split) = (self.doc.numw, self.w, self.split_on);
        let bg = if i == sel.cursor {
            t().review_cur_bg
        } else {
            t().review_sel_bg
        };
        let st = Style::new().bg(bg).fg(t().review_fg);
        let sides: &[Side] = match (split, matches!(row, Row::Pair(..)), sel.side) {
            (true, true, Side::Both) => &[Side::Old, Side::New],
            (true, true, Side::Old) => &[Side::Old],
            (true, true, Side::New) => &[Side::New],
            _ => &[Side::Both],
        };
        let mut line = line;
        for &s in sides {
            let present = match row {
                Row::Pair(_, _, a, b) => match s {
                    Side::Old => a.is_some(),
                    Side::New => b.is_some(),
                    Side::Both => true,
                },
                _ => true,
            };
            if !present {
                continue;
            }
            let (cx, a, b) = code_x(nw, w, split && matches!(row, Row::Pair(..)), s);
            line = patch_cols(line, a, b, st);
            if let (Some((x0, x1)), true) = (sel.span, i == sel.anchor) {
                let from = (cx + x0).saturating_sub(self.hscroll).max(cx);
                let to = (cx + x1).saturating_sub(self.hscroll);
                if to > from {
                    line = patch_cols(
                        line,
                        from,
                        to,
                        Style::new().bg(t().review_span_bg).fg(t().review_fg),
                    );
                }
            }
        }
        line
    }

    /// Draw the menu or the comment box over the body.
    pub(crate) fn draw_review(&self, f: &mut Frame, area: Rect) {
        let Some(r) = &self.review else {
            return;
        };
        if let Some(m) = &r.menu {
            let labels: Vec<String> = self.menu_items().into_iter().map(|i| i.1).collect();
            draw_menu(f, self.menu_rect(m), &labels, m.sel);
        }
        if let Some(ed) = &r.editor {
            let w = 76.min(area.width.saturating_sub(2)).max(20);
            let text_lines = ed.text.split('\n').count() as u16;
            let quoted = ed.draft.lines.len().min(4) as u16;
            let h = (text_lines + quoted + 5).clamp(8, area.height.max(8));
            let rect = crate::draw::centered(area, w, h);
            f.render_widget(Clear, rect);
            f.render_widget(Block::new().style(t().popup()), rect);
            let title = format!(
                " comment for lead · {}:{} ",
                ed.draft.file,
                lines_label(&ed.draft)
            );
            let block = Block::new()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(t().border_focus))
                .title(Span::styled(
                    title,
                    Style::new().add_modifier(Modifier::BOLD),
                ))
                .title_bottom(Span::styled(
                    " Ctrl+S send · Ctrl+A add to review · Esc cancel ",
                    dim(),
                ));
            let inner = block.inner(rect);
            f.render_widget(block, rect);
            let iw = inner.width as usize;
            let mut lines: Vec<Line> = vec![];
            for q in ed.draft.lines.iter().take(4) {
                let color = match q.sign {
                    '+' => t().ok,
                    '-' => t().error,
                    _ => t().muted,
                };
                let s: Spans = vec![Span::styled(
                    format!("{}{}", q.sign, q.text),
                    Style::new().fg(color),
                )];
                lines.push(Line::from(clip(s, iw)));
            }
            if ed.draft.lines.len() > 4 {
                lines.push(Line::styled(
                    format!("… {} more lines", ed.draft.lines.len() - 4),
                    dim(),
                ));
            }
            lines.push(Line::styled("─".repeat(iw), dim()));
            let n = ed.text.split('\n').count();
            for (k, t) in ed.text.split('\n').enumerate() {
                let mut l = vec![Span::raw(t.to_string())];
                if k + 1 == n {
                    l.push(Span::styled("█", accent()));
                }
                lines.push(Line::from(l));
            }
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        }
    }
}

/// Where a right-click menu with `labels` opens over `body` (below the
/// clicked row when it fits, else above the bottom edge).
pub(crate) fn menu_rect(body: Rect, m: &Menu, labels: &[String]) -> Rect {
    let w = labels.iter().map(|l| str_width(l)).max().unwrap_or(4) as u16 + 4;
    let h = labels.len() as u16 + 2;
    let x = (body.x + m.x).min((body.x + body.width).saturating_sub(w));
    let y = if body.y + m.y + 1 + h <= body.y + body.height {
        body.y + m.y + 1
    } else {
        (body.y + body.height).saturating_sub(h)
    };
    Rect::new(x, y, w.min(body.width), h.min(body.height))
}

/// The menu item a click at (`x`, `y`) lands on, if any.
pub(crate) fn menu_hit(rect: Rect, x: u16, y: u16) -> Option<usize> {
    let hit = x > rect.x
        && x < rect.x + rect.width.saturating_sub(1)
        && y > rect.y
        && y < rect.y + rect.height.saturating_sub(1);
    hit.then(|| (y - rect.y - 1) as usize)
}

/// Draw a right-click menu (the diff's and the Files view's).
pub(crate) fn draw_menu(f: &mut Frame, rect: Rect, labels: &[String], sel: usize) {
    f.render_widget(Clear, rect);
    f.render_widget(Block::new().style(t().popup()), rect);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(t().border_focus));
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let lines: Vec<Line> = labels
        .iter()
        .enumerate()
        .map(|(k, label)| {
            let l = Line::from(format!(" {label} "));
            if k == sel {
                l.patch_style(Style::new().bg(t().sel_bg))
            } else {
                l
            }
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

/// Patch `style` over display columns `[a, b)` of `line`.
pub fn patch_cols(line: Line<'static>, a: usize, b: usize, style: Style) -> Line<'static> {
    let mut out: Spans = vec![];
    let mut col = 0;
    for s in line.spans {
        let mut cur = String::new();
        let mut cur_in = None;
        for c in s.content.chars() {
            let w = cw(c);
            let inn = col < b && col + w.max(1) > a;
            if cur_in.is_some_and(|v| v != inn) {
                let st = if cur_in == Some(true) {
                    s.style.patch(style)
                } else {
                    s.style
                };
                out.push(Span::styled(std::mem::take(&mut cur), st));
            }
            cur_in = Some(inn);
            cur.push(c);
            col += w;
        }
        if !cur.is_empty() {
            let st = if cur_in == Some(true) {
                s.style.patch(style)
            } else {
                s.style
            };
            out.push(Span::styled(cur, st));
        }
    }
    Line::from(out).style(line.style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyEventKind;
    use std::sync::Mutex;

    const DIFF: &str = "diff --git a/src/count.rs b/src/count.rs
--- a/src/count.rs
+++ b/src/count.rs
@@ -1,3 +1,4 @@
 use std::io;
-fn count(items: &[u32]) -> usize {
+fn count(items: &[u64]) -> usize {
+    // counted
     items.len()
@@ -20,1 +21,1 @@ fn main() {
-    old();
+    new();
";

    type Sent = Arc<Mutex<Vec<String>>>;

    fn view(split: bool, ok: bool) -> (DiffView, Sent) {
        let sent: Sent = Arc::default();
        let s2 = sent.clone();
        let sink = ReviewSink::new(move |b| {
            if !ok {
                return Err("no lead".into());
            }
            s2.lock().unwrap().push(b.to_string());
            Ok("sent to lead".into())
        });
        let mut dv = DiffView::parse(DIFF);
        dv.enable_review(Some("t7".into()), sink);
        dv.split = split;
        let w = if split { 160 } else { 100 };
        dv.prepare(w, 30);
        dv.body.set(Rect::new(0, 0, w as u16, 30));
        (dv, sent)
    }

    fn key(dv: &mut DiffView, c: KeyCode) {
        dv.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }
    fn ctrl(dv: &mut DiffView, c: char) {
        dv.on_key(KeyEvent::new_with_kind(
            KeyCode::Char(c),
            KeyModifiers::CONTROL,
            KeyEventKind::Press,
        ));
    }
    fn typ(dv: &mut DiffView, s: &str) {
        for c in s.chars() {
            key(dv, KeyCode::Char(c));
        }
    }
    fn mouse(dv: &mut DiffView, kind: MouseEventKind, x: u16, y: u16) -> bool {
        dv.on_mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    }
    fn signs(c: &Comment) -> Vec<(char, Option<usize>, Option<usize>)> {
        c.lines.iter().map(|q| (q.sign, q.old, q.new)).collect()
    }
    fn cur(dv: &DiffView) -> Comment {
        draft(dv, &dv.review.as_ref().unwrap().sel.unwrap()).unwrap()
    }

    #[test]
    fn keyboard_selection_extends_over_lines() {
        let (mut dv, _) = view(false, true);
        key(&mut dv, KeyCode::Char('v'));
        assert!(dv.captures_keys());
        key(&mut dv, KeyCode::Char('j'));
        key(&mut dv, KeyCode::Down);
        let c = cur(&dv);
        assert_eq!(c.file, "src/count.rs");
        assert_eq!(
            signs(&c),
            [
                (' ', Some(1), Some(1)),
                ('-', Some(2), None),
                ('+', None, Some(2))
            ]
        );
        assert_eq!(lines_label(&c), "1-2");
        assert!(dv.status().contains("3 lines selected"), "{}", dv.status());
        assert_eq!(dv.hints(&[]), bar(SEL_KEYS, true));
        key(&mut dv, KeyCode::Esc);
        assert!(!dv.captures_keys());
    }

    #[test]
    fn selection_spans_hunks_and_skips_the_hunk_band() {
        let (mut dv, _) = view(false, true);
        key(&mut dv, KeyCode::Char('v'));
        for _ in 0..5 {
            key(&mut dv, KeyCode::Char('j'));
        }
        let c = cur(&dv);
        assert_eq!(c.lines.len(), 6);
        assert_eq!(c.lines[4].text, "    items.len()");
        assert_eq!(c.lines[5].text, "    old();");
        assert_eq!(c.lines[5].old, Some(20));
        assert_eq!(lines_label(&c), "1-4");
        // The last line: no row past it.
        for _ in 0..5 {
            key(&mut dv, KeyCode::Char('j'));
        }
        assert_eq!(cur(&dv).lines.last().unwrap().new, Some(21));
    }

    #[test]
    fn mouse_drag_inside_a_line_selects_text() {
        let (mut dv, _) = view(false, true);
        // Row 3 is `-fn count…`; code starts at 2*3+6 = 12 (gutters are 3 wide).
        assert!(mouse(
            &mut dv,
            MouseEventKind::Down(MouseButton::Left),
            15,
            3
        ));
        mouse(&mut dv, MouseEventKind::Drag(MouseButton::Left), 19, 3);
        mouse(&mut dv, MouseEventKind::Up(MouseButton::Left), 19, 3);
        let c = cur(&dv);
        assert_eq!(signs(&c), [('-', Some(2), None)]);
        assert_eq!(c.excerpt.as_deref(), Some("count"));
        assert_eq!(copy_text(&c), "count");
        // A drag over rows selects whole lines.
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Left), 13, 2);
        mouse(&mut dv, MouseEventKind::Drag(MouseButton::Left), 13, 4);
        let c = cur(&dv);
        assert_eq!(c.lines.len(), 3);
        assert_eq!(c.excerpt, None);
        // A plain click on code clears it.
        mouse(&mut dv, MouseEventKind::Up(MouseButton::Left), 13, 4);
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Left), 20, 5);
        mouse(&mut dv, MouseEventKind::Up(MouseButton::Left), 20, 5);
        assert!(dv.review.as_ref().unwrap().sel.is_none());
        // The wheel still scrolls.
        mouse(&mut dv, MouseEventKind::ScrollDown, 5, 5);
        assert_eq!(dv.scroll, dv.max_scroll().min(3));
    }

    #[test]
    fn split_view_selects_one_side() {
        let (mut dv, _) = view(true, true);
        assert!(dv.split_on);
        // Row 3 pairs `-fn` (old) with `+fn` (new); click the gutters.
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Left), 1, 3);
        mouse(&mut dv, MouseEventKind::Up(MouseButton::Left), 1, 3);
        assert_eq!(signs(&cur(&dv)), [('-', Some(2), None)]);
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Left), 81, 3);
        mouse(&mut dv, MouseEventKind::Up(MouseButton::Left), 81, 3);
        assert_eq!(signs(&cur(&dv)), [('+', None, Some(2))]);
        // Keyboard: both sides, then `h` narrows to the old side.
        key(&mut dv, KeyCode::Esc);
        key(&mut dv, KeyCode::Char('v'));
        key(&mut dv, KeyCode::Char('j'));
        assert_eq!(cur(&dv).lines.len(), 3);
        key(&mut dv, KeyCode::Char('h'));
        assert_eq!(
            signs(&cur(&dv)),
            [(' ', Some(1), Some(1)), ('-', Some(2), None)]
        );
        // Toggling split keeps the selection on the same lines.
        dv.toggle_split();
        assert!(!dv.split_on);
        assert!(dv.review.as_ref().unwrap().sel.is_some());
    }

    #[test]
    fn message_names_task_file_lines_and_quotes_them() {
        let (mut dv, _) = view(false, true);
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Left), 15, 3);
        mouse(&mut dv, MouseEventKind::Drag(MouseButton::Left), 19, 3);
        let mut c = cur(&dv);
        c.body = "Keep u32 here.".into();
        let mut c2 = c.clone();
        c2.lines = vec![Quoted {
            sign: '+',
            old: None,
            new: Some(21),
            text: "    new();".into(),
        }];
        c2.excerpt = None;
        c2.body = "Why?".into();
        assert_eq!(
            format_message(Some("t7"), &[c.clone()]),
            "[quote] from the diff of task t7: src/count.rs:old 2\n\
             Review of task t7: 1 comment. Fix exactly what is quoted.\n\
             \n\
             ## 1. src/count.rs:old 2 (old 2)\n\
             ```diff\n\
             -fn count(items: &[u32]) -> usize {\n\
             ```\n\
             Selected text: `count`\n\
             Keep u32 here.\n"
        );
        let m = format_message(None, &[c, c2]);
        assert!(
            m.starts_with("[quote] from the uncommitted diff: src/count.rs:old 2 (+1 more)\n"),
            "{m}"
        );
        assert!(m.contains("working tree diff: 2 comments"), "{m}");
        assert!(
            m.contains("## 2. src/count.rs:21 (new 21)\n```diff\n+    new();\n```\nWhy?\n"),
            "{m}"
        );
    }

    #[test]
    fn a_fence_outgrows_backticks_in_the_code() {
        let c = Comment {
            file: "a.md".into(),
            lines: vec![Quoted {
                sign: '+',
                old: None,
                new: Some(1),
                text: "```rust".into(),
            }],
            excerpt: None,
            body: "x".into(),
        };
        assert!(format_message(None, &[c]).contains("````diff\n+```rust\n````\n"));
    }

    #[test]
    fn comments_queue_and_send_together() {
        let (mut dv, sent) = view(false, true);
        key(&mut dv, KeyCode::Char('c'));
        assert!(dv.flash.as_deref().unwrap().contains("select lines first"));
        key(&mut dv, KeyCode::Char('v'));
        key(&mut dv, KeyCode::Char('c'));
        assert_eq!(dv.hints(&[]), bar(EDIT_KEYS, true));
        ctrl(&mut dv, 'a');
        assert_eq!(dv.flash.as_deref(), Some("write a comment first"));
        typ(&mut dv, "first q");
        ctrl(&mut dv, 'a');
        assert!(!dv.captures_keys());
        assert!(dv.status().contains("1 comment queued (S: send 1 to lead)"));
        assert!(dv.hints(&[]).contains(&bar(QUEUE_KEYS, true)[0]));
        // A second comment, sent with Ctrl+S: both go in one message.
        key(&mut dv, KeyCode::Char('v'));
        key(&mut dv, KeyCode::Char('j'));
        key(&mut dv, KeyCode::Char('c'));
        typ(&mut dv, "second");
        key(&mut dv, KeyCode::Enter);
        typ(&mut dv, "line");
        ctrl(&mut dv, 's');
        assert_eq!(dv.flash.as_deref(), Some("sent to lead"));
        let s = sent.lock().unwrap().clone();
        assert_eq!(s.len(), 1);
        assert!(
            s[0].starts_with("[quote] from the diff of task t7: src/count.rs:1 (+1 more)"),
            "{}",
            s[0]
        );
        assert!(
            s[0].contains("first q\n") && s[0].contains("second\nline\n"),
            "{}",
            s[0]
        );
        assert!(dv.review.as_ref().unwrap().queue.is_empty());
        assert!(!dv.captures_keys());
    }

    #[test]
    fn a_failed_send_keeps_the_comments() {
        let (mut dv, _) = view(false, false);
        key(&mut dv, KeyCode::Char('v'));
        key(&mut dv, KeyCode::Char('c'));
        typ(&mut dv, "fix");
        ctrl(&mut dv, 's');
        assert_eq!(dv.flash.as_deref(), Some("not sent: no lead"));
        assert_eq!(dv.review.as_ref().unwrap().queue.len(), 1);
        key(&mut dv, KeyCode::Char('S'));
        assert_eq!(dv.review.as_ref().unwrap().queue.len(), 1);
    }

    #[test]
    fn right_click_menu_copies_and_comments() {
        let (mut dv, _) = view(false, true);
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Right), 20, 4);
        let items: Vec<MenuItem> = dv.menu_items().iter().map(|i| i.0).collect();
        assert_eq!(items, [MenuItem::Comment, MenuItem::Copy, MenuItem::Cancel]);
        assert_eq!(dv.hints(&[]), bar(MENU_KEYS, true));
        key(&mut dv, KeyCode::Char('j'));
        key(&mut dv, KeyCode::Enter);
        let r = dv.review.as_ref().unwrap();
        assert_eq!(
            r.copied.as_deref(),
            Some("+fn count(items: &[u64]) -> usize {\n")
        );
        assert_eq!(dv.flash.as_deref(), Some("copied 1 line"));
        // Click the first item: the comment box opens.
        mouse(&mut dv, MouseEventKind::Down(MouseButton::Right), 20, 4);
        let m = dv.review.as_ref().unwrap().menu.unwrap();
        let mr = dv.menu_rect(&m);
        mouse(
            &mut dv,
            MouseEventKind::Down(MouseButton::Left),
            mr.x + 2,
            mr.y + 1,
        );
        assert!(dv.review.as_ref().unwrap().editor.is_some());
    }

    #[test]
    fn selection_and_box_draw() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let (mut dv, _) = view(false, true);
        key(&mut dv, KeyCode::Char('v'));
        key(&mut dv, KeyCode::Char('j'));
        let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
        t.draw(|f| dv.draw(f, f.area())).unwrap();
        let buf = t.backend().buffer().clone();
        // The selected line's gutter is painted.
        assert_eq!(buf[(1, 2)].bg, crate::theme::t().review_sel_bg);
        assert_eq!(buf[(1, 3)].bg, crate::theme::t().review_cur_bg);
        assert_ne!(buf[(1, 4)].bg, crate::theme::t().review_sel_bg);
        key(&mut dv, KeyCode::Char('c'));
        typ(&mut dv, "hello");
        t.draw(|f| dv.draw(f, f.area())).unwrap();
        let text: String = (0..30)
            .flat_map(|y| (0..100).map(move |x| (x, y)))
            .map(|(x, y)| t.backend().buffer()[(x, y)].symbol().to_string())
            .collect();
        assert!(text.contains("comment for lead · src/count.rs:1"), "{text}");
        assert!(text.contains("hello█"), "{text}");
        assert!(text.contains("Ctrl+S send"), "{text}");
    }

    #[test]
    fn osc52_encodes() {
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
        assert_eq!(osc52("abc"), "\x1b]52;c;YWJj\x07");
    }
}
