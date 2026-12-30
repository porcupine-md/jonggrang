//! Pure rendering of an [`App`] (after [`App::prepare`]) into a frame.
use crate::app::{App, Areas, Focus, Input, Mode, Show, NARROW, VIEWS};
use crate::doc::{human_size, Kind};
use crate::git::{Gutter, Mark};
use crate::hints::{accent, dim, hint_bar, Hint};
use crate::text::{clip, overlay, skip_cols, split_rows, str_width, truncate, Spans};
use crate::theme::t;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::keys::{b, bar, h, r, Bind, DOWN, ENTER, K, LEFT, PGDN, PGUP, RIGHT, TAB, UP};

const JK: &[K] = &[K::Ch('j'), K::Ch('k'), DOWN, UP];
const NN: &[K] = &[K::Ch('n'), K::Ch('N')];
const QUIT: Bind = b(&[K::Ch('q')], "q", "quit", "quit");
const HELP: Bind = b(&[K::Ch('?')], "?", "help", "help");

/// Keys every non-Git screen of the viewer takes (help lists them).
pub(crate) const GLOBAL_KEYS: &[Bind] = &[
    h(&[TAB], "Tab", "switch list and viewer"),
    h(&[K::Ctrl('p')], "Ctrl-P", "find a file by name"),
    h(
        &[K::Ch('1'), K::Ch('2'), K::Ch('3'), K::Ch('4'), K::Ch('5')],
        "1 2 3 4 5",
        "views (see the header)",
    ),
    h(&[K::Ch('D')], "D", "toggle files / uncommitted"),
    h(&[K::Ch('.')], ".", "hidden and ignored files"),
    h(&[K::Ch('r')], "r", "refresh"),
    h(&[K::Ch('?')], "?", "this help"),
    h(&[K::Ch('q')], "q", "quit"),
];
pub(crate) const TREE_KEYS: &[Bind] = &[
    b(JK, "j/k", "move", "move"),
    b(&[ENTER, K::Ch('l')], "⏎/l", "open", "open"),
    b(&[K::Ch('h'), LEFT], "h", "close", "close"),
    b(&[K::Ch('/')], "/", "find file", "find"),
    b(&[TAB], "Tab", "viewer", "view"),
    b(&[K::Ch('.')], ".", "hidden", "hidden"),
    b(&[K::Ch('D')], "D", "uncommitted", "uncommitted"),
    h(&[K::Ch('S')], "S", "save a copy of the file as…"),
    h(&[K::Ch('o')], "o", "open the file with the default app"),
    h(&[K::Ch('O')], "O", "reveal the file in the file manager"),
    HELP,
    QUIT,
];
pub(crate) const DIFFS_LIST_KEYS: &[Bind] = &[
    b(JK, "j/k", "select", "sel"),
    b(&[TAB], "Tab", "viewer", "view"),
    b(&[K::Ch('/')], "/", "find file", "find"),
    b(&[K::Ch('D')], "D", "files", "files"),
    b(&[K::Ch('r')], "r", "refresh", "refresh"),
    HELP,
    QUIT,
];
pub(crate) const VIEW_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(&[PGUP, PGDN], "PgUp/PgDn", "page", "page"),
    b(&[K::Ch('g'), K::Ch('G')], "g/G", "top/end", "top/end"),
    b(&[K::Ch('/')], "/", "search", "search"),
    b(NN, "n/N", "next/prev match", "next"),
    b(&[K::Ch('w')], "w", "wrap", "wrap"),
    h(&[LEFT, RIGHT], "←/→", "scroll sideways (no wrap)"),
    h(&[K::Ch('Y')], "Y", "copy the whole file"),
    h(&[K::Ch('S')], "S", "save a copy as…"),
    h(&[K::Ch('o')], "o", "open with the default app"),
    h(&[K::Ch('O')], "O", "reveal in the file manager"),
    b(&[K::Ch('d')], "d", "diff vs HEAD", "diff"),
    b(&[TAB], "Tab", "tree", "tree"),
    b(&[K::Ch('v')], "v", "select lines (then y copies)", "select"),
    HELP,
    QUIT,
];
pub(crate) const MD_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(&[PGUP, PGDN], "PgUp/PgDn", "page", "page"),
    b(&[K::Ch('g'), K::Ch('G')], "g/G", "top/end", "top/end"),
    b(&[K::Ch('/')], "/", "search", "search"),
    b(NN, "n/N", "next/prev match", "next"),
    b(&[K::Ch('m')], "m", "markdown preview / source", "md"),
    h(&[K::Ch('v')], "v", "select lines (in the source)"),
    h(&[K::Ch('Y')], "Y", "copy the whole file"),
    h(&[K::Ch('S')], "S", "save a copy as…"),
    h(&[K::Ch('o')], "o", "open with the default app"),
    h(&[K::Ch('O')], "O", "reveal in the file manager"),
    b(&[K::Ch('d')], "d", "diff vs HEAD", "diff"),
    b(&[TAB], "Tab", "tree", "tree"),
    HELP,
    QUIT,
];
/// The diff view in the Files view (`d`).
pub(crate) const DIFF_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(NN, "n/N", "next/prev hunk", "hunk"),
    b(&[ENTER], "⏎", "fold file", "fold"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    r(&[K::Ch('v')], "v", "select lines", "select"),
    b(&[LEFT, RIGHT], "←/→", "sideways", "side"),
    b(&[K::Ch('d')], "d", "source", "source"),
    b(&[TAB], "Tab", "tree", "tree"),
    HELP,
    QUIT,
];
/// The diff view in the Uncommitted view: `]`/`[` and `f` work on the
/// changed-file list.
pub(crate) const UNCOMMITTED_DIFF_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(NN, "n/N", "next/prev hunk", "hunk"),
    b(&[ENTER], "⏎", "fold file", "fold"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[K::Ch('f')], "f", "file list", "files"),
    r(&[K::Ch('v')], "v", "select lines", "select"),
    b(&[K::Ch('D')], "D", "files", "files"),
    HELP,
    QUIT,
];
/// The Changes view's commit list.
pub(crate) const COMMITS_LIST_KEYS: &[Bind] = &[
    b(JK, "j/k", "select", "select"),
    b(&[ENTER, K::Ch('l')], "⏎/l", "open diff", "open"),
    b(&[TAB], "Tab", "diff", "diff"),
    b(
        &[K::Ch('1'), K::Ch('2'), K::Ch('3'), K::Ch('4'), K::Ch('5')],
        "1-5",
        "views",
        "views",
    ),
    HELP,
    QUIT,
];
/// A commit's diff in the Changes view.
pub(crate) const COMMIT_DIFF_KEYS: &[Bind] = &[
    b(JK, "j/k", "scroll", "scroll"),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(NN, "n/N", "next/prev hunk", "hunk"),
    b(&[ENTER], "⏎", "fold file", "fold"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[K::Ch('f')], "f", "file list", "files"),
    r(&[K::Ch('v')], "v", "select lines", "select"),
    b(&[TAB], "Tab", "list", "list"),
    HELP,
    QUIT,
];
const SEARCH_HINTS: &[Hint] = &[("⏎", "search", "search"), ("Esc", "cancel", "cancel")];
const FINDER_HINTS: &[Hint] = &[
    ("type", "to filter", "filter"),
    ("↑/↓", "select", "sel"),
    ("⏎", "open", "open"),
    ("Esc", "close", "close"),
];
const HELP_HINTS: &[Hint] = &[("any key", "closes help", "close")];

/// The binding table of the screen `app` shows, when it is a plain screen
/// (not Git, help, an input, the jump list or a review mode).
pub(crate) fn screen_keys(app: &App) -> &'static [Bind] {
    if app.mode == Mode::Issues {
        return crate::issuesview::screen_keys(app);
    }
    if app.focus == Focus::Viewer && app.show == Show::Diff && app.dv.is_some() {
        return match app.mode {
            Mode::Changes => COMMIT_DIFF_KEYS,
            Mode::Diffs => UNCOMMITTED_DIFF_KEYS,
            _ => DIFF_KEYS,
        };
    }
    match (app.focus, app.mode) {
        (Focus::Tree, Mode::Changes) => COMMITS_LIST_KEYS,
        (Focus::Tree, Mode::Diffs) => DIFFS_LIST_KEYS,
        (Focus::Tree, _) => TREE_KEYS,
        (Focus::Viewer, _)
            if app.doc.as_ref().is_some_and(|d| d.kind == Kind::Markdown)
                && app.mode == Mode::Files =>
        {
            MD_KEYS
        }
        (Focus::Viewer, _) => VIEW_KEYS,
    }
}

/// The hint bar of the screen `app` shows, from its binding table.
pub(crate) fn hint_set(app: &App) -> Vec<Hint> {
    if app.mode == Mode::Git {
        return crate::gitdraw::hint_set(app);
    }
    if app.help {
        return HELP_HINTS.to_vec();
    }
    if app.mode == Mode::Issues {
        return crate::issuesview::hint_set(app);
    }
    match &app.input {
        Some(Input::Search(_)) => return SEARCH_HINTS.to_vec(),
        Some(Input::Finder(_)) => return FINDER_HINTS.to_vec(),
        Some(Input::Save(s)) if s.confirm.is_some() => {
            return crate::filesel::OVERWRITE_HINTS.to_vec()
        }
        Some(Input::Save(_)) => return crate::filesel::SAVE_HINTS.to_vec(),
        None => {}
    }
    if app.mode == Mode::Files {
        if app.fsel.menu.is_some() {
            return bar(crate::review::MENU_KEYS, false);
        }
        if app.fsel.sel.is_some() {
            return bar(crate::filesel::FILE_SEL_KEYS, false);
        }
    }
    let review = app.dv.as_ref().is_some_and(|d| d.review.is_some());
    if app.focus == Focus::Viewer && app.show == Show::Diff {
        if let Some(dv) = &app.dv {
            if dv.jump.is_some() {
                return bar(crate::diffview::JUMP_KEYS, false);
            }
            if let Some(h) = dv.review_hints() {
                return h;
            }
        }
    }
    bar(screen_keys(app), review)
}

/// Header, panes, status line and hint bar for `area`.
pub fn layout(app: &App, area: Rect) -> Areas {
    let hint_rows = 1;
    let [header, body, status, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(hint_rows),
    ])
    .areas(area);
    let (left, viewer) = if app.mode == Mode::Git {
        use crate::gitview::Panel;
        if area.width < NARROW {
            if app.git.panel == Panel::Preview {
                (None, Some(body))
            } else {
                (Some(body), None)
            }
        } else {
            let lw = (area.width * 2 / 5).clamp(34, 64);
            let [l, _sep, v] = Layout::horizontal([
                Constraint::Length(lw),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(body);
            (Some(l), Some(v))
        }
    } else if area.width < NARROW {
        match app.focus {
            Focus::Tree => (Some(body), None),
            Focus::Viewer => (None, Some(body)),
        }
    } else {
        // The commit list needs room for titles.
        let lw = if matches!(app.mode, Mode::Changes | Mode::Issues) {
            (area.width * 2 / 5).clamp(30, 60)
        } else {
            (area.width / 4).clamp(24, 40)
        };
        let [l, _sep, v] = Layout::horizontal([
            Constraint::Length(lw),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(body);
        (Some(l), Some(v))
    };
    Areas {
        header,
        left,
        viewer,
        status,
        hints: hint,
    }
}

pub fn mark_style(m: Mark) -> Style {
    Style::new().fg(match m {
        Mark::Modified => t().warn,
        Mark::Added => t().ok,
        Mark::Untracked => t().untracked,
        Mark::Deleted => t().error,
    })
}

/// `── TITLE ─────── right ─`, the title bold (accent when focused).
pub(crate) fn heading(title: &str, right: &str, w: u16, focused: bool) -> Line<'static> {
    let w = w as usize;
    let right = if right.is_empty() {
        String::new()
    } else {
        format!(" {right} ─")
    };
    let room = w.saturating_sub(str_width(&right) + 4);
    let title = truncate(vec![Span::raw(title.to_string())], room);
    let tw = crate::text::width(&title);
    let fill = w.saturating_sub(3 + tw + 1 + str_width(&right));
    let tstyle = if focused {
        accent().add_modifier(Modifier::BOLD)
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    };
    let mut spans = vec![Span::styled("── ", dim())];
    spans.extend(title.into_iter().map(|s| Span::styled(s.content, tstyle)));
    spans.push(Span::raw(" "));
    spans.push(Span::styled("─".repeat(fill), dim()));
    spans.push(Span::styled(right, dim()));
    Line::from(spans)
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    let a = app.areas;
    f.render_widget(Block::new().style(t().screen()), area);
    draw_header(f, a.header, app);
    if let Some(l) = a.left {
        match app.mode {
            Mode::Files => draw_tree(f, l, app),
            Mode::Diffs => draw_changed(f, l, app),
            Mode::Git => crate::gitdraw::draw_left(f, app),
            Mode::Changes => crate::changesview::draw_list(f, l, app),
            Mode::Issues => crate::issuesview::draw_list(f, l, app),
        }
        if let Some(v) = a.viewer {
            // Separator column between the panes.
            let sep = Rect::new(
                l.x + l.width,
                l.y,
                v.x.saturating_sub(l.x + l.width),
                l.height,
            );
            f.render_widget(
                Block::new()
                    .borders(Borders::LEFT)
                    .border_style(Style::new().fg(t().border)),
                sep,
            );
        }
    }
    if let Some(v) = a.viewer {
        if app.mode == Mode::Git {
            crate::gitdraw::draw_preview(f, v, app);
        } else if app.mode == Mode::Issues {
            crate::issuesview::draw_detail(f, v, app);
        } else {
            draw_viewer(f, v, app);
        }
    }
    draw_status(f, a.status, app);
    f.render_widget(
        Paragraph::new(hint_bar(&hint_set(app), area.width)),
        a.hints,
    );
    if app.mode == Mode::Git {
        crate::gitdraw::draw_modal(f, area, app);
        if app.git.help {
            crate::gitdraw::draw_help(f, area);
        }
        return;
    }
    if app.mode == Mode::Files {
        app.draw_fmenu(f);
    }
    if let Some(Input::Finder(fd)) = &app.input {
        draw_finder(f, area, fd);
    }
    if app.help {
        draw_help(f, area);
    }
}

fn draw_header(f: &mut Frame, r: Rect, app: &App) {
    let name = app
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.root.display().to_string());
    let mut spans: Spans = Vec::new();
    let short = short_tabs(r);
    for (m, k, label) in VIEWS {
        if *m == app.mode {
            spans.push(Span::styled(
                format!(" {k} {label} "),
                Style::new().fg(t().on_accent).bg(t().accent).bold(),
            ));
        } else if short {
            spans.push(Span::styled(format!(" {k} "), accent().bold()));
        } else {
            spans.push(Span::styled(format!(" {k} "), accent().bold()));
            spans.push(Span::styled(format!("{label} "), dim()));
        }
    }
    debug_assert_eq!(
        crate::text::width(&spans),
        header_tabs(r, app.mode)
            .last()
            .map_or(0, |t| (t.2 - r.x) as usize)
    );
    spans.push(Span::raw(" "));
    spans.push(Span::styled(name, Style::new().bold()));
    if let Some(b) = &app.branch {
        spans.push(Span::styled(format!(" · {b}"), dim()));
    }
    let mut right: Spans = Vec::new();
    if app.tree.show_all {
        right.push(Span::styled("all files · ", dim()));
    }
    if app.repo.is_some() {
        let n = app.changed.len();
        right.push(if n == 0 {
            Span::styled("clean", dim())
        } else {
            Span::styled(format!("{n} changed"), Style::new().fg(t().warn))
        });
    }
    let used = crate::text::width(&spans) + crate::text::width(&right) + 1;
    if used <= r.width as usize {
        spans.push(Span::raw(" ".repeat(r.width as usize - used)));
        spans.extend(right);
    }
    f.render_widget(Paragraph::new(Line::from(clip(spans, r.width as usize))), r);
}

/// Whether `r` is too narrow for every tab's label (a phone terminal):
/// then only the active tab shows its label, the others just their key.
fn short_tabs(r: Rect) -> bool {
    let full: usize = VIEWS
        .iter()
        .map(|(_, k, label)| str_width(&format!(" {k} {label} ")))
        .sum();
    full > r.width as usize
}

/// The header tabs drawn in `r` with `active` selected: `(mode, first
/// column, end column)`. Each is ` K Label ` (the key, then the label), or
/// ` K ` for an inactive tab when `r` is narrow, as [`draw_header`] draws
/// it; clicks are hit-tested against the same columns.
pub fn header_tabs(r: Rect, active: Mode) -> Vec<(Mode, u16, u16)> {
    let mut x = r.x;
    let short = short_tabs(r);
    VIEWS
        .iter()
        .map(|(m, k, label)| {
            let w = if short && *m != active {
                str_width(&format!(" {k} "))
            } else {
                str_width(&format!(" {k} {label} "))
            } as u16;
            let t = (*m, x, x + w);
            x += w;
            t
        })
        .collect()
}

/// The header tab at column `x` of row `y`, if any.
pub fn header_hit(app: &App, x: u16, y: u16) -> Option<Mode> {
    let r = app.areas.header;
    if y != r.y || r.width == 0 {
        return None;
    }
    header_tabs(r, app.mode)
        .into_iter()
        .find(|t| x >= t.1 && x < t.2 && t.2 <= r.x + r.width)
        .map(|t| t.0)
}

pub(crate) fn sel_style(focused: bool) -> Style {
    if focused {
        Style::new().bg(t().sel_focus_bg).fg(t().sel_focus_fg)
    } else {
        Style::new().bg(t().sel_bg)
    }
}

fn draw_tree(f: &mut Frame, r: Rect, app: &App) {
    let focused = app.focus == Focus::Tree;
    let root_name = app
        .root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let right = if app.tree.show_all { "all" } else { "" };
    let mut lines = vec![heading(&root_name, right, r.width, focused)];
    let h = r.height.saturating_sub(1) as usize;
    let w = r.width as usize;
    let t = &app.tree;
    if t.rows.is_empty() {
        lines.push(Line::styled(" (empty)", dim()));
    }
    for (i, row) in t.rows.iter().enumerate().skip(t.scroll).take(h) {
        let mark = if row.is_dir {
            app.folders.get(&row.path).copied()
        } else {
            app.status.get(&row.path).copied()
        };
        let glyph = match (row.is_dir, row.expanded) {
            (true, true) => "▾ ",
            (true, false) => "▸ ",
            _ => "  ",
        };
        let mut name_style = if row.is_dir {
            Style::new().fg(crate::theme::t().link).bold()
        } else if row.name.starts_with('.') {
            dim()
        } else {
            Style::new()
        };
        if let Some(m) = mark {
            name_style = name_style.patch(mark_style(m));
        }
        let mut left: Spans = vec![
            Span::raw(format!(" {}", "  ".repeat(row.depth))),
            Span::styled(glyph, dim()),
            Span::styled(row.name.clone(), name_style),
        ];
        let tag: Spans = match mark {
            Some(m) if row.is_dir => vec![Span::styled(" •", mark_style(m))],
            Some(m) => vec![Span::styled(
                format!(" {}", m.letter()),
                mark_style(m).bold(),
            )],
            None => vec![],
        };
        let tw = crate::text::width(&tag) + 1;
        left = truncate(left, w.saturating_sub(tw));
        let pad = w.saturating_sub(crate::text::width(&left) + tw);
        left.push(Span::raw(" ".repeat(pad)));
        left.extend(tag);
        left.push(Span::raw(" "));
        let mut line = Line::from(left);
        if i == t.sel {
            line = line.patch_style(sel_style(focused));
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(lines), r);
}

fn draw_changed(f: &mut Frame, r: Rect, app: &App) {
    let focused = app.focus == Focus::Tree;
    let n = app.changed.len();
    let mut lines = vec![heading("uncommitted", &format!("{n}"), r.width, focused)];
    let h = r.height.saturating_sub(1) as usize;
    let w = r.width as usize;
    if app.repo.is_none() {
        lines.push(Line::styled(" not a git repository", dim()));
    } else if n == 0 {
        for l in EMPTY_UNCOMMITTED {
            lines.push(Line::styled(format!(" {l}"), dim()));
        }
    }
    for (i, (p, m)) in app.changed.iter().enumerate().skip(app.cscroll).take(h) {
        let rel = app.rel(p);
        let (dir, name) = match rel.rfind('/') {
            Some(k) => (rel[..=k].to_string(), rel[k + 1..].to_string()),
            None => (String::new(), rel.clone()),
        };
        let mut spans: Spans = vec![
            Span::styled(format!(" {} ", m.letter()), mark_style(*m).bold()),
            Span::styled(name, Style::new()),
            Span::styled(format!("  {dir}"), dim()),
        ];
        spans = truncate(spans, w);
        let pad = w.saturating_sub(crate::text::width(&spans));
        spans.push(Span::raw(" ".repeat(pad)));
        let mut line = Line::from(spans);
        if i == app.csel {
            line = line.patch_style(sel_style(focused));
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(lines), r);
}

/// The Uncommitted view's empty state: agents commit each passing task
/// at once, so a clean tree is the usual case.
const EMPTY_UNCOMMITTED: &[&str] = &[
    "No uncommitted changes.",
    "Recent task commits are in",
    "the changes tab (4).",
];

fn notice(app: &App) -> Option<Vec<Line<'static>>> {
    let d = app.doc.as_ref()?;
    let rel = app.rel(&d.path);
    let msg: Vec<String> = match &d.kind {
        Kind::Text | Kind::Markdown => return None,
        Kind::Dir { entries } => vec![format!("folder · {entries} entries")],
        Kind::Binary => vec![
            format!("binary file · {}", human_size(d.size)),
            "not shown".into(),
        ],
        Kind::TooLarge => vec![
            format!("large file · {}", human_size(d.size)),
            format!(
                "files over {} are not shown",
                human_size(crate::doc::MAX_SIZE)
            ),
        ],
        Kind::Image { format, dims } => {
            let mut v = vec![format!("image · {format}")];
            if let Some((w, h)) = dims {
                v.push(format!("{w} × {h} px"));
            }
            v.push(human_size(d.size));
            v
        }
        Kind::Missing => {
            if app.status.get(&d.path) == Some(&Mark::Deleted) {
                vec![
                    "deleted in the working tree".into(),
                    "d shows the diff".into(),
                ]
            } else {
                vec!["file not found".into()]
            }
        }
        Kind::Error(e) => vec![format!("cannot read: {e}")],
    };
    let mut out = vec![
        Line::raw(""),
        Line::styled(format!("  {rel}"), Style::new().bold()),
    ];
    out.extend(
        msg.into_iter()
            .map(|m| Line::styled(format!("  {m}"), dim())),
    );
    Some(out)
}

pub(crate) fn diff_style(l: &str) -> Style {
    if l.starts_with("+++")
        || l.starts_with("---")
        || l.starts_with("diff ")
        || l.starts_with("index ")
    {
        Style::new().add_modifier(Modifier::BOLD)
    } else if l.starts_with('+') {
        Style::new().fg(t().ok)
    } else if l.starts_with('-') {
        Style::new().fg(t().error)
    } else if l.starts_with("@@") {
        Style::new().fg(t().accent)
    } else if l.starts_with(' ') {
        Style::new()
    } else {
        dim()
    }
}

fn hit_style(current: bool) -> Style {
    if current {
        Style::new().bg(t().warn).fg(t().on_accent).bold()
    } else {
        Style::new().bg(t().hit_other_bg)
    }
}

/// Search overlay ranges for line `i`: (others, current).
type Ranges = Vec<(usize, usize)>;

fn hits_on(app: &App, i: usize) -> (Ranges, Ranges) {
    let Some(s) = &app.search else {
        return (vec![], vec![]);
    };
    let mut other = vec![];
    let mut cur = vec![];
    for (k, &(l, a, b)) in s.hits.iter().enumerate() {
        if l == i {
            if k == s.cur {
                cur.push((a, b));
            } else {
                other.push((a, b));
            }
        }
    }
    (other, cur)
}

/// Visible viewer rows for a body `w`×`h` (pure; also used by tests).
pub fn viewer_rows(app: &App, w: usize, h: usize) -> Vec<Line<'static>> {
    if app.show != Show::Diff {
        if let Some(n) = notice(app) {
            return n;
        }
    }
    if app.doc.is_none() && app.show != Show::Diff {
        return vec![Line::raw(""), Line::styled("  no file selected", dim())];
    }
    let n = app.line_count();
    if n == 0 {
        if app.show == Show::Diff && app.mode == Mode::Diffs && app.changed.is_empty() {
            return vec![
                Line::raw(""),
                Line::styled(
                    "  No uncommitted changes. Recent task commits are in the changes tab (4).",
                    dim(),
                ),
            ];
        }
        let msg = match app.show {
            Show::Diff => "no changes against HEAD",
            _ => "(empty file)",
        };
        return vec![Line::raw(""), Line::styled(format!("  {msg}"), dim())];
    }
    let gw = app.gutter_width();
    let cw = w.saturating_sub(gw).max(1);
    let numw = gw.saturating_sub(3);
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut i = app.scroll;
    while rows.len() < h && i < n {
        let content: Spans = match app.show {
            Show::Rendered => app
                .md
                .as_ref()
                .and_then(|m| m.1.get(i))
                .map(|l| l.spans.clone())
                .unwrap_or_default(),
            Show::Diff => {
                let t = app.line_text(i);
                let st = diff_style(&t);
                vec![Span::styled(t, st)]
            }
            Show::Source => match app.hl.as_ref().and_then(|h| h.done.get(i)) {
                Some(sp) => sp.clone(),
                None => vec![Span::raw(app.line_text(i))],
            },
        };
        let (other, cur) = hits_on(app, i);
        let content = overlay(
            overlay(content, &other, hit_style(false)),
            &cur,
            hit_style(true),
        );
        let gutter: Spans = if gw > 0 {
            let num_style = if app.mark_line == Some(i + 1) {
                Style::new().fg(t().warn).bold()
            } else {
                dim()
            };
            let (g, gs) = match app.gutter.get(&(i + 1)) {
                Some(Gutter::Added) => ("▎", Style::new().fg(t().ok)),
                Some(Gutter::Modified) => ("▎", Style::new().fg(t().warn)),
                Some(Gutter::Deleted) => ("▁", Style::new().fg(t().error)),
                None => (" ", Style::new()),
            };
            vec![
                Span::styled(format!("{:>numw$} ", i + 1), num_style),
                Span::styled(g, gs),
                Span::raw(" "),
            ]
        } else {
            vec![]
        };
        if app.show == Show::Rendered {
            rows.push(Line::from(clip(content, w)));
        } else if app.wrap {
            // The top line may be scrolled partway: drop its hidden rows.
            let skip = if i == app.scroll { app.skip } else { 0 };
            for (k, r) in split_rows(content, cw).into_iter().enumerate().skip(skip) {
                if rows.len() >= h {
                    break;
                }
                let mut spans = if k == 0 {
                    gutter.clone()
                } else {
                    vec![Span::raw(" ".repeat(gw))]
                };
                spans.extend(r);
                rows.push(app.fsel_paint(i, k, Line::from(spans)));
            }
        } else {
            let mut spans = gutter;
            spans.extend(clip(skip_cols(content, app.hscroll), cw));
            rows.push(app.fsel_paint(i, 0, Line::from(spans)));
        }
        i += 1;
    }
    rows
}

fn draw_viewer(f: &mut Frame, r: Rect, app: &App) {
    let focused = app.focus == Focus::Viewer;
    if app.mode == Mode::Changes {
        let (title, right) = app.changes_title();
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
        match &app.dv {
            Some(dv) => dv.draw(f, body),
            None => f.render_widget(Paragraph::new(app.changes_empty()), body),
        }
        return;
    }
    let (title, right) = match &app.doc {
        Some(d) => {
            let mut right = vec![];
            if d.is_text() {
                right.push(format!("{} lines", d.lines.len()));
            }
            match app.show {
                Show::Rendered => right.push("preview".into()),
                Show::Diff => right.push("diff vs HEAD".into()),
                Show::Source => {
                    if let Some(h) = &app.hl {
                        right.push(h.name.clone());
                    }
                }
            }
            if let Some(m) = app.status.get(&d.path) {
                right.push(m.letter().to_string());
            }
            (app.rel(&d.path), right.join(" · "))
        }
        None => (String::new(), String::new()),
    };
    let body = Rect::new(
        r.x + 1,
        r.y + 1,
        r.width.saturating_sub(1),
        r.height.saturating_sub(1),
    );
    f.render_widget(
        Paragraph::new(heading(&title, &right, r.width, focused)),
        Rect::new(r.x, r.y, r.width, 1),
    );
    if let (Show::Diff, Some(dv)) = (app.show, &app.dv) {
        dv.draw(f, body);
        return;
    }
    let rows = viewer_rows(app, body.width as usize, body.height as usize);
    f.render_widget(Paragraph::new(rows), body);
}

fn draw_status(f: &mut Frame, r: Rect, app: &App) {
    let w = r.width as usize;
    if let Some(Input::Search(q)) = &app.input {
        let l = Line::from(vec![
            Span::styled(" /", accent().bold()),
            Span::raw(q.clone()),
            Span::styled("▏", accent()),
        ]);
        f.render_widget(Paragraph::new(l), r);
        return;
    }
    if let Some(Input::Save(s)) = &app.input {
        f.render_widget(Paragraph::new(crate::filesel::save_prompt(s, w)), r);
        return;
    }
    let mut left: Spans = vec![Span::raw(" ")];
    if app.mode == Mode::Git {
        left = crate::gitdraw::status_spans(app);
    } else if app.mode == Mode::Issues {
        left = crate::issuesview::status_spans(app);
    } else if app.areas.viewer.is_none() {
        // Narrow, tree only: where the selection is.
        let what = match app.mode {
            Mode::Diffs => app.changed.get(app.csel).map(|c| app.rel(&c.0)),
            Mode::Changes => Some(app.changes_title().0).filter(|t| !t.is_empty()),
            _ => app.tree.selected().map(|r| app.rel(&r.path)),
        };
        if let Some(w) = what {
            left.push(Span::styled(w, dim()));
        }
    } else if let (Show::Diff, Some(dv)) = (app.show, &app.dv) {
        left.push(Span::styled(dv.status(), dim()));
    } else if app.doc.is_some() || app.show == Show::Diff {
        let n = app.line_count();
        if n > 0 {
            let top = app.scroll + 1;
            let bot = (app.scroll + app.view_h).min(n);
            let unit = if app.show == Show::Rendered {
                "rows"
            } else {
                "lines"
            };
            left.push(Span::styled(format!("{top}-{bot}/{n} {unit}"), dim()));
        }
        let mut flags = vec![];
        if app.wrap && app.show != Show::Rendered {
            flags.push("wrap".to_string());
            if app.skip > 0 {
                flags.push(format!("line {} row {}", app.scroll + 1, app.skip + 1));
            }
        }
        if app.hscroll > 0 && !app.wrap {
            flags.push(format!("col {}", app.hscroll + 1));
        }
        if let Some(s) = app.fsel_status() {
            flags.push(s);
        }
        if let Some(s) = &app.search {
            flags.push(format!(
                "/{} {}/{}",
                s.query,
                (s.cur + 1).min(s.hits.len()),
                s.hits.len()
            ));
        }
        for fl in flags {
            left.push(Span::styled(" · ", dim()));
            left.push(Span::styled(fl, accent()));
        }
    }
    if let Some(msg) = &app.flash {
        let lw = crate::text::width(&left);
        let mw = str_width(msg) + 1;
        if lw + mw < w {
            left.push(Span::raw(" ".repeat(w - lw - mw)));
            left.push(Span::styled(msg.clone(), Style::new().fg(t().warn)));
        } else {
            left = vec![Span::styled(format!(" {msg}"), Style::new().fg(t().warn))];
        }
    }
    f.render_widget(Paragraph::new(Line::from(clip(left, w))), r);
}

pub(crate) fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn draw_finder(f: &mut Frame, area: Rect, fd: &crate::app::Finder) {
    let r = centered(
        area,
        80.min(area.width.saturating_sub(4)),
        20.min(area.height.saturating_sub(4)),
    );
    f.render_widget(Clear, r);
    f.render_widget(Block::new().style(t().popup()), r);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(t().border_focus))
        .title(Span::styled(" find file ", Style::new().bold()))
        .title_bottom(Line::styled(
            format!(" {} of {} ", fd.hits.len(), fd.files.len()),
            dim(),
        ));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let w = inner.width as usize;
    let mut lines = vec![Line::from(vec![
        Span::styled("› ", accent().bold()),
        Span::raw(fd.query.clone()),
        Span::styled("▏", accent()),
    ])];
    let h = inner.height.saturating_sub(1) as usize;
    let start = fd.sel.saturating_sub(h.saturating_sub(1));
    for (k, (i, pos)) in fd.hits.iter().enumerate().skip(start).take(h) {
        let name = &fd.files[*i];
        let mut spans: Spans = vec![Span::raw(" ")];
        for (ci, c) in name.chars().enumerate() {
            let st = if pos.contains(&ci) {
                accent().bold()
            } else {
                Style::new()
            };
            spans.push(Span::styled(c.to_string(), st));
        }
        let mut spans = truncate(spans, w);
        let pad = w.saturating_sub(crate::text::width(&spans));
        spans.push(Span::raw(" ".repeat(pad)));
        let mut l = Line::from(spans);
        if k == fd.sel {
            l = l.patch_style(Style::new().bg(t().sel_bg));
        }
        lines.push(l);
    }
    if fd.hits.is_empty() {
        lines.push(Line::styled(" no match", dim()));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// The sections of the viewer's help, from the binding tables.
pub(crate) fn help_sections() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    use crate::diffview::KEYS;
    use crate::review::{QUEUE_KEYS, REVIEW_KEYS};
    crate::keys::help(&[
        ("Everywhere", &[GLOBAL_KEYS]),
        (
            "Tree and lists",
            &[TREE_KEYS, DIFFS_LIST_KEYS, COMMITS_LIST_KEYS],
        ),
        ("File", &[VIEW_KEYS, MD_KEYS, crate::filesel::FILE_SEL_KEYS]),
        (
            "Diff",
            &[
                KEYS,
                DIFF_KEYS,
                UNCOMMITTED_DIFF_KEYS,
                COMMIT_DIFF_KEYS,
                REVIEW_KEYS,
                QUEUE_KEYS,
            ],
        ),
        (
            "Issues",
            &[
                crate::issuesview::ISSUES_LIST_KEYS,
                crate::issuesview::ISSUE_KEYS,
                crate::issuesview::ISSUES_INPUT_KEYS,
            ],
        ),
    ])
}

fn draw_help(f: &mut Frame, area: Rect) {
    let sections = help_sections();
    let label_w = sections
        .iter()
        .flat_map(|s| s.1.iter().map(|x| str_width(x.0)))
        .max()
        .unwrap_or(0);
    // One column's width: ` label  text `, sized to the widest entry.
    let col_w = sections
        .iter()
        .flat_map(|s| s.1.iter().map(|x| label_w + str_width(x.1) + 3))
        .max()
        .unwrap_or(0);
    // One block of lines per section, then one or two columns of blocks.
    let blocks: Vec<Vec<Line>> = sections
        .into_iter()
        .map(|(title, keys)| {
            let mut v = vec![Line::styled(format!(" {title}"), Style::new().bold())];
            v.extend(keys.iter().map(|(k, d)| {
                Line::from(vec![
                    Span::styled(format!(" {k:<label_w$} "), accent().bold()),
                    Span::raw(*d),
                ])
            }));
            v
        })
        .collect();
    let total: usize = blocks.iter().map(|b| b.len() + 1).sum();
    let two = area.width as usize >= col_w * 2 + 2;
    let mut cols: Vec<Vec<Line>> = vec![vec![]];
    for b in blocks {
        let n = cols[cols.len() - 1].len();
        if two && cols.len() == 1 && n > 0 && n + b.len() / 2 >= total / 2 {
            cols.push(vec![]);
        }
        let last = cols.last_mut().unwrap();
        if !last.is_empty() {
            last.push(Line::raw(""));
        }
        last.extend(b);
    }
    let rows = cols.iter().map(Vec::len).max().unwrap_or(0);
    let mut lines: Vec<Line> = (0..rows)
        .map(|i| {
            let mut spans: Vec<Span> = vec![];
            for (c, col) in cols.iter().enumerate() {
                let l = col.get(i).cloned().unwrap_or_default();
                let w = l.width();
                spans.extend(l.spans);
                if c + 1 < cols.len() {
                    spans.push(Span::raw(" ".repeat(col_w.saturating_sub(w))));
                }
            }
            Line::from(spans)
        })
        .collect();
    // Too tall for the terminal: cut the keys, keep the footer (3 rows) and
    // the borders.
    let room = (area.height as usize).saturating_sub(2 + 3);
    if lines.len() > room {
        lines.truncate(room.saturating_sub(1));
        lines.push(Line::styled(" … more keys in a taller terminal", dim()));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(" M", mark_style(Mark::Modified).bold()),
        Span::raw(" modified "),
        Span::styled(" A", mark_style(Mark::Added).bold()),
        Span::raw(" added "),
        Span::styled(" U", mark_style(Mark::Untracked).bold()),
        Span::raw(" untracked "),
        Span::styled(" D", mark_style(Mark::Deleted).bold()),
        Span::raw(" deleted"),
    ]));
    lines.push(Line::styled(
        " files & changes are read-only · any key closes",
        dim(),
    ));
    let w = (if two { col_w * 2 } else { col_w }).max(48) as u16 + 2;
    let r = centered(
        area,
        w.min(area.width.saturating_sub(2)),
        lines.len() as u16 + 2,
    );
    f.render_widget(Clear, r);
    f.render_widget(Block::new().style(t().popup()), r);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::new()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(t().border_focus))
                .title(Span::styled(" files · help ", Style::new().bold())),
        ),
        r,
    );
}
