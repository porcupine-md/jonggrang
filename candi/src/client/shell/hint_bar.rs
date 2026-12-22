//! Always-visible bottom hint bar: mode badge and key hints on the left, a
//! runtime summary in the middle, and the version on the right.
//!
//! Every key shown here is read from the live keybinding table, so rebinding a
//! key updates the bar. When the row is too narrow, the lowest-priority items
//! are dropped first; the row never wraps.

use super::*;
use crate::api::schema::AgentStatus;
use crate::config::ActionKeybinds;

/// Terminals shorter than this keep every row for panes.
pub(super) const HINT_BAR_MIN_ROWS: u16 = 6;

const HINT_GAP: u16 = 2;
const ZONE_GAP: u16 = 3;

pub(super) struct HintBarContext<'a> {
    pub(super) mode: ClientShellMode,
    /// A popup owns the keyboard; the bar then only offers its close key.
    pub(super) overlay_open: bool,
    pub(super) copy_mode: Option<&'a ClientCopyModeState>,
    pub(super) endpoint_error: Option<&'a str>,
    pub(super) snapshot: Option<&'a ClientShellSnapshot>,
    pub(super) keybinds: &'a LiveKeybindConfig,
    pub(super) palette: &'a Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Zone {
    Left,
    Middle,
    Right,
}

#[derive(Debug)]
struct Item {
    zone: Zone,
    /// Lower values survive longer on narrow terminals.
    priority: u8,
    spans: Vec<(String, Style)>,
    /// Shorter stand-in for the item at this index, shown only when that
    /// item does not fit.
    fallback_for: Option<usize>,
}

impl Item {
    fn width(&self) -> u16 {
        self.spans
            .iter()
            .map(|(text, _)| render::display_width(text))
            .fold(0u16, u16::saturating_add)
    }
}

/// One key hint as shown in the bar, e.g. `v` + `split→`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct KeyHint {
    pub(super) key: String,
    pub(super) label: &'static str,
    pub(super) priority: u8,
}

pub(super) fn mode_label(mode: ClientShellMode) -> &'static str {
    match mode {
        ClientShellMode::Terminal => "NORMAL",
        ClientShellMode::Prefix => "PREFIX",
        ClientShellMode::Navigate => "NAVIGATE",
        ClientShellMode::Resize => "RESIZE",
        ClientShellMode::Copy => "COPY",
    }
}

/// Shortens a binding label for the hint row: `minus` → `-`, `shift+x` → `X`.
pub(super) fn compact_key(label: &str) -> String {
    let label = label.trim();
    match label {
        "minus" => return "-".to_owned(),
        "plus" => return "+".to_owned(),
        "up" => return "↑".to_owned(),
        "down" => return "↓".to_owned(),
        "left" => return "←".to_owned(),
        "right" => return "→".to_owned(),
        _ => {}
    }
    if let Some(rest) = label.strip_prefix("shift+") {
        let mut chars = rest.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            if c.is_ascii_lowercase() {
                return c.to_ascii_uppercase().to_string();
            }
        }
    }
    label.to_owned()
}

/// Right-hand side of the first prefix binding (`prefix+v` → `v`).
pub(super) fn prefix_key(bindings: &ActionKeybinds) -> Option<String> {
    bindings
        .bindings
        .iter()
        .find(|binding| binding.trigger.is_prefix())
        .map(|binding| {
            compact_key(
                binding
                    .label
                    .strip_prefix("prefix+")
                    .unwrap_or(&binding.label),
            )
        })
}

/// First direct (no prefix) binding.
pub(super) fn direct_key(bindings: &ActionKeybinds) -> Option<String> {
    bindings
        .bindings
        .iter()
        .find(|binding| binding.trigger.is_direct())
        .map(|binding| compact_key(&binding.label))
}

/// How to reach an action from NORMAL mode: its direct key, or `prefix key`.
pub(super) fn normal_key(bindings: &ActionKeybinds, prefix: &str) -> Option<String> {
    direct_key(bindings).or_else(|| prefix_key(bindings).map(|key| format!("{prefix} {key}")))
}

/// Joins several prefix keys into one hint key (`n/p`, `hjkl`). Returns None
/// unless every action has a prefix binding.
fn joined_prefix_keys(bindings: &[&ActionKeybinds]) -> Option<String> {
    let keys = bindings
        .iter()
        .map(|bindings| prefix_key(bindings))
        .collect::<Option<Vec<_>>>()?;
    let separator = if keys.iter().all(|key| key.chars().count() == 1) && keys.len() > 2 {
        ""
    } else {
        "/"
    };
    Some(keys.join(separator))
}

/// Next-key hints while PREFIX is active, in display order.
pub(super) fn prefix_hints(keybinds: &LiveKeybindConfig) -> Vec<KeyHint> {
    let k = &keybinds.keybinds;
    let mut hints = Vec::new();
    let single = |bindings: &ActionKeybinds, label: &'static str, priority: u8| {
        prefix_key(bindings).map(|key| KeyHint {
            key,
            label,
            priority,
        })
    };
    let entries = [
        single(&k.split_vertical, "split→", 1),
        single(&k.split_horizontal, "split↓", 2),
        single(&k.close_pane, "close", 4),
        single(&k.zoom, "zoom", 5),
        single(&k.new_tab, "tab", 7),
        joined_prefix_keys(&[&k.next_tab, &k.previous_tab]).map(|key| KeyHint {
            key,
            label: "tabs",
            priority: 8,
        }),
        single(&k.workspace_picker, "ws", 9),
        joined_prefix_keys(&[
            &k.focus_pane_left,
            &k.focus_pane_down,
            &k.focus_pane_up,
            &k.focus_pane_right,
        ])
        .map(|key| KeyHint {
            key,
            label: "focus",
            priority: 10,
        }),
        joined_prefix_keys(&[&k.next_agent, &k.previous_agent]).map(|key| KeyHint {
            key,
            label: "agents",
            priority: 11,
        }),
        single(&k.goto, "find", 12),
        single(&k.resize_mode, "resize", 13),
        single(&k.copy_mode, "copy", 14),
        single(&k.toggle_sidebar, "sidebar", 15),
        single(&k.rename_pane, "rename", 16),
        single(&k.help, "keys", 3),
        single(&k.detach, "detach", 6),
        single(&k.next_blocked_agent, "blocked", 4),
        single(&k.show_board, "board", 4),
        single(&k.pane_menu, "menu", 4),
        single(&k.hide_agent, "hide", 4),
        single(&k.show_hidden_agent, "unhide", 4),
    ];
    hints.extend(entries.into_iter().flatten());
    hints.push(KeyHint {
        key: "esc".to_owned(),
        label: "cancel",
        priority: 17,
    });
    hints
}

/// Prefix guidance shown while NORMAL is active.
pub(super) fn normal_hints(keybinds: &LiveKeybindConfig) -> Vec<KeyHint> {
    let k = &keybinds.keybinds;
    let prefix = keybinds.primary_prefix_label();
    let mut hints = vec![KeyHint {
        key: prefix.clone(),
        label: "prefix",
        priority: 1,
    }];
    let mut push = |bindings: &ActionKeybinds, label: &'static str, priority: u8| {
        if let Some(key) = normal_key(bindings, &prefix) {
            hints.push(KeyHint {
                key,
                label,
                priority,
            });
        }
    };
    push(&k.help, "keys", 2);
    push(&k.split_vertical, "split", 5);
    push(&k.workspace_picker, "workspaces", 6);
    push(&k.next_agent, "next agent", 7);
    push(&k.detach, "detach", 8);
    hints.push(KeyHint {
        key: "right-click".to_owned(),
        label: "menu",
        priority: 9,
    });
    hints
}

fn navigate_hints(keybinds: &LiveKeybindConfig) -> Vec<KeyHint> {
    let k = &keybinds.keybinds;
    let label = |bindings: &ActionKeybinds| {
        bindings
            .bindings
            .first()
            .map(|binding| compact_key(&binding.label))
    };
    let mut hints = vec![KeyHint {
        key: "esc".to_owned(),
        label: "back",
        priority: 1,
    }];
    if let (Some(up), Some(down)) = (
        label(&k.navigate.workspace_up),
        label(&k.navigate.workspace_down),
    ) {
        hints.push(KeyHint {
            key: format!("{up}/{down}"),
            label: "workspace",
            priority: 2,
        });
    }
    hints.push(KeyHint {
        key: "enter".to_owned(),
        label: "open",
        priority: 3,
    });
    if let (Some(left), Some(down), Some(up), Some(right)) = (
        label(&k.navigate.pane_left),
        label(&k.navigate.pane_down),
        label(&k.navigate.pane_up),
        label(&k.navigate.pane_right),
    ) {
        hints.push(KeyHint {
            key: format!("{left}{down}{up}{right}"),
            label: "pane",
            priority: 5,
        });
    }
    hints.push(KeyHint {
        key: "tab".to_owned(),
        label: "cycle pane",
        priority: 6,
    });
    if let Some(key) = prefix_key(&k.help) {
        hints.push(KeyHint {
            key,
            label: "keys",
            priority: 4,
        });
    }
    hints
}

fn resize_hints() -> Vec<KeyHint> {
    [
        ("h/l", "width", 1),
        ("j/k", "height", 2),
        ("esc", "done", 3),
    ]
    .into_iter()
    .map(|(key, label, priority)| KeyHint {
        key: key.to_owned(),
        label,
        priority,
    })
    .collect()
}

fn copy_hints() -> Vec<KeyHint> {
    [
        ("hjkl", "move", 2),
        ("v", "select", 3),
        ("y", "copy", 1),
        ("/", "search", 4),
        ("q", "exit", 1),
    ]
    .into_iter()
    .map(|(key, label, priority)| KeyHint {
        key: key.to_owned(),
        label,
        priority,
    })
    .collect()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct AgentCounts {
    pub(super) total: usize,
    pub(super) working: usize,
    pub(super) idle: usize,
    pub(super) blocked: usize,
    pub(super) done: usize,
}

pub(super) fn agent_counts(snapshot: &ClientShellSnapshot) -> AgentCounts {
    let mut counts = AgentCounts::default();
    for agent in &snapshot.agents {
        counts.total += 1;
        match agent.agent_status {
            AgentStatus::Working => counts.working += 1,
            AgentStatus::Blocked => counts.blocked += 1,
            AgentStatus::Done => counts.done += 1,
            AgentStatus::Idle | AgentStatus::Unknown => counts.idle += 1,
        }
    }
    counts
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn agent_summary_item(snapshot: &ClientShellSnapshot, palette: &Palette, priority: u8) -> Item {
    let counts = agent_counts(snapshot);
    let base = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    let dim = Style::default().fg(palette.overlay0).bg(palette.panel_bg);
    let count_style = |count: usize, color| {
        if count > 0 {
            Style::default()
                .fg(color)
                .bg(palette.panel_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            dim
        }
    };
    let sep = (" · ".to_owned(), dim);
    let mut spans = vec![(
        plural(counts.total, "agent", "agents"),
        if counts.total > 0 { base } else { dim },
    )];
    if counts.total > 0 {
        spans.extend([
            sep.clone(),
            (
                format!("{} working", counts.working),
                count_style(counts.working, palette.yellow),
            ),
            sep.clone(),
            (format!("{} idle", counts.idle), dim),
            sep.clone(),
            (
                format!("{} blocked", counts.blocked),
                count_style(counts.blocked, palette.red),
            ),
        ]);
        if counts.done > 0 {
            spans.extend([
                sep,
                (
                    format!("{} done", counts.done),
                    count_style(counts.done, palette.green),
                ),
            ]);
        }
    }
    Item {
        zone: Zone::Middle,
        fallback_for: None,
        priority,
        spans,
    }
}

/// `3 agents ◐1 ○1 ●1` for bars too narrow for the spelled-out summary.
fn compact_agent_summary_item(
    snapshot: &ClientShellSnapshot,
    palette: &Palette,
    priority: u8,
    full: usize,
) -> Item {
    let counts = agent_counts(snapshot);
    let base = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    let mut spans = vec![(plural(counts.total, "agent", "agents"), base)];
    for (glyph, count, color, always) in [
        ("◐", counts.working, palette.yellow, true),
        ("○", counts.idle, palette.overlay0, true),
        ("●", counts.blocked, palette.red, true),
        ("✔", counts.done, palette.green, false),
    ] {
        if counts.total == 0 || (!always && count == 0) {
            continue;
        }
        spans.push((
            format!(" {glyph}{count}"),
            Style::default().fg(color).bg(palette.panel_bg),
        ));
    }
    Item {
        zone: Zone::Middle,
        priority,
        spans,
        fallback_for: Some(full),
    }
}

/// `3 panes · tab 2/4` for the focused tab, plus `zoom` when zoomed.
pub(super) fn pane_tab_summary(snapshot: &ClientShellSnapshot) -> Option<String> {
    let tab_id = snapshot.focused_tab_id.as_deref()?;
    let tab = snapshot.tabs.iter().find(|tab| tab.tab_id == tab_id)?;
    let tabs = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == tab.workspace_id)
        .collect::<Vec<_>>();
    let index = tabs
        .iter()
        .position(|candidate| candidate.tab_id == tab_id)?;
    let panes = snapshot
        .panes
        .iter()
        .filter(|pane| pane.tab_id == tab_id)
        .count();
    let mut text = format!(
        "{} · tab {}/{}",
        plural(panes, "pane", "panes"),
        index + 1,
        tabs.len()
    );
    if tab.zoomed {
        text.push_str(" · zoom");
    }
    Some(text)
}

fn hint_items(
    hints: Vec<KeyHint>,
    palette: &Palette,
    key_style: Style,
    priority_offset: u8,
) -> Vec<Item> {
    let label_style = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    hints
        .into_iter()
        .map(|hint| Item {
            zone: Zone::Left,
            fallback_for: None,
            priority: hint.priority.saturating_add(priority_offset),
            spans: vec![
                (hint.key, key_style),
                (format!(" {}", hint.label), label_style),
            ],
        })
        .collect()
}

pub(super) fn render_hint_bar(buffer: &mut Buffer, bar: Rect, ctx: HintBarContext<'_>) {
    if bar.is_empty() {
        return;
    }
    let palette = ctx.palette;
    // Copy mode keeps its detailed, stateful footer (search prompt, match
    // counts); endpoint errors keep their message.
    if ctx.endpoint_error.is_some()
        || (!ctx.overlay_open && ctx.mode == ClientShellMode::Copy && ctx.copy_mode.is_some())
    {
        render::render_mode_bar(
            buffer,
            bar,
            ctx.mode,
            ctx.copy_mode,
            ctx.endpoint_error,
            false,
            ctx.keybinds,
            palette,
        );
        return;
    }

    let base = Style::default().fg(palette.overlay0).bg(palette.panel_bg);
    buffer.set_style(bar, base);
    for x in bar.x..bar.right() {
        buffer[(x, bar.y)].set_symbol(" ").set_style(base);
    }

    let badge_bg = match ctx.mode {
        _ if ctx.overlay_open => palette.overlay1,
        ClientShellMode::Terminal => palette.green,
        ClientShellMode::Prefix => palette.accent,
        ClientShellMode::Navigate => palette.blue,
        ClientShellMode::Resize => palette.mauve,
        ClientShellMode::Copy => palette.yellow,
    };
    let badge_style = Style::default()
        .fg(palette.fill_foreground())
        .bg(badge_bg)
        .add_modifier(Modifier::BOLD);
    let key_style = Style::default()
        .fg(palette.accent)
        .bg(palette.panel_bg)
        .add_modifier(Modifier::BOLD);

    let (hints, summary_priority) = match ctx.mode {
        _ if ctx.overlay_open => (
            vec![KeyHint {
                key: "esc".to_owned(),
                label: "close",
                priority: 1,
            }],
            3,
        ),
        // In NORMAL the summary matters more than the extra hints.
        ClientShellMode::Terminal => (normal_hints(ctx.keybinds), 3),
        ClientShellMode::Prefix => (prefix_hints(ctx.keybinds), 40),
        ClientShellMode::Navigate => (navigate_hints(ctx.keybinds), 20),
        ClientShellMode::Resize => (resize_hints(), 20),
        ClientShellMode::Copy => (copy_hints(), 20),
    };
    let mut items = hint_items(hints, palette, key_style, 0);
    if let Some(snapshot) = ctx.snapshot {
        items.push(agent_summary_item(snapshot, palette, summary_priority));
        let full = items.len() - 1;
        items.push(compact_agent_summary_item(
            snapshot,
            palette,
            summary_priority,
            full,
        ));
        if let Some(text) = pane_tab_summary(snapshot) {
            items.push(Item {
                zone: Zone::Middle,
                fallback_for: None,
                priority: summary_priority.saturating_add(1),
                spans: vec![(
                    text,
                    Style::default().fg(palette.overlay1).bg(palette.panel_bg),
                )],
            });
        }
    }
    if ctx.mode == ClientShellMode::Navigate
        && ctx
            .snapshot
            .is_some_and(|snapshot| snapshot.update_available.is_some())
    {
        items.push(Item {
            zone: Zone::Right,
            fallback_for: None,
            priority: 4,
            spans: vec![(
                "update ready".to_owned(),
                Style::default()
                    .fg(palette.accent)
                    .bg(palette.panel_bg)
                    .add_modifier(Modifier::BOLD),
            )],
        });
    }
    items.push(Item {
        zone: Zone::Right,
        fallback_for: None,
        priority: summary_priority.saturating_add(2),
        spans: vec![(
            format!("candi {}", crate::build_info::version()),
            Style::default().fg(palette.overlay0).bg(palette.panel_bg),
        )],
    });

    let badge = if ctx.overlay_open {
        " POPUP ".to_owned()
    } else {
        format!(" {} ", mode_label(ctx.mode))
    };
    let badge_width = render::display_width(&badge);
    let selected = select_items(&items, bar.width.saturating_sub(badge_width + 1));

    // Left zone: badge then hints in display order.
    let end = bar.right();
    let mut x = render::put_segment(buffer, bar.x, bar.y, end, &badge, badge_style);
    x = x.saturating_add(1).min(end);
    let mut first = true;
    for (index, item) in items.iter().enumerate() {
        if item.zone != Zone::Left || !selected[index] {
            continue;
        }
        if !first {
            x = x.saturating_add(HINT_GAP).min(end);
        }
        first = false;
        for (text, style) in &item.spans {
            x = render::put_segment(buffer, x, bar.y, end, text, *style);
        }
    }
    let left_end = x;

    // Right zone, flush right with one cell of padding.
    let right_width = zone_width(&items, &selected, Zone::Right, ZONE_GAP);
    let right_start = end.saturating_sub(right_width.saturating_add(1));
    if right_width > 0 {
        draw_zone(
            buffer,
            &items,
            &selected,
            Zone::Right,
            right_start,
            bar.y,
            end,
            ZONE_GAP,
            palette,
        );
    }

    // Middle zone, centered in the free space between left and right.
    let middle_width = zone_width(&items, &selected, Zone::Middle, ZONE_GAP);
    if middle_width > 0 {
        let free_start = left_end.saturating_add(ZONE_GAP);
        let free_end = if right_width > 0 {
            right_start.saturating_sub(ZONE_GAP)
        } else {
            end
        };
        if free_end > free_start && free_end - free_start >= middle_width {
            let centered = bar.x + bar.width.saturating_sub(middle_width) / 2;
            let start = centered.clamp(free_start, free_end - middle_width);
            draw_zone(
                buffer,
                &items,
                &selected,
                Zone::Middle,
                start,
                bar.y,
                free_end,
                ZONE_GAP,
                palette,
            );
        }
    }
}

fn zone_width(items: &[Item], selected: &[bool], zone: Zone, gap: u16) -> u16 {
    let mut width = 0u16;
    let mut count = 0u16;
    for (index, item) in items.iter().enumerate() {
        if item.zone == zone && selected[index] {
            width = width.saturating_add(item.width());
            count += 1;
        }
    }
    width.saturating_add(gap.saturating_mul(count.saturating_sub(1)))
}

#[allow(clippy::too_many_arguments)]
fn draw_zone(
    buffer: &mut Buffer,
    items: &[Item],
    selected: &[bool],
    zone: Zone,
    start: u16,
    y: u16,
    end: u16,
    gap: u16,
    palette: &Palette,
) {
    let mut x = start;
    let mut first = true;
    for (index, item) in items.iter().enumerate() {
        if item.zone != zone || !selected[index] {
            continue;
        }
        if !first {
            let separator = Style::default().fg(palette.surface1).bg(palette.panel_bg);
            x = render::put_segment(buffer, x, y, end, " │ ", separator);
            x = x.saturating_add(gap.saturating_sub(3)).min(end);
        }
        first = false;
        for (text, style) in &item.spans {
            x = render::put_segment(buffer, x, y, end, text, *style);
        }
    }
}

/// Picks the items that fit in `available` cells, highest priority first.
fn select_items(items: &[Item], available: u16) -> Vec<bool> {
    let mut order = (0..items.len()).collect::<Vec<_>>();
    order.sort_by_key(|&index| (items[index].priority, index));
    let mut selected = vec![false; items.len()];
    for index in order {
        if items[index]
            .fallback_for
            .is_some_and(|primary| selected[primary])
        {
            continue;
        }
        selected[index] = true;
        if required_width(items, &selected) > available {
            selected[index] = false;
        }
    }
    selected
}

fn required_width(items: &[Item], selected: &[bool]) -> u16 {
    let left = zone_width(items, selected, Zone::Left, HINT_GAP);
    let middle = zone_width(items, selected, Zone::Middle, ZONE_GAP);
    let right = zone_width(items, selected, Zone::Right, ZONE_GAP);
    let zones = [left, middle, right]
        .into_iter()
        .filter(|width| *width > 0)
        .count() as u16;
    // One cell of right padding, and a gap between each pair of zones.
    left.saturating_add(middle)
        .saturating_add(right)
        .saturating_add(ZONE_GAP.saturating_mul(zones.saturating_sub(1)))
        .saturating_add(u16::from(right > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keybinds() -> LiveKeybindConfig {
        let config = Config::default();
        LiveKeybindConfig {
            prefix: config.prefix_keys(),
            keybinds: config.keybinds(),
        }
    }

    fn row_text(buffer: &Buffer, y: u16) -> String {
        (buffer.area.x..buffer.area.right())
            .map(|x| buffer[(x, y)].symbol().to_owned())
            .collect::<String>()
    }

    fn render(mode: ClientShellMode, width: u16, keybinds: &LiveKeybindConfig) -> String {
        let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
        let palette = Palette::catppuccin();
        render_hint_bar(
            &mut buffer,
            Rect::new(0, 0, width, 1),
            HintBarContext {
                mode,
                overlay_open: false,
                copy_mode: None,
                endpoint_error: None,
                snapshot: None,
                keybinds,
                palette: &palette,
            },
        );
        row_text(&buffer, 0)
    }

    #[test]
    fn compact_key_shortens_common_labels() {
        assert_eq!(compact_key("minus"), "-");
        assert_eq!(compact_key("shift+x"), "X");
        assert_eq!(compact_key("shift+tab"), "shift+tab");
        assert_eq!(compact_key("ctrl+b"), "ctrl+b");
    }

    #[test]
    fn prefix_hints_follow_the_default_binding_table() {
        let hints = prefix_hints(&keybinds())
            .into_iter()
            .map(|hint| format!("{} {}", hint.key, hint.label))
            .collect::<Vec<_>>();
        assert_eq!(
            hints,
            [
                "v split→",
                "- split↓",
                "x close",
                "z zoom",
                "c tab",
                "n/p tabs",
                "w ws",
                "hjkl focus",
                "g find",
                "r resize",
                "[ copy",
                "b sidebar",
                "P rename",
                "? keys",
                "q detach",
                "B blocked",
                "a board",
                "m menu",
                "i hide",
                "I unhide",
                "esc cancel",
            ]
        );
    }

    #[test]
    fn hints_follow_rebound_keys() {
        let mut config = Config::default();
        config.keys.prefix = crate::config::BindingConfig::one("ctrl+a");
        config.keys.split_vertical = crate::config::BindingConfig::one("prefix+y");
        config.keys.help = crate::config::BindingConfig::one("f1");
        let keybinds = LiveKeybindConfig {
            prefix: config.prefix_keys(),
            keybinds: config.keybinds(),
        };
        let normal = render(ClientShellMode::Terminal, 160, &keybinds);
        assert!(normal.contains("ctrl+a prefix"), "{normal}");
        assert!(normal.contains("f1 keys"), "{normal}");
        assert!(normal.contains("ctrl+a y split"), "{normal}");
        let prefix = render(ClientShellMode::Prefix, 160, &keybinds);
        assert!(!prefix.contains("? keys"), "{prefix}");
    }

    #[test]
    fn bar_shows_mode_badge_hints_and_version() {
        let normal = render(ClientShellMode::Terminal, 160, &keybinds());
        assert!(
            normal.starts_with(" NORMAL  ctrl+b prefix  ctrl+b ? keys"),
            "{normal}"
        );
        assert!(
            normal
                .trim_end()
                .ends_with(&format!("candi {}", crate::build_info::version())),
            "{normal}"
        );
        let prefix = render(ClientShellMode::Prefix, 160, &keybinds());
        assert!(
            prefix.starts_with(" PREFIX  v split→  - split↓  x close"),
            "{prefix}"
        );
    }

    #[test]
    fn narrow_bars_drop_low_priority_hints_without_wrapping() {
        for width in [12u16, 20, 40, 60, 80] {
            let text = render(ClientShellMode::Prefix, width, &keybinds());
            assert_eq!(text.chars().count(), usize::from(width));
            assert!(text.starts_with(" PREFIX "), "{width}: {text}");
            // Hints are dropped whole; none is cut in half at the edge.
            assert!(!text.contains("spli "), "{width}: {text}");
        }
        let narrow = render(ClientShellMode::Prefix, 40, &keybinds());
        assert!(narrow.contains("v split→"), "{narrow}");
        assert!(narrow.contains("? keys"), "{narrow}");
        assert!(!narrow.contains("rename"), "{narrow}");
    }
}
