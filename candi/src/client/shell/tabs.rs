use super::*;
use crate::api::schema::AgentStatus;

const TAB_SCROLL_BUTTON_WIDTH: u16 = 3;
const MIN_TAB_STRIP_WIDTH: u16 =
    MIN_TAB_WIDTH + NEW_TAB_WIDTH + TAB_SCROLL_BUTTON_WIDTH.saturating_mul(2);

pub(crate) fn render_tab_bar(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    tab_scroll: &mut usize,
    reveal_focused_tab: &mut bool,
    tab_drag_insert_index: Option<usize>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    buffer.set_style(area, Style::default().bg(palette.panel_bg));
    let tabs = snapshot
        .tabs
        .iter()
        .filter(|tab| Some(tab.workspace_id.as_str()) == snapshot.focused_workspace_id.as_deref())
        .collect::<Vec<_>>();
    let desired_widths = tabs
        .iter()
        .map(|tab| {
            let label = tab_label(tab);
            let badge = tab_badge(tab, snapshot, config).map_or(0, |(glyph, _)| {
                display_width(glyph).saturating_add(TAB_BADGE_GAP)
            });
            display_width(&label)
                .saturating_add(badge)
                .saturating_add(4)
                .max(MIN_TAB_WIDTH)
        })
        .collect::<Vec<_>>();
    let content = tab_bar_content_area(snapshot, area);
    let mouse_chrome = config.mouse_capture;
    let new_tab_width = if mouse_chrome { NEW_TAB_WIDTH } else { 0 };
    let desired_total = desired_widths
        .iter()
        .copied()
        .fold(0_u16, u16::saturating_add)
        .saturating_add(tabs.len().saturating_sub(1).min(u16::MAX as usize) as u16)
        .saturating_add(new_tab_width);
    let overflow =
        desired_total > content.width && (!mouse_chrome || content.width >= MIN_TAB_STRIP_WIDTH);
    let available = if overflow && mouse_chrome {
        content
            .width
            .saturating_sub(NEW_TAB_WIDTH)
            .saturating_sub(TAB_SCROLL_BUTTON_WIDTH.saturating_mul(2))
    } else {
        content.width.saturating_sub(new_tab_width)
    };
    let max_scroll = max_tab_scroll(&desired_widths, available);
    if !overflow {
        *tab_scroll = 0;
    } else if *reveal_focused_tab {
        if let Some(focused) = tabs.iter().position(|tab| tab.focused) {
            *tab_scroll = centered_tab_scroll(focused, &desired_widths, available).min(max_scroll);
        }
    } else {
        *tab_scroll = (*tab_scroll).min(max_scroll);
    }
    *reveal_focused_tab = false;

    let mut x = content.x;
    let tab_right = if overflow && mouse_chrome {
        hits.tab_scroll_left = Rect::new(
            content.x,
            content.y,
            TAB_SCROLL_BUTTON_WIDTH.min(content.width),
            1,
        );
        put_text(
            buffer,
            hits.tab_scroll_left.x,
            content.y,
            hits.tab_scroll_left.width,
            " < ",
            Style::default()
                .fg(if *tab_scroll > 0 {
                    palette.overlay1
                } else {
                    palette.overlay0
                })
                .bg(palette.surface0),
        );
        x = hits.tab_scroll_left.right();
        content
            .right()
            .saturating_sub(NEW_TAB_WIDTH + TAB_SCROLL_BUTTON_WIDTH)
    } else {
        content.right().saturating_sub(new_tab_width)
    };

    let mut first_visible = None;
    let mut last_visible = None;
    for (index, tab) in tabs.iter().enumerate().skip(*tab_scroll) {
        let name = tab_label(tab);
        let desired = desired_widths[index];
        let remaining = tab_right.saturating_sub(x);
        let width = desired.min(remaining);
        if width == 0 {
            break;
        }
        let rect = Rect::new(x, area.y, width, 1);
        let style = if tab.focused {
            let base = Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent);
            if tab.custom_label {
                base.add_modifier(Modifier::BOLD)
            } else {
                base
            }
        } else if tab.custom_label {
            Style::default().fg(palette.overlay1).bg(palette.surface0)
        } else {
            Style::default().fg(palette.overlay0).bg(palette.surface0)
        };
        let badge = tab_badge(tab, snapshot, config);
        let cell = tab_cell(&name, badge.map(|(glyph, _)| glyph), width);
        put_text(buffer, rect.x, rect.y, rect.width, &cell.text, style);
        if let (Some((glyph, status)), Some(offset)) = (badge, cell.badge_x) {
            let badge_style = match status {
                // Idle has no colour of its own: keep it readable on the focused tab.
                AgentStatus::Idle if tab.focused => style,
                _ => style.fg(status_color(status, palette)),
            };
            let badge_style = if status == AgentStatus::Blocked {
                badge_style.add_modifier(Modifier::BOLD)
            } else {
                badge_style
            };
            put_text(
                buffer,
                rect.x.saturating_add(offset),
                rect.y,
                display_width(glyph),
                glyph,
                badge_style,
            );
        }
        hits.tabs.push((rect, tab.tab_id.clone()));
        first_visible.get_or_insert(index);
        last_visible = Some(index);
        x = x.saturating_add(width + 1);
        if width < desired {
            break;
        }
    }

    if overflow && mouse_chrome {
        hits.tab_scroll_right = Rect::new(tab_right, area.y, TAB_SCROLL_BUTTON_WIDTH, 1);
        let can_scroll_right = *tab_scroll < max_scroll;
        put_text(
            buffer,
            hits.tab_scroll_right.x,
            area.y,
            hits.tab_scroll_right.width,
            " > ",
            Style::default()
                .fg(if can_scroll_right {
                    palette.overlay1
                } else {
                    palette.overlay0
                })
                .bg(palette.surface0),
        );
        hits.new_tab = Rect::new(
            hits.tab_scroll_right.right(),
            area.y,
            content
                .right()
                .saturating_sub(hits.tab_scroll_right.right())
                .min(NEW_TAB_WIDTH),
            1,
        );
    } else if mouse_chrome {
        hits.new_tab = Rect::new(
            x.min(content.right()),
            area.y,
            content.right().saturating_sub(x).min(NEW_TAB_WIDTH),
            1,
        );
    }
    if mouse_chrome {
        put_text(
            buffer,
            hits.new_tab.x,
            area.y,
            hits.new_tab.width,
            " + ",
            Style::default().fg(palette.overlay1).bg(palette.panel_bg),
        );
    }

    if first_visible.is_some_and(|index| index > 0) {
        let ellipsis_x = if hits.tab_scroll_left.width > 0 {
            hits.tab_scroll_left.right()
        } else {
            content.x
        };
        put_text(
            buffer,
            ellipsis_x,
            area.y,
            u16::from(ellipsis_x < content.right()),
            "…",
            Style::default().fg(palette.overlay0),
        );
    }
    if last_visible.is_some_and(|index| index + 1 < tabs.len()) {
        let ellipsis_x = if hits.tab_scroll_right.width > 0 {
            hits.tab_scroll_right.x.saturating_sub(1)
        } else {
            content.right().saturating_sub(1)
        };
        put_text(
            buffer,
            ellipsis_x,
            area.y,
            u16::from(ellipsis_x >= content.x && ellipsis_x < content.right()),
            "…",
            Style::default().fg(palette.overlay0),
        );
    }

    if let Some(insert_index) = tab_drag_insert_index {
        if let Some(indicator_x) = tab_drop_indicator_x(hits, &tabs, insert_index) {
            put_text(
                buffer,
                indicator_x.min(content.right().saturating_sub(1)),
                area.y,
                1,
                "│",
                Style::default().fg(palette.accent),
            );
        }
    }
    render_tab_bar_status(buffer, area, snapshot, palette);
}

pub(crate) fn tab_bar_status_width(snapshot: &ClientShellSnapshot) -> u16 {
    let content = snapshot.tab_bar_right.iter().fold(0u16, |width, segment| {
        width.saturating_add(display_width(&segment.text))
    });
    let separators = snapshot.tab_bar_right.len().saturating_sub(1);
    content.saturating_add(
        display_width(&snapshot.tab_bar_right_separator)
            .saturating_mul(separators.min(u16::MAX as usize) as u16),
    )
}

fn tab_bar_status_area(snapshot: &ClientShellSnapshot, area: Rect) -> Option<Rect> {
    let width = tab_bar_status_width(snapshot);
    if width == 0 {
        return None;
    }
    let reserved = width.saturating_add(1);
    (area.width.saturating_sub(reserved) >= MIN_TAB_STRIP_WIDTH)
        .then(|| Rect::new(area.right().saturating_sub(width), area.y, width, 1))
}

fn tab_bar_content_area(snapshot: &ClientShellSnapshot, area: Rect) -> Rect {
    let reserved = tab_bar_status_area(snapshot, area)
        .map(|status| status.width.saturating_add(1))
        .unwrap_or(0);
    Rect {
        width: area.width.saturating_sub(reserved),
        ..area
    }
}

fn render_tab_bar_status(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    palette: &Palette,
) {
    let Some(status) = tab_bar_status_area(snapshot, area) else {
        return;
    };
    let separator_width = display_width(&snapshot.tab_bar_right_separator);
    let mut x = status.x;
    for (index, segment) in snapshot.tab_bar_right.iter().enumerate() {
        if index > 0 && separator_width > 0 {
            put_text(
                buffer,
                x,
                area.y,
                separator_width,
                &snapshot.tab_bar_right_separator,
                Style::default().fg(palette.overlay0).bg(palette.panel_bg),
            );
            x = x.saturating_add(separator_width);
        }
        let width = display_width(&segment.text);
        let style = if segment.accent {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.overlay1).bg(palette.panel_bg)
        };
        put_text(buffer, x, area.y, width, &segment.text, style);
        x = x.saturating_add(width);
    }
}

fn tab_drop_indicator_x(
    hits: &ShellHitMap,
    tabs: &[&ClientShellTab],
    insert_index: usize,
) -> Option<u16> {
    let visible = hits
        .tabs
        .iter()
        .filter_map(|(rect, tab_id)| {
            tabs.iter()
                .position(|tab| tab.tab_id == *tab_id)
                .map(|index| (index, *rect))
        })
        .collect::<Vec<_>>();
    let (first_index, first_rect) = *visible.first()?;
    let (last_index, last_rect) = *visible.last()?;
    if insert_index == 0 {
        return Some(if first_index == 0 {
            first_rect.x
        } else {
            hits.tab_scroll_left.right()
        });
    }
    if let Some((_, rect)) = visible.iter().find(|(index, _)| *index == insert_index) {
        return Some(rect.x.saturating_sub(1));
    }
    if insert_index >= tabs.len() {
        return Some(if last_index + 1 >= tabs.len() {
            last_rect.right()
        } else {
            hits.tab_scroll_right.x.saturating_sub(1)
        });
    }
    None
}

fn centered_tab_scroll(focused: usize, widths: &[u16], available: u16) -> usize {
    let mut best = focused;
    let mut best_distance = u16::MAX;
    for start in 0..=focused {
        let before = widths
            .iter()
            .copied()
            .enumerate()
            .skip(start)
            .take(focused.saturating_sub(start))
            .fold(0u16, |width, (_, tab)| width.saturating_add(tab + 1));
        if before >= available {
            continue;
        }
        let focused_width = widths[focused].min(available.saturating_sub(before));
        let center = before.saturating_mul(2).saturating_add(focused_width);
        let distance = center.abs_diff(available);
        if distance <= best_distance {
            best_distance = distance;
            best = start;
        }
    }
    best
}

fn max_tab_scroll(widths: &[u16], available: u16) -> usize {
    let Some((&last, preceding)) = widths.split_last() else {
        return 0;
    };
    let mut start = preceding.len();
    let mut used = u32::from(last);
    // Keep the longest fully visible suffix, not merely a sliver of the last tab.
    // An oversized last tab must still be reachable at the start of the strip.
    for width in preceding.iter().rev() {
        let required = used + 1 + u32::from(*width);
        if required > u32::from(available) {
            break;
        }
        used = required;
        start -= 1;
    }
    start
}

/// Columns between a tab's badge and its name.
const TAB_BADGE_GAP: u16 = 1;

/// Badge glyph for an aggregated tab agent status; `None` for a status that
/// shows no badge.
pub(super) fn tab_badge_glyph(status: AgentStatus) -> Option<&'static str> {
    match status {
        AgentStatus::Working => Some("●"),
        AgentStatus::Blocked => Some("!"),
        AgentStatus::Idle => Some("○"),
        AgentStatus::Done => Some("✓"),
        AgentStatus::Unknown => None,
    }
}

/// The badge of `tab`: the most urgent state of the agent panes in it (the
/// endpoint projection already aggregates it into `tab.agent_status`). A tab
/// without agents, or with tab badges turned off, has none.
pub(super) fn tab_badge(
    tab: &ClientShellTab,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
) -> Option<(&'static str, AgentStatus)> {
    if !config.tab_badges
        || !snapshot
            .agents
            .iter()
            .any(|agent| agent.tab_id == tab.tab_id)
    {
        return None;
    }
    tab_badge_glyph(tab.agent_status).map(|glyph| (glyph, tab.agent_status))
}

/// One tab's text, padded to `width`, and where its badge starts.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TabCell {
    pub(super) text: String,
    pub(super) badge_x: Option<u16>,
}

/// Lay out `badge name` centered in `width` columns. The badge is never cut:
/// when the cell is narrow the name is truncated (with an ellipsis), and when
/// only the badge fits the name is dropped. A cut name leaves the first
/// column blank: the strip's overflow `…` marker may cover a clipped tab's
/// first cell, and it must not cover the badge.
pub(super) fn tab_cell(name: &str, badge: Option<&str>, width: u16) -> TabCell {
    let badge_width = badge.map_or(0, display_width);
    let reserved = badge_width.saturating_add(TAB_BADGE_GAP).saturating_add(1);
    let cut = badge.is_some() && display_width(name) > width.saturating_sub(reserved);
    let content = match badge {
        Some(glyph) if width <= reserved => glyph.to_owned(),
        Some(glyph) => {
            let budget = width.saturating_sub(reserved);
            format!(
                "{glyph}{gap:gap_width$}{name}",
                gap = "",
                gap_width = TAB_BADGE_GAP as usize,
                name = crate::ui::truncate_end(name, usize::from(budget)),
            )
        }
        None => name.to_owned(),
    };
    let padding = width.saturating_sub(display_width(&content));
    let left = if cut { padding } else { padding / 2 };
    TabCell {
        text: format!(
            "{empty:left$}{content}{empty:right_padding$}",
            empty = "",
            left = left as usize,
            right_padding = padding.saturating_sub(left) as usize,
        ),
        badge_x: badge.map(|_| left),
    }
}

fn tab_label(tab: &ClientShellTab) -> String {
    if tab.zoomed {
        format!("{} Z", tab.label)
    } else {
        tab.label.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{max_tab_scroll, tab_badge_glyph, tab_cell, TabCell};
    use crate::api::schema::AgentStatus;

    #[test]
    fn badge_glyph_per_state() {
        assert_eq!(tab_badge_glyph(AgentStatus::Working), Some("●"));
        assert_eq!(tab_badge_glyph(AgentStatus::Blocked), Some("!"));
        assert_eq!(tab_badge_glyph(AgentStatus::Idle), Some("○"));
        assert_eq!(tab_badge_glyph(AgentStatus::Done), Some("✓"));
        assert_eq!(tab_badge_glyph(AgentStatus::Unknown), None);
    }

    #[test]
    fn tab_cell_centers_badge_and_name() {
        assert_eq!(
            tab_cell("dev", Some("●"), 9),
            TabCell {
                text: "  ● dev  ".into(),
                badge_x: Some(2)
            }
        );
        assert_eq!(
            tab_cell("dev", None, 7),
            TabCell {
                text: "  dev  ".into(),
                badge_x: None
            }
        );
    }

    #[test]
    fn narrow_tab_cell_truncates_the_name_never_the_badge() {
        let cell = tab_cell("worker-1", Some("!"), 7);
        assert_eq!(cell.text, " ! wor…");
        assert_eq!(cell.badge_x, Some(1));
        assert_eq!(
            tab_cell("worker-1", Some("!"), 2),
            TabCell {
                text: " !".into(),
                badge_x: Some(1)
            }
        );
        assert_eq!(
            tab_cell("worker-1", Some("!"), 1),
            TabCell {
                text: "!".into(),
                badge_x: Some(0)
            }
        );
    }

    #[test]
    fn trailing_scroll_limit_accounts_for_full_widths_and_separators() {
        for (widths, available, expected) in [
            (&[][..], 0, 0),
            (&[8, 13][..], 0, 1),
            (&[8, 13][..], 1, 1),
            (&[8, 13][..], 12, 1),
            (&[8, 13][..], 21, 1),
            (&[8, 13][..], 22, 0),
            (&[8, 13][..], 30, 0),
            (&[8, u16::MAX][..], u16::MAX, 1),
        ] {
            assert_eq!(
                max_tab_scroll(widths, available),
                expected,
                "widths={widths:?}, available={available}"
            );
        }
    }
}
