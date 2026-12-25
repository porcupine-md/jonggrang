//! Pure rendering of the Git view: the panel column, the preview (diff with
//! the selected hunk / lines marked, commit graphs), dialogs and help.
use crate::app::App;
use crate::draw::{centered, diff_style, heading, sel_style};
use crate::gitdata::{Commit, LogRow, RefKind, Section};
use crate::gitview::{Editor, Modal, Panel, PreviewKind, Row, LEFT, SPINNER};
use crate::hints::{accent, dim, Hint};
use crate::keys::{b, bar, Bind, DOWN, ENTER, ESC, K, PGDN, PGUP, SPACE, TAB, UP};
use crate::text::{clip, truncate, Spans};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use std::collections::HashMap;

const H_STATUS: &[Bind] = &[
    b(&[TAB, K::Ch('h'), K::Ch('l')], "Tab/h/l", "panel", "panel"),
    b(&[ENTER], "⏎", "preview", "preview"),
    b(&[K::Ch('c')], "c", "commit", "commit"),
    b(&[K::Ch('P')], "P", "push", "push"),
    b(&[K::Ch('p')], "p", "pull", "pull"),
    b(&[K::Ch('f')], "f", "fetch", "fetch"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_FILES: &[Bind] = &[
    b(&[SPACE], "Space", "stage/unstage", "stage"),
    b(&[ENTER], "⏎", "hunks", "hunks"),
    b(&[K::Ch('a')], "a", "all", "all"),
    b(&[K::Ch('d')], "d", "discard", "discard"),
    b(&[K::Ch('c')], "c", "commit", "commit"),
    b(&[K::Ch('t')], "t", "tree/flat", "tree"),
    b(&[K::Ch('i')], "i", "ignore", "ignore"),
    b(&[K::Ch('s')], "s", "stash", "stash"),
    b(&[TAB], "Tab", "panel", "panel"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_CONFLICT: &[Bind] = &[
    b(&[K::Ch('o')], "o", "ours", "ours"),
    b(&[K::Ch('t')], "t", "theirs", "theirs"),
    b(&[K::Ch('b')], "b", "both (edit)", "both"),
    b(&[SPACE], "Space", "mark resolved", "resolved"),
    b(&[ENTER], "⏎", "diff", "diff"),
    b(&[TAB], "Tab", "panel", "panel"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_BRANCHES: &[Bind] = &[
    b(&[SPACE, ENTER], "Space/⏎", "checkout", "checkout"),
    b(&[K::Ch('n')], "n", "new", "new"),
    b(&[K::Ch('D')], "D", "delete", "delete"),
    b(&[K::Ch('M')], "M", "merge", "merge"),
    b(&[K::Ch('R')], "R", "rename", "rename"),
    b(
        &[K::Ch('P'), K::Ch('p'), K::Ch('f')],
        "P/p/f",
        "push/pull/fetch",
        "push/pull",
    ),
    b(&[TAB], "Tab", "panel", "panel"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_STASH: &[Bind] = &[
    b(&[ENTER], "⏎", "apply", "apply"),
    b(&[K::Ch('g')], "g", "pop", "pop"),
    b(&[K::Ch('D')], "D", "drop", "drop"),
    b(&[K::Ch('s')], "s", "stash", "stash"),
    b(&[TAB], "Tab", "panel", "panel"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_LOG: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "commit",
        "commit",
    ),
    b(&[ENTER], "⏎", "diff", "diff"),
    b(&[K::Ch('c')], "c", "commit", "commit"),
    b(&[K::Ch('A')], "A", "amend", "amend"),
    b(&[K::Ch('P')], "P", "push", "push"),
    b(&[TAB], "Tab", "panel", "panel"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
const H_HUNK_STAGE: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), K::Ch('n'), K::Ch('N')],
        "j/k n/N",
        "hunk",
        "hunk",
    ),
    b(&[SPACE], "Space", "stage hunk", "stage"),
    b(&[ENTER], "⏎", "lines", "lines"),
    b(&[K::Ch('d')], "d", "discard hunk", "discard"),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[ESC, K::Ch('h')], "Esc/h", "files", "back"),
    b(&[K::Ch('c')], "c", "commit", "commit"),
    b(&[K::Ch('?')], "?", "help", "help"),
];
const H_HUNK_UNSTAGE: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), K::Ch('n'), K::Ch('N')],
        "j/k n/N",
        "hunk",
        "hunk",
    ),
    b(&[SPACE], "Space", "unstage hunk", "unstage"),
    b(&[ENTER], "⏎", "lines", "lines"),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[ESC, K::Ch('h')], "Esc/h", "files", "back"),
    b(&[K::Ch('c')], "c", "commit", "commit"),
    b(&[K::Ch('?')], "?", "help", "help"),
];
const H_LINES: &[Bind] = &[
    b(&[K::Ch('j'), K::Ch('k'), DOWN, UP], "j/k", "line", "line"),
    b(&[SPACE], "Space", "stage/unstage line(s)", "apply"),
    b(&[K::Ch('v')], "v", "range", "range"),
    b(&[K::Ch('d')], "d", "discard", "discard"),
    b(&[ENTER, ESC], "⏎/Esc", "hunks", "hunks"),
    b(&[K::Ch('?')], "?", "help", "help"),
];
const H_TEXT: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "scroll",
        "scroll",
    ),
    b(&[PGUP, PGDN], "PgUp/PgDn", "page", "page"),
    b(&[K::Ch('g'), K::Ch('G')], "g/G", "top/end", "top/end"),
    b(&[ESC, K::Ch('h')], "Esc/h", "back", "back"),
    b(&[K::Ch('?')], "?", "help", "help"),
    b(&[K::Ch('q')], "q", "quit", "quit"),
];
/// A multi-file patch in the preview: the shared diff keys.
const H_PATCH: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "scroll",
        "scroll",
    ),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(&[K::Ch('n'), K::Ch('N')], "n/N", "next/prev hunk", "hunk"),
    b(&[ENTER], "⏎", "fold file", "fold"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[K::Ch('f')], "f", "file list", "files"),
    b(&[ESC, K::Ch('h')], "Esc/h", "back", "back"),
    b(&[K::Ch('?')], "?", "help", "help"),
];
const H_CONFIRM: &[Bind] = &[
    b(&[K::Ch('y'), ENTER], "y/⏎", "yes", "yes"),
    b(&[K::Ch('n'), ESC], "n/Esc", "cancel", "cancel"),
];
const H_PROMPT: &[Bind] = &[
    b(&[ENTER], "⏎", "ok", "ok"),
    b(&[ESC], "Esc", "cancel", "cancel"),
];
const H_CHOICE: &[Bind] = &[
    b(&[], "key", "choose", "choose"),
    b(&[ESC], "Esc", "cancel", "cancel"),
];
const H_COMMIT: &[Bind] = &[
    b(&[K::Ctrl('s')], "Ctrl+S", "commit", "commit"),
    b(&[ENTER], "⏎ on empty line", "commit", "commit"),
    b(&[K::Ctrl('j')], "Ctrl+J", "new line", "newline"),
    b(&[UP, DOWN], "↑/↓", "history (empty)", "history"),
    b(&[ESC], "Esc", "cancel", "cancel"),
];
const H_MESSAGE: &[Bind] = &[
    b(&[ESC, ENTER], "Esc/⏎", "close", "close"),
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "scroll",
        "scroll",
    ),
];
const H_HELP: &[Bind] = &[b(&[], "any key", "closes help", "close")];

/// Every Git view table, for tests.
#[cfg(test)]
pub const TABLES: &[(&str, &[Bind])] = &[
    ("git status", H_STATUS),
    ("git files", H_FILES),
    ("git conflict", H_CONFLICT),
    ("git branches", H_BRANCHES),
    ("git stash", H_STASH),
    ("git log", H_LOG),
    ("git hunk_stage", H_HUNK_STAGE),
    ("git hunk_unstage", H_HUNK_UNSTAGE),
    ("git lines", H_LINES),
    ("git text", H_TEXT),
    ("git patch", H_PATCH),
    ("git confirm", H_CONFIRM),
    ("git prompt", H_PROMPT),
    ("git choice", H_CHOICE),
    ("git commit", H_COMMIT),
    ("git message", H_MESSAGE),
    ("git help", H_HELP),
];

pub fn hint_set(app: &App) -> Vec<Hint> {
    bar(git_keys(app), false)
}

/// The binding table of the Git view's current screen.
pub fn git_keys(app: &App) -> &'static [Bind] {
    let g = &app.git;
    if g.help {
        return H_HELP;
    }
    match &g.modal {
        Some(Modal::Confirm { .. }) => return H_CONFIRM,
        Some(Modal::Choice { .. }) => return H_CHOICE,
        Some(Modal::Prompt { .. }) => return H_PROMPT,
        Some(Modal::Commit(_)) => return H_COMMIT,
        Some(Modal::Message { .. }) => return H_MESSAGE,
        None => {}
    }
    match g.panel {
        Panel::Status => H_STATUS,
        Panel::Files => {
            if g.row()
                .is_some_and(|r| r.section() == Section::Conflicts && matches!(r, Row::File { .. }))
            {
                H_CONFLICT
            } else {
                H_FILES
            }
        }
        Panel::Branches => H_BRANCHES,
        Panel::Stash => H_STASH,
        Panel::Log => H_LOG,
        Panel::Preview => match &g.preview.kind {
            PreviewKind::Patch(d) if d.jump.is_some() => crate::diffview::JUMP_KEYS,
            PreviewKind::Patch(_) => H_PATCH,
            PreviewKind::Diff(h) if h.lines.is_some() => H_LINES,
            PreviewKind::Diff(h) if h.whole.is_none() && !h.fd.hunks.is_empty() => {
                if h.section == Section::Staged {
                    H_HUNK_UNSTAGE
                } else {
                    H_HUNK_STAGE
                }
            }
            _ => H_TEXT,
        },
    }
}

/// Left column split into panels: status fixed, the rest shared by weight
/// (the focused panel weighs most), each panel at least a heading and a
/// row and never more than its content needs while another wants more;
/// what is left goes to the focused panel.
pub fn panel_rects(app: &App, r: Rect) -> Vec<(Panel, Rect)> {
    let g = &app.git;
    let status_h: u16 = if r.height >= 18 { 3 } else { 2 };
    let status_h = status_h.min(r.height);
    let rest = r.height - status_h;
    let focus = if g.panel == Panel::Preview {
        g.last_left
    } else {
        g.panel
    };
    let want = |n: usize| (n.max(1) + 1).min(u16::MAX as usize) as u16;
    let panels: [(Panel, u16, u16); 4] = [
        (Panel::Files, 4, want(g.rows.len())),
        (Panel::Branches, 2, want(g.branches.len())),
        (Panel::Stash, 1, want(g.stashes.len())),
        (Panel::Log, 3, want(g.log.len())),
    ];
    let weight = |p: Panel, w: u16| if p == focus { w * 3 } else { w };
    let mut h: Vec<u16> = panels.iter().map(|_| 2.min(rest / 4)).collect();
    let mut spare = rest.saturating_sub(h.iter().sum());
    // Water-fill: share the spare by weight among panels below their want.
    while spare > 0 {
        let open: Vec<usize> = (0..4).filter(|&i| h[i] < panels[i].2).collect();
        if open.is_empty() {
            break;
        }
        let total: u16 = open.iter().map(|&i| weight(panels[i].0, panels[i].1)).sum();
        let mut given = 0;
        for &i in &open {
            let share = (spare * weight(panels[i].0, panels[i].1) / total).max(1);
            let add = share.min(panels[i].2 - h[i]).min(spare - given);
            h[i] += add;
            given += add;
        }
        if given == 0 {
            break;
        }
        spare -= given;
    }
    if spare > 0 {
        let i = panels.iter().position(|p| p.0 == focus).unwrap_or(3);
        h[i] += spare;
    }
    let mut out = vec![(Panel::Status, Rect::new(r.x, r.y, r.width, status_h))];
    let mut y = r.y + status_h;
    for (i, (p, _, _)) in panels.iter().enumerate() {
        out.push((*p, Rect::new(r.x, y, r.width, h[i])));
        y += h[i];
    }
    out
}

fn code_style(section: Section, code: char) -> Style {
    let c = match (section, code) {
        (Section::Conflicts, _) => Color::Red,
        (Section::Untracked, _) => Color::LightGreen,
        (_, 'D') => Color::Red,
        (_, 'A') | (_, 'R') | (_, 'C') => Color::Green,
        (Section::Staged, _) => Color::Green,
        _ => Color::Yellow,
    };
    Style::new().fg(c)
}

fn section_style(s: Section) -> Style {
    Style::new()
        .fg(match s {
            Section::Conflicts => Color::Red,
            Section::Staged => Color::Green,
            Section::Changes => Color::Yellow,
            Section::Untracked => Color::LightGreen,
        })
        .bold()
}

/// Pad to `w` and highlight when selected.
fn row_line(spans: Spans, w: usize, selected: bool, focused: bool) -> Line<'static> {
    let mut spans = truncate(spans, w);
    let pad = w.saturating_sub(crate::text::width(&spans));
    spans.push(Span::raw(" ".repeat(pad)));
    let l = Line::from(spans);
    if selected {
        l.patch_style(sel_style(focused))
    } else {
        l
    }
}

pub fn draw_left(f: &mut Frame, app: &App) {
    for (p, r) in &app.git.areas.panels {
        if r.height == 0 {
            continue;
        }
        let lines = panel_lines(app, *p, *r);
        f.render_widget(Paragraph::new(lines), *r);
    }
}

fn panel_lines(app: &App, p: Panel, r: Rect) -> Vec<Line<'static>> {
    let g = &app.git;
    let focused = g.panel == p;
    let w = r.width as usize;
    let h = r.height.saturating_sub(1) as usize;
    let scroll = g.scrolls.get(&p).copied().unwrap_or(0);
    let idx = LEFT.iter().position(|x| *x == p).map_or(0, |i| i + 1);
    let title = format!("{idx} {}", p.title());
    let mut out = Vec::new();
    match p {
        Panel::Status => {
            let name = app
                .root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            out.push(heading(&title, &name, r.width, focused));
            out.extend(status_lines(app, w).into_iter().take(h));
        }
        Panel::Files => {
            let n: usize = g.status.staged.len()
                + g.status.changes.len()
                + g.status.untracked.len()
                + g.status.conflicts.len();
            let right = format!("{} · {n}", if g.tree { "tree" } else { "flat" });
            out.push(heading(&title, &right, r.width, focused));
            if g.rows.is_empty() {
                out.push(Line::styled(" working tree clean", dim()));
            }
            for (i, row) in g.rows.iter().enumerate().skip(scroll).take(h) {
                let spans: Spans = match row {
                    Row::Header(s, n) => vec![
                        Span::styled(format!(" {} ", s.title()), section_style(*s)),
                        Span::styled(format!("{n}"), dim()),
                    ],
                    Row::Dir { path, depth, .. } => {
                        let name = path.rsplit('/').next().unwrap_or(path);
                        vec![
                            Span::raw(format!(" {}", "  ".repeat(*depth + 1))),
                            Span::styled("▾ ", dim()),
                            Span::styled(format!("{name}/"), Style::new().fg(Color::Blue).bold()),
                        ]
                    }
                    Row::File { section, depth, .. } => {
                        let e = g.entry(row).expect("entry");
                        let mut v = vec![
                            Span::raw(format!(" {}", "  ".repeat(*depth + 1))),
                            Span::styled(
                                format!("{} ", e.code),
                                code_style(*section, e.code).bold(),
                            ),
                        ];
                        let (dir, name) = if g.tree {
                            (
                                String::new(),
                                e.path.rsplit('/').next().unwrap_or(&e.path).to_string(),
                            )
                        } else {
                            match e.path.rfind('/') {
                                Some(k) => (e.path[..=k].to_string(), e.path[k + 1..].to_string()),
                                None => (String::new(), e.path.clone()),
                            }
                        };
                        if let Some(o) = &e.orig {
                            v.push(Span::styled(format!("{o} → "), dim()));
                        }
                        v.push(Span::styled(dir, dim()));
                        v.push(Span::styled(name, code_style(*section, e.code)));
                        v
                    }
                };
                out.push(row_line(spans, w, i == g.fsel, focused));
            }
        }
        Panel::Branches => {
            out.push(heading(
                &title,
                &g.branches.len().to_string(),
                r.width,
                focused,
            ));
            for (i, b) in g.branches.iter().enumerate().skip(scroll).take(h) {
                let mut v: Spans = vec![Span::styled(
                    if b.head { " * " } else { "   " },
                    Style::new().fg(Color::Green).bold(),
                )];
                let st = if b.head {
                    Style::new().fg(Color::Green).bold()
                } else if b.remote {
                    Style::new().fg(Color::Red)
                } else {
                    Style::new()
                };
                v.push(Span::styled(b.name.clone(), st));
                let track = track_short(&b.track);
                if !track.is_empty() {
                    v.push(Span::styled(
                        format!(" {track}"),
                        Style::new().fg(Color::Yellow),
                    ));
                }
                if let Some(u) = &b.upstream {
                    v.push(Span::styled(format!(" → {u}"), dim()));
                }
                v.push(Span::styled(format!("  {}", b.subject), dim()));
                out.push(row_line(v, w, i == g.bsel, focused));
            }
            if g.branches.is_empty() {
                out.push(Line::styled(" no branches yet", dim()));
            }
        }
        Panel::Stash => {
            out.push(heading(
                &title,
                &g.stashes.len().to_string(),
                r.width,
                focused,
            ));
            for (i, s) in g.stashes.iter().enumerate().skip(scroll).take(h) {
                let n = s.name.trim_start_matches("stash@{").trim_end_matches('}');
                let v: Spans = vec![
                    Span::styled(format!(" {n} "), Style::new().fg(Color::Magenta)),
                    Span::raw(s.subject.clone()),
                ];
                out.push(row_line(v, w, i == g.ssel, focused));
            }
            if g.stashes.is_empty() && h > 0 {
                out.push(Line::styled(" no stashes", dim()));
            }
        }
        Panel::Log => {
            let n = g.log.iter().filter(|r| r.commit.is_some()).count();
            out.push(heading(&title, &n.to_string(), r.width, focused));
            for (i, row) in g.log.iter().enumerate().skip(scroll).take(h) {
                let v = log_spans(row, &g.agents, true);
                out.push(row_line(v, w, i == g.lsel, focused));
            }
            if g.log.is_empty() {
                out.push(Line::styled(" no commits yet", dim()));
            }
        }
        Panel::Preview => {}
    }
    out
}

fn track_short(t: &str) -> String {
    if t == "gone" {
        return "gone".into();
    }
    let mut s = String::new();
    for p in t.split(", ") {
        if let Some(n) = p.strip_prefix("ahead ") {
            s.push_str(&format!("↑{n}"));
        } else if let Some(n) = p.strip_prefix("behind ") {
            s.push_str(&format!("↓{n}"));
        }
    }
    s
}

fn status_lines(app: &App, _w: usize) -> Vec<Line<'static>> {
    let g = &app.git;
    if g.dirs.is_none() {
        return vec![Line::styled(" not a git repository", dim())];
    }
    let h = &g.status.head;
    let mut l1: Spans = vec![Span::raw(" ")];
    match (&h.branch, &h.oid) {
        (Some(b), _) => l1.push(Span::styled(
            b.clone(),
            Style::new().fg(Color::Green).bold(),
        )),
        (None, Some(o)) => {
            l1.push(Span::styled(
                "detached ",
                Style::new().fg(Color::Red).bold(),
            ));
            l1.push(Span::styled(
                o.chars().take(7).collect::<String>(),
                Style::new().fg(Color::Yellow),
            ));
        }
        (None, None) => l1.push(Span::styled("no commits yet", dim())),
    }
    match &h.upstream {
        Some(u) => {
            l1.push(Span::styled(format!(" → {u} "), dim()));
            let c = |n: u32| {
                if n > 0 {
                    Style::new().fg(Color::Yellow).bold()
                } else {
                    dim()
                }
            };
            l1.push(Span::styled(format!("↑{}", h.ahead), c(h.ahead)));
            l1.push(Span::raw(" "));
            l1.push(Span::styled(format!("↓{}", h.behind), c(h.behind)));
        }
        None if h.branch.is_some() => l1.push(Span::styled(" (no upstream)", dim())),
        None => {}
    }
    if let Some(s) = h.state {
        l1.push(Span::raw(" "));
        l1.push(Span::styled(
            format!(" {s} "),
            Style::new().bg(Color::Red).fg(Color::Black).bold(),
        ));
    }
    let st = &g.status;
    let mut l2: Spans = vec![Span::raw(" ")];
    let parts = [
        (st.conflicts.len(), "conflicts", Section::Conflicts),
        (st.staged.len(), "staged", Section::Staged),
        (st.changes.len(), "changed", Section::Changes),
        (st.untracked.len(), "untracked", Section::Untracked),
    ];
    let mut any = false;
    for (n, label, s) in parts {
        if n == 0 {
            continue;
        }
        if any {
            l2.push(Span::styled(" · ", dim()));
        }
        any = true;
        l2.push(Span::styled(
            format!("{n} {label}"),
            section_style(s).remove_modifier(Modifier::BOLD),
        ));
    }
    if !any {
        l2.push(Span::styled("clean", dim()));
    }
    vec![Line::from(l1), Line::from(l2)]
}

const LANES: [Color; 6] = [
    Color::Cyan,
    Color::Green,
    Color::Yellow,
    Color::Magenta,
    Color::Blue,
    Color::Red,
];

/// `git log --graph` ascii → box-drawing, colored per lane.
pub fn graph_spans(g: &str) -> Spans {
    g.chars()
        .enumerate()
        .map(|(i, c)| {
            let st = Style::new().fg(LANES[(i / 2) % LANES.len()]);
            let (t, st) = match c {
                '*' => ("●", st.bold()),
                '|' => ("│", st),
                '/' => ("╱", st),
                '\\' => ("╲", st),
                '_' => ("─", st),
                '-' => ("─", st),
                '.' => ("┄", st),
                ' ' => (" ", st),
                _ => return Span::styled(c.to_string(), st),
            };
            Span::styled(t, st)
        })
        .collect()
}

fn chip(text: String, bg: Color) -> Span<'static> {
    Span::styled(
        format!(" {text} "),
        Style::new().bg(bg).fg(Color::Black).bold(),
    )
}

/// The agent label of a commit: jonggrang task (`t3`) and who did it (the
/// task's assignee, else the `Jonggrang-Agent` trailer, else the
/// Co-authored-by names).
pub fn agent_label(c: &Commit, agents: &HashMap<String, String>) -> Option<String> {
    let who = c
        .task
        .as_ref()
        .and_then(|t| agents.get(t).cloned())
        .or_else(|| c.agent.clone())
        .or_else(|| (!c.coauthors.is_empty()).then(|| c.coauthors.join(",")));
    match (&c.task, who) {
        (Some(t), Some(w)) => Some(format!("{t} {w}")),
        (Some(t), None) => Some(t.clone()),
        (None, Some(w)) => Some(w),
        (None, None) => None,
    }
}

pub fn log_spans(row: &LogRow, agents: &HashMap<String, String>, author: bool) -> Spans {
    let mut v: Spans = vec![Span::raw(" ")];
    v.extend(graph_spans(&row.graph));
    let Some(c) = &row.commit else {
        return v;
    };
    v.push(Span::raw(" "));
    v.push(Span::styled(
        c.short.clone(),
        Style::new().fg(Color::Yellow),
    ));
    let mut i = 0;
    while i < c.refs.len() {
        let (k, name) = &c.refs[i];
        let (bg, text) = match k {
            // `HEAD -> main`: one chip.
            RefKind::Head if c.refs.get(i + 1).is_some_and(|r| r.0 == RefKind::Local) => {
                i += 1;
                (Color::Cyan, format!("HEAD→{}", c.refs[i].1))
            }
            RefKind::Head => (Color::Cyan, name.clone()),
            RefKind::Local => (Color::Green, name.clone()),
            RefKind::Remote => (Color::Red, name.clone()),
            RefKind::Tag => (Color::Yellow, format!("tag {name}")),
        };
        v.push(Span::raw(" "));
        v.push(chip(text, bg));
        i += 1;
    }
    if let Some(a) = agent_label(c, agents) {
        v.push(Span::raw(" "));
        v.push(chip(format!("⚙ {a}"), Color::Magenta));
    }
    let subject = match &c.task {
        Some(t) => c
            .subject
            .strip_prefix(&format!("{t}:"))
            .map(str::trim_start)
            .unwrap_or(&c.subject)
            .to_string(),
        None => c.subject.clone(),
    };
    v.push(Span::raw(format!(" {subject}")));
    if author {
        v.push(Span::styled(format!("  {}", c.author), dim()));
    }
    v
}

/// Visible preview rows for a body `w`×`h` (pure; also used by tests).
pub fn preview_rows(app: &App, w: usize, h: usize) -> Vec<Line<'static>> {
    let p = &app.git.preview;
    let mut out = Vec::new();
    match &p.kind {
        PreviewKind::Text(t) => {
            if t.iter().all(|l| l.is_empty()) {
                out.push(Line::raw(""));
                out.push(Line::styled("  nothing to show", dim()));
            }
            for l in t.iter().skip(p.scroll).take(h) {
                let st = if l.starts_with("commit ") {
                    Style::new().fg(Color::Yellow).bold()
                } else {
                    diff_style(l)
                };
                out.push(Line::from(clip(vec![Span::styled(format!(" {l}"), st)], w)));
            }
        }
        PreviewKind::Log(rows) => {
            for r in rows.iter().skip(p.scroll).take(h) {
                out.push(Line::from(clip(log_spans(r, &app.git.agents, true), w)));
            }
            if rows.is_empty() {
                out.push(Line::styled("  no commits", dim()));
            }
        }
        PreviewKind::Patch(dv) => return dv.view_rows(),
        PreviewKind::Diff(hv) => {
            if hv.fd.raw.is_empty() {
                out.push(Line::raw(""));
                out.push(Line::styled("  no changes", dim()));
            }
            let picked = hv.picked().unwrap_or_default();
            let ls = hv.lines.as_ref();
            let w2 = w.saturating_sub(2);
            for row in hv.rows.iter().skip(p.scroll).take(h) {
                let in_sel = hv.whole.is_none() && row.hunk().is_some_and(|(_, hh)| hh == hv.sel);
                let cursor = in_sel && ls.is_some_and(|ls| row.shows(ls.cursor));
                let is_picked = in_sel && picked.iter().any(|x| row.shows(*x));
                let mut v: Spans = vec![
                    Span::styled(if in_sel { "▌" } else { " " }, accent()),
                    Span::styled(
                        if cursor {
                            "▶"
                        } else if is_picked {
                            "•"
                        } else {
                            " "
                        },
                        accent().bold(),
                    ),
                ];
                let line = crate::diffview::render_row(&hv.doc, *row, w2, 0, false);
                let mut body = Line::from(line.spans);
                if cursor {
                    body = body.patch_style(Style::new().add_modifier(Modifier::REVERSED));
                }
                v.extend(body.spans);
                out.push(Line::from(v));
            }
            if let Some(why) = hv.whole {
                if out.len() < h {
                    out.push(Line::raw(""));
                    out.push(Line::styled(
                        format!("  {why}: Space in Files stages/unstages it whole"),
                        dim(),
                    ));
                }
            }
        }
    }
    out
}

pub fn draw_preview(f: &mut Frame, r: Rect, app: &App) {
    let p = &app.git.preview;
    let focused = app.git.panel == Panel::Preview;
    let mut right = p.right.clone();
    if let PreviewKind::Patch(dv) = &p.kind {
        right = format!("{right} · {}", dv.status());
    }
    if let PreviewKind::Diff(hv) = &p.kind {
        if hv.split_on {
            right.push_str(" · split");
        }
        if !hv.fd.hunks.is_empty() && hv.whole.is_none() {
            right = format!("{right} · hunk {}/{}", hv.sel + 1, hv.fd.hunks.len());
        }
        if hv.lines.is_some() {
            right.push_str(" · lines");
        }
    }
    f.render_widget(
        Paragraph::new(heading(
            &p.title,
            right.trim_start_matches(" · "),
            r.width,
            focused,
        )),
        Rect::new(r.x, r.y, r.width, 1),
    );
    let body = Rect::new(r.x, r.y + 1, r.width, r.height.saturating_sub(1));
    if let PreviewKind::Patch(dv) = &p.kind {
        dv.draw(f, body);
        return;
    }
    f.render_widget(
        Paragraph::new(preview_rows(app, body.width as usize, body.height as usize)),
        body,
    );
}

/// Status line content in the Git view: background job spinner, else the
/// preview position.
pub fn status_spans(app: &App) -> Spans {
    let mut v: Spans = vec![Span::raw(" ")];
    if let Some(j) = &app.git.job {
        let i = (j.started.elapsed().as_millis() / 100) as usize % SPINNER.len();
        v.push(Span::styled(SPINNER[i], accent().bold()));
        v.push(Span::styled(
            format!(" {} … {}s", j.op.label, j.started.elapsed().as_secs()),
            accent(),
        ));
        return v;
    }
    let p = &app.git.preview;
    let n = p.len();
    if n > 0 {
        let top = p.scroll + 1;
        let bot = (p.scroll + app.git.prev_h).min(n);
        v.push(Span::styled(format!("{top}-{bot}/{n} lines"), dim()));
    }
    v
}

fn dialog(
    f: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    w: u16,
    border: Style,
) {
    let w = w.min(area.width.saturating_sub(2)).max(10);
    let inner_w = w.saturating_sub(2) as usize;
    // Rows the wrapped lines take.
    let rows: usize = lines
        .iter()
        .map(|l| l.width().div_ceil(inner_w.max(1)).max(1))
        .sum();
    let h = (rows as u16 + 2).min(area.height.saturating_sub(2));
    let r = centered(area, w, h);
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).block(
            Block::new()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border)
                .title(Span::styled(format!(" {title} "), Style::new().bold())),
        ),
        r,
    );
}

pub fn draw_modal(f: &mut Frame, area: Rect, app: &App) {
    let Some(m) = &app.git.modal else {
        return;
    };
    let red = Style::new().fg(Color::Red);
    match m {
        Modal::Confirm { title, body, .. } => {
            let mut l: Vec<Line> = body.iter().map(|b| Line::raw(format!(" {b}"))).collect();
            l.push(Line::raw(""));
            l.push(Line::from(vec![
                Span::styled(" y", accent().bold()),
                Span::raw(" / ⏎ yes   "),
                Span::styled("n", accent().bold()),
                Span::raw(" / Esc cancel"),
            ]));
            dialog(f, area, title, l, 70, Style::new().fg(Color::Yellow));
        }
        Modal::Choice {
            title,
            body,
            options,
        } => {
            let mut l: Vec<Line> = body.iter().map(|b| Line::raw(format!(" {b}"))).collect();
            l.push(Line::raw(""));
            for (k, label, _) in options {
                l.push(Line::from(vec![
                    Span::styled(format!(" {k}"), accent().bold()),
                    Span::raw(format!("  {label}")),
                ]));
            }
            l.push(Line::from(vec![
                Span::styled(" Esc", accent().bold()),
                Span::raw(" cancel"),
            ]));
            dialog(f, area, title, l, 76, Style::new().fg(Color::Yellow));
        }
        Modal::Prompt { title, text, .. } => {
            let l = vec![Line::from(vec![
                Span::styled(" › ", accent().bold()),
                Span::raw(text.clone()),
                Span::styled("▏", accent()),
            ])];
            dialog(f, area, title, l, 60, accent());
        }
        Modal::Message {
            title,
            body,
            error,
            scroll,
        } => {
            let mut l: Vec<Line> = body
                .iter()
                .skip(*scroll)
                .map(|b| {
                    if b.starts_with("hint:") {
                        Line::styled(format!(" {b}"), Style::new().fg(Color::Yellow))
                    } else {
                        Line::raw(format!(" {b}"))
                    }
                })
                .take(area.height.saturating_sub(8) as usize)
                .collect();
            l.push(Line::raw(""));
            l.push(Line::styled(" Esc / ⏎ closes", dim()));
            dialog(f, area, title, l, 90, if *error { red } else { accent() });
        }
        Modal::Commit(ed) => draw_editor(f, area, ed),
    }
}

fn draw_editor(f: &mut Frame, area: Rect, ed: &Editor) {
    let w = 76.min(area.width.saturating_sub(2));
    let body_h = (ed.lines.len() as u16).clamp(6, area.height.saturating_sub(10).max(3));
    let extra = if ed.pushed { 4 } else { 3 };
    let r = centered(area, w, body_h + 2 + extra);
    f.render_widget(Clear, r);
    let subject = ed.lines.first().map_or(0, |l| l.chars().count());
    let title = if ed.amend {
        " amend last commit "
    } else {
        " commit "
    };
    let count_style = if subject > 72 {
        Style::new().fg(Color::Red)
    } else if subject > 50 {
        Style::new().fg(Color::Yellow)
    } else {
        dim()
    };
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(accent())
        .title(Span::styled(title, Style::new().bold()))
        .title_bottom(Line::styled(format!(" subject {subject} "), count_style).right_aligned());
    let inner = block.inner(r);
    f.render_widget(block, r);
    let iw = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    if ed.pushed {
        lines.push(Line::styled(
            " already pushed: amending rewrites a published commit",
            Style::new().fg(Color::Yellow),
        ));
    }
    let top = ed.row.saturating_sub(body_h as usize - 1);
    for (i, l) in ed.lines.iter().enumerate().skip(top).take(body_h as usize) {
        let st = if i == 0 {
            Style::new().bold()
        } else {
            Style::new()
        };
        let chars: Vec<char> = l.chars().collect();
        // Keep the cursor in view on long lines.
        let start = if i == ed.row {
            ed.col.saturating_sub(iw.saturating_sub(3))
        } else {
            0
        };
        let mut v: Spans = vec![Span::raw(" ")];
        if i == ed.row {
            let before: String = chars[start..ed.col.min(chars.len())].iter().collect();
            let at: String = chars.get(ed.col).map_or(" ".into(), |c| c.to_string());
            let after: String = chars.iter().skip(ed.col + 1).collect();
            v.push(Span::styled(before, st));
            v.push(Span::styled(at, st.add_modifier(Modifier::REVERSED)));
            v.push(Span::styled(after, st));
        } else {
            v.push(Span::styled(l.clone(), st));
        }
        lines.push(Line::from(clip(v, iw)));
    }
    if ed.lines.len() == 1 && ed.lines[0].is_empty() {
        lines[if ed.pushed { 1 } else { 0 }] = Line::from(vec![
            Span::raw(" "),
            Span::styled(" ", Style::new().add_modifier(Modifier::REVERSED)),
            Span::styled(" subject line (↑ recalls recent subjects)", dim()),
        ]);
    }
    while lines.len() < body_h as usize + usize::from(ed.pushed) {
        lines.push(Line::raw(""));
    }
    lines.push(Line::raw(""));
    lines.push(Line::from(vec![
        Span::styled(" Ctrl+S", accent().bold()),
        Span::styled(" commit · ", dim()),
        Span::styled("⏎", accent().bold()),
        Span::styled(" on empty line commits · ", dim()),
        Span::styled("Ctrl+J", accent().bold()),
        Span::styled(" newline · ", dim()),
        Span::styled("Esc", accent().bold()),
        Span::styled(" cancel", dim()),
    ]));
    if let Some(i) = ed.hidx {
        lines.push(Line::styled(
            format!(" history {}/{}", i + 1, ed.history.len()),
            dim(),
        ));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

pub fn draw_help(f: &mut Frame, area: Rect) {
    let groups: &[(&str, &[(&str, &str)])] = &[
        (
            "panels",
            &[
                ("Tab l / S-Tab h", "next / previous panel (preview last)"),
                ("Alt+1…5", "status, files, branches, stash, log"),
                ("j k  g G", "move, top / end"),
                ("1 2 3 4", "files · uncommitted · git · changes"),
                ("r R", "refresh (R renames in branches)"),
            ],
        ),
        (
            "files",
            &[
                ("Space", "stage / unstage file, folder, section"),
                ("⏎", "open the diff: hunks"),
                ("a", "stage all / unstage all"),
                ("d", "discard (confirm)"),
                ("i", "add to .gitignore (confirm)"),
                ("t", "tree / flat"),
                ("o t b", "conflict: ours / theirs / both (edit)"),
            ],
        ),
        (
            "diff",
            &[
                ("j k  n N", "next / previous hunk (line in line mode)"),
                ("] [  s", "next / previous file, split view"),
                ("Space", "stage / unstage hunk or lines"),
                ("⏎  v", "line mode, range"),
                ("d", "discard hunk / lines (confirm)"),
            ],
        ),
        (
            "commit & sync",
            &[
                ("c  A", "commit, amend"),
                ("P p f", "push, pull (ff-only), fetch"),
            ],
        ),
        (
            "branches · stash",
            &[
                ("Space ⏎", "checkout · apply"),
                ("n D M R", "new, delete, merge, rename"),
                ("s g D", "stash, pop, drop"),
            ],
        ),
    ];
    let keys_n: usize = groups.iter().map(|g| g.1.len()).sum();
    // Group headings only when everything fits.
    let headings = keys_n + groups.len() + 3 <= area.height as usize;
    let mut lines: Vec<Line> = Vec::new();
    for (g, keys) in groups {
        if headings {
            lines.push(Line::styled(format!(" {g}"), Style::new().bold()));
        }
        for (k, v) in *keys {
            lines.push(Line::from(vec![
                Span::styled(format!("  {k:<16}"), accent().bold()),
                Span::raw(*v),
            ]));
        }
    }
    lines.push(Line::styled(
        " destructive actions always ask first · any key closes",
        dim(),
    ));
    let r = centered(
        area,
        64.min(area.width.saturating_sub(2)),
        (lines.len() as u16 + 2).min(area.height),
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::new()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(accent())
                .title(Span::styled(" git · help ", Style::new().bold())),
        ),
        r,
    );
}
