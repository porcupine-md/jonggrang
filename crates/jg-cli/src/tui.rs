//! `jonggrang board`: the interactive board (ratatui). Runs the same
//! orchestrator rounds as `watch` ([`crate::engine`]) and draws tasks, agents,
//! link messages and events; a detail panel when the pane is wide.
//!
//! Rendering is pure: [`draw`] takes a [`Data`] snapshot and the [`Ui`]
//! state, so it is tested at fixed sizes with ratatui's `TestBackend`.
use crate::board::{self, Snapshot};
use crate::engine::Engine;
use crate::project::Project;
use crate::style::{now, trunc};
use jg_proto::*;

mod peers;
mod theme;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event as TermEvent, KeyCode, KeyEvent,
    KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use std::collections::HashMap;
use std::io::IsTerminal;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

/// Panes at least this wide get the detail panel.
pub const WIDE: u16 = 100;
const FLASH_FOR: Duration = Duration::from_secs(4);

/// Everything one frame shows (read from the ledger after a round).
pub struct Data {
    pub project: String,
    pub root: String,
    pub snap: Snapshot,
    /// candi's status per agent (overrides the ledger's).
    pub live: HashMap<String, String>,
    /// Agents whose harness quit to a shell: their pane only runs a shell
    /// (`exited`; `agent restart` or candi's Restart pane brings them back).
    pub exited: std::collections::HashSet<String>,
    pub messages: Vec<Message>,
    /// Engine actions (time, text), newest last.
    pub log: Vec<(i64, String)>,
    pub candi: bool,
    pub now: i64,
    /// Files the selected task touched.
    pub touched: Vec<String>,
    /// Reviewers' claims on tasks awaiting approval (`review_next`).
    pub claims: Vec<ReviewClaim>,
    /// The PEERS view's data (`p`); `None`: this server has no peer, so
    /// the view and its key are hidden.
    pub peers: Option<std::sync::Arc<peers::PeersData>>,
}

impl Data {
    /// Before the first good ledger read: nothing to show but the header
    /// (which carries the read error).
    fn empty(p: &Project) -> Data {
        Data {
            project: p.name(),
            root: p.root.display().to_string(),
            snap: Snapshot {
                tasks: Vec::new(),
                ready: Default::default(),
                waits_lease: Default::default(),
                agents: Vec::new(),
                leases: Vec::new(),
                events: Vec::new(),
                waits: Vec::new(),
                hidden: Default::default(),
                models: HashMap::new(),
                lanes: HashMap::new(),
                usage: HashMap::new(),
                summary: None,
                stuck: HashMap::new(),
                context_budget: jg_hook::DEFAULT_CONTEXT_BUDGET,
                budgets: HashMap::new(),
            },
            live: HashMap::new(),
            exited: Default::default(),
            messages: Vec::new(),
            log: Vec::new(),
            candi: true,
            now: now(),
            touched: Vec::new(),
            claims: Vec::new(),
            peers: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum View {
    Board,
    Help,
    /// A task's diff in the shared diff viewer (`d`).
    Diff {
        task: String,
        view: Box<DiffView>,
    },
    Links {
        scroll: usize,
    },
    /// Paired servers, proxy tasks and the peer log (`p`), read-only.
    Peers {
        scroll: usize,
    },
    /// Project memory: current nodes, newest first (`m`).
    Memory {
        nodes: Vec<MemNode>,
        sel: usize,
    },
    /// One memory node (⏎ in the memory view).
    MemNode {
        nodes: Vec<MemNode>,
        sel: usize,
        scroll: usize,
    },
}

/// Board form over the AGENTS section. `a` / `x` / `n`.
#[derive(Clone, Debug)]
pub enum Prompt {
    Add {
        role: usize,
        harness: usize,
        name: String,
        tab: usize,
        field: usize,
    },
    Rename {
        who: String,
        buf: String,
    },
    Stop {
        who: String,
    },
    /// `R` on a done task: revert it (`task revert`). `R` again restarts.
    Revert {
        id: String,
        lines: Vec<String>,
    },
    /// Right-click or `o` on the selected agent. `m` and Enter are taken.
    Menu {
        who: String,
        sel: usize,
        hidden: bool,
    },
}

pub struct Ui {
    /// Selected task id (kept across reorders).
    pub sel: Option<String>,
    /// Selected row in the AGENTS section (`[` / `]`).
    pub agent_sel: usize,
    pub prompt: Option<Prompt>,
    pub view: View,
    pub flash: Option<String>,
    flash_at: Option<Instant>,
    /// Body height of the last full-screen view, for paging.
    page: usize,
    /// The board still runs a replaced binary ([`crate::restale::SelfWatch`]).
    /// Header alert (text, urgent): a failing round or read, stalled
    /// rounds, or a board left on a replaced binary.
    pub alert: Option<(String, bool)>,
    /// The last ledger read failed with this.
    read_error: Option<String>,
}

impl Default for Ui {
    fn default() -> Self {
        Ui {
            sel: None,
            agent_sel: 0,
            prompt: None,
            view: View::Board,
            flash: None,
            flash_at: None,
            page: 20,
            alert: None,
            read_error: None,
        }
    }
}

impl Ui {
    fn flash(&mut self, s: impl Into<String>) {
        self.flash = Some(s.into());
        self.flash_at = Some(Instant::now());
    }
}

/// Index of the selected task in board order (first task when none).
pub fn selected(d: &Data, ui: &Ui) -> Option<usize> {
    if d.snap.tasks.is_empty() {
        return None;
    }
    Some(
        ui.sel
            .as_ref()
            .and_then(|id| d.snap.tasks.iter().position(|t| &t.id == id))
            .unwrap_or(0),
    )
}

// ───────────────────────────── styles ─────────────────────────────

fn dim() -> Style {
    Style::new().fg(theme::muted())
}
fn accent() -> Style {
    Style::new().fg(theme::accent())
}

/// Board glyph and color for a task status.
pub fn task_glyph(s: TaskStatus) -> (&'static str, Color) {
    match s {
        TaskStatus::Queued => ("○", theme::status(s)),
        TaskStatus::Running => ("◐", theme::status(s)),
        TaskStatus::Claimed => ("●", theme::status(s)),
        TaskStatus::Waiting => ("◔", theme::status(s)),
        TaskStatus::Approval => ("◇", theme::status(s)),
        TaskStatus::Done => ("✔", theme::status(s)),
        TaskStatus::Cancelled => ("⊘", theme::status(s)),
        TaskStatus::Review | TaskStatus::Blocked => ("✖", theme::status(s)),
    }
}

fn ago(now: i64, at: i64) -> String {
    let d = (now - at).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m", d / 60),
        3600..=86_399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86_400),
    }
}

fn padr(s: &str, w: usize) -> String {
    let s = trunc(s, w);
    let n = s.chars().count();
    format!("{s}{}", " ".repeat(w.saturating_sub(n)))
}

/// `── TITLE ─────── right ─`
fn heading(title: &str, right: &str, w: u16) -> Line<'static> {
    let w = w as usize;
    let left = format!("── {title} ");
    let right = if right.is_empty() {
        String::new()
    } else {
        format!(" {right} ──")
    };
    let fill = w.saturating_sub(left.chars().count() + right.chars().count());
    let rule = Style::new().fg(theme::border());
    Line::from(vec![
        Span::styled("── ", rule),
        Span::styled(title.to_string(), accent().bold()),
        Span::raw(" "),
        Span::styled("─".repeat(fill), rule),
        Span::styled(right, dim()),
    ])
}

/// Accent while work remains, ok once every task is finished.
fn progress(done: usize, total: usize, cells: usize) -> Vec<Span<'static>> {
    let fill = if total > 0 && done >= total {
        theme::ok()
    } else {
        theme::accent()
    };
    let total = total.max(1);
    let full = (done * cells + total / 2) / total;
    vec![
        Span::styled("█".repeat(full.min(cells)), Style::new().fg(fill)),
        Span::styled(
            "░".repeat(cells - full.min(cells)),
            Style::new().fg(theme::border()),
        ),
    ]
}

// ───────────────────────────── hint bar ─────────────────────────────

use jg_view::diffview::DiffView;
use jg_view::hints::{hints, Hint};

const BOARD_HINTS: &[Hint] = &[
    ("j/k", "select", "sel"),
    ("⏎", "jump to worker", "jump"),
    ("d", "diff", "diff"),
    ("f", "files", "files"),
    ("D", "diffs", "diffs"),
    ("r", "retry", "retry"),
    ("b", "block", "block"),
    ("l", "links", "links"),
    ("m", "memory", "mem"),
    ("p", "peers", "peers"),
    ("a", "add agent", "add"),
    ("x", "stop agent", "stop"),
    ("n", "rename", "ren"),
    ("y", "layout", "lay"),
    ("h", "hide pane", "hide"),
    ("o", "agent menu", "menu"),
    ("?", "help", "help"),
    ("q", "quit", "quit"),
];
/// The board's hint bar with the keys `[board.keys]` gives.
fn board_hints() -> Vec<Hint> {
    let m = jg_view::keys::board();
    BOARD_HINTS.iter().map(|h| m.hint("board", *h)).collect()
}
/// [`board_hints`] for this frame: `peers` only when there is a peer.
fn board_hints_for(d: &Data) -> Vec<Hint> {
    let mut h = board_hints();
    if d.peers.is_none() {
        h.retain(|x| x.2 != "peers");
    }
    h
}
const MEMORY_HINTS: &[Hint] = &[
    ("j/k", "select", "sel"),
    ("⏎", "show node", "show"),
    ("m/Esc", "board", "board"),
    ("q", "quit", "quit"),
];
/// The board's own keys in the diff view, after the shared diff keys.
const DIFF_EXTRA_HINTS: &[Hint] = &[("Esc", "back", "back"), ("q", "quit", "quit")];
const PAGER_HINTS: &[Hint] = &[
    ("j/k", "scroll", "scroll"),
    ("space/b", "page", "page"),
    ("g/G", "top/end", "top/end"),
    ("Esc", "back", "back"),
    ("q", "quit", "quit"),
];

// ───────────────────────────── drawing ─────────────────────────────

pub fn draw(f: &mut Frame, d: &Data, ui: &Ui) {
    let area = f.area();
    if !matches!(ui.view, View::Diff { .. }) {
        // The theme's background and text under everything the board draws.
        f.render_widget(Block::new().style(theme::screen()), area);
    }
    match &ui.view {
        View::Diff { task, view } => draw_diff(f, area, d, task, view),
        View::Links { scroll } => draw_links(f, area, d, *scroll),
        View::Peers { scroll } => draw_peers(f, area, d, *scroll),
        View::Memory { nodes, sel } => draw_memory(f, area, d, nodes, *sel),
        View::MemNode { nodes, sel, scroll } => {
            if let Some(n) = nodes.get(*sel) {
                draw_mem_node(f, area, n, *scroll)
            }
        }
        View::Board | View::Help => {
            draw_board(f, area, d, ui);
            if ui.view == View::Help {
                draw_help(f, area);
            }
            if let Some(p) = &ui.prompt {
                draw_prompt(f, area, p);
            }
        }
    }
}

fn draw_board(f: &mut Frame, area: Rect, d: &Data, ui: &Ui) {
    let hint = hints(&board_hints_for(d), area.width);
    let done = board::all_done(&d.snap.tasks);
    let deadlock = d.snap.deadlock(d.now);
    let [head, banner, body, status, foot] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(u16::from(
            done || deadlock.is_some() || d.snap.summary.is_some(),
        )),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(hint.len() as u16),
    ])
    .areas(area);
    draw_header(f, head, d, ui.alert.as_ref());
    if let Some((cycle, woke)) = &deadlock {
        let woke = woke
            .as_ref()
            .map(|t| format!(" · woke {t}"))
            .unwrap_or_default();
        let text = trunc(
            &format!(" ⚠ deadlock {cycle}{woke} "),
            (area.width as usize).saturating_sub(1),
        );
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(text, theme::on(theme::error()).bold()),
            ])),
            banner,
        );
    } else if let Some((path, head)) = &d.snap.summary {
        let text = trunc(
            &format!(" ✔ {head} · {path} · s dismiss "),
            (area.width as usize).saturating_sub(1),
        );
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(text, theme::on(theme::ok()).bold()),
            ])),
            banner,
        );
    } else if done {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    format!(" ✔ all done · {} task(s) ", d.snap.tasks.len()),
                    theme::on(theme::ok()).bold(),
                ),
            ])),
            banner,
        );
    }
    let sel = selected(d, ui);
    if area.width >= WIDE {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)])
                .spacing(1)
                .areas(body);
        draw_columns(f, left, d, sel, ui.agent_sel, false);
        draw_detail(f, right, d, sel);
    } else {
        draw_columns(f, body, d, sel, ui.agent_sel, true);
    }
    draw_status(f, status, d, ui);
    f.render_widget(Paragraph::new(hint), foot);
}

fn draw_header(f: &mut Frame, r: Rect, d: &Data, alert: Option<&(String, bool)>) {
    let w = r.width as usize;
    let c = board::counts(&d.snap.tasks);
    let n = |s: TaskStatus| c.get(&s).copied().unwrap_or(0);
    let mut l1 = vec![
        Span::raw(" "),
        Span::styled(" JONGGRANG ", theme::on(theme::accent()).bold()),
        Span::raw(" "),
        Span::styled(d.project.clone(), Style::new().bold()),
    ];
    let used = 13 + d.project.chars().count();
    let (tail, urgent) = match alert {
        Some((n, u)) => (trunc(n, w.saturating_sub(used + 3)), *u),
        None if d.candi => (String::new(), false),
        None => ("candi offline".to_string(), false),
    };
    let room = w.saturating_sub(used + 2 + tail.chars().count() + 2);
    if room > 8 {
        l1.push(Span::styled(format!("  {}", trunc(&d.root, room)), dim()));
    }
    if !tail.is_empty() {
        let pad = w.saturating_sub(Line::from(l1.clone()).width() + tail.chars().count() + 1);
        l1.push(Span::raw(" ".repeat(pad)));
        let color = if urgent {
            theme::error()
        } else {
            theme::warn()
        };
        l1.push(Span::styled(tail, Style::new().fg(color).bold()));
    }
    let total = d.snap.tasks.len();
    let cells = (w / 5).clamp(8, 24);
    let mut l2 = vec![Span::raw(" ")];
    let (finished, label) = board::progress_text(&d.snap.tasks);
    l2.extend(progress(finished, total, cells));
    l2.push(Span::styled(format!(" {label}"), dim()));
    let groups = [
        (TaskStatus::Done, n(TaskStatus::Done), "done"),
        (TaskStatus::Running, n(TaskStatus::Running), "running"),
        (TaskStatus::Claimed, n(TaskStatus::Claimed), "claimed"),
        (TaskStatus::Waiting, n(TaskStatus::Waiting), "waiting"),
        (TaskStatus::Approval, n(TaskStatus::Approval), "approval"),
        (
            TaskStatus::Review,
            n(TaskStatus::Review) + n(TaskStatus::Blocked),
            "attention",
        ),
        (TaskStatus::Queued, n(TaskStatus::Queued), "queued"),
        (TaskStatus::Cancelled, n(TaskStatus::Cancelled), "cancelled"),
    ];
    // Long labels (`✔ 3 done`) only when they all fit on the line.
    let long: usize = groups
        .iter()
        .filter(|g| g.1 > 0)
        .map(|(_, k, label)| 4 + k.to_string().len() + 1 + label.len())
        .sum();
    let wide = w >= 90 && Line::from(l2.clone()).width() + long < w;
    for (st, k, label) in groups {
        if k == 0 {
            continue;
        }
        let (g, col) = task_glyph(st);
        l2.push(Span::raw("  "));
        let text = if wide {
            format!("{g} {k} {label}")
        } else {
            format!("{g} {k}")
        };
        l2.push(Span::styled(text, Style::new().fg(col)));
    }
    if let Some((b, failed)) = crate::ci::header_badge() {
        l2.push(Span::raw("  "));
        let col = if failed {
            theme::error()
        } else {
            theme::subtext()
        };
        l2.push(Span::styled(b, Style::new().fg(col)));
    }
    f.render_widget(Paragraph::new(vec![Line::from(l1), Line::from(l2)]), r);
}

/// Tasks, agents, link, recent (and on narrow panes a short detail strip).
/// Agent row under a right-click, if the click landed on one.
fn agent_at(area: Rect, d: &Data, sel: Option<usize>, col: u16, row: u16) -> Option<usize> {
    let hint_h = hints(&board_hints_for(d), area.width).len() as u16;
    let banner = u16::from(
        board::all_done(&d.snap.tasks)
            || d.snap.deadlock(d.now).is_some()
            || d.snap.summary.is_some(),
    );
    let body_y = area.y + 2 + banner;
    let body_h = area.height.saturating_sub(2 + banner + 1 + hint_h);
    let body = Rect {
        x: area.x,
        y: body_y,
        width: area.width,
        height: body_h,
    };
    let wide = area.width >= WIDE;
    let column = if wide {
        Layout::horizontal([Constraint::Percentage(58), Constraint::Percentage(42)])
            .spacing(1)
            .split(body)[0]
    } else {
        body
    };
    if col < column.x || col >= column.x + column.width {
        return None;
    }
    let agents = section_rects(column, d, !wide, sel.is_some())[2];
    if row <= agents.y || row >= agents.y + agents.height {
        return None;
    }
    let i = (row - agents.y - 1) as usize;
    (i < d.snap.agents.len()).then_some(i)
}

fn section_rects(r: Rect, d: &Data, narrow: bool, strip: bool) -> [Rect; 5] {
    let h = r.height;
    let agents_h = (d.snap.agents.len().max(1) as u16 + 1).min(9);
    let mut link_h = (d.messages.len().clamp(1, if narrow { 3 } else { 4 }) as u16) + 1;
    let strip_h = if strip { 3 } else { 0 };
    let mut recent_min = 3;
    let tasks_want = d.snap.tasks.len().max(1) as u16 + 1;
    // A short pane (a phone in landscape) gives the task list room first:
    // the link and recent sections shrink to one line each.
    if h.saturating_sub(agents_h + link_h + strip_h + recent_min) < tasks_want {
        link_h = link_h.min(2);
        recent_min = 2;
    }
    let fixed = agents_h + link_h + strip_h + recent_min;
    let tasks_h = tasks_want.min(h.saturating_sub(fixed)).max(3.min(h));
    let [tasks, strip, agents, link, recent] = Layout::vertical([
        Constraint::Length(tasks_h),
        Constraint::Length(strip_h),
        Constraint::Length(agents_h),
        Constraint::Length(link_h),
        Constraint::Fill(1),
    ])
    .areas(r);
    [tasks, strip, agents, link, recent]
}

fn draw_columns(
    f: &mut Frame,
    r: Rect,
    d: &Data,
    sel: Option<usize>,
    agent_sel: usize,
    narrow: bool,
) {
    let strip_on = narrow && sel.is_some();
    let [tasks, strip, agents, link, recent] = section_rects(r, d, narrow, strip_on);
    draw_tasks(f, tasks, d, sel);
    if strip_on {
        draw_strip(f, strip, d, sel);
    }
    draw_agents(f, agents, d, agent_sel);
    draw_link(f, link, d);
    draw_recent(f, recent, d);
}

fn draw_tasks(f: &mut Frame, r: Rect, d: &Data, sel: Option<usize>) {
    let w = r.width as usize;
    let tasks = &d.snap.tasks;
    let mut lines = vec![heading("TASKS", &format!("{}", tasks.len()), r.width)];
    if tasks.is_empty() {
        lines.push(Line::styled(
            "  no tasks yet: jonggrang task import <plan.yaml>",
            dim(),
        ));
        f.render_widget(Paragraph::new(lines), r);
        return;
    }
    let status_of: HashMap<&str, TaskStatus> =
        tasks.iter().map(|t| (t.id.as_str(), t.status)).collect();
    let id_w = tasks
        .iter()
        .map(|t| t.id.chars().count())
        .max()
        .unwrap_or(2)
        // Long ids get room up to ID_MAX, but never more than a quarter of the pane.
        .clamp(2, (w / 4).clamp(8, crate::style::ID_MAX));
    let who_w = if w >= 44 {
        tasks
            .iter()
            .filter_map(|t| t.assignee.as_ref().map(|a| a.chars().count()))
            .max()
            .unwrap_or(1)
            .clamp(1, 10)
    } else {
        0
    };
    let deps_w = if w >= 56 {
        tasks
            .iter()
            .filter(|t| !t.deps.is_empty())
            .map(|t| 2 + t.deps.join(",").chars().count())
            .max()
            .unwrap_or(0)
            .min(14)
    } else {
        0
    };
    // marker(1) glyph(2) id title who deps
    let fixed = 1 + 2 + id_w + 2 + who_w + usize::from(who_w > 0) * 2 + deps_w + 1;
    let title_w = w.saturating_sub(fixed).max(6);
    let rows = (r.height as usize).saturating_sub(1);
    let sel_i = sel.unwrap_or(0);
    let off = (sel_i + 1).saturating_sub(rows);
    for (i, t) in tasks.iter().enumerate().skip(off).take(rows) {
        let is_sel = Some(i) == sel;
        let (g, col) = task_glyph(t.status);
        let ready = t.status == TaskStatus::Queued && d.snap.ready.contains(&t.id);
        let gcol = if ready { theme::accent() } else { col };
        let mut spans = vec![
            Span::styled(if is_sel { "▍" } else { " " }, accent()),
            Span::styled(format!("{g} "), Style::new().fg(gcol)),
            Span::styled(padr(&t.id, id_w), Style::new().bold()),
            Span::raw("  "),
        ];
        let title_style = if t.status.is_finished() {
            dim()
        } else {
            Style::new()
        };
        // A waiting task shows what it waits on before its title: ⏳t2.
        // A dep-ready task another task's lease blocks shows that task:
        // lease:t2.
        let mut tw = title_w;
        if let Some(h) = d
            .snap
            .waits_lease
            .get(&t.id)
            .filter(|_| t.status == TaskStatus::Queued)
        {
            let mark = format!("lease:{h} ");
            let mw = Line::raw(mark.as_str()).width();
            if mw + 4 <= tw {
                spans.push(Span::styled(mark, Style::new().fg(theme::warn())));
                tw -= mw;
            }
        }
        if let Some(w) = d
            .snap
            .wait_of(&t.id)
            .filter(|_| t.status == TaskStatus::Waiting)
        {
            let on = w
                .on_task
                .clone()
                .or_else(|| w.on_path.as_ref().map(|p| trunc(p, 12)))
                .unwrap_or_default();
            let mark = format!("⏳{on} ");
            let mw = Line::raw(mark.as_str()).width();
            if mw + 4 <= tw {
                spans.push(Span::styled(mark, Style::new().fg(theme::warn())));
                tw -= mw;
            }
        }
        spans.push(Span::styled(padr(&t.title, tw), title_style));
        if who_w > 0 {
            spans.push(Span::raw("  "));
            spans.push(match &t.assignee {
                Some(a) => Span::styled(padr(a, who_w), Style::new().fg(theme::accent2())),
                None => Span::styled(padr("—", who_w), dim()),
            });
        }
        if deps_w > 0 && !t.deps.is_empty() {
            spans.push(Span::styled(" ⤷", dim()));
            let mut left = deps_w.saturating_sub(2);
            for (k, dep) in t.deps.iter().enumerate() {
                let piece = if k == 0 {
                    dep.clone()
                } else {
                    format!(",{dep}")
                };
                if piece.chars().count() > left {
                    spans.push(Span::styled("…", dim()));
                    break;
                }
                left -= piece.chars().count();
                let c = match status_of.get(dep.as_str()) {
                    Some(TaskStatus::Done) => theme::ok(),
                    Some(s) if s.is_active() => theme::info(),
                    _ => theme::muted(),
                };
                spans.push(Span::styled(piece, Style::new().fg(c)));
            }
        }
        let mut line = Line::from(spans);
        if is_sel {
            line = line.style(
                Style::new()
                    .bg(theme::selection())
                    .add_modifier(Modifier::BOLD),
            );
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(lines), r);
}

/// Narrow panes: two lines about the selected task under the list.
fn draw_strip(f: &mut Frame, r: Rect, d: &Data, sel: Option<usize>) {
    let Some(t) = sel.and_then(|i| d.snap.tasks.get(i)) else {
        return;
    };
    let w = r.width as usize;
    let goal = if t.goal.trim().is_empty() {
        t.title.clone()
    } else {
        t.goal.trim().replace('\n', " ")
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(" › ", accent()),
        Span::styled(t.id.clone(), Style::new().bold()),
        Span::raw(" "),
        Span::raw(trunc(&goal, w.saturating_sub(5 + t.id.chars().count()))),
    ])];
    let second = match t.status {
        TaskStatus::Review | TaskStatus::Blocked => last_line(t.note.as_deref()).map(|n| {
            Span::styled(
                trunc(&format!("   ↳ {n}"), w),
                Style::new().fg(theme::error()),
            )
        }),
        TaskStatus::Approval => Some(Span::styled(
            trunc(&format!("   ◇ awaiting review{}", review_by(d, t)), w),
            Style::new().fg(theme::review()),
        )),
        TaskStatus::Done => t
            .note
            .as_deref()
            .map(|c| Span::styled(trunc(&format!("   commit {c}"), w), dim())),
        TaskStatus::Cancelled => last_line(t.note.as_deref())
            .map(|n| Span::styled(trunc(&format!("   ⊘ cancelled: {n}"), w), dim())),
        TaskStatus::Waiting => d.snap.wait_of(&t.id).map(|wt| {
            Span::styled(
                trunc(
                    &format!("   ⏳ {}", wait_text(wt, d.now)),
                    w.saturating_sub(1),
                ),
                Style::new().fg(theme::warn()),
            )
        }),
        _ => {
            let globs = t.paths.join(" ");
            let gate = t.accept.as_deref().unwrap_or("no gate");
            Some(Span::styled(
                trunc(&format!("   {globs}  ⚑ {gate}"), w),
                dim(),
            ))
        }
    };
    if let Some(s) = second {
        lines.push(Line::from(s));
    }
    f.render_widget(Paragraph::new(lines), r);
}

/// `waiting on t2 (needs the API) since 3m`
fn wait_text(w: &Wait, now: i64) -> String {
    let reason = if w.reason.trim().is_empty() {
        String::new()
    } else {
        format!(" ({})", w.reason.trim())
    };
    format!(
        "waiting on {}{reason} since {}",
        Snapshot::wait_target(w),
        ago(now, w.since)
    )
}

fn last_line(s: Option<&str>) -> Option<String> {
    s?.trim()
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim().to_string())
}

/// The agent `id`'s current name, else the id itself (claims store ids).
fn shown(d: &Data, id: &str) -> String {
    d.snap
        .agents
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.name.clone())
        .unwrap_or_else(|| id.to_string())
}

/// Who reviews task `t`: ` (checker, 2m)`, or ` (unclaimed)`; with lanes
/// other than `code`, each lane: `: code ✔ · security …`.
fn review_by(d: &Data, t: &Task) -> String {
    let lanes = d.snap.lanes_text(&t.id, |at| ago(d.now, at));
    if !lanes.is_empty() {
        return format!(": {lanes}");
    }
    match d.claims.iter().find(|c| c.task_id == t.id) {
        Some(c) => format!(" ({}, {})", shown(d, &c.reviewer), ago(d.now, c.since)),
        None => " (unclaimed)".to_string(),
    }
}

fn current_tasks(d: &Data) -> HashMap<&str, &str> {
    d.snap
        .tasks
        .iter()
        .filter(|t| t.status.is_active())
        .filter_map(|t| t.assignee.as_deref().map(|a| (a, t.id.as_str())))
        .collect()
}

/// A harness's colour, from the theme: each harness keeps its own hue
/// (blue, mauve, mint, green, amber), in the theme's shade.
fn kind_color(kind: &str) -> Color {
    let p = theme::pal();
    theme::col(match jg_hook::harness::get(kind).map(|s| s.color) {
        Some(jg_hook::harness::Color::Blue) => p.info,
        Some(jg_hook::harness::Color::Magenta) => p.review,
        Some(jg_hook::harness::Color::Cyan) => p.accent2,
        Some(jg_hook::harness::Color::Green) => p.ok,
        Some(jg_hook::harness::Color::Yellow) => p.warn,
        // Non-claude used to render magenta.
        None => p.review,
    })
}

fn draw_agents(f: &mut Frame, r: Rect, d: &Data, sel: usize) {
    let w = r.width as usize;
    let mut lines = vec![heading(
        "AGENTS",
        &format!("{}", d.snap.agents.len()),
        r.width,
    )];
    if d.snap.agents.is_empty() {
        lines.push(Line::styled("  no agents: jonggrang up", dim()));
    }
    let current = current_tasks(d);
    // Names with a reviewer focus (`checker [security]`) may run wider.
    let focused = d.snap.agents.iter().any(|a| d.snap.shown_name(a) != a.name);
    let name_w = d
        .snap
        .agents
        .iter()
        .map(|a| d.snap.shown_name(a).chars().count())
        .max()
        .unwrap_or(4)
        .clamp(4, if focused { 24 } else { 12 });
    let show_kind = w >= 48;
    let show_seen = w >= 62;
    let show_usage = w >= 76;
    // `42k/200k` after the context bar: room for it on a wide pane only.
    let show_tokens = w >= 96;
    let cells = if w >= 80 { 10 } else { 6 };
    // The current task id: 5 columns, more on a narrow pane that drops the
    // kind column (a phone), always followed by a gap.
    let longest = current
        .values()
        .map(|t| t.chars().count())
        .max()
        .unwrap_or(1);
    let task_w = if !show_kind {
        let room = w.saturating_sub(3 + name_w + 1 + 8 + 1 + cells + 5);
        longest.clamp(5, room.max(5))
    } else if w >= 90 {
        longest.clamp(5, 14)
    } else {
        5
    };
    for (i, a) in d.snap.agents.iter().enumerate() {
        let hidden = d.snap.hidden.contains(&a.id);
        let exited = d.exited.contains(&a.id);
        let st = if exited {
            "exited".into()
        } else if hidden {
            "hidden".into()
        } else {
            d.live
                .get(&a.id)
                .cloned()
                .unwrap_or_else(|| a.status.clone())
        };
        let col = if exited {
            theme::error()
        } else if hidden {
            theme::muted()
        } else {
            theme::agent(&st)
        };
        let mark = if i == sel {
            " \u{25b8} "
        } else if hidden {
            " \u{25cc} "
        } else {
            " \u{25cf} "
        };
        let name_style = if hidden {
            Style::new().fg(theme::muted()).add_modifier(Modifier::DIM)
        } else {
            Style::new().bold()
        };
        let mut spans = vec![
            Span::styled(mark, Style::new().fg(col)),
            Span::styled(padr(&d.snap.shown_name(a), name_w), name_style),
            Span::raw(" "),
        ];
        if show_kind {
            let kc = kind_color(&a.kind);
            spans.push(Span::styled(padr(&a.kind, 7), Style::new().fg(kc)));
            let label = d.snap.kind_label(a);
            if let Some(m) = label.strip_prefix(a.kind.as_str()).map(str::trim) {
                if !m.is_empty() {
                    spans.push(Span::styled(format!("{m} "), dim()));
                }
            }
        }
        spans.push(Span::styled(padr(&st, 8), Style::new().fg(col)));
        match current.get(a.name.as_str()) {
            Some(t) => spans.push(Span::styled(padr(t, task_w), Style::new().bold())),
            None => spans.push(Span::styled(padr("—", task_w), dim())),
        }
        spans.push(Span::raw(" "));
        match a.context_used {
            Some(c) => {
                let c = c.clamp(0.0, 1.0);
                let full = ((c * cells as f32).round() as usize).min(cells);
                let cc = theme::context(c);
                spans.push(Span::styled("▰".repeat(full), Style::new().fg(cc)));
                spans.push(Span::styled(
                    "▱".repeat(cells - full),
                    Style::new().fg(theme::border()),
                ));
                spans.push(Span::styled(
                    format!(" {:>3.0}%", c * 100.0),
                    Style::new().fg(cc),
                ));
            }
            None => spans.push(Span::styled(padr("—", cells + 5), dim())),
        }
        if !exited && show_tokens {
            let l = board::context_label(a, d.snap.budget_of(a)).unwrap_or_default();
            spans.push(Span::styled(format!(" {l:<9}"), dim()));
        }
        if !exited && show_usage {
            spans.push(Span::styled(
                format!(
                    "  {}",
                    padr(&board::usage_cell(d.snap.usage.get(&a.id)), 12)
                ),
                dim(),
            ));
        }
        if !exited && show_seen {
            spans.push(Span::styled(
                format!("  {:>3}", ago(d.now, a.last_seen)),
                dim(),
            ));
        }
        if exited {
            spans.push(Span::styled(
                exited_hint(&a.name),
                Style::new().fg(theme::error()),
            ));
        }
        if let Some(r) = d.snap.stuck.get(&a.id) {
            spans.push(Span::styled(
                format!("  stuck: {r}"),
                Style::new().fg(theme::error()),
            ));
        }
        if let Some(m) = local_mcp_recent(d, &a.id) {
            spans.push(Span::styled(
                format!("  {m}"),
                Style::new().fg(theme::info()),
            ));
        }
        lines.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(lines), r);
}

fn draw_link(f: &mut Frame, r: Rect, d: &Data) {
    let w = r.width as usize;
    let unread = d.messages.iter().filter(|m| !m.read).count();
    let right = if unread > 0 {
        format!("{unread} unread")
    } else {
        String::new()
    };
    let mut lines = vec![heading("LINK", &right, r.width)];
    let rows = (r.height as usize).saturating_sub(1);
    if d.messages.is_empty() {
        lines.push(Line::styled("  no messages", dim()));
    }
    let start = d.messages.len().saturating_sub(rows);
    for m in &d.messages[start..] {
        lines.push(message_line(m, d.now, w));
    }
    f.render_widget(Paragraph::new(lines), r);
}

fn message_line(m: &Message, now: i64, w: usize) -> Line<'static> {
    let head = format!(" {:>3} ", ago(now, m.at));
    let who = format!("{} → {}", m.from, m.to);
    let body = m.body.lines().next().unwrap_or("").to_string();
    let room = w.saturating_sub(head.chars().count() + who.chars().count() + 2);
    Line::from(vec![
        Span::styled(head, dim()),
        Span::styled(who, Style::new().fg(theme::accent2())),
        Span::raw("  "),
        Span::styled(
            trunc(&body, room),
            if m.read {
                Style::new()
            } else {
                Style::new().bold()
            },
        ),
    ])
}

/// A local MCP call (`localmcp.call`, recorded by the hook) as
/// `worker-1 → local-chrome.navigate  {args}`.
fn local_mcp_detail(d: &Data, e: &Event) -> Option<String> {
    if e.kind != jg_hook::localmcp::CALL_EVENT {
        return None;
    }
    let who = e
        .agent
        .as_deref()
        .map(|id| {
            d.snap
                .agents
                .iter()
                .find(|a| a.id == id)
                .map_or_else(|| id.to_string(), |a| d.snap.shown_name(a))
        })
        .unwrap_or_default();
    let server = e.data["server"].as_str().unwrap_or("local-?");
    let tool = e.data["tool"].as_str().unwrap_or("?");
    let mut s = format!("{who} \u{2192} {server}.{tool}");
    if let Some(a) = e.data["args"].as_str().filter(|a| !a.is_empty()) {
        s.push_str("  ");
        s.push_str(a);
    }
    Some(s)
}

/// How long the agents view shows an agent's last local MCP call.
const LOCAL_MCP_RECENT_SECS: i64 = 120;

/// `→ local-chrome.navigate` when agent `id` called a local MCP tool
/// within [`LOCAL_MCP_RECENT_SECS`].
fn local_mcp_recent(d: &Data, id: &str) -> Option<String> {
    let e = d
        .snap
        .events
        .iter()
        .rev()
        .find(|e| e.kind == jg_hook::localmcp::CALL_EVENT && e.agent.as_deref() == Some(id))?;
    (d.now - e.at <= LOCAL_MCP_RECENT_SECS).then(|| {
        format!(
            "\u{2192} {}.{}",
            e.data["server"].as_str().unwrap_or("local-?"),
            e.data["tool"].as_str().unwrap_or("?")
        )
    })
}

fn event_color(kind: &str) -> Color {
    if kind.ends_with(".done") || kind.ends_with(".delivered") {
        theme::ok()
    } else if kind.contains("waiting") || kind.contains("resumed") || kind.contains("woken") {
        theme::warn()
    } else if kind.contains("deadlock")
        || kind.contains("blocked")
        || kind.contains("review")
        || kind.contains("fail")
        || kind.contains("reclaimed")
        || kind.contains("violation")
    {
        theme::error()
    } else if kind.starts_with("link.") || kind.starts_with("localmcp.") {
        theme::accent()
    } else if kind.contains("claimed") || kind.contains("running") {
        theme::info()
    } else {
        theme::subtext()
    }
}

fn draw_recent(f: &mut Frame, r: Rect, d: &Data) {
    if r.height == 0 {
        return;
    }
    let w = r.width as usize;
    let mut lines = vec![heading("RECENT", "", r.width)];
    let rows = (r.height as usize).saturating_sub(1);
    let ev = &d.snap.events;
    let kind_w = if w >= 70 { 16 } else { 14 };
    for e in &ev[ev.len().saturating_sub(rows)..] {
        let who = [e.task_id.as_deref(), e.agent.as_deref()]
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let head = format!(" {:>3} ", ago(d.now, e.at));
        let detail = local_mcp_detail(d, e).unwrap_or_else(|| board::event_detail(&e.data));
        let used = head.len() + kind_w + 1 + who.chars().count() + 2;
        lines.push(Line::from(vec![
            Span::styled(head, dim()),
            Span::styled(padr(&e.kind, kind_w), Style::new().fg(event_color(&e.kind))),
            Span::raw(" "),
            Span::styled(who, Style::new().fg(theme::accent2())),
            Span::raw("  "),
            Span::styled(trunc(&detail, w.saturating_sub(used)), dim()),
        ]));
    }
    f.render_widget(Paragraph::new(lines), r);
}

/// The wide-pane detail panel for the selected task.
fn draw_detail(f: &mut Frame, r: Rect, d: &Data, sel: Option<usize>) {
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::border()));
    let Some(t) = sel.and_then(|i| d.snap.tasks.get(i)) else {
        f.render_widget(
            Paragraph::new(Line::styled(" nothing selected", dim())).block(block.title(" DETAIL ")),
            r,
        );
        return;
    };
    let title = Line::from(vec![
        Span::raw(" "),
        Span::styled(t.id.clone(), accent().bold()),
        Span::styled(" · ", dim()),
        Span::styled(
            trunc(&t.title, (r.width as usize).saturating_sub(t.id.len() + 8)),
            Style::new().bold(),
        ),
        Span::raw(" "),
    ]);
    let (g, col) = task_glyph(t.status);
    let label = |s: &str| Span::styled(format!("{s:<8}"), dim());
    let mut lines: Vec<Line> = Vec::new();
    let mut head = vec![Span::styled(
        format!("{g} {}", t.status.as_str()),
        Style::new().fg(col).bold(),
    )];
    if t.status == TaskStatus::Queued && d.snap.ready.contains(&t.id) {
        head.push(Span::styled(" (ready)", accent()));
    } else if let Some(h) = d
        .snap
        .waits_lease
        .get(&t.id)
        .filter(|_| t.status == TaskStatus::Queued)
    {
        head.push(Span::styled(
            format!(" (waits lease: {h})"),
            Style::new().fg(theme::warn()),
        ));
    }
    if let Some(a) = &t.assignee {
        head.push(Span::styled("  ", dim()));
        head.push(Span::styled(a.clone(), Style::new().fg(theme::accent2())));
    }
    head.push(Span::styled(
        format!("  · {} ago", ago(d.now, t.updated_at)),
        dim(),
    ));
    lines.push(Line::from(head));
    if let Some(wt) = d
        .snap
        .wait_of(&t.id)
        .filter(|_| t.status == TaskStatus::Waiting)
    {
        lines.push(Line::styled(
            format!("⏳ {}", wait_text(wt, d.now)),
            Style::new().fg(theme::warn()),
        ));
    }
    let mut route = t.role.as_str().to_string();
    if let Some(k) = &t.agent {
        route.push_str(&format!(" · {k} only"));
    }
    lines.push(Line::from(vec![label("role"), Span::raw(route)]));
    if !t.deps.is_empty() {
        let status_of: HashMap<&str, TaskStatus> = d
            .snap
            .tasks
            .iter()
            .map(|t| (t.id.as_str(), t.status))
            .collect();
        let mut spans = vec![label("deps")];
        for dep in &t.deps {
            let (g, c) = status_of
                .get(dep.as_str())
                .map(|s| task_glyph(*s))
                .unwrap_or(("?", theme::muted()));
            spans.push(Span::styled(format!("{g} {dep}  "), Style::new().fg(c)));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::raw(""));
    if !t.goal.trim().is_empty() {
        lines.push(Line::from(label("goal")));
        for l in t.goal.trim().lines() {
            lines.push(Line::raw(format!("  {l}")));
        }
        lines.push(Line::raw(""));
    }
    let held: Vec<&str> = d
        .snap
        .leases
        .iter()
        .filter(|l| l.task_id == t.id)
        .map(|l| l.glob.as_str())
        .collect();
    let mut paths = vec![label("paths")];
    if t.paths.is_empty() {
        paths.push(Span::styled("none (auto-extends)", dim()));
    }
    for p in &t.paths {
        let c = if held.contains(&p.as_str()) {
            theme::ok()
        } else {
            theme::subtext()
        };
        paths.push(Span::styled(format!("{p}  "), Style::new().fg(c)));
    }
    lines.push(Line::from(paths));
    let extra: Vec<&str> = held
        .iter()
        .copied()
        .filter(|g| !t.paths.iter().any(|p| p == g))
        .collect();
    let mut lease = vec![label("leases")];
    if held.is_empty() {
        lease.push(Span::styled("none held", dim()));
    } else {
        lease.push(Span::styled(
            format!("{} held", held.len()),
            Style::new().fg(theme::ok()),
        ));
        if !extra.is_empty() {
            lease.push(Span::styled(format!("  +{}", extra.join("  ")), dim()));
        }
    }
    lines.push(Line::from(lease));
    if !d.touched.is_empty() {
        lines.push(Line::from(vec![
            label("touched"),
            Span::raw(d.touched.join("  ")),
        ]));
    }
    lines.push(Line::from(vec![
        label("gate"),
        match &t.accept {
            Some(c) => Span::styled(c.clone(), accent()),
            None => Span::styled("none", dim()),
        },
    ]));
    match t.status {
        TaskStatus::Done => {
            if let Some(c) = &t.note {
                lines.push(Line::from(vec![
                    label("commit"),
                    Span::styled(c.clone(), Style::new().fg(theme::ok())),
                ]));
            }
        }
        TaskStatus::Approval => {
            // Committed, not final: who reviews it.
            if let Some(c) = &t.note {
                lines.push(Line::from(vec![
                    label("commit"),
                    Span::styled(c.clone(), Style::new().fg(theme::review())),
                ]));
            }
            lines.push(Line::from(vec![
                label("review"),
                Span::styled(
                    match d.claims.iter().find(|c| c.task_id == t.id) {
                        _ if !d.snap.lanes_text(&t.id, |_| String::new()).is_empty() => {
                            d.snap.lanes_text(&t.id, |at| ago(d.now, at))
                        }
                        Some(c) => format!(
                            "{}, reviewing since {}",
                            shown(d, &c.reviewer),
                            ago(d.now, c.since)
                        ),
                        None => "unclaimed: idle reviewers are prompted".to_string(),
                    },
                    Style::new().fg(theme::review()),
                ),
            ]));
        }
        _ => {
            if let Some(note) = t.note.as_deref().filter(|n| !n.trim().is_empty()) {
                let red = matches!(t.status, TaskStatus::Review | TaskStatus::Blocked);
                lines.push(Line::raw(""));
                lines.push(Line::from(label(if red { "output" } else { "note" })));
                let all: Vec<&str> = note.trim_end().lines().collect();
                let inner = (r.height as usize).saturating_sub(lines.len() + 2).max(2);
                for l in &all[all.len().saturating_sub(inner.min(10))..] {
                    lines.push(Line::styled(
                        format!("  {l}"),
                        if red {
                            Style::new().fg(theme::error())
                        } else {
                            dim()
                        },
                    ));
                }
            }
        }
    }
    // This task's history, newest last, in whatever room is left.
    let hist: Vec<&Event> = d
        .snap
        .events
        .iter()
        .filter(|e| e.task_id.as_deref() == Some(t.id.as_str()))
        .collect();
    let room = (r.height as usize).saturating_sub(lines.len() + 4);
    if !hist.is_empty() && room >= 2 {
        lines.push(Line::raw(""));
        lines.push(Line::from(label("history")));
        for e in &hist[hist.len().saturating_sub(room - 1)..] {
            lines.push(Line::from(vec![
                Span::styled(format!("  {:>3} ", ago(d.now, e.at)), dim()),
                Span::styled(e.kind.clone(), Style::new().fg(event_color(&e.kind))),
                Span::raw(" "),
                Span::styled(
                    e.agent.clone().unwrap_or_default(),
                    Style::new().fg(theme::accent2()),
                ),
            ]));
        }
    }
    f.render_widget(
        Paragraph::new(lines)
            .block(block.title(title))
            .wrap(Wrap { trim: false }),
        r,
    );
}

fn draw_status(f: &mut Frame, r: Rect, d: &Data, ui: &Ui) {
    let line = if let Some(m) = &ui.flash {
        Line::from(vec![
            Span::styled(" ▸ ", Style::new().fg(theme::warn())),
            Span::raw(m.clone()),
        ])
    } else if let Some((at, s)) = d.log.last() {
        Line::from(vec![
            Span::styled(format!(" {} ", crate::orchestrate::clock(*at)), dim()),
            Span::raw(s.clone()),
        ])
    } else if !d.candi {
        Line::styled(
            " candi not reachable: board only (no nudges, no delivery)",
            dim(),
        )
    } else {
        Line::styled(" watching", dim())
    };
    f.render_widget(Paragraph::new(line), r);
}

fn draw_help(f: &mut Frame, area: Rect) {
    let keys: &[(&str, &str)] = &[
        ("j / k  ↓ / ↑", "select task"),
        ("g / G", "first / last task"),
        ("⏎", "jump to the worker's pane"),
        ("d", "diff of the task"),
        ("f", "the task's file in the viewer"),
        ("D", "uncommitted changes (diffs)"),
        ("r", "retry a review/blocked task"),
        ("R", "revert a done task / restart"),
        ("I", "import GitHub issues"),
        ("b", "block task (tells its worker)"),
        ("l", "link messages"),
        ("m", "project memory"),
        ("p", "peers (when this server has one)"),
        ("[ / ]", "select agent"),
        ("a", "add an agent (a form)"),
        ("x", "stop the selected agent"),
        ("n", "rename the selected agent"),
        ("y", "cycle that tab's layout"),
        ("h", "hide or show the selected pane"),
        ("o", "agent menu (right-click a row)"),
        ("s", "dismiss the summary banner"),
        ("?", "this help"),
        ("q  Ctrl-C", "quit"),
    ];
    // Narrow panes (a phone) get the whole pane; descriptions wrap under
    // themselves, never under the key column.
    let w = if area.width < 64 {
        area.width
    } else {
        62.min(area.width.saturating_sub(2))
    };
    let desc_w = (w as usize).saturating_sub(2 + 14).max(8);
    let mut lines: Vec<Line> = Vec::new();
    for (k, v) in keys {
        for (i, part) in wrap_words(v, desc_w).into_iter().enumerate() {
            let key = if i == 0 {
                jg_view::keys::board().relabel("board", k, None)
            } else {
                ""
            };
            lines.push(Line::from(vec![
                Span::styled(format!(" {key:<13}"), accent().bold()),
                Span::raw(part),
            ]));
        }
    }
    lines.push(Line::raw(""));
    let legend: Vec<Span> = [
        TaskStatus::Queued,
        TaskStatus::Running,
        TaskStatus::Claimed,
        TaskStatus::Waiting,
        TaskStatus::Approval,
        TaskStatus::Done,
        TaskStatus::Review,
        TaskStatus::Cancelled,
    ]
    .iter()
    .map(|s| {
        let (g, c) = task_glyph(*s);
        let name = match s {
            TaskStatus::Review => "review/blocked",
            TaskStatus::Approval => "awaiting review",
            _ => s.as_str(),
        };
        Span::styled(format!(" {g} {name}"), Style::new().fg(c))
    })
    .collect();
    // The legend, packed into as many lines as the box needs.
    let inner = (w as usize).saturating_sub(2);
    let mut row: Vec<Span> = Vec::new();
    for sp in legend {
        if !row.is_empty() && Line::from(row.clone()).width() + sp.width() > inner {
            lines.push(Line::from(std::mem::take(&mut row)));
        }
        row.push(sp);
    }
    lines.push(Line::from(row));
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + (area.width.saturating_sub(w)) / 2,
        area.y + (area.height.saturating_sub(h)) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .style(theme::panel())
            .block(popup_block(" help ").title_bottom(Line::styled(" any key closes ", dim()))),
        r,
    );
}

fn draw_prompt(f: &mut Frame, area: Rect, prompt: &Prompt) {
    let w = 52.min(area.width.saturating_sub(2));
    let tabs_note = "tab: left/right · field: tab · enter adds · esc cancels";
    let mut lines: Vec<Line> = match prompt {
        Prompt::Add {
            role,
            harness,
            name,
            tab,
            field,
        } => {
            let roles = ["worker", "reviewer"];
            let kinds = jg_hook::harness::KINDS;
            let mark = |i: usize| if *field == i { ">" } else { " " };
            vec![
                Line::raw(format!(
                    " {} role     {}",
                    mark(0),
                    roles.get(*role).unwrap_or(&"worker")
                )),
                Line::raw(format!(
                    " {} harness  {}",
                    mark(1),
                    kinds.get(*harness).copied().unwrap_or("claude")
                )),
                Line::raw(format!(
                    " {} name     {}",
                    mark(2),
                    if name.is_empty() {
                        "(next worker-N)"
                    } else {
                        name
                    }
                )),
                Line::raw(format!(" {} tab      #{tab} (left/right)", mark(3))),
                Line::styled(tabs_note, dim()),
            ]
        }
        Prompt::Rename { who, buf } => vec![
            Line::raw(format!(" rename {who}")),
            Line::raw(format!(" {buf}_")),
            Line::styled("enter saves · esc cancels", dim()),
        ],
        Prompt::Stop { who } => vec![
            Line::raw(format!(" stop {who}?")),
            Line::styled("y stops · n/esc cancels", dim()),
        ],
        Prompt::Revert { id, lines } => {
            let mut v = vec![Line::raw(format!(" revert {id}?"))];
            v.extend(lines.iter().map(|l| Line::raw(format!(" {l}"))));
            v.push(Line::styled(
                "y reverts · R restarts the board · n/esc cancels",
                dim(),
            ));
            v
        }
        Prompt::Menu { who, sel, hidden } => {
            let items = menu_items(*hidden);
            let mut lines = vec![Line::raw(format!(" {who}"))];
            for (i, item) in items.iter().enumerate() {
                let mark = if i == *sel { ">" } else { " " };
                lines.push(Line::raw(format!(" {mark} {item}")));
            }
            lines.push(Line::styled("j/k · enter · esc", dim()));
            lines
        }
    };
    // The last line is the key note: word-wrapped to the box, so a narrow
    // pane (a phone) still shows all of it.
    if let Some(note) = lines.pop() {
        let text: String = note.spans.iter().map(|s| s.content.as_ref()).collect();
        let inner = (w as usize).saturating_sub(3).max(8);
        for l in wrap_words(&text, inner) {
            lines.push(Line::styled(format!(" {l}"), dim()));
        }
    }
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + (area.width.saturating_sub(w)) / 2,
        area.y + (area.height.saturating_sub(h)) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    f.render_widget(
        Paragraph::new(lines)
            .style(theme::panel())
            .block(popup_block(" agent ")),
        r,
    );
}

/// A popup's frame: rounded, in the focus border colour, accent title.
fn popup_block(title: &'static str) -> Block<'static> {
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::border_focus()))
        .title(Span::styled(title, accent().bold()))
}

/// Full-screen pager with a title line and the pager hint bar.
/// Greedy word wrap to `width` columns (chars); long words are split.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > width {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            out.push(head);
        }
        let need = cur.chars().count() + usize::from(!cur.is_empty()) + word.chars().count();
        if need > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

fn pager(f: &mut Frame, area: Rect, title: Line<'static>, body: Vec<Line<'static>>, scroll: usize) {
    let hint = hints(PAGER_HINTS, area.width);
    let [head, main, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(hint.len() as u16),
    ])
    .areas(area);
    f.render_widget(Paragraph::new(title), head);
    let max = body.len().saturating_sub(main.height as usize);
    let scroll = scroll.min(max);
    f.render_widget(
        Paragraph::new(body).scroll((scroll.min(u16::MAX as usize) as u16, 0)),
        main,
    );
    f.render_widget(Paragraph::new(hint), foot);
}

fn draw_diff(f: &mut Frame, area: Rect, d: &Data, task: &str, dv: &DiffView) {
    let title = d
        .snap
        .tasks
        .iter()
        .find(|t| t.id == task)
        .map(|t| format!("{task} · {}", t.title))
        .unwrap_or_else(|| task.to_string());
    let head = jg_view::diffview::page_title("DIFF", &title, &dv.doc, area.width as usize);
    jg_view::diffview::draw_page(f, area, dv, head, DIFF_EXTRA_HINTS);
}

/// Size the views that lay themselves out (the diff view) for the frame.
pub fn prepare(ui: &mut Ui, area: Rect) {
    if let View::Diff { view, .. } = &mut ui.view {
        jg_view::diffview::prepare_page(view, area, DIFF_EXTRA_HINTS);
    }
}

fn draw_links(f: &mut Frame, area: Rect, d: &Data, scroll: usize) {
    let head = Line::from(vec![
        Span::styled(" LINK ", theme::on(theme::accent()).bold()),
        Span::styled(format!("  last {} message(s)", d.messages.len()), dim()),
    ]);
    let mut body: Vec<Line<'static>> = Vec::new();
    if d.messages.is_empty() {
        body.push(Line::styled(" no messages yet", dim()));
    }
    for m in &d.messages {
        body.push(Line::from(vec![
            Span::styled(format!(" {:>3} ", ago(d.now, m.at)), dim()),
            Span::styled(
                format!("{} → {}", m.from, m.to),
                Style::new().fg(theme::accent2()),
            ),
            Span::styled(
                if m.read { "" } else { "  unread" },
                Style::new().fg(theme::warn()),
            ),
        ]));
        for l in m.body.lines() {
            body.push(Line::raw(format!("     {l}")));
        }
    }
    pager(f, area, head, body, scroll);
}

/// PEERS view (`p`): see [`peers`].
fn draw_peers(f: &mut Frame, area: Rect, d: &Data, scroll: usize) {
    let Some(pd) = d.peers.as_deref() else {
        let head = Line::styled(" PEERS ", theme::on(theme::accent()).bold());
        let body = vec![Line::styled(" no peers any more", dim())];
        return pager(f, area, head, body, scroll);
    };
    pager(
        f,
        area,
        peers::title(pd),
        peers::body(pd, d.now, area.width),
        scroll,
    );
}

fn mem_kind_color(kind: &str) -> Color {
    match kind {
        "decision" => theme::accent(),
        "gotcha" => theme::warn(),
        "convention" => theme::info(),
        "module" => theme::review(),
        "fact" => theme::ok(),
        _ => theme::muted(),
    }
}

/// MEMORY view: one line per current node: glyph, kind, title, about, by.
fn draw_memory(f: &mut Frame, area: Rect, d: &Data, nodes: &[MemNode], sel: usize) {
    let hint = hints(MEMORY_HINTS, area.width);
    let [head, main, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(hint.len() as u16),
    ])
    .areas(area);
    let title = Line::from(vec![
        Span::styled(" MEMORY ", theme::on(theme::accent()).bold()),
        Span::styled(
            format!("  {} current node(s), newest first", nodes.len()),
            dim(),
        ),
    ]);
    f.render_widget(Paragraph::new(title), head);
    let w = area.width as usize;
    let title_w = w.saturating_sub(52).clamp(12, 60);
    let mut body: Vec<Line<'static>> = Vec::new();
    if nodes.is_empty() {
        body.push(Line::styled(
            " no project memory yet: agents add it with task_done learnings",
            dim(),
        ));
    }
    for (i, n) in nodes.iter().enumerate() {
        let c = mem_kind_color(&n.kind);
        let at = jg_core::memory::ulid_ms(&n.id)
            .map(|ms| ago(d.now, (ms / 1000) as i64))
            .unwrap_or_default();
        let mut line = Line::from(vec![
            Span::styled(
                format!(" {} ", crate::memory::kind_glyph(&n.kind)),
                Style::new().fg(c),
            ),
            Span::styled(padr(&n.kind, 11), Style::new().fg(c)),
            Span::styled(
                padr(&trunc(&n.title, title_w), title_w + 1),
                Style::new().bold(),
            ),
            Span::raw(padr(&trunc(&n.about.join(" "), 18), 19)),
            Span::styled(padr(&trunc(&crate::memory::by_text(&n.by), 16), 17), dim()),
            Span::styled(at, dim()),
        ]);
        if i == sel {
            line = line.style(
                Style::new()
                    .bg(theme::selection())
                    .add_modifier(Modifier::BOLD),
            );
        }
        body.push(line);
    }
    let h = main.height as usize;
    let scroll = (sel + 1).saturating_sub(h.max(1));
    f.render_widget(
        Paragraph::new(body).scroll((scroll.min(u16::MAX as usize) as u16, 0)),
        main,
    );
    f.render_widget(Paragraph::new(hint), foot);
}

fn draw_mem_node(f: &mut Frame, area: Rect, n: &MemNode, scroll: usize) {
    let c = mem_kind_color(&n.kind);
    let head = Line::from(vec![
        Span::styled(" MEMORY ", theme::on(theme::accent()).bold()),
        Span::styled(
            format!(" {} {} ", crate::memory::kind_glyph(&n.kind), n.kind),
            Style::new().fg(c),
        ),
        Span::styled(n.title.clone(), Style::new().bold()),
    ]);
    let kv = |k: &str, v: String| {
        Line::from(vec![Span::styled(format!(" {k:<11}"), dim()), Span::raw(v)])
    };
    let mut body = vec![
        kv("id", n.id.clone()),
        kv("about", n.about.join("  ")),
        kv("by", crate::memory::by_text(&n.by)),
        kv("created", n.created.clone()),
    ];
    if !n.links.is_empty() {
        body.push(kv("links", n.links.join("  ")));
    }
    if !n.supersedes.is_empty() {
        body.push(kv("supersedes", n.supersedes.join("  ")));
    }
    body.push(Line::raw(""));
    let width = (area.width as usize).saturating_sub(2).max(20);
    for l in n.body.lines() {
        body.extend(
            wrap_words(l, width)
                .into_iter()
                .map(|w| Line::raw(format!(" {w}"))),
        );
    }
    pager(f, area, head, body, scroll);
}

fn open_memory(p: &Project, ui: &mut Ui, sel: usize) {
    match p.ledger.memory_graph() {
        Ok(g) => {
            let nodes: Vec<MemNode> = g.live().into_iter().cloned().collect();
            let sel = sel.min(nodes.len().saturating_sub(1));
            ui.view = View::Memory { nodes, sel };
        }
        Err(e) => ui.flash(format!("memory: {e}")),
    }
}

/// Keys of the MEMORY list view.
fn memory_key(p: &Project, ui: &mut Ui, k: KeyEvent) -> Flow {
    let View::Memory { nodes, sel } = &mut ui.view else {
        return Flow::Continue;
    };
    let n = nodes.len();
    match k.code {
        KeyCode::Char('q') => return Flow::Quit,
        KeyCode::Esc | KeyCode::Char('m') | KeyCode::Backspace => ui.view = View::Board,
        KeyCode::Char('j') | KeyCode::Down => *sel = (*sel + 1).min(n.saturating_sub(1)),
        KeyCode::Char('k') | KeyCode::Up => *sel = sel.saturating_sub(1),
        KeyCode::Char('g') | KeyCode::Home => *sel = 0,
        KeyCode::Char('G') | KeyCode::End => *sel = n.saturating_sub(1),
        KeyCode::Char('r') => {
            let s = *sel;
            open_memory(p, ui, s);
        }
        KeyCode::Enter if n > 0 => {
            ui.view = View::MemNode {
                nodes: std::mem::take(nodes),
                sel: *sel,
                scroll: 0,
            }
        }
        _ => {}
    }
    Flow::Continue
}

// ───────────────────────────── loop ─────────────────────────────

fn gather(
    p: &Project,
    log: Vec<(i64, String)>,
    round: &crate::engine::Round,
    ui: &Ui,
    peers: Option<std::sync::Arc<peers::PeersData>>,
) -> anyhow::Result<Data> {
    let snap = board::snapshot(p, 40)?;
    let sel_id = ui
        .sel
        .clone()
        .or_else(|| snap.tasks.first().map(|t| t.id.clone()));
    let touched = sel_id
        .and_then(|id| p.ledger.touched(&id).ok())
        .map(|v| v.into_iter().map(|t| t.path).collect())
        .unwrap_or_default();
    let exited = if round.candi {
        exited_agents(p, &snap.agents)
    } else {
        Default::default()
    };
    Ok(Data {
        project: p.name(),
        root: p.root.display().to_string(),
        snap,
        live: round.live.clone(),
        exited,
        messages: p.inbox.recent(100)?,
        log,
        candi: round.candi,
        now: now(),
        touched,
        claims: p.ledger.review_claims()?,
        peers,
    })
}

/// Agents whose pane only runs a shell: their harness quit (`exited`).
/// Empty when candi is not reachable.
fn exited_agents(p: &Project, agents: &[AgentInfo]) -> std::collections::HashSet<String> {
    let Some(h) = crate::link::candi_at(&p.root) else {
        return Default::default();
    };
    agents
        .iter()
        .filter(|a| a.status != "gone")
        .filter_map(|a| {
            let pane = a.pane_id.as_deref()?;
            only_shell(&h, pane).then(|| a.id.clone())
        })
        .collect()
}

/// The pane's foreground processes are all shells (an unknown or empty
/// list is not: nothing is claimed then).
fn only_shell(h: &jg_runtime::Candi, pane: &str) -> bool {
    let Ok(r) = h.call("pane.process_info", serde_json::json!({ "pane_id": pane })) else {
        return false;
    };
    let names: Vec<&str> = r["process_info"]["foreground_processes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["name"].as_str())
        .collect();
    !names.is_empty() && names.iter().all(|n| crate::orchestrate::is_shell(n))
}

/// The hint on an `exited` agent's row.
fn exited_hint(name: &str) -> String {
    format!("  right-click its pane, Restart pane, or `jonggrang agent restart {name}`")
}

enum Flow {
    Continue,
    /// Something changed: run a round now.
    Refresh,
    Quit,
    /// `R`: restart the board on the installed binary.
    Restart,
}

fn move_sel(d: &Data, ui: &mut Ui, to: impl FnOnce(usize, usize) -> usize) {
    let n = d.snap.tasks.len();
    if n == 0 {
        return;
    }
    let cur = selected(d, ui).unwrap_or(0);
    let next = to(cur, n).min(n - 1);
    ui.sel = Some(d.snap.tasks[next].id.clone());
}

fn scroll_of(view: &mut View) -> Option<&mut usize> {
    match view {
        View::Links { scroll } | View::Peers { scroll } | View::MemNode { scroll, .. } => {
            Some(scroll)
        }
        _ => None,
    }
}

/// A mouse wheel step: one Up or Down key, in every view that scrolls.
/// The board captures the mouse (for its right-click menu), so the
/// terminal no longer turns the wheel into arrow keys for it. `None`: not
/// a wheel event, or the help screen or a text prompt is open (there an
/// arrow key would close it or change a field).
fn wheel(p: &Project, d: &Data, ui: &mut Ui, kind: MouseEventKind) -> Option<Flow> {
    let code = match kind {
        MouseEventKind::ScrollDown => KeyCode::Down,
        MouseEventKind::ScrollUp => KeyCode::Up,
        _ => return None,
    };
    if ui.view == View::Help || !matches!(ui.prompt, None | Some(Prompt::Menu { .. })) {
        return None;
    }
    Some(handle_key(
        p,
        d,
        ui,
        KeyEvent::new(code, KeyModifiers::NONE),
    ))
}

fn handle_key(p: &Project, d: &Data, ui: &mut Ui, k: KeyEvent) -> Flow {
    if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
        return Flow::Quit;
    }
    if ui.prompt.is_some() {
        return prompt_key(p, d, ui, k);
    }
    if ui.view == View::Help {
        ui.view = View::Board;
        return Flow::Continue;
    }
    if matches!(ui.view, View::Memory { .. }) {
        return memory_key(p, ui, k);
    }
    if let View::Diff { view, .. } = &mut ui.view {
        let jump = view.captures_keys();
        match k.code {
            KeyCode::Char('q') if !jump => return Flow::Quit,
            KeyCode::Esc | KeyCode::Backspace if !jump => ui.view = View::Board,
            _ => {
                view.flash = None;
                // `[viewer.keys]` holds the diff keys, as in the viewer.
                let k = if jump {
                    Some(k)
                } else {
                    jg_view::keys::viewer().remap("diffview", k)
                };
                if let Some(k) = k {
                    view.on_key(k);
                }
            }
        }
        return Flow::Continue;
    }
    let page = ui.page.max(1);
    if let View::MemNode { nodes, sel, .. } = &mut ui.view {
        if matches!(
            k.code,
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h')
        ) {
            ui.view = View::Memory {
                nodes: std::mem::take(nodes),
                sel: *sel,
            };
            return Flow::Continue;
        }
    }
    if let Some(s) = scroll_of(&mut ui.view) {
        match k.code {
            KeyCode::Char('q') => return Flow::Quit,
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                ui.view = View::Board
            }
            KeyCode::Char('j') | KeyCode::Down => *s += 1,
            KeyCode::Char('k') | KeyCode::Up => *s = s.saturating_sub(1),
            KeyCode::Char(' ') | KeyCode::PageDown | KeyCode::Char('f') => *s += page,
            KeyCode::Char('b') | KeyCode::PageUp => *s = s.saturating_sub(page),
            KeyCode::Char('g') | KeyCode::Home => *s = 0,
            KeyCode::Char('G') | KeyCode::End => *s = usize::MAX / 2,
            _ => {}
        }
        return Flow::Continue;
    }
    // `[board.keys]`: a rebound key arrives as its action's default.
    let Some(k) = jg_view::keys::board().remap("board", k) else {
        return Flow::Continue;
    };
    let sel = selected(d, ui).and_then(|i| d.snap.tasks.get(i)).cloned();
    match k.code {
        KeyCode::Char('q') => return Flow::Quit,
        // A stray Esc (phone keyboards, a closed candi menu) must not end
        // the board: its pane and tab would close with it.
        KeyCode::Esc => ui.flash = None,
        KeyCode::Char('j') | KeyCode::Down => move_sel(d, ui, |c, _| c + 1),
        KeyCode::Char('k') | KeyCode::Up => move_sel(d, ui, |c, _| c.saturating_sub(1)),
        KeyCode::Char('g') | KeyCode::Home => move_sel(d, ui, |_, _| 0),
        KeyCode::Char('G') | KeyCode::End => move_sel(d, ui, |_, n| n - 1),
        KeyCode::Char('?') => ui.view = View::Help,
        KeyCode::Char('m') => open_memory(p, ui, 0),
        KeyCode::Char('l') => {
            ui.view = View::Links {
                scroll: usize::MAX / 2,
            }
        }
        KeyCode::Char('p') => match d.peers {
            Some(_) => ui.view = View::Peers { scroll: 0 },
            None => ui.flash("no peers: pair one with `jonggrang peer invite` / `peer add`"),
        },
        KeyCode::Char('d') => {
            // In the session: the `changes` tab shows the task's commit.
            let jumped = sel
                .as_ref()
                .and_then(|t| crate::files::show_task_changes(&p.root, &t.id));
            if let Some(msg) = jumped {
                ui.flash(msg);
            } else if let Some(t) = sel {
                match jg_core::task_diff(&p.ledger, &t.id) {
                    Ok(d) => {
                        let mut text = String::new();
                        if let Some(c) = &d.commit {
                            text.push_str(&format!("commit {c}\n\n"));
                        }
                        text.push_str(&d.text);
                        let mut view = Box::new(DiffView::parse(&text));
                        view.enable_review(Some(t.id.clone()), crate::link::review_sink(&p.root));
                        ui.view = View::Diff {
                            task: t.id.clone(),
                            view,
                        }
                    }
                    Err(e) => ui.flash(format!("diff {}: {e}", t.id)),
                }
            }
        }
        KeyCode::Char('f') => {
            let file = sel.as_ref().and_then(|t| {
                let touched: Vec<String> = p
                    .ledger
                    .touched(&t.id)
                    .map(|v| v.into_iter().map(|c| c.path).collect())
                    .unwrap_or_default();
                crate::files::task_file(&p.root, &touched, &t.paths)
            });
            ui.flash(crate::files::open_from_board(
                &p.root,
                file.as_deref(),
                false,
            ));
        }
        KeyCode::Char('D') => ui.flash(crate::files::open_from_board(&p.root, None, true)),
        KeyCode::Char('I') => {
            ui.flash(crate::github::import_from_board(p));
            return Flow::Refresh;
        }
        KeyCode::Char('R') => match sel.filter(|t| t.status == TaskStatus::Done) {
            Some(t) => match crate::task::revert::board_lines(p, &t.id) {
                Ok(lines) => ui.prompt = Some(Prompt::Revert { id: t.id, lines }),
                Err(e) => ui.flash(format!("revert {}: {e:#}", t.id)),
            },
            None => return Flow::Restart,
        },
        KeyCode::Enter => match sel {
            Some(t) => ui.flash(jump(p, d, &t)),
            None => ui.flash("no task selected"),
        },
        KeyCode::Char('s') if d.snap.summary.is_some() => match board::dismiss_summary(&p.ledger) {
            Ok(()) => {
                ui.flash("summary dismissed");
                return Flow::Refresh;
            }
            Err(e) => ui.flash(format!("dismiss summary: {e:#}")),
        },
        KeyCode::Char('r') => {
            if let Some(t) = sel {
                match p.ledger.retry(&t.id) {
                    Ok(_) => {
                        ui.flash(format!("{} back in the queue", t.id));
                        return Flow::Refresh;
                    }
                    Err(Error::Refused(_)) => ui.flash(format!(
                        "{} is {}: only review/blocked tasks can be retried",
                        t.id,
                        t.status.as_str()
                    )),
                    Err(e) => ui.flash(format!("retry {}: {e}", t.id)),
                }
            }
        }
        KeyCode::Char('b') => {
            if let Some(t) = sel {
                ui.flash(block(p, &t));
                return Flow::Refresh;
            }
        }
        KeyCode::Char('[') => {
            ui.agent_sel = ui.agent_sel.saturating_sub(1);
        }
        KeyCode::Char(']') => {
            let n = d.snap.agents.len();
            if n > 0 {
                ui.agent_sel = (ui.agent_sel + 1).min(n - 1);
            }
        }
        KeyCode::Char('a') => {
            ui.prompt = Some(Prompt::Add {
                role: 0,
                harness: 0,
                name: String::new(),
                tab: 0,
                field: 0,
            });
        }
        KeyCode::Char('x') => {
            if let Some(a) = d.snap.agents.get(ui.agent_sel) {
                ui.prompt = Some(Prompt::Stop {
                    who: a.name.clone(),
                });
            } else {
                ui.flash("no agent selected");
            }
        }
        KeyCode::Char('n') => {
            if let Some(a) = d.snap.agents.get(ui.agent_sel) {
                ui.prompt = Some(Prompt::Rename {
                    who: a.name.clone(),
                    buf: a.name.clone(),
                });
            } else {
                ui.flash("no agent selected");
            }
        }
        KeyCode::Char('y') => {
            let msg = match d.snap.agents.get(ui.agent_sel) {
                Some(a) => cycle_layout(p, a),
                None => "no agent selected".into(),
            };
            ui.flash(msg);
            return Flow::Refresh;
        }
        KeyCode::Char('h') => {
            let msg = toggle_hidden(p, d, ui);
            ui.flash(msg);
            return Flow::Refresh;
        }
        KeyCode::Char('o') => open_agent_menu(d, ui),
        _ => {}
    }
    Flow::Continue
}

fn prompt_key(p: &Project, _d: &Data, ui: &mut Ui, k: KeyEvent) -> Flow {
    let Some(prompt) = ui.prompt.clone() else {
        return Flow::Continue;
    };
    match k.code {
        KeyCode::Esc => {
            ui.prompt = None;
            return Flow::Continue;
        }
        KeyCode::Enter => return submit_prompt(p, ui, prompt),
        _ => {}
    }
    match prompt {
        Prompt::Menu {
            who,
            mut sel,
            hidden,
        } => match k.code {
            KeyCode::Char('j') | KeyCode::Down => {
                sel = (sel + 1) % MENU_LEN;
                ui.prompt = Some(Prompt::Menu { who, sel, hidden });
            }
            KeyCode::Char('k') | KeyCode::Up => {
                sel = (sel + MENU_LEN - 1) % MENU_LEN;
                ui.prompt = Some(Prompt::Menu { who, sel, hidden });
            }
            KeyCode::Char(c) if c.is_ascii_digit() && (1..=5).contains(&(c as u8 - b'0')) => {
                sel = (c as u8 - b'1') as usize;
                ui.prompt = None;
                return submit_prompt(p, ui, Prompt::Menu { who, sel, hidden });
            }
            _ => {}
        },
        Prompt::Revert { id, .. } => match k.code {
            KeyCode::Char('y') => {
                ui.prompt = None;
                ui.flash(crate::task::revert::board_apply(p, &id));
                return Flow::Refresh;
            }
            KeyCode::Char('R') => {
                ui.prompt = None;
                return Flow::Restart;
            }
            KeyCode::Char('n') => {
                ui.prompt = None;
                ui.flash("not reverted");
            }
            _ => {}
        },
        Prompt::Stop { who } => {
            if k.code == KeyCode::Char('y') {
                ui.prompt = None;
                return submit_prompt(p, ui, Prompt::Stop { who });
            }
            if k.code == KeyCode::Char('n') {
                ui.prompt = None;
                ui.flash("cancelled");
            }
        }
        Prompt::Rename { who, mut buf } => {
            match k.code {
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => buf.push(c),
                _ => {}
            }
            ui.prompt = Some(Prompt::Rename { who, buf });
        }
        Prompt::Add {
            mut role,
            mut harness,
            mut name,
            mut tab,
            mut field,
        } => {
            let tabs = agent_tabs(p);
            match k.code {
                KeyCode::Tab | KeyCode::Down => field = (field + 1) % 4,
                KeyCode::BackTab | KeyCode::Up => field = (field + 3) % 4,
                KeyCode::Left | KeyCode::Char('h') => {
                    cycle_add(&mut role, &mut harness, &mut tab, field, &tabs, -1)
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    cycle_add(&mut role, &mut harness, &mut tab, field, &tabs, 1)
                }
                KeyCode::Backspace if field == 2 => {
                    name.pop();
                }
                KeyCode::Char(c) if field == 2 && !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    name.push(c);
                }
                _ => {}
            }
            ui.prompt = Some(Prompt::Add {
                role,
                harness,
                name,
                tab,
                field,
            });
        }
    }
    Flow::Continue
}

fn cycle_add(
    role: &mut usize,
    harness: &mut usize,
    tab: &mut usize,
    field: usize,
    tabs: &[String],
    dir: isize,
) {
    let step = |n: &mut usize, len: usize| {
        if len == 0 {
            return;
        }
        *n = (*n as isize + dir).rem_euclid(len as isize) as usize;
    };
    match field {
        0 => step(role, 2),
        1 => step(harness, jg_hook::harness::KINDS.len()),
        3 => step(tab, tabs.len().max(1)),
        _ => {}
    }
}

const MENU_LEN: usize = 5;

fn menu_items(hidden: bool) -> [&'static str; MENU_LEN] {
    [
        if hidden { "Show pane" } else { "Hide pane" },
        "Focus pane",
        "Rename…",
        "Stop",
        "Add worker",
    ]
}

fn open_agent_menu(d: &Data, ui: &mut Ui) {
    let Some(a) = d.snap.agents.get(ui.agent_sel) else {
        ui.flash("no agent selected");
        return;
    };
    ui.prompt = Some(Prompt::Menu {
        who: a.name.clone(),
        sel: 0,
        hidden: d.snap.hidden.contains(&a.id),
    });
}

fn agent_tabs(p: &Project) -> Vec<String> {
    crate::team::Team::load_or_default(&p.root)
        .map(|t| {
            t.tabs
                .into_iter()
                .filter(|t| t.kind == crate::team::TabKind::Agents)
                .map(|t| t.name)
                .collect()
        })
        .unwrap_or_default()
}

fn submit_prompt(p: &Project, ui: &mut Ui, prompt: Prompt) -> Flow {
    ui.prompt = None;
    let msg = match prompt {
        Prompt::Stop { who } => match crate::agentcmd::stop(
            p,
            crate::agentcmd::StopArgs {
                agent: who,
                force: false,
            },
            true,
        ) {
            Ok(_) => "stopped".into(),
            Err(e) => format!("{e:#}"),
        },
        Prompt::Rename { who, buf } => {
            let name = buf.trim();
            if name.is_empty() {
                "name is empty".into()
            } else {
                match crate::rename::run_with(p, &who, name, true, true) {
                    Ok(_) => format!("{who} → {name}"),
                    Err(e) => format!("{e:#}"),
                }
            }
        }
        Prompt::Add {
            role,
            harness,
            name,
            tab,
            ..
        } => {
            let tabs = agent_tabs(p);
            // The tab choice matters only when agents share tabs.
            let shared = crate::team::Team::load_or_default(&p.root)
                .is_ok_and(|t| t.placement == crate::placement::Placement::Pane);
            let tab = tabs.get(tab).cloned().filter(|_| shared);
            match crate::agentcmd::add(
                p,
                crate::agentcmd::AddArgs {
                    role: if role == 1 { "reviewer" } else { "worker" }.into(),
                    harness: Some(
                        jg_hook::harness::KINDS
                            .get(harness)
                            .copied()
                            .unwrap_or("claude")
                            .into(),
                    ),
                    model: None,
                    effort: None,
                    profile: None,
                    focus: None,
                    spec: None,
                    name: {
                        let n = name.trim();
                        (!n.is_empty()).then(|| n.to_string())
                    },
                    placement: None,
                    tab,
                    save: true,
                    // The board respects max_agents.
                    force: false,
                    // Reuses a gone agent of that role and harness first.
                    fresh: false,
                },
                true,
            ) {
                Ok(_) => "agent added".into(),
                Err(e) => format!("{e:#}"),
            }
        }
        Prompt::Menu { who, sel, hidden } => {
            return menu_action(p, ui, &who, sel, hidden);
        }
        Prompt::Revert { id, .. } => crate::task::revert::board_apply(p, &id),
    };
    ui.flash(msg);
    Flow::Refresh
}

fn menu_action(p: &Project, ui: &mut Ui, who: &str, sel: usize, hidden: bool) -> Flow {
    match sel {
        0 => {
            let msg = if hidden {
                match crate::agentcmd::show(
                    p,
                    crate::agentcmd::ShowArgs {
                        agent: Some(who.into()),
                        all: false,
                    },
                    true,
                ) {
                    Ok(_) => format!("showed {who}"),
                    Err(e) => format!("{e:#}"),
                }
            } else {
                match crate::agentcmd::hide(
                    p,
                    crate::agentcmd::HideArgs { agent: who.into() },
                    true,
                ) {
                    Ok(_) => format!("hid {who}"),
                    Err(e) => format!("{e:#}"),
                }
            };
            ui.flash(msg);
            Flow::Refresh
        }
        1 => {
            ui.flash(match crate::agentcmd::focus(p, who) {
                Ok(s) => s,
                Err(e) => format!("{e:#}"),
            });
            Flow::Refresh
        }
        2 => {
            ui.prompt = Some(Prompt::Rename {
                who: who.into(),
                buf: who.into(),
            });
            Flow::Continue
        }
        3 => {
            ui.prompt = Some(Prompt::Stop { who: who.into() });
            Flow::Continue
        }
        _ => {
            ui.prompt = Some(Prompt::Add {
                role: 0,
                harness: 0,
                name: String::new(),
                tab: 0,
                field: 0,
            });
            Flow::Continue
        }
    }
}

fn toggle_hidden(p: &Project, d: &Data, ui: &Ui) -> String {
    let Some(a) = d.snap.agents.get(ui.agent_sel) else {
        return "no agent selected".into();
    };
    if d.snap.hidden.contains(&a.id) {
        match crate::agentcmd::show(
            p,
            crate::agentcmd::ShowArgs {
                agent: Some(a.name.clone()),
                all: false,
            },
            true,
        ) {
            Ok(_) => format!("showed {}", a.name),
            Err(e) => format!("{e:#}"),
        }
    } else {
        match crate::agentcmd::hide(
            p,
            crate::agentcmd::HideArgs {
                agent: a.name.clone(),
            },
            true,
        ) {
            Ok(_) => format!("hid {}", a.name),
            Err(e) => format!("{e:#}"),
        }
    }
}

fn cycle_layout(p: &Project, agent: &AgentInfo) -> String {
    use jg_runtime::layout::Preset;
    let team = match crate::team::Team::load_or_default(&p.root) {
        Ok(t) => t,
        Err(e) => return format!("team: {e:#}"),
    };
    let tab_name = team
        .agents
        .iter()
        .find(|a| a.name == agent.name)
        .map(|a| a.tab.clone())
        .or_else(|| {
            team.tabs
                .iter()
                .find(|t| t.kind == crate::team::TabKind::Agents)
                .map(|t| t.name.clone())
        });
    let Some(tab_name) = tab_name else {
        return "no agents tab".into();
    };
    let Some(tab) = team.tabs.iter().find(|t| t.name == tab_name) else {
        return format!("no tab {tab_name}");
    };
    let order = [
        Preset::Rows,
        Preset::Columns,
        Preset::Grid,
        Preset::MainTop,
        Preset::MainLeft,
    ];
    let i = order.iter().position(|x| *x == tab.layout).unwrap_or(0);
    let next = order[(i + 1) % order.len()];
    match crate::relayout::run_with(p, &tab_name, next.as_str(), None, true, true) {
        Ok(_) => format!("{tab_name} layout → {next}"),
        Err(e) => format!("layout: {e:#}"),
    }
}

/// Focus the assignee's pane in candi.
fn jump(p: &Project, d: &Data, t: &Task) -> String {
    let Some(name) = &t.assignee else {
        return format!("{} has no worker", t.id);
    };
    let Some(pane) = d
        .snap
        .agents
        .iter()
        .find(|a| &a.name == name)
        .and_then(|a| a.pane_id.clone())
    else {
        return format!("{name} has no candi pane");
    };
    let Some(h) = crate::link::candi_at(&p.root) else {
        return "candi not reachable".into();
    };
    match h.focus_pane(&pane) {
        Ok(()) => format!("jumped to {name} (pane {pane})"),
        Err(e) => format!("focus {pane}: {e}"),
    }
}

/// Block an active task from the board and tell its worker.
fn block(p: &Project, t: &Task) -> String {
    if !t.status.is_active() {
        return format!(
            "{} is {}: only claimed/running tasks can be blocked",
            t.id,
            t.status.as_str()
        );
    }
    let note = "blocked from the board";
    if let Err(e) = p.ledger.set_status(&t.id, TaskStatus::Blocked, Some(note)) {
        return format!("block {}: {e}", t.id);
    }
    if let Some(a) = &t.assignee {
        let _ = p.inbox.send(
            "human",
            a,
            &format!(
                "Your task {} was blocked from the board: stop working on it and call task_next.",
                t.id
            ),
        );
    }
    format!("{} blocked; its worker is told", t.id)
}

pub fn run(p: &Project, interval: u64) -> anyhow::Result<i32> {
    if !std::io::stdout().is_terminal() {
        anyhow::bail!("board needs a terminal: use `jonggrang watch` or `status --json`");
    }
    let interval = Duration::from_secs(interval.max(1));
    let mut engine = Engine::new(false);
    crate::restale::note_reexec(p, &mut engine);
    let mut me = crate::restale::SelfWatch::new();
    let exe = me.path().to_path_buf();
    let status = Mutex::new(Status::new());
    let (tx, rx) = mpsc::channel();
    let peer_data = peers::Shared::default();
    std::thread::scope(|s| {
        let st = &status;
        let pd = &peer_data;
        s.spawn(move || peers::collector(&p.ledger, pd));
        s.spawn(move || {
            let enabled = || crate::restale::self_enabled(&p.root);
            ticker(
                rx,
                st,
                interval,
                &mut engine,
                &mut |e| e.tick(p),
                &mut me,
                &enabled,
            );
        });
        let res = ui_loop(p, interval, &tx, &status, &exe, &peer_data);
        let _ = tx.send(Cmd::Stop);
        peer_data
            .stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        res
    })
}

/// The terminal side: init, run, restore; re-exec when the ticker says so.
fn ui_loop(
    p: &Project,
    interval: Duration,
    tx: &mpsc::Sender<Cmd>,
    status: &Mutex<Status>,
    exe: &std::path::Path,
    peer_data: &peers::Shared,
) -> anyhow::Result<i32> {
    let mut ui = Ui::default();
    // Outlives event_loop: after a failed re-exec the board comes back
    // with what it last showed, even if the ledger cannot be read now.
    let mut data = Data::empty(p);
    loop {
        let mut term = ratatui::init();
        let _ = execute!(std::io::stdout(), EnableMouseCapture);
        let res = event_loop(
            &mut term, p, interval, tx, status, peer_data, &mut ui, &mut data,
        );
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        ratatui::restore();
        match res? {
            Exit::Quit => return Ok(0),
            Exit::Reexec => {
                // Terminal restored and the ticker paused between rounds:
                // nothing in flight, swap the process.
                let _ = p.ledger.emit(
                    "board.reexec_start",
                    None,
                    None,
                    serde_json::json!({"exe": exe}),
                );
                let e = crate::restale::reexec(exe);
                let _ = tx.send(Cmd::Note(format!(
                    "board restart on the new jonggrang build failed: {e}"
                )));
                let _ = tx.send(Cmd::ExecFailed(e));
                lock(status).reexec = false;
            }
        }
    }
}

/// Why [`event_loop`] returned.
enum Exit {
    Quit,
    /// The installed binary was replaced: re-exec it (terminal restored).
    Reexec,
}

/// Requests from the terminal side to the ticker.
enum Cmd {
    /// Run a round now (a board action changed something).
    Refresh,
    /// Add a line to the board log.
    Note(String),
    /// `R`: restart the board on the installed binary.
    Restart,
    /// The re-exec failed: keep running on this build and say so.
    ExecFailed(std::io::Error),
    Stop,
}

/// What the ticker last did, read by the terminal side every frame.
struct Status {
    round: Option<crate::engine::Round>,
    log: Vec<(i64, String)>,
    /// The last round failed with this (cleared by a good round).
    error: Option<String>,
    /// When the last round ended (well or not).
    last_round: Instant,
    /// Rounds completed (tests watch it move).
    rounds: u64,
    /// The board runs a replaced binary and stays on it.
    notice: Option<String>,
    /// Paused between rounds: the terminal side should re-exec now.
    reexec: bool,
}

impl Status {
    fn new() -> Self {
        Status {
            round: None,
            log: Vec::new(),
            error: None,
            last_round: Instant::now(),
            rounds: 0,
            notice: None,
            reexec: false,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The orchestrator loop, on its own thread: one round every `interval`
/// (or on [`Cmd::Refresh`]), whatever the terminal does. A board whose pane
/// output is not drained (candi busy, a session handoff) blocks in its
/// terminal writes; with rounds on the drawing thread that froze kickoffs,
/// wake-ups and reviewer prompts with it, silently.
fn ticker(
    rx: mpsc::Receiver<Cmd>,
    status: &Mutex<Status>,
    interval: Duration,
    engine: &mut Engine,
    tick: &mut dyn FnMut(&mut Engine) -> anyhow::Result<crate::engine::Round>,
    me: &mut crate::restale::SelfWatch,
    enabled: &dyn Fn() -> bool,
) {
    use crate::restale::SelfStep;
    let mut next = Instant::now();
    // Waiting for the terminal side to re-exec: no rounds meanwhile.
    let mut paused = false;
    loop {
        let cmd = if paused {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        } else {
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        match cmd {
            Some(Cmd::Stop) => return,
            Some(Cmd::Note(s)) => {
                engine.note(s);
                lock(status).log = engine.log.iter().cloned().collect();
                continue;
            }
            Some(Cmd::ExecFailed(e)) => {
                me.exec_failed(&e);
                paused = false;
                lock(status).notice = me.notice.clone();
                continue;
            }
            Some(Cmd::Restart) => {
                me.force();
                paused = true;
                lock(status).reexec = true;
                continue;
            }
            Some(Cmd::Refresh) | None => {}
        }
        if paused {
            continue;
        }
        let r = tick(engine);
        let step = me.check(enabled());
        let mut st = lock(status);
        match r {
            Ok(r) => {
                st.round = Some(r);
                st.error = None;
            }
            Err(e) => {
                let msg = format!("board round failed (retrying): {e:#}");
                if st.error.as_deref() != Some(msg.as_str()) {
                    engine.note(msg.clone());
                }
                st.error = Some(msg);
            }
        }
        st.rounds += 1;
        st.last_round = Instant::now();
        st.log = engine.log.iter().cloned().collect();
        st.notice = me.notice.clone();
        // Between rounds, nothing in flight: a safe point to swap.
        if step == SelfStep::Reexec {
            paused = true;
            st.reexec = true;
        }
        next = Instant::now() + interval;
    }
}

/// The header's alert, most urgent first: a failing round or read, rounds
/// that stopped coming, the board left on a replaced binary.
fn alert(st: &Status, read_error: Option<&str>, interval: Duration) -> Option<(String, bool)> {
    if let Some(e) = st.error.as_deref().or(read_error) {
        return Some((e.to_string(), true));
    }
    let late = st.last_round.elapsed();
    if late > (interval * 3).max(Duration::from_secs(30)) {
        return Some((
            format!("board rounds stalled for {}s", late.as_secs()),
            true,
        ));
    }
    st.notice.clone().map(|n| (n, false))
}

/// A failed ledger read (a locked database, a ledger written by a newer
/// jonggrang) must not end the board: its pane would close. Log it once,
/// show it in the header, keep the last good state and retry.
fn survive<T>(
    note: &mut dyn FnMut(String),
    ui: &mut Ui,
    what: &str,
    r: anyhow::Result<T>,
) -> Option<T> {
    match r {
        Ok(v) => {
            ui.read_error = None;
            Some(v)
        }
        Err(e) => {
            let msg = format!("board {what} failed (retrying): {e:#}");
            if ui.read_error.as_deref() != Some(msg.as_str()) {
                note(msg.clone());
            }
            ui.read_error = Some(msg);
            None
        }
    }
}

/// One ledger read for the board: a good one replaces `data`, a failed one
/// keeps the last-known state (empty before the first good read) and sets
/// `ui.read_error`, which makes [`event_loop`] retry on every tick.
fn reload(note: &mut dyn FnMut(String), ui: &mut Ui, data: &mut Data, r: anyhow::Result<Data>) {
    if let Some(d) = survive(note, ui, "read", r) {
        *data = d;
    }
    // Pin the selection to a task id so reorders do not move it.
    if ui.sel.is_none() {
        ui.sel = data.snap.tasks.first().map(|t| t.id.clone());
    }
}

/// The ticker's last round, or an empty one before the first.
fn round_of(st: &Status) -> crate::engine::Round {
    match &st.round {
        Some(r) => crate::engine::Round {
            live: r.live.clone(),
            candi: r.candi,
        },
        None => crate::engine::Round {
            live: HashMap::new(),
            candi: true,
        },
    }
}

#[allow(clippy::too_many_arguments)] // the board's shared state, one each
fn event_loop(
    term: &mut ratatui::DefaultTerminal,
    p: &Project,
    interval: Duration,
    tx: &mpsc::Sender<Cmd>,
    status: &Mutex<Status>,
    peer_data: &peers::Shared,
    ui: &mut Ui,
    data: &mut Data,
) -> anyhow::Result<Exit> {
    let read = |ui: &Ui| {
        let (round, log) = {
            let st = lock(status);
            (round_of(&st), st.log.clone())
        };
        gather(p, log, &round, ui, peer_data.get())
    };
    let mut note = |s: String| {
        let _ = tx.send(Cmd::Note(s));
    };
    // Never `?` here: ui_loop re-enters after a failed re-exec, and an
    // error would close the board's pane.
    reload(&mut note, ui, data, read(ui));
    let mut last_read = Instant::now();
    loop {
        if ui.flash_at.is_some_and(|t| t.elapsed() > FLASH_FOR) {
            ui.flash = None;
            ui.flash_at = None;
        }
        {
            let st = lock(status);
            if st.reexec {
                return Ok(Exit::Reexec);
            }
            ui.alert = alert(&st, ui.read_error.as_deref(), interval);
        }
        let size = term.size()?;
        ui.page = (size.height as usize).saturating_sub(3);
        prepare(ui, Rect::new(0, 0, size.width, size.height));
        term.draw(|f| draw(f, data, ui))?;
        let mut flow = Flow::Continue;
        let mut dirty = false;
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                TermEvent::Key(k) if k.kind == KeyEventKind::Press => {
                    flow = handle_key(p, data, ui, k);
                    peer_data.opened(matches!(ui.view, View::Peers { .. }));
                    dirty = true;
                }
                TermEvent::Mouse(m)
                    if m.kind == MouseEventKind::Down(MouseButton::Right)
                        && ui.prompt.is_none()
                        && ui.view == View::Board =>
                {
                    let size = term.size()?;
                    let area = Rect::new(0, 0, size.width, size.height);
                    if let Some(i) = agent_at(area, data, selected(data, ui), m.column, m.row) {
                        ui.agent_sel = i;
                        open_agent_menu(data, ui);
                        dirty = true;
                    }
                }
                TermEvent::Mouse(m)
                    if matches!(ui.view, View::Diff { .. }) && ui.prompt.is_none() =>
                {
                    if let View::Diff { view, .. } = &mut ui.view {
                        dirty = view.on_mouse(m);
                    }
                }
                TermEvent::Mouse(m) => {
                    if let Some(f) = wheel(p, data, ui, m.kind) {
                        flow = f;
                        dirty = true;
                    }
                }
                TermEvent::Resize(..) => dirty = true,
                _ => {}
            }
        }
        match flow {
            Flow::Quit => return Ok(Exit::Quit),
            Flow::Restart => {
                let _ = tx.send(Cmd::Restart);
            }
            Flow::Refresh => {
                // Team actions (agentcmd / rename / relayout) print to
                // stdout under the board: repaint everything next frame.
                term.clear()?;
                let _ = tx.send(Cmd::Refresh);
            }
            Flow::Continue => {}
        }
        // A failing read retries every tick (~250ms), not once a second.
        if dirty || ui.read_error.is_some() || last_read.elapsed() >= Duration::from_secs(1) {
            reload(&mut note, ui, data, read(ui));
            last_read = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::collections::HashSet;

    const NOW: i64 = 1_800_000_000;

    /// A failed read (here: a task status this build cannot read, as when
    /// an old board met `cancelled`) keeps the board alive, logs it once and
    /// keeps it in the header until a read succeeds.
    #[test]
    fn a_failed_read_does_not_end_the_board() {
        let mut ui = Ui::default();
        let mut log = Vec::new();
        let mut note = |s: String| log.push(s);
        let bad = || -> anyhow::Result<u8> { anyhow::bail!("unknown task status \"cancelled\"") };
        assert_eq!(survive(&mut note, &mut ui, "read", bad()), None);
        assert_eq!(survive(&mut note, &mut ui, "read", bad()), None);
        let st = Status::new();
        let (text, urgent) = alert(&st, ui.read_error.as_deref(), Duration::from_secs(2)).unwrap();
        assert!(text.contains("board read failed (retrying)"));
        assert!(urgent);
        assert_eq!(survive(&mut note, &mut ui, "read", Ok(7)), Some(7));
        assert!(ui.read_error.is_none());
        assert_eq!(log.iter().filter(|l| l.contains("cancelled")).count(), 1);
    }

    /// ui_loop re-enters event_loop after a failed re-exec: a ledger read
    /// that fails then (or on the very first frame) must not return an
    /// error (that closed the board's pane). The board shows the empty
    /// state with the error in the header, retries, and shows the data
    /// once a read succeeds.
    #[test]
    fn a_failed_first_read_keeps_the_board_and_retries() {
        let mut ui = Ui::default();
        let mut log = Vec::new();
        let mut note = |s: String| log.push(s);
        let mut d = data();
        d.snap.tasks.clear();
        d.snap.agents.clear();
        let mut shown = d;
        let st = Status::new();
        for _ in 0..3 {
            reload(
                &mut note,
                &mut ui,
                &mut shown,
                Err(anyhow::anyhow!("database is locked")),
            );
            assert!(
                ui.read_error.is_some(),
                "a failed read is retried every tick"
            );
        }
        assert!(shown.snap.tasks.is_empty());
        assert!(ui.sel.is_none());
        ui.alert = alert(&st, ui.read_error.as_deref(), Duration::from_secs(2));
        let out = render(&shown, &ui, 140, 30);
        assert!(out.contains("board read failed (retrying)"), "{out}");
        assert!(out.contains("database is locked"), "{out}");
        // The next tick reads fine: the board shows the data.
        reload(&mut note, &mut ui, &mut shown, Ok(data()));
        assert!(ui.read_error.is_none());
        assert!(!shown.snap.tasks.is_empty());
        assert!(ui.sel.is_some(), "the selection is pinned once tasks show");
        ui.alert = alert(&st, ui.read_error.as_deref(), Duration::from_secs(2));
        let out = render(&shown, &ui, 140, 30);
        assert!(!out.contains("read failed"), "{out}");
        assert!(out.contains("Todo store"), "{out}");
        // A later failure keeps the last-known data on screen.
        reload(
            &mut note,
            &mut ui,
            &mut shown,
            Err(anyhow::anyhow!("database is locked")),
        );
        assert!(!shown.snap.tasks.is_empty());
        drop(note);
        assert_eq!(log.iter().filter(|l| l.contains("locked")).count(), 2);
    }

    fn no_self_watch() -> crate::restale::SelfWatch {
        crate::restale::SelfWatch::at("/nonexistent/jonggrang".into(), None)
    }

    /// The freeze seen on a long-running board: rounds ran on the drawing
    /// thread, so a terminal write that blocked (pane output not drained)
    /// stopped every round, silently. Rounds now run on their own thread:
    /// here the "terminal side" never reads the status at all, and rounds
    /// (all-done or not) keep coming.
    #[test]
    fn rounds_keep_running_while_the_terminal_is_blocked() {
        let status = Mutex::new(Status::new());
        let (tx, rx) = mpsc::channel();
        let mut engine = Engine::new(false);
        let mut me = no_self_watch();
        let calls = std::sync::atomic::AtomicU32::new(0);
        std::thread::scope(|s| {
            let st = &status;
            let calls = &calls;
            s.spawn(move || {
                let mut tick = |_: &mut Engine| {
                    let n = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if n == 1 {
                        anyhow::bail!("ledger locked");
                    }
                    Ok(crate::engine::Round {
                        live: HashMap::new(),
                        candi: false,
                    })
                };
                ticker(
                    rx,
                    st,
                    Duration::from_millis(10),
                    &mut engine,
                    &mut tick,
                    &mut me,
                    &|| true,
                );
            });
            let t0 = Instant::now();
            while lock(&status).rounds < 4 && t0.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            tx.send(Cmd::Stop).unwrap();
        });
        let st = lock(&status);
        assert!(st.rounds >= 4, "rounds: {}", st.rounds);
        // The failed round was logged once and cleared by the next good one.
        assert!(st.error.is_none());
        assert_eq!(
            st.log
                .iter()
                .filter(|(_, l)| l.contains("ledger locked"))
                .count(),
            1
        );
    }

    /// A failing round shows in the header (red) instead of only a flash;
    /// rounds that stop coming say so too.
    #[test]
    fn round_errors_and_stalls_show_in_the_header() {
        let i = Duration::from_secs(2);
        let mut st = Status::new();
        assert_eq!(alert(&st, None, i), None);
        st.error = Some("board round failed (retrying): boom".into());
        assert!(alert(&st, None, i).unwrap().1);
        st.error = None;
        st.last_round = Instant::now() - Duration::from_secs(90);
        let (t, urgent) = alert(&st, None, i).unwrap();
        assert!(t.contains("stalled for 9"), "{t}");
        assert!(urgent);
        st.last_round = Instant::now();
        st.notice = Some(crate::restale::SELF_NOTICE.into());
        assert!(!alert(&st, None, i).unwrap().1);
        // The header draws it.
        let mut term = Terminal::new(TestBackend::new(140, 30)).unwrap();
        let ui = Ui {
            alert: alert(&st, None, i),
            ..Ui::default()
        };
        term.draw(|f| draw(f, &data(), &ui)).unwrap();
        let buf = format!("{:?}", term.backend().buffer());
        assert!(buf.contains("press R to restart the board"));
    }

    /// `R` (or a new build) pauses rounds until the terminal side re-execs;
    /// a failed exec resumes them with the notice.
    #[test]
    fn restart_pauses_rounds_and_a_failed_exec_resumes_them() {
        let status = Mutex::new(Status::new());
        let (tx, rx) = mpsc::channel();
        let mut engine = Engine::new(false);
        let mut me = no_self_watch();
        std::thread::scope(|s| {
            let st = &status;
            s.spawn(move || {
                let mut tick = |_: &mut Engine| {
                    Ok(crate::engine::Round {
                        live: HashMap::new(),
                        candi: true,
                    })
                };
                ticker(
                    rx,
                    st,
                    Duration::from_millis(5),
                    &mut engine,
                    &mut tick,
                    &mut me,
                    &|| true,
                );
            });
            let wait = |f: &dyn Fn(&Status) -> bool| {
                let t0 = Instant::now();
                while !f(&lock(&status)) && t0.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(2));
                }
            };
            wait(&|s| s.rounds >= 1);
            tx.send(Cmd::Restart).unwrap();
            wait(&|s| s.reexec);
            let paused_at = lock(&status).rounds;
            std::thread::sleep(Duration::from_millis(40));
            assert_eq!(lock(&status).rounds, paused_at, "no rounds while paused");
            lock(&status).reexec = false;
            tx.send(Cmd::ExecFailed(std::io::Error::other("ENOENT")))
                .unwrap();
            wait(&|s| s.rounds > paused_at + 1);
            assert!(lock(&status)
                .notice
                .as_deref()
                .unwrap()
                .contains("restart failed: ENOENT"));
            tx.send(Cmd::Stop).unwrap();
        });
    }

    fn task(id: &str, title: &str, status: TaskStatus, who: Option<&str>, deps: &[&str]) -> Task {
        Task {
            id: id.into(),
            title: title.into(),
            goal: format!("Implement {title} with tests."),
            role: Role::Worker,
            paths: vec![format!("src/{id}/**"), format!("test/{id}/**")],
            deps: deps.iter().map(|d| d.to_string()).collect(),
            agent: None,
            profile: None,
            graph: None,
            accept: Some(format!("cargo test {id}")),
            preview: None,
            reviews: None,
            status,
            assignee: who.map(str::to_string),
            note: None,
            created_at: NOW - 3600,
            updated_at: NOW - 120,
        }
    }

    fn agent(name: &str, kind: &str, status: &str, ctx: Option<f32>, pane: &str) -> AgentInfo {
        AgentInfo {
            id: name.into(),
            name: name.into(),
            aliases: vec![],
            role: if name == "lead" {
                Role::Lead
            } else {
                Role::Worker
            },
            kind: kind.into(),
            pane_id: Some(pane.into()),
            status: status.into(),
            context_used: ctx,
            last_seen: NOW - 15,
        }
    }

    fn data() -> Data {
        let mut review = task(
            "t4",
            "Validation errors as JSON",
            TaskStatus::Review,
            None,
            &["t1"],
        );
        review.note = Some(
            "running 3 tests\ntest todos::rejects_empty ... FAILED\nexpected 422, got 200".into(),
        );
        let mut done = task("t1", "Todo store", TaskStatus::Done, Some("worker-1"), &[]);
        done.note = Some("4f2a9c1".into());
        // Passed its gate while a reviewer is live: committed, awaiting review.
        let mut approval = task(
            "t7",
            "OpenAPI schema of the API",
            TaskStatus::Approval,
            Some("worker-2"),
            &["t2"],
        );
        approval.note = Some("9c1d2e3f".into());
        let tasks = vec![
            task(
                "t2",
                "GET /todos endpoint",
                TaskStatus::Running,
                Some("worker-1"),
                &["t1"],
            ),
            task(
                "t3",
                "POST /todos with validation",
                TaskStatus::Claimed,
                Some("worker-2"),
                &["t1"],
            ),
            review,
            approval,
            task(
                "t5",
                "Pagination and filtering of the list",
                TaskStatus::Queued,
                None,
                &["t2", "t3"],
            ),
            task("t6", "README usage section", TaskStatus::Queued, None, &[]),
            done,
        ];
        let ready: HashSet<String> = ["t6".to_string()].into();
        let leases = vec![
            Lease {
                glob: "src/t2/**".into(),
                task_id: "t2".into(),
                holder: "worker-1".into(),
                acquired_at: NOW - 100,
            },
            Lease {
                glob: "test/t2/**".into(),
                task_id: "t2".into(),
                holder: "worker-1".into(),
                acquired_at: NOW - 100,
            },
        ];
        let ev = |seq: i64,
                  ago: i64,
                  kind: &str,
                  task: Option<&str>,
                  agent: Option<&str>,
                  data: serde_json::Value| Event {
            seq,
            at: NOW - ago,
            kind: kind.into(),
            task_id: task.map(str::to_string),
            agent: agent.map(str::to_string),
            data,
        };
        let events = vec![
            ev(
                1,
                900,
                "task.done",
                Some("t1"),
                Some("worker-1"),
                serde_json::json!({"commit": "4f2a9c1"}),
            ),
            ev(
                2,
                600,
                "task.claimed",
                Some("t2"),
                Some("worker-1"),
                serde_json::json!({}),
            ),
            ev(
                3,
                400,
                "task.review",
                Some("t4"),
                Some("worker-2"),
                serde_json::json!({"from": "running"}),
            ),
            ev(
                4,
                300,
                "task.claimed",
                Some("t3"),
                Some("worker-2"),
                serde_json::json!({}),
            ),
            ev(
                5,
                60,
                "link.sent",
                None,
                Some("worker-2"),
                serde_json::json!({"to": "worker-1", "message_id": 1}),
            ),
            ev(
                6,
                30,
                "task.approval",
                Some("t7"),
                Some("worker-2"),
                serde_json::json!({"commit": "9c1d2e3f"}),
            ),
        ];
        let msg = |id: i64, from: &str, to: &str, body: &str, read: bool| Message {
            id,
            from: from.into(),
            to: to.into(),
            body: body.into(),
            at: NOW - 60 * (5 - id),
            read,
        };
        Data {
            project: "todo-api".into(),
            root: "/work/todo-api".into(),
            snap: Snapshot {
                tasks,
                ready,
                waits_lease: Default::default(),
                agents: vec![
                    agent("lead", "claude", "idle", Some(0.21), "w1-p1"),
                    agent("worker-1", "claude", "working", Some(0.47), "w1-p3"),
                    agent("worker-2", "pi", "working", Some(0.88), "w1-p4"),
                    {
                        let mut checker = agent("checker", "pi", "idle", Some(0.12), "w1-p5");
                        checker.role = Role::Reviewer;
                        checker
                    },
                ],
                leases,
                events,
                models: Default::default(),
                lanes: Default::default(),
                waits: vec![],
                hidden: HashSet::new(),
                summary: None,
                stuck: HashMap::new(),
                context_budget: jg_hook::DEFAULT_CONTEXT_BUDGET,
                budgets: HashMap::new(),
                usage: HashMap::from([
                    (
                        "worker-1".to_string(),
                        Usage {
                            input: 1_200,
                            output: 48_000,
                            cache_read: 1_100_000,
                            cache_write: 90_000,
                            cost_usd: None,
                        },
                    ),
                    (
                        "worker-2".to_string(),
                        Usage {
                            input: 310_000,
                            output: 22_000,
                            cost_usd: Some(0.84),
                            ..Default::default()
                        },
                    ),
                ]),
            },
            live: HashMap::from([("lead".to_string(), "idle".to_string())]),
            exited: Default::default(),
            messages: vec![
                msg(
                    1,
                    "lead",
                    "worker-1",
                    "Use the shared Todo type from t1.",
                    true,
                ),
                msg(
                    2,
                    "worker-2",
                    "worker-1",
                    "I need src/t2/types.rs too: can you export Todo?",
                    false,
                ),
            ],
            log: vec![(NOW - 30, "nudged worker-2 toward t3".into())],
            candi: true,
            now: NOW,
            touched: vec!["src/t2/list.rs".into(), "test/t2/list.rs".into()],
            claims: vec![ReviewClaim {
                task_id: "t7".into(),
                reviewer: "checker".into(),
                since: NOW - 120,
                lane: "code".into(),
            }],
            peers: None,
        }
    }

    /// Render to plain text (one line per row, trailing spaces trimmed).
    fn render(d: &Data, ui: &Ui, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, d, ui)).unwrap();
        let buf = t.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..h {
            let mut line = String::new();
            for x in 0..w {
                line.push_str(buf[(x, y)].symbol());
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// Compare with `src/snapshots/<name>.txt`; `UPDATE_SNAPSHOTS=1` (or a
    /// missing file) writes it.
    fn snapshot(name: &str, got: &str) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/snapshots")
            .join(format!("{name}.txt"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, got).unwrap();
            return;
        }
        let want = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            got, want,
            "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
        );
    }

    /// A cancelled task: ⊘ in the list, its reason under it when selected,
    /// and progress counting it as finished.
    #[test]
    fn board_with_a_cancelled_task() {
        let mut d = data();
        let t6 = d.snap.tasks.iter_mut().find(|t| t.id == "t6").unwrap();
        t6.status = TaskStatus::Cancelled;
        t6.note = Some("covered by t5".into());
        let ui = Ui {
            sel: Some("t6".into()),
            ..Ui::default()
        };
        let out = render(&d, &ui, 60, 34);
        snapshot("board_cancelled_60", &out);
        assert!(widest(&out) <= 60);
        for want in ["⊘ t6", "2/7 (1 cancelled)", "⊘ cancelled: covered by t5"] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
    }

    fn widest(s: &str) -> usize {
        s.lines().map(|l| l.chars().count()).max().unwrap_or(0)
    }

    #[test]
    fn board_at_60_cols() {
        let d = data();
        let ui = Ui {
            sel: Some("t4".into()),
            ..Ui::default()
        };
        let out = render(&d, &ui, 60, 34);
        snapshot("board_60", &out);
        assert!(widest(&out) <= 60);
        for want in [
            "JONGGRANG",
            "todo-api",
            "── TASKS",
            "◐ t2",
            "● t3",
            "✖ t4",
            "◇ t7",
            "○ t5",
            "✔ t1",
            "worker-1",
            "── AGENTS",
            "── LINK",
            "1 unread",
            "── RECENT",
            "↳ expected 422, got 200",
            "j/k",
            "quit",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        // No detail panel on narrow panes.
        assert!(!out.contains("╭"), "{out}");
        // The hint bar is the last line(s).
        assert!(out.trim_end().lines().last().unwrap().contains("quit"));
    }

    #[test]
    fn board_at_140_cols() {
        let d = data();
        let ui = Ui::default();
        let out = render(&d, &ui, 140, 34);
        snapshot("board_140", &out);
        assert!(widest(&out) <= 140);
        for want in [
            "╭",
            "t2 · GET /todos endpoint",
            "goal",
            "Implement GET /todos endpoint",
            "2 held",
            "touched",
            "src/t2/list.rs",
            "cargo test t2",
            "a add",
            "x stop",
            "n ren",
            "y lay",
            "1 running",
            "1 attention",
            "◇ 1 approval",
            "◇ t7  OpenAPI schema",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
    }

    /// A task that passed its gate while a reviewer is live waits in
    /// `approval`: counted in the header, and its panel shows the commit and
    /// who reviews it (or that nobody has claimed it yet). The help explains
    /// the glyph.
    #[test]
    fn approval_task_shows_the_review_state() {
        let mut d = data();
        let ui = |sel: &str, view: View| Ui {
            sel: Some(sel.into()),
            view,
            ..Ui::default()
        };
        let wide = render(&d, &ui("t7", View::Board), 140, 34);
        for want in [
            "◇ 1 approval",
            "◇ t7  OpenAPI schema",
            "commit",
            "9c1d2e3f",
            "review",
            "checker, reviewing since 2m",
        ] {
            assert!(wide.contains(want), "missing {want:?}:\n{wide}");
        }
        let narrow = render(&d, &ui("t7", View::Board), 60, 34);
        assert!(
            narrow.contains("◇ awaiting review (checker, 2m)"),
            "{narrow}"
        );
        // Not claimed yet: the board says reviewers are being prompted.
        d.claims.clear();
        let narrow = render(&d, &ui("t7", View::Board), 60, 34);
        assert!(narrow.contains("◇ awaiting review (unclaimed)"), "{narrow}");
        let wide = render(&d, &ui("t7", View::Board), 140, 34);
        assert!(
            wide.contains("unclaimed: idle reviewers are prompted"),
            "{wide}"
        );
        let help = render(&d, &ui("t7", View::Help), 100, 40);
        for want in ["◔ waiting", "◇ awaiting review", "✖ review/blocked"] {
            assert!(help.contains(want), "missing {want:?}:\n{help}");
        }
    }

    /// Long ids (named tasks) widen the id column up to a cap; titles stay
    /// aligned and the board still fits 60 columns.
    fn long_id_data() -> Data {
        let mut d = data();
        for (old, new) in [
            ("t2", "memory-bash-guard"),
            ("t3", "task-list-columns"),
            ("t6", "an-id-that-is-far-too-long-to-show"),
        ] {
            let t = d.snap.tasks.iter_mut().find(|t| t.id == old).unwrap();
            t.id = new.into();
        }
        d
    }

    #[test]
    fn board_with_long_ids() {
        let d = long_id_data();
        let ui = Ui {
            sel: Some("t4".into()),
            ..Ui::default()
        };
        for (w, name) in [(60u16, "board_long_ids_60"), (140, "board_long_ids_140")] {
            let out = render(&d, &ui, w, 34);
            snapshot(name, &out);
            assert!(widest(&out) <= w as usize, "{out}");
            // Titles start in one column whatever the id length.
            // The task row: its glyph is in column 1 (after the marker).
            let col = |glyph: &str, s: &str| {
                let l = out
                    .lines()
                    .find(|l| l.chars().nth(1) == glyph.chars().next() && l.contains(s))
                    .unwrap_or_else(|| panic!("{s}:\n{out}"));
                l[..l.find(s).unwrap()].chars().count()
            };
            let c = col("✔", "Todo store");
            assert_eq!(col("✖", "Validation errors"), c, "{out}");
            assert_eq!(col("○", "Pagination"), c, "{out}");
            assert_eq!(col("○", "README"), c, "{out}");
        }
    }

    /// t3 waits on t2: `⏳t2` in the list, the wait in the detail panel /
    /// strip, a waiting count in the header. A wait cycle shows a red banner.
    fn waiting_data() -> Data {
        let mut d = data();
        let t3 = d.snap.tasks.iter_mut().find(|t| t.id == "t3").unwrap();
        t3.status = TaskStatus::Waiting;
        d.snap.waits = vec![Wait {
            task_id: "t3".into(),
            agent: "worker-2".into(),
            on_task: Some("t2".into()),
            on_path: None,
            reason: "needs the Todo type".into(),
            since: NOW - 180,
            on_status: Some(TaskStatus::Running),
        }];
        d
    }

    #[test]
    fn board_with_a_waiting_task() {
        let d = waiting_data();
        let ui = Ui {
            sel: Some("t3".into()),
            ..Ui::default()
        };
        let out = render(&d, &ui, 60, 34);
        snapshot("board_wait_60", &out);
        assert!(widest(&out) <= 60, "{out}");
        // `render` shows the second cell of the wide ⏳ as a space.
        for want in [
            "◔ t3",
            "⏳ t2 POST",
            "⏳  waiting on t2 (needs the Todo type) since 3m",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        let out = render(&d, &ui, 140, 34);
        snapshot("board_wait_140", &out);
        assert!(widest(&out) <= 140, "{out}");
        for want in [
            "◔ 1 waiting",
            "◔ waiting",
            "⏳  waiting on t2 (needs the Todo type) since 3m",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        assert!(!out.contains("deadlock"), "{out}");
    }

    /// A dep-ready task another task's lease blocks is not shown as ready:
    /// the list names the holder before the title, the detail says why.
    #[test]
    fn board_with_a_lease_blocked_task() {
        let mut d = data();
        let t6 = d.snap.tasks.iter().find(|t| t.id == "t6").unwrap();
        assert_eq!(t6.status, TaskStatus::Queued);
        d.snap.ready.remove("t6");
        d.snap.waits_lease.insert("t6".into(), "t2".into());
        let ui = Ui {
            sel: Some("t6".into()),
            ..Ui::default()
        };
        let out = render(&d, &ui, 140, 34);
        assert!(widest(&out) <= 140, "{out}");
        for want in ["lease:t2 ", "(waits lease: t2)"] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        assert!(!out.contains("(ready)"), "{out}");
    }

    #[test]
    fn exited_agent_row_says_so_with_the_restart_hint() {
        let mut d = data();
        d.exited.insert("lead".into());
        // Its tokens, usage and last seen make room for the hint.
        let out = render(&d, &Ui::default(), 99, 40);
        let row = out
            .lines()
            .find(|l| l.contains("lead") && l.contains("claude"))
            .unwrap_or_else(|| panic!("{out}"));
        assert!(row.contains("exited"), "{row}");
        assert!(
            row.contains("right-click its pane, Restart pane, or"),
            "{row}"
        );
        assert_eq!(
            exited_hint("lead"),
            "  right-click its pane, Restart pane, or `jonggrang agent restart lead`"
        );
        // Only the exited one.
        assert_eq!(out.matches("exited").count(), 1, "{out}");
    }

    #[test]
    fn deadlock_banner() {
        let mut d = waiting_data();
        // t2 waits on t3 as well: a cycle.
        let t2 = d.snap.tasks.iter_mut().find(|t| t.id == "t2").unwrap();
        t2.status = TaskStatus::Waiting;
        d.snap.waits.push(Wait {
            task_id: "t2".into(),
            agent: "worker-1".into(),
            on_task: Some("t3".into()),
            on_path: None,
            reason: String::new(),
            since: NOW - 60,
            on_status: Some(TaskStatus::Waiting),
        });
        let out = render(&d, &Ui::default(), 60, 34);
        assert!(out.contains("⚠ deadlock t3 → t2 → t3"), "{out}");
        assert!(widest(&out) <= 60, "{out}");
        // Broken by the engine: the event keeps the banner up for a while.
        let mut d = waiting_data();
        d.snap.events.push(Event {
            seq: 9,
            at: NOW - 30,
            kind: "task.deadlock".into(),
            task_id: Some("t2".into()),
            agent: Some("worker-1".into()),
            data: serde_json::json!({"cycle": ["t3", "t2", "t3"], "woke": "t2"}),
        });
        let out = render(&d, &Ui::default(), 140, 34);
        assert!(out.contains("⚠ deadlock t3 → t2 → t3 · woke t2"), "{out}");
        d.now = NOW + board::DEADLOCK_SHOW_SECS;
        let out = render(&d, &Ui::default(), 140, 34);
        assert!(!out.contains("⚠ deadlock"), "{out}");
    }

    #[test]
    fn local_mcp_calls_show_in_recent_and_agents() {
        let mut d = data();
        d.snap.events.push(Event {
            seq: 10,
            at: NOW - 5,
            kind: jg_hook::localmcp::CALL_EVENT.into(),
            task_id: Some("t2".into()),
            agent: Some("worker-1".into()),
            data: jg_hook::localmcp::event_data("chrome", "navigate", r#"{"url":"https://x"}"#),
        });
        let out = render(&d, &Ui::default(), 220, 40);
        assert!(out.contains("worker-1 → local-chrome.navigate"), "{out}");
        assert!(out.contains("→ local-chrome.navigate"), "{out}");
        // Old calls leave the agents view (RECENT keeps them).
        d.now = NOW + LOCAL_MCP_RECENT_SECS;
        assert_eq!(local_mcp_recent(&d, "worker-1"), None);
        d.now = NOW;
        assert!(local_mcp_recent(&d, "worker-1").is_some());
        assert_eq!(local_mcp_recent(&d, "worker-2"), None);
    }

    /// The agent forms draw over the board at 60 columns; the selected
    /// agent is marked ▸.
    #[test]
    fn agent_prompts_fit_60_cols() {
        let d = data();
        for (prompt, want) in [
            (
                Prompt::Add {
                    role: 1,
                    harness: 1,
                    name: String::new(),
                    tab: 0,
                    field: 2,
                },
                vec!["reviewer", "pi", "> name", "(next worker-N)"],
            ),
            (
                Prompt::Rename {
                    who: "worker-1".into(),
                    buf: "alice".into(),
                },
                vec!["rename worker-1", "alice_"],
            ),
            (
                Prompt::Stop {
                    who: "worker-2".into(),
                },
                vec!["stop worker-2?", "y stops"],
            ),
            (
                Prompt::Menu {
                    who: "worker-1".into(),
                    sel: 0,
                    hidden: false,
                },
                vec!["> Hide pane", "Focus pane", "Rename", "Stop", "Add worker"],
            ),
        ] {
            let ui = Ui {
                agent_sel: 1,
                prompt: Some(prompt),
                ..Ui::default()
            };
            let out = render(&d, &ui, 60, 34);
            assert!(widest(&out) <= 60, "{out}");
            for w in want {
                assert!(out.contains(w), "missing {w:?}:\n{out}");
            }
        }
        let out = render(
            &d,
            &Ui {
                agent_sel: 1,
                ..Ui::default()
            },
            60,
            34,
        );
        assert!(out.contains(" ▸ worker-1"), "{out}");
    }

    #[test]
    fn add_form_fields_wrap_both_ways() {
        let tabs = vec!["team".to_string(), "review".to_string()];
        let (mut role, mut harness, mut tab) = (0, 0, 0);
        cycle_add(&mut role, &mut harness, &mut tab, 0, &tabs, -1);
        assert_eq!(role, 1);
        // A full lap over the available harnesses wraps back to the first.
        for _ in 0..jg_hook::harness::KINDS.len() {
            cycle_add(&mut role, &mut harness, &mut tab, 1, &tabs, 1);
        }
        assert_eq!(harness, 0);
        cycle_add(&mut role, &mut harness, &mut tab, 1, &tabs, -1);
        assert_eq!(harness, jg_hook::harness::KINDS.len() - 1);
        cycle_add(&mut role, &mut harness, &mut tab, 1, &tabs, 1);
        cycle_add(&mut role, &mut harness, &mut tab, 3, &tabs, 1);
        assert_eq!(tab, 1);
        // The name field ignores left/right.
        cycle_add(&mut role, &mut harness, &mut tab, 2, &tabs, 1);
        assert_eq!((role, harness, tab), (1, 0, 1));
    }

    #[test]
    fn all_done_banner_and_help_and_diff() {
        let mut d = data();
        for t in &mut d.snap.tasks {
            t.status = TaskStatus::Done;
        }
        let out = render(&d, &Ui::default(), 60, 30);
        assert!(out.contains("✔ all done · 7 task(s)"), "{out}");
        let ui = Ui {
            view: View::Help,
            ..Ui::default()
        };
        let out = render(&d, &ui, 60, 30);
        assert!(out.contains("jump to the worker's pane"), "{out}");
        let mut ui = Ui {
            view: View::Diff {
                task: "t2".into(),
                view: Box::new(DiffView::parse(
                    "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n",
                )),
            },
            ..Ui::default()
        };
        prepare(&mut ui, Rect::new(0, 0, 60, 12));
        let out = render(&d, &ui, 60, 12);
        assert!(out.contains("DIFF  t2 · GET /todos endpoint"), "{out}");
        assert!(out.contains("+1 −1"), "{out}");
        assert!(out.contains("+ new") && out.contains("Esc back"), "{out}");
    }

    #[test]
    fn session_summary_banner_replaces_all_done_until_dismissed() {
        let mut d = data();
        for t in &mut d.snap.tasks {
            t.status = TaskStatus::Done;
        }
        d.snap.summary = Some((
            ".jonggrang/reports/20261225-070000.md".into(),
            "7 done · 5 commits · 2h07m".into(),
        ));
        let out = render(&d, &Ui::default(), 120, 30);
        assert!(
            out.contains(
                "✔ 7 done · 5 commits · 2h07m · .jonggrang/reports/20261225-070000.md · s dismiss"
            ),
            "{out}"
        );
        assert!(!out.contains("all done · 7 task(s)"), "{out}");
        // Dismissed (the snapshot has no open summary): the plain banner.
        d.snap.summary = None;
        let out = render(&d, &Ui::default(), 120, 30);
        assert!(out.contains("✔ all done · 7 task(s)"), "{out}");
    }

    #[test]
    fn memory_view_lists_nodes_and_shows_one() {
        let d = data();
        let node = |n: u64, kind: &str, title: &str| MemNode {
            id: jg_core::memory::ulid_from(1_700_000_000_000 + n, n as u128),
            kind: kind.into(),
            title: title.into(),
            about: vec!["src/todos/**".into()],
            by: MemBy {
                agent: Some("worker-1".into()),
                task: Some("t3".into()),
                branch: Some("main".into()),
            },
            created: "2026-12-22T00:00:00Z".into(),
            body: "Use SQLite.\nWhy: one file.".into(),
            ..Default::default()
        };
        let nodes = vec![
            node(2, "gotcha", "IDs are strings"),
            node(1, "decision", "Todos live in SQLite"),
        ];
        let ui = Ui {
            view: View::Memory {
                nodes: nodes.clone(),
                sel: 1,
            },
            ..Ui::default()
        };
        let out = render(&d, &ui, 100, 8);
        assert!(out.starts_with(" MEMORY   2 current node(s)"), "{out}");
        assert!(out.contains("▲ gotcha     IDs are strings"), "{out}");
        assert!(out.contains("◆ decision   Todos live in SQLite"), "{out}");
        assert!(
            out.contains("src/todos/**") && out.contains("worker-1 · t3"),
            "{out}"
        );
        assert!(out.contains("⏎ show node"), "{out}");
        let narrow = render(&d, &ui, 60, 8);
        assert!(widest(&narrow) <= 60, "{narrow}");
        let ui = Ui {
            view: View::MemNode {
                nodes,
                sel: 1,
                scroll: 0,
            },
            ..Ui::default()
        };
        let out = render(&d, &ui, 100, 12);
        assert!(out.contains("◆ decision Todos live in SQLite"), "{out}");
        assert!(out.contains("worker-1 · t3 · main"), "{out}");
        assert!(out.contains(" Why: one file."), "{out}");
    }

    #[test]
    fn memory_body_wraps() {
        let w = wrap_words("aaa bbb ccc ddddddddddddd e", 7);
        assert_eq!(w, ["aaa bbb", "ccc", "ddddddd", "dddddd", "e"]);
        assert!(w.iter().all(|l| l.chars().count() <= 7));
        assert_eq!(wrap_words("", 5), [""]);
    }

    #[test]
    fn hidden_agent_is_dimmed_with_a_marker() {
        let mut d = data();
        d.snap.hidden.insert("worker-2".into());
        let out = render(&d, &Ui::default(), 60, 34);
        snapshot("board_hidden_60", &out);
        assert!(out.contains("\u{25cc} worker-2"), "{out}");
        assert!(out.contains("hidden"), "{out}");
        assert!(widest(&out) <= 60, "{out}");
    }

    #[test]
    fn mouse_wheel_scrolls_the_task_list() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let d = data();
        let mut ui = Ui::default();
        assert_eq!(selected(&d, &ui), Some(0));
        for _ in 0..3 {
            assert!(wheel(&p, &d, &mut ui, MouseEventKind::ScrollDown).is_some());
        }
        assert_eq!(selected(&d, &ui), Some(3));
        wheel(&p, &d, &mut ui, MouseEventKind::ScrollUp);
        assert_eq!(selected(&d, &ui), Some(2));
        // Not a wheel event: nothing happens.
        assert!(wheel(&p, &d, &mut ui, MouseEventKind::Moved).is_none());
        assert_eq!(selected(&d, &ui), Some(2));
        // Help stays open: the wheel does not act as a key there.
        ui.view = View::Help;
        assert!(wheel(&p, &d, &mut ui, MouseEventKind::ScrollDown).is_none());
        assert_eq!(ui.view, View::Help);
        // The diff view scrolls.
        let text: String = std::iter::once("--- a/x\n+++ b/x\n@@ -1,50 +1,50 @@\n".to_string())
            .chain((0..50).map(|i| format!(" line {i}\n")))
            .collect();
        ui.view = View::Diff {
            task: "t2".into(),
            view: Box::new(DiffView::parse(&text)),
        };
        prepare(&mut ui, Rect::new(0, 0, 60, 20));
        wheel(&p, &d, &mut ui, MouseEventKind::ScrollDown);
        assert!(
            matches!(&ui.view, View::Diff { view, .. } if view.scroll == 1),
            "{:?}",
            ui.view
        );
    }

    #[test]
    fn menu_key_opens_and_moves() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let d = data();
        let mut ui = Ui {
            agent_sel: 1,
            ..Ui::default()
        };
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        handle_key(&p, &d, &mut ui, key('o'));
        match &ui.prompt {
            Some(Prompt::Menu { who, sel, hidden }) => {
                assert_eq!((who.as_str(), *sel, *hidden), ("worker-1", 0, false));
            }
            other => panic!("menu not open: {other:?}"),
        }
        handle_key(&p, &d, &mut ui, key('j'));
        match &ui.prompt {
            Some(Prompt::Menu { sel: 1, .. }) => {}
            other => panic!("j did not move the menu: {other:?}"),
        }
        handle_key(&p, &d, &mut ui, key('k'));
        match &ui.prompt {
            Some(Prompt::Menu { sel: 0, .. }) => {}
            other => panic!("k did not move the menu: {other:?}"),
        }
        handle_key(&p, &d, &mut ui, key('3'));
        assert!(
            matches!(&ui.prompt, Some(Prompt::Rename { who, .. }) if who == "worker-1"),
            "{:?}",
            ui.prompt
        );
        let area = Rect::new(0, 0, 60, 34);
        let mut found = None;
        for row in 0..34 {
            if let Some(i) = agent_at(area, &d, Some(3), 2, row) {
                found = Some(i);
                break;
            }
        }
        assert_eq!(found, Some(0), "right-click should land on an agent row");
    }

    /// Phone portrait (46x30, compact mode in a phone terminal): nothing
    /// overflows, agent rows keep a gap between columns, and the help and
    /// the agent prompts show every line.
    #[test]
    fn board_at_phone_size() {
        let d = data();
        let ui = Ui {
            sel: Some("t4".into()),
            ..Ui::default()
        };
        let out = render(&d, &ui, 46, 30);
        snapshot("board_46", &out);
        assert!(widest(&out) <= 46, "{out}");
        for want in [
            "── TASKS",
            "✖ t4  Validation errors",
            "── AGENTS",
            " ● worker-1 working t2 ",
            "── LINK",
            "── RECENT",
            "q quit",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        let help = render(
            &d,
            &Ui {
                view: View::Help,
                ..Ui::default()
            },
            46,
            30,
        );
        assert!(widest(&help) <= 46, "{help}");
        for want in ["select task", "q  Ctrl-C    quit", "any key closes"] {
            assert!(help.contains(want), "help missing {want:?}:\n{help}");
        }
        for (w, h) in [(46, 30), (54, 34), (100, 24)] {
            let add = render(
                &d,
                &Ui {
                    prompt: Some(Prompt::Add {
                        role: 0,
                        harness: 0,
                        name: String::new(),
                        tab: 0,
                        field: 0,
                    }),
                    ..Ui::default()
                },
                w,
                h,
            );
            assert!(widest(&add) <= w as usize, "{add}");
            assert!(add.contains("cancels"), "{w}x{h}:\n{add}");
        }
        // Landscape: the status counts drop their labels rather than run off.
        let land = render(&d, &ui, 100, 24);
        assert!(widest(&land) <= 100, "{land}");
        assert!(land.contains("✔ 1  ◐ 1"), "{land}");
        // A short landscape pane (sidebar beside it): the task list gets
        // the room, link and recent shrink to a line each.
        let land = render(&d, &ui, 96, 24);
        assert!(land.contains("○ t6"), "{land}");
        assert!(land.contains("── RECENT"), "{land}");
    }

    /// `[board.keys]`: a rebound key works and shows in the hint bar and
    /// help; the old key does nothing.
    #[test]
    fn board_keys_rebind_quit_and_show_it() {
        use jg_view::keys::{set_thread_keymaps, Keymap, BOARD_ACTIONS, VIEWER_ACTIONS};
        let b = Keymap::from_config(
            "board",
            BOARD_ACTIONS,
            "[board.keys]\nquit = \"Q\"\nretry = [\"t\", \"T\"]\n",
        );
        assert!(b.problems.is_empty(), "{:?}", b.problems);
        set_thread_keymaps(b, Keymap::defaults("viewer", VIEWER_ACTIONS));
        let h = board_hints();
        assert!(h.contains(&("Q", "quit", "quit")), "{h:?}");
        assert!(h.contains(&("t/T", "retry", "retry")), "{h:?}");
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let d = data();
        let mut ui = Ui::default();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert!(matches!(
            handle_key(&p, &d, &mut ui, key('q')),
            Flow::Continue
        ));
        assert!(matches!(handle_key(&p, &d, &mut ui, key('Q')), Flow::Quit));
        set_thread_keymaps(
            Keymap::defaults("board", BOARD_ACTIONS),
            Keymap::defaults("viewer", VIEWER_ACTIONS),
        );
        assert_eq!(board_hints(), BOARD_HINTS.to_vec(), "defaults unchanged");
    }

    fn peers_data() -> peers::PeersData {
        use jg_core::peertask::{Offer, PeerTask};
        let pt = |dir: &str, id: &str, peer: &str, status: &str, title: &str| PeerTask {
            dir: dir.into(),
            peer: peer.repeat(8),
            peer_name: peer.into(),
            task_id: id.into(),
            local_id: if dir == "in" {
                format!("{id}-b")
            } else {
                String::new()
            },
            project: String::new(),
            offer: Offer {
                id: id.into(),
                title: title.into(),
                ..Offer::default()
            },
            status: status.into(),
            reason: if status == "refused" {
                "not here".into()
            } else {
                String::new()
            },
            result: None,
            last_sent: String::new(),
            by: "lead".into(),
            at: NOW - 600,
            updated: NOW - 120,
        };
        peers::PeersData {
            rows: vec![
                peers::PeerRow {
                    name: "bob".into(),
                    granted: "read-only".into(),
                    received: "control".into(),
                    scope: "api +agents / there: web +agents".into(),
                    transport: "iroh".into(),
                    online: "yes/iroh".into(),
                    state: "active".into(),
                    queued: 2,
                    expired: 1,
                    agents: Some("lead@bob (lead, idle), worker-1@bob (worker, busy)".into()),
                },
                peers::PeerRow {
                    name: "carol".into(),
                    scope: "-".into(),
                    transport: "lite".into(),
                    online: "no".into(),
                    state: "removing (revoke pending)".into(),
                    ..Default::default()
                },
            ],
            tasks: vec![
                pt("out", "users-schema", "bob", "running", "Users schema"),
                pt("in", "login", "bob", "accepted", "Login page"),
                pt("out", "deploy", "carol", "refused", "Deploy"),
            ],
            log: vec![
                (NOW - 300, "connect    bob (bbbbbbbb) peer".into()),
                (NOW - 60, "revoke     carol (cccccccc) peer".into()),
            ],
        }
    }

    /// The PEERS view: one row per peer (mode, transport, online, queued /
    /// expired, state, scope, shared agents), proxy tasks both ways, the
    /// peer log.
    #[test]
    fn peers_view_snapshot() {
        let mut d = data();
        d.peers = Some(std::sync::Arc::new(peers_data()));
        let ui = Ui {
            view: View::Peers { scroll: 0 },
            ..Ui::default()
        };
        let out = render(&d, &ui, 110, 24);
        for want in [
            "PEERS",
            "@bob",
            "read-only / control",
            "yes/iroh",
            "removing (revoke pending)",
            "api +agents / there: web +agents",
            "lead@bob (lead, idle)",
            "users-schema@bob",
            "from login@bob",
            "→ login-b",
            "(not here)",
            "PEER LOG",
            "revoke     carol",
        ] {
            assert!(out.contains(want), "missing {want:?}:\n{out}");
        }
        snapshot("board_peers_110", &out);
    }

    /// `p` and its hint exist only when this server has a peer; Esc goes
    /// back to the board.
    #[test]
    fn peers_key_only_with_peers() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        let mut d = data();
        let mut ui = Ui::default();
        assert!(!board_hints_for(&d).iter().any(|h| h.2 == "peers"));
        assert!(!render(&d, &ui, 200, 34).contains("p peers"));
        handle_key(&p, &d, &mut ui, key('p'));
        assert_eq!(ui.view, View::Board);
        assert!(ui.flash.as_deref().unwrap_or("").contains("no peers"));
        d.peers = Some(std::sync::Arc::new(peers_data()));
        assert!(board_hints_for(&d).iter().any(|h| h.2 == "peers"));
        handle_key(&p, &d, &mut ui, key('p'));
        assert_eq!(ui.view, View::Peers { scroll: 0 });
        handle_key(&p, &d, &mut ui, key('j'));
        assert_eq!(ui.view, View::Peers { scroll: 1 });
        handle_key(
            &p,
            &d,
            &mut ui,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        );
        assert_eq!(ui.view, View::Board);
    }

    /// Esc on the task list leaves the board running: a stray Esc from a
    /// phone keyboard must not close its pane. `q` still quits.
    #[test]
    fn esc_does_not_quit_the_board() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let d = data();
        let mut ui = Ui::default();
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(matches!(handle_key(&p, &d, &mut ui, esc), Flow::Continue));
        let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        assert!(matches!(handle_key(&p, &d, &mut ui, q), Flow::Quit));
    }

    #[test]
    fn hint_bar_fits_or_wraps() {
        assert!(hints(BOARD_HINTS, 140).len() <= 2);
        let narrow = hints(BOARD_HINTS, 60);
        assert!(narrow.iter().all(|l| l.width() <= 60));
        for w in [40u16, 51, 60, 72] {
            let ls = hints(BOARD_HINTS, w);
            assert!(ls.iter().all(|l| l.width() <= w as usize), "width {w}");
            let keys: usize = ls.iter().map(|l| l.spans.len()).sum();
            assert!(keys >= BOARD_HINTS.len() * 3, "every hint kept at {w}");
        }
    }

    #[test]
    fn selection_follows_task_id() {
        let d = data();
        let mut ui = Ui::default();
        assert_eq!(selected(&d, &ui), Some(0));
        move_sel(&d, &mut ui, |c, _| c + 1);
        assert_eq!(ui.sel.as_deref(), Some("t3"));
        move_sel(&d, &mut ui, |_, n| n + 5);
        assert_eq!(ui.sel.as_deref(), Some("t1"));
        ui.sel = Some("gone".into());
        assert_eq!(selected(&d, &ui), Some(0));
    }
}
