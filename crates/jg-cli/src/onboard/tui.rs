//! The full-screen `jonggrang onboard` (ratatui, like the board): a step
//! bar, the step's rows with their current values, a key line.
//!
//! [`draw`] is pure over [`Onboard`] and [`key`] maps one key to a state
//! change (and maybe an [`Action`]), so both are tested without a terminal
//! (`TestBackend` snapshots in `src/snapshots/onboard_*.txt`).
use super::checks::{Candi, Need};
use super::model::{Action, Changes, Field, Onboard, Picker, Step};
use super::nav::{self, Button, Nav};
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::io::Write;

const ACCENT: Color = Color::Cyan;

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

/// The step bar: `1 Checks · 2 Harnesses · …`, the current step
/// highlighted, steps with changes marked `•`.
fn step_bar(o: &Onboard) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, s) in Step::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", dim()));
        }
        let mark = if o.step_changed(*s) { "•" } else { "" };
        let text = format!("{} {}{mark}", i + 1, s.title());
        let style = if *s == o.step {
            Style::default()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else if o.step_changed(*s) {
            Style::default().fg(Color::Yellow)
        } else {
            dim()
        };
        spans.push(Span::styled(text, style));
    }
    Line::from(spans)
}

fn keys_line(o: &Onboard) -> Line<'static> {
    if let Some(f) = &o.flash {
        return Line::from(Span::styled(
            format!(" {f}"),
            Style::default().fg(Color::Yellow),
        ));
    }
    let k = |key: &str, what: &str| {
        vec![
            Span::styled(format!(" {key}"), Style::default().fg(ACCENT)),
            Span::styled(format!(" {what} "), dim()),
        ]
    };
    let mut v: Vec<Span> = Vec::new();
    if o.picker.is_some() {
        v.extend(k("↑↓", "move"));
        v.extend(k("↵", "choose"));
        v.extend(k("esc", "cancel"));
        return Line::from(v);
    }
    if o.editing.is_some() {
        v.extend(k("↵", "done"));
        v.extend(k("esc", "cancel"));
        return Line::from(v);
    }
    // Only what matters now; every key is behind `?`.
    match o.step {
        Step::Checks => {
            v.extend(k("r", "recheck"));
            v.extend(k("c", "copy install"));
        }
        Step::Summary => {
            v.extend(k("w", "apply"));
            v.extend(k("↑↓", "scroll"));
        }
        _ => {}
    }
    v.extend(k("tab", "buttons"));
    v.extend(k("?", "all keys"));
    v.extend(k("q", "quit"));
    Line::from(v)
}

/// What ↵ / space do right now: on the focused button, the selected row,
/// or the text being typed.
pub fn hint(o: &Onboard) -> String {
    if let Some(p) = &o.picker {
        return match &p.harness {
            None => "↵: use this harness, then choose its model · esc: cancel".into(),
            Some(_) => "↵: use this model / effort (Custom… types a SPEC) · esc: cancel".into(),
        };
    }
    if let Some((f, _)) = &o.editing {
        let what = match f {
            Field::Lead | Field::Worker => "a SPEC like claude:opus@max or pi",
            Field::Reviewer => "a SPEC like codex, or none",
            Field::Workers => "a number",
            Field::Prefix => "a key like ctrl+b (empty: candi's default)",
            Field::Machine => "an SSH target like user@host (empty: none)",
            _ => "the value",
        };
        return format!("Type {what}, then ↵ to keep it or esc to cancel.");
    }
    if let Some(b) = o.focus {
        return match (b, o.step) {
            (Button::Defaults, _) => {
                "↵: keep every value as it is and go straight to the Summary".into()
            }
            (Button::Back, Step::Summary) if o.error_step().is_some() => {
                let s = o.error_step().unwrap_or(Step::Team);
                format!("↵: go to the {} step to fix the error", s.title())
            }
            (Button::Back, s) => format!("↵: back to {}", s.prev().title()),
            (Button::Next, Step::Summary) => "↵: apply: write every change listed above".into(),
            (Button::Next, s) => format!(
                "↵: next step ({}) · ↑↓: choose a row of this step to change it",
                s.next().title()
            ),
        };
    }
    match o.step {
        Step::Checks => match o.selected_hint() {
            Some(_) => "c: copy its install command · r: check again after installing".into(),
            None => "Nothing to do on this row · r: check again after installing something".into(),
        },
        Step::Summary => "↑↓: scroll · ‹ Back to change something · Apply writes".into(),
        _ => match o.fields().get(o.cursor) {
            Some(f) => row_hint(o, f),
            None => "Nothing to set here: press Next.".into(),
        },
    }
}

/// What space / ↵ do on a row.
fn row_hint(o: &Onboard, f: &Field) -> String {
    let harnesses = |cur: &str, none: bool| {
        let mut ch = o.choices(cur);
        ch.retain(|k| k != "none");
        if none {
            ch.push("none".into());
        }
        let mut s = ch.join(" → ");
        if ch.len() > 1 {
            s.push_str(" → …");
        }
        s
    };
    let on_off = |on: bool| if on { "off" } else { "on" };
    match f {
        Field::Lead => format!(
            "↵: choose from list · space: next ({})",
            harnesses(&o.cur.lead.harness, false)
        ),
        Field::Worker => format!(
            "↵: choose from list · space: next ({})",
            harnesses(&o.cur.worker.harness, false)
        ),
        Field::Reviewer => {
            let cur = o
                .cur
                .reviewer
                .as_ref()
                .map_or("none", |r| r.harness.as_str());
            format!(
                "↵: choose from list · space: next ({})",
                harnesses(cur, true)
            )
        }
        Field::Workers => format!(
            "space or +: one more · -: one fewer · ↵: type a number (0 to {})",
            o.workers_cap()
        ),
        Field::Lane(l) => format!(
            "space: turn the {l} review lane {}",
            on_off(o.cur.lanes.contains(*l))
        ),
        Field::Autoscale => format!("space: turn autoscale {}", on_off(o.cur.autoscale)),
        Field::Placement => "space: switch placement (tab → role → pane)".into(),
        Field::Integration(k) => {
            if o.cur.integrations.contains(*k) {
                format!("space: keep the {k} integration as it is")
            } else {
                format!("space: install (or update) the {k} integration")
            }
        }
        Field::Theme => "space: next theme".into(),
        Field::Prefix => "↵: type a key like ctrl+b or ctrl+a (empty: candi's default)".into(),
        Field::AutoUpgrade => format!(
            "space: turn session upgrades {}",
            on_off(o.cur.prefs.auto_upgrade_on())
        ),
        Field::AutoRestartStale => format!(
            "space: turn stale-agent restarts {}",
            on_off(o.cur.auto_restart_stale)
        ),
        Field::Notifications => {
            format!("space: turn notifications {}", on_off(o.cur.notifications))
        }
        Field::Machine => "↵: type an SSH target like user@host (empty: none)".into(),
    }
}

/// The intro under the step header: the step's sentences, then the quick
/// path (Checks) or what Apply writes (Summary).
pub fn intro(o: &Onboard) -> Vec<String> {
    let mut v = vec![o.step.about().to_string()];
    match o.step {
        Step::Checks => v.push(
            "New here? Press ↵ on Next through every step, then Apply. The defaults work. (Use defaults skips to the Summary.)"
                .into(),
        ),
        Step::Summary => v.push(match o.changes() {
            Err(_) => "Fix the error below first; Apply writes nothing while it is there.".into(),
            Ok(c) if c.is_empty() => "Nothing to change: Apply closes without writing.".into(),
            Ok(c) => {
                let mut what: Vec<String> = Vec::new();
                if let Some(p) = &c.team {
                    what.push(p.path.display().to_string());
                }
                if let Some((p, _, _)) = &c.candi {
                    what.push(p.display().to_string());
                }
                let runs = c.installs.len() + usize::from(c.machine.is_some());
                if runs > 0 {
                    what.push(format!(
                        "runs {runs} command{}",
                        if runs == 1 { "" } else { "s" }
                    ));
                }
                format!("Apply writes: {}", what.join(", "))
            }
        }),
        _ => {}
    }
    v
}

/// Keep the cursor row visible in `h` rows: the first row to show.
fn offset(cursor: usize, h: usize) -> usize {
    if h == 0 {
        0
    } else {
        cursor.saturating_sub(h - 1)
    }
}

fn row_style(sel: bool) -> Style {
    if sel {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
    }
}

fn checks_lines(o: &Onboard, w: usize) -> Vec<Line<'static>> {
    let r = &o.report;
    let mut out = Vec::new();
    let mut i = 0;
    for t in &r.tools {
        let (mark, color) = match (t.ok, t.need) {
            (true, _) => ("✔", Color::Green),
            (false, Need::Required) => ("✗", Color::Red),
            (false, Need::Recommended) => ("!", Color::Yellow),
        };
        let need = match t.need {
            Need::Required => "required",
            Need::Recommended => "recommended",
        };
        let detail = match &t.problem {
            Some(p) => p.clone(),
            None => t
                .version
                .clone()
                .or_else(|| t.path.as_ref().map(|p| p.display().to_string()))
                .unwrap_or_default(),
        };
        let sel = o.cursor == i;
        let mut spans = vec![
            Span::styled(if sel { "› " } else { "  " }, Style::default().fg(ACCENT)),
            Span::styled(mark, Style::default().fg(color)),
            Span::styled(
                format!(" {:<9}", t.name),
                row_style(sel && o.focus.is_none()),
            ),
            Span::styled(format!("{need:<12}"), dim()),
            Span::raw(crate::style::trunc(&detail, w.saturating_sub(28))),
        ];
        if !t.ok {
            if let Some(h) = t.hint.filter(|_| sel) {
                spans = vec![spans.remove(0), spans.remove(0), spans.remove(0)];
                spans.push(Span::styled(
                    crate::style::trunc(&format!("install: {h}"), w.saturating_sub(14)),
                    Style::default().fg(ACCENT),
                ));
            }
        }
        out.push(Line::from(spans));
        i += 1;
    }
    for h in r.harnesses.iter().filter(|h| h.supported) {
        let sel = o.cursor == i;
        let (mark, color) = if h.installed {
            ("✔", Color::Green)
        } else {
            ("·", Color::DarkGray)
        };
        let candi = match h.candi {
            Candi::Installed => "candi ✔",
            Candi::Outdated => "candi outdated",
            Candi::Missing => "candi missing",
            Candi::Unknown => "",
        };
        let mut spans = vec![
            Span::styled(if sel { "› " } else { "  " }, Style::default().fg(ACCENT)),
            Span::styled(mark, Style::default().fg(color)),
            // One space after a name longer than the column (antigravity).
            Span::styled(
                format!(" {:<8} ", h.kind),
                row_style(sel && o.focus.is_none()),
            ),
        ];
        if h.installed {
            spans.push(Span::styled(
                format!("{:<12}", h.semver.as_deref().unwrap_or("?")),
                dim(),
            ));
            spans.push(Span::styled(
                format!("{candi:<16}"),
                Style::default().fg(match h.candi {
                    Candi::Installed => Color::Green,
                    Candi::Outdated => Color::Yellow,
                    _ => Color::DarkGray,
                }),
            ));
        } else {
            spans.push(Span::styled(format!("{:<12}", "missing"), dim()));
            if let Some(hint) = h.hint {
                let s = if sel {
                    Style::default().fg(ACCENT)
                } else {
                    dim()
                };
                spans.push(Span::styled(
                    crate::style::trunc(hint, w.saturating_sub(26)),
                    s,
                ));
            }
        }
        out.push(Line::from(spans));
        i += 1;
    }
    out.push(Line::raw(""));
    let cfg = &r.global_config;
    out.push(Line::from(vec![
        Span::styled("  team file  ", dim()),
        Span::raw(match (&cfg.path, cfg.present) {
            (Some(p), true) => p.display().to_string(),
            (Some(p), false) => format!("none yet ({})", p.display()),
            (None, _) => "no home directory".into(),
        }),
    ]));
    out.push(Line::from(vec![
        Span::styled("  on PATH    ", dim()),
        Span::raw(match (&r.binary.on_path, r.binary.same) {
            (Some(p), true) => p.display().to_string(),
            (Some(p), false) => format!("{} (another copy)", p.display()),
            (None, _) => "jonggrang is not on PATH".into(),
        }),
    ]));
    out
}

pub(crate) fn field_lines(o: &Onboard, w: usize) -> Vec<Line<'static>> {
    let fields = o.fields();
    if fields.is_empty() {
        let msg = match o.step {
            Step::Integrations => {
                "No installed harness has a candi integration here: nothing to do (n goes on)."
            }
            _ => "Nothing to set here.",
        };
        return vec![Line::styled(format!("  {msg}"), dim())];
    }
    let lw = fields
        .iter()
        .map(|f| f.label().chars().count())
        .max()
        .unwrap_or(8)
        + 2;
    let mut out = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        let sel = o.cursor == i;
        let cur = o.value(f, &o.cur);
        let was = o.value(f, &o.orig);
        let mut spans = vec![
            Span::styled(if sel { "› " } else { "  " }, Style::default().fg(ACCENT)),
            Span::styled(
                format!("{:<lw$}", f.label()),
                row_style(sel && o.focus.is_none()),
            ),
        ];
        match &o.editing {
            Some((ef, text)) if ef == f => {
                spans.push(Span::styled(
                    format!("{text}▏"),
                    Style::default().fg(Color::Black).bg(Color::White),
                ));
            }
            _ => {
                let changed = cur != was;
                let st = if changed {
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    bold()
                };
                spans.push(Span::styled(cur, st));
                if changed {
                    spans.push(Span::styled(format!("   (was {was})"), dim()));
                }
            }
        }
        if let Field::Integration(k) = f {
            let st = match o.candi_state(k) {
                Candi::Installed => ("installed", Color::Green),
                Candi::Outdated => ("outdated", Color::Yellow),
                _ => ("missing", Color::DarkGray),
            };
            spans.push(Span::styled(
                format!("   candi: {}", st.0),
                Style::default().fg(st.1),
            ));
        }
        out.push(Line::from(spans));
    }
    // What the selected row means.
    if let Some(f) = fields.get(o.cursor) {
        out.push(Line::raw(""));
        for l in explain(o, f) {
            out.push(Line::styled(
                format!("  {}", crate::style::trunc(&l, w.saturating_sub(4))),
                dim(),
            ));
        }
    }
    out
}

/// Help text for the selected field.
fn explain(o: &Onboard, f: &Field) -> Vec<String> {
    let kinds = || {
        o.choices("")
            .into_iter()
            .filter(|k| !k.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match f {
        Field::Lead | Field::Worker | Field::Reviewer => vec![
            format!("Harnesses found on this machine: {}.", kinds()),
            "↵: pick one, then a model; Custom… types a SPEC like claude:opus@max.".into(),
        ],
        Field::Workers => vec![
            "Starter workers `up` starts beside the lead.".into(),
            format!(
                "max_agents adjusts automatically to fit the team (at most {} agents).",
                o.agent_limit()
            ),
        ],
        Field::Lane(l) => vec![format!(
            "A reviewer for the {l} lane (all lanes run the reviewer's harness)."
        )],
        Field::Autoscale => vec!["The board adds and stops workers by itself (autoscale.enabled).".into()],
        Field::Placement => vec![
            "tab: a tab per agent · role: a workers and a reviewers tab · pane: one shared tab.".into(),
        ],
        Field::Integration(k) => {
            let at = o
                .report
                .harnesses
                .iter()
                .find(|h| h.kind == *k)
                .and_then(|h| h.candi_path.clone());
            let mut v = vec![format!("Apply runs `jonggrang runtime integration install {k}`.")];
            if let Some(p) = at {
                v.push(format!("writes {}", p.display()));
            }
            v
        }
        Field::Theme => vec!["candi's colours ([theme] name in candi's config.toml).".into()],
        Field::Prefix => vec!["The key before every candi shortcut ([keys] prefix), e.g. ctrl+b, ctrl+a.".into()],
        Field::AutoUpgrade => vec![
            "Opening a session on an older candi server upgrades it in place ([session] auto_upgrade).".into(),
        ],
        Field::AutoRestartStale => vec![
            "After a reinstall the board restarts idle agents on the old binary (auto_restart_stale).".into(),
        ],
        Field::Notifications => vec![
            "A candi toast and an OS notification when a gate fails, a task is rejected, the lead waits or all is done (notify: enabled).".into(),
        ],
        Field::Machine => vec!["An SSH target (user@host) Apply saves with `jonggrang machine add`.".into()],
    }
}

fn summary_lines(o: &Onboard) -> Vec<Line<'static>> {
    o.summary_lines()
        .into_iter()
        .map(|l| {
            let st = if l.starts_with("+++") || l.starts_with("---") {
                bold()
            } else if l.starts_with('+') {
                Style::default().fg(Color::Green)
            } else if l.starts_with('-') {
                Style::default().fg(Color::Red)
            } else if l.starts_with("@@") {
                Style::default().fg(ACCENT)
            } else if l.starts_with("run:") {
                Style::default().fg(Color::Yellow)
            } else if l.starts_with("error:") {
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Line::styled(format!(" {l}"), st)
        })
        .collect()
}

const HELP: &[(&str, &str)] = &[
    ("↑↓ / j k", "move"),
    ("space", "change the selected value (cycle / toggle)"),
    ("↵", "choose from a list (harness rows) or type a value"),
    ("+ / -", "workers count"),
    ("s", "skip the step: keep what is there"),
    ("n / →", "next step"),
    ("b / ←", "previous step"),
    (
        "tab",
        "focus the buttons (‹ Back, Next ›, Use defaults); ↵ or a click presses",
    ),
    ("r", "Checks: check again"),
    ("c", "Checks: copy the selected install command"),
    ("w", "Summary: write every change (the Apply button)"),
    ("q / esc", "quit without writing"),
    ("?", "this list"),
];

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

/// The buttons this step shows.
pub fn nav(o: &Onboard) -> Nav {
    let left = match o.step {
        Step::Checks => (Button::Defaults, nav::DEFAULTS.to_string()),
        Step::Summary => match o.error_step() {
            Some(s) => (Button::Back, format!("‹ Go to {}", s.title())),
            None => (Button::Back, nav::BACK.to_string()),
        },
        _ => (Button::Back, nav::BACK.to_string()),
    };
    Nav {
        left: Some(left),
        next: if o.step == Step::Summary {
            "Apply".into()
        } else {
            nav::NEXT.into()
        },
    }
}

/// The buttons' row in [`areas`].
pub const BUTTONS: usize = 5;

/// Greedy word wrap of `text` into lines of at most `width` characters.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(10);
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let n = line.chars().count();
        if n > 0 && n + 1 + word.chars().count() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// The intro, wrapped to the screen width (one column in from each edge).
fn intro_lines(o: &Onboard, area: Rect) -> Vec<String> {
    let w = area.width.saturating_sub(2) as usize;
    intro(o).iter().flat_map(|l| wrap(l, w)).collect()
}

/// The screen's rows: step bar, step header, intro, body, hint line,
/// buttons, key line. The intro takes the lines it needs (at most 4).
pub fn areas(o: &Onboard, area: Rect) -> [Rect; 7] {
    let n = intro_lines(o, area).len().clamp(1, 4) as u16;
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(n),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area)
}

pub fn draw(f: &mut Frame, o: &Onboard) {
    let area = f.area();
    let [bar, header, about, body, hint_row, buttons, keys] = areas(o, area);
    f.render_widget(Paragraph::new(step_bar(o)), bar);
    f.render_widget(
        Paragraph::new(Line::styled(
            format!(" {}", o.step.header()),
            bold().fg(ACCENT),
        )),
        header,
    );
    let intro: Vec<Line> = intro_lines(o, area)
        .into_iter()
        .map(|l| Line::raw(format!(" {l}")))
        .collect();
    f.render_widget(Paragraph::new(intro), about);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim())
        .title(Span::styled(
            format!(" {} ", o.step.title()),
            bold().fg(ACCENT),
        ))
        .title_bottom(Line::styled(
            format!(" jonggrang onboard · {} ", o.team_path.display()),
            dim(),
        ));
    let inner = block.inner(body);
    f.render_widget(block, body);
    let w = inner.width as usize;
    let h = inner.height as usize;
    let lines = match o.step {
        Step::Checks => checks_lines(o, w),
        Step::Summary => summary_lines(o),
        _ => field_lines(o, w),
    };
    let skip = match o.step {
        // The Summary scrolls: its cursor is the first line shown.
        Step::Summary => o.cursor.min(lines.len().saturating_sub(1)),
        _ => offset(o.cursor, h),
    };
    let shown: Vec<Line> = lines.into_iter().skip(skip).take(h).collect();
    f.render_widget(Paragraph::new(shown), inner);
    if !o.help && !o.confirm_quit {
        f.render_widget(
            Paragraph::new(Line::styled(
                format!(
                    " {}",
                    crate::style::trunc(&hint(o), area.width.saturating_sub(2) as usize)
                ),
                Style::default().fg(Color::Yellow),
            )),
            hint_row,
        );
    }
    nav(o).render(f, buttons, o.focus, ACCENT);
    f.render_widget(Paragraph::new(keys_line(o)), keys);

    if o.picker.is_some() {
        draw_picker(f, o, area);
    }
    if o.help {
        let r = centered(area, 60, HELP.len() as u16 + 4);
        f.render_widget(Clear, r);
        let lines: Vec<Line> = HELP
            .iter()
            .map(|(k, what)| {
                Line::from(vec![
                    Span::styled(format!(" {k:<10}"), Style::default().fg(ACCENT)),
                    Span::raw(*what),
                ])
            })
            .collect();
        f.render_widget(
            Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(" keys · any key closes "),
            ),
            r,
        );
    } else if o.confirm_quit {
        let r = centered(area, 46, 5);
        f.render_widget(Clear, r);
        f.render_widget(
            Paragraph::new(vec![
                Line::raw(" You have changes. Quit without writing?"),
                Line::styled(" y quit · n stay", dim()),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::Yellow)),
            ),
            r,
        );
    }
}

/// The picker popup on a screen of `area`: centred, as wide as its
/// longest entry, one row per entry (as many as fit).
pub fn picker_rect(p: &Picker, area: Rect) -> Rect {
    let w = p
        .items
        .iter()
        .map(|i| {
            let (l, n) = i.label();
            l.chars().count() + n.chars().count() + 1
        })
        .max()
        .unwrap_or(10)
        .max(p.title().chars().count())
        + 6;
    centered(area, w as u16, p.items.len() as u16 + 2)
}

/// The first entry shown in a popup with `h` entry rows.
fn picker_offset(p: &Picker, h: usize) -> usize {
    offset(p.sel, h).min(p.items.len().saturating_sub(h.max(1)))
}

/// Draw the open harness picker over the screen (`o.picker`).
pub fn draw_picker(f: &mut Frame, o: &Onboard, area: Rect) {
    let Some(p) = &o.picker else { return };
    let r = picker_rect(p, area);
    let h = r.height.saturating_sub(2) as usize;
    let skip = picker_offset(p, h);
    let lines: Vec<Line> = p
        .items
        .iter()
        .enumerate()
        .skip(skip)
        .take(h)
        .map(|(i, item)| {
            let (label, note) = item.label();
            let sel = i == p.sel;
            let mark = if p.current == Some(i) { "● " } else { "  " };
            let mut spans = vec![
                Span::styled(if sel { "›" } else { " " }, Style::default().fg(ACCENT)),
                Span::styled(mark, Style::default().fg(ACCENT)),
                Span::styled(label, row_style(sel).add_modifier(Modifier::BOLD)),
            ];
            if !note.is_empty() {
                let st = if note == "(not installed)" {
                    Style::default().fg(Color::Yellow)
                } else {
                    dim()
                };
                spans.push(Span::styled(format!(" {note}"), st));
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(ACCENT))
                .title(Span::styled(p.title(), bold().fg(ACCENT))),
        ),
        r,
    );
}

/// A key while the picker is open: ↑↓ / k j move, ↵ picks, esc (or q)
/// cancels. `false` when no picker is open.
pub fn picker_key(o: &mut Onboard, k: KeyEvent) -> bool {
    if o.picker.is_none() {
        return false;
    }
    match k.code {
        KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => o.pick_move(true),
        KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => o.pick_move(false),
        KeyCode::Enter => o.pick_selected(),
        KeyCode::Esc | KeyCode::Char('q') => o.pick_cancel(),
        _ => {}
    }
    true
}

/// A click while the picker is open: on an entry picks it; outside the
/// popup closes it.
pub fn picker_click(o: &mut Onboard, area: Rect, col: u16, row: u16) {
    let Some(p) = &o.picker else { return };
    let r = picker_rect(p, area);
    let inside = col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height;
    if !inside {
        return o.pick_cancel();
    }
    let h = r.height.saturating_sub(2) as usize;
    if row > r.y && row < r.y + r.height - 1 {
        let i = picker_offset(p, h) + (row - r.y - 1) as usize;
        if i < p.items.len() {
            if let Some(p) = o.picker.as_mut() {
                p.sel = i;
            }
            o.pick(i);
        }
    }
}

/// One key. Returns what the terminal side must do, if anything.
pub fn key(o: &mut Onboard, k: KeyEvent) -> Option<Action> {
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    if o.help {
        o.help = false;
        return None;
    }
    if o.confirm_quit {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('q') => return Some(Action::Quit),
            _ => o.confirm_quit = false,
        }
        return None;
    }
    if picker_key(o, k) {
        return None;
    }
    if let Some((_, text)) = o.editing.as_mut() {
        match k.code {
            KeyCode::Enter => o.commit(),
            KeyCode::Esc => {
                o.editing = None;
                o.flash = None;
            }
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char(c) => text.push(c),
            _ => {}
        }
        return None;
    }
    o.flash = None;
    if k.code == KeyCode::Enter {
        if let Some(b) = o.focus {
            return press(o, b);
        }
    }
    let act = key_rows(o, k);
    o.focus = nav(o).fix(o.focus);
    act
}

/// Press a navigation button: Back, Next, or on the Summary Apply (as w).
pub fn press(o: &mut Onboard, b: Button) -> Option<Action> {
    let act = match b {
        // On a Summary with an error, Back is "Go to <the step to fix>".
        Button::Back => {
            match o.error_step().filter(|_| o.step == Step::Summary) {
                Some(s) => o.go(s),
                None => o.back(),
            }
            None
        }
        Button::Defaults => {
            o.go(Step::Summary);
            None
        }
        Button::Next if o.step == Step::Summary => match o.changes() {
            Ok(_) => Some(Action::Write),
            Err(e) => {
                o.flash = Some(format!("cannot apply: {e:#}"));
                None
            }
        },
        Button::Next => {
            o.next();
            None
        }
    };
    o.focus = nav(o).fix(o.focus);
    act
}

/// A left click at (`col`, `row`) on a screen of `area`: presses the
/// button under it (focusing it), when no overlay or edit is open.
pub fn click(o: &mut Onboard, area: Rect, col: u16, row: u16) -> Option<Action> {
    if o.help || o.confirm_quit || o.editing.is_some() {
        return None;
    }
    if o.picker.is_some() {
        picker_click(o, area, col, row);
        return None;
    }
    let b = nav(o).hit(areas(o, area)[BUTTONS], col, row)?;
    o.flash = None;
    o.focus = Some(b);
    press(o, b)
}

/// A key for the rows (no button focused, or one that is not ↵).
fn key_rows(o: &mut Onboard, k: KeyEvent) -> Option<Action> {
    match k.code {
        KeyCode::Tab => o.focus = nav(o).tab(o.focus, false),
        KeyCode::BackTab => o.focus = nav(o).tab(o.focus, true),
        KeyCode::Char('q') | KeyCode::Esc => {
            if o.has_changes() {
                o.confirm_quit = true;
            } else {
                return Some(Action::Quit);
            }
        }
        KeyCode::Char('?') => o.help = true,
        KeyCode::Up | KeyCode::Char('k') => {
            o.focus = None;
            o.up()
        }
        KeyCode::Down | KeyCode::Char('j') => {
            o.focus = None;
            o.down()
        }
        // Moving by key lands on the rows (↵ edits them, as before);
        // only a pressed button keeps the focus.
        KeyCode::Char('n') | KeyCode::Right => {
            o.focus = None;
            o.next()
        }
        KeyCode::Char('b') | KeyCode::Left => {
            o.focus = None;
            o.back()
        }
        KeyCode::Char('s') => {
            o.focus = None;
            o.skip()
        }
        KeyCode::Char(' ') => o.toggle(),
        KeyCode::Enter => match o.step {
            Step::Checks => o.next(),
            Step::Summary => {}
            _ => o.edit(),
        },
        KeyCode::Char('+') | KeyCode::Char('=') => o.bump(true),
        KeyCode::Char('-') => o.bump(false),
        KeyCode::Char('r') if o.step == Step::Checks => return Some(Action::Recheck),
        KeyCode::Char('c') if o.step == Step::Checks => match o.selected_hint() {
            Some(h) => {
                o.flash = Some(format!("copied: {h}"));
                return Some(Action::Copy(h.to_string()));
            }
            None => o.flash = Some("nothing to install on this row".into()),
        },
        KeyCode::Char('w') if o.step == Step::Summary => match o.changes() {
            Ok(_) => return Some(Action::Write),
            Err(e) => o.flash = Some(format!("cannot write: {e:#}")),
        },
        _ => {}
    }
    None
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

/// Run the wizard on this terminal. `Some(changes)` when the user wrote
/// (`w`), `None` when they quit. Nothing is written here.
pub fn run(mut o: Onboard) -> anyhow::Result<Option<Changes>> {
    let mut term = ratatui::init();
    crate::onboard::mouse(true);
    let res = (|| -> anyhow::Result<Option<Changes>> {
        loop {
            term.draw(|f| draw(f, &o))?;
            let act = match crate::onboard::read_event("jonggrang onboard")? {
                Event::Key(k) if k.kind == KeyEventKind::Press => key(&mut o, k),
                Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                    let s = term.size()?;
                    click(&mut o, Rect::new(0, 0, s.width, s.height), m.column, m.row)
                }
                _ => continue,
            };
            match act {
                Some(Action::Quit) => return Ok(None),
                Some(Action::Write) => return Ok(Some(o.changes()?)),
                Some(Action::Recheck) => {
                    o.report = super::model::system_report();
                    o.cursor = o.cursor.min(o.rows().saturating_sub(1));
                    o.flash = Some("checked again".into());
                }
                Some(Action::Copy(s)) => {
                    let mut out = std::io::stdout();
                    let _ = out.write_all(osc52(&s).as_bytes());
                    let _ = out.flush();
                }
                None => {}
            }
        }
    })();
    crate::onboard::mouse(false);
    ratatui::restore();
    res
}

#[cfg(test)]
mod tests;
