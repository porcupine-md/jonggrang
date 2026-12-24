//! The full-screen `jonggrang onboard` (ratatui, like the board): a step
//! bar, the step's rows with their current values, a key line.
//!
//! [`draw`] is pure over [`Onboard`] and [`key`] maps one key to a state
//! change (and maybe an [`Action`]), so both are tested without a terminal
//! (`TestBackend` snapshots in `src/snapshots/onboard_*.txt`).
use super::checks::{Candi, Need};
use super::model::{Action, Changes, Field, Onboard, Step};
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
    if o.editing.is_some() {
        v.extend(k("↵", "done"));
        v.extend(k("esc", "cancel"));
        return Line::from(v);
    }
    if let Some(b) = o.focus {
        v.extend(k(
            "↵",
            match b {
                Button::Back => "back",
                Button::Next if o.step == Step::Summary => "apply",
                Button::Next => "next",
            },
        ));
        v.extend(k("tab", "move"));
        v.extend(k("q", "quit"));
        return Line::from(v);
    }
    match o.step {
        Step::Checks => {
            v.extend(k("r", "recheck"));
            v.extend(k("c", "copy install"));
        }
        Step::Summary => {
            v.extend(k("w", "apply"));
            v.extend(k("↑↓", "scroll"));
        }
        _ => {
            v.extend(k("space", "change"));
            v.extend(k("↵", "edit"));
            v.extend(k("s", "skip"));
        }
    }
    if o.step != Step::Checks {
        v.extend(k("b", "back"));
    }
    if o.step != Step::Summary {
        v.extend(k("n", "next"));
    }
    v.extend(k("tab", "buttons"));
    v.extend(k("q", "quit"));
    v.extend(k("?", "help"));
    Line::from(v)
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
            Span::styled(format!(" {:<9}", t.name), row_style(sel)),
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
            Span::styled(format!(" {:<9}", h.kind), row_style(sel)),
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
            Span::styled(format!("{:<lw$}", f.label()), row_style(sel)),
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
            format!("space cycles the harnesses found ({}); ↵ types a SPEC:", kinds()),
            "KIND[:MODEL][@EFFORT], e.g. claude:opus@max, pi:openai/gpt-5.5@high.".into(),
        ],
        Field::Workers => vec![
            "Starter workers `up` starts; space, + and - change it, ↵ types it.".into(),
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
            let mut v = vec![format!("space: run `jonggrang runtime integration install {k}`.")];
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
        Field::Machine => vec!["↵ types an SSH target (user@host) to save with `jonggrang machine add`.".into()],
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
    ("↵", "edit it as text (SPEC, number, key, host)"),
    ("+ / -", "workers count"),
    ("s", "skip the step: keep what is there"),
    ("n / →", "next step"),
    ("b / ←", "previous step"),
    ("tab", "focus ‹ Back / Next ›; ↵ or a click presses"),
    ("r", "Checks: check again"),
    ("c", "Checks: copy the selected install command"),
    ("w", "Summary: write every change"),
    ("q / esc", "quit without writing"),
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
    Nav {
        back: o.step != Step::Checks,
        next: if o.step == Step::Summary {
            "Apply".into()
        } else {
            nav::NEXT.into()
        },
    }
}

/// The screen's rows: step bar, about line, body, buttons, key line.
pub fn areas(area: Rect) -> [Rect; 5] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area)
}

pub fn draw(f: &mut Frame, o: &Onboard) {
    let area = f.area();
    let [bar, about, body, buttons, keys] = areas(area);
    f.render_widget(Paragraph::new(step_bar(o)), bar);
    f.render_widget(
        Paragraph::new(Line::styled(format!(" {}", o.step.about()), dim())),
        about,
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim())
        .title(Span::styled(
            format!(" {} · {} ", o.step.index() + 1, o.step.title()),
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
    nav(o).render(f, buttons, o.focus, ACCENT);
    f.render_widget(Paragraph::new(keys_line(o)), keys);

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
        Button::Back => {
            o.back();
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
    let b = nav(o).hit(areas(area)[3], col, row)?;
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
        KeyCode::Char('n') | KeyCode::Right => o.next(),
        KeyCode::Char('b') | KeyCode::Left => o.back(),
        KeyCode::Char('s') => o.skip(),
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
