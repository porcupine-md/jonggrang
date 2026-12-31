use super::*;

mod settings_overlay;
mod worktree_overlays;

#[derive(Default)]
pub(crate) struct OverlayRender {
    pub(crate) area: Rect,
    pub(crate) menu_rows: Vec<(Rect, usize)>,
    pub(crate) primary: Rect,
    pub(crate) clear: Rect,
    pub(crate) cancel: Rect,
    pub(crate) navigator_popup: Rect,
    pub(crate) navigator_search: Rect,
    pub(crate) navigator_rows: Vec<(Rect, ClientNavigatorTarget)>,
    pub(crate) navigator_scrollbar: Rect,
    pub(crate) navigator_scroll_metrics: Option<crate::pane::ScrollMetrics>,
    pub(crate) worktree_search: Rect,
    pub(crate) worktree_rows: Vec<(Rect, usize)>,
    pub(crate) help_popup: Rect,
    pub(crate) help_scrollbar: Rect,
    pub(crate) help_scroll_metrics: Option<crate::pane::ScrollMetrics>,
    pub(crate) help_max_scroll: usize,
    pub(crate) settings_popup: Rect,
    pub(crate) settings_tabs: Vec<(Rect, ClientSettingsSection)>,
    pub(crate) settings_choices: Vec<(Rect, usize)>,
    pub(crate) cursor: Option<crate::protocol::CursorState>,
}

pub(crate) fn render_client_overlay(
    b: &mut Buffer,
    o: &ClientShellOverlay,
    s: &ClientShellSnapshot,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    k: &LiveKeybindConfig,
    tab_badges: bool,
    p: &Palette,
) -> Option<OverlayRender> {
    if !matches!(
        o,
        ClientShellOverlay::Navigator(_)
            | ClientShellOverlay::ContextMenu(_)
            | ClientShellOverlay::GlobalMenu(_)
    ) {
        for y in b.area.y..b.area.bottom() {
            for x in b.area.x..b.area.right() {
                let c = &mut b[(x, y)];
                c.set_style(c.style().add_modifier(Modifier::DIM));
            }
        }
    }
    match o {
        ClientShellOverlay::Onboarding => render_onboarding_overlay(b, k, p),
        ClientShellOverlay::Rename(v) => render_rename_overlay(b, v, p),
        ClientShellOverlay::ConfirmClose(v) => render_confirm_close_overlay(b, v, p),
        ClientShellOverlay::Help(v) => render_help_overlay(b, v, k, p),
        ClientShellOverlay::Navigator(v) => {
            render_navigator_overlay(b, v, endpoints, active_endpoint_id, p)
        }
        ClientShellOverlay::Settings(v) => settings_overlay::render_settings_overlay(
            b,
            v,
            s.integration_updates_available,
            tab_badges,
            p,
        ),
        ClientShellOverlay::WorktreeCreate(v) => {
            worktree_overlays::render_worktree_create_overlay(b, v, p)
        }
        ClientShellOverlay::WorktreeOpen(v) => {
            worktree_overlays::render_worktree_open_overlay(b, v, p)
        }
        ClientShellOverlay::WorktreeRemove(v) => {
            worktree_overlays::render_worktree_remove_overlay(b, v, p)
        }
        ClientShellOverlay::ProjectPicker(v) => render_project_picker(b, v, p),
        ClientShellOverlay::LocalMcp(v) => render_local_mcp(b, v, p),
        ClientShellOverlay::LocalMcpConfirm(v) => {
            render_local_mcp_confirm(b, v, std::time::Instant::now(), p)
        }
        ClientShellOverlay::ContextMenu(_) | ClientShellOverlay::GlobalMenu(_) => None,
    }
}

pub(crate) fn render_global_menu(
    buffer: &mut Buffer,
    launcher: Rect,
    menu: &ClientGlobalMenuOverlay,
    snapshot: &ClientShellSnapshot,
    palette: &Palette,
) -> Option<OverlayRender> {
    let items = super::super::global_menu::global_menu_items(snapshot);
    let screen = buffer.area;
    let width = items
        .iter()
        .map(|(label, action)| {
            display_width(label)
                + u16::from(super::super::global_menu::global_menu_item_has_badge(
                    snapshot, *action,
                )) * 2
        })
        .max()
        .unwrap_or(8)
        .saturating_add(4)
        .min(screen.width.max(1));
    let height = (items.len() as u16)
        .saturating_add(2)
        .min(screen.height.max(1));
    let x = launcher
        .right()
        .saturating_sub(width)
        .min(screen.right().saturating_sub(width));
    let y = launcher.y.saturating_sub(height).max(screen.y);
    let rect = Rect::new(x, y, width, height);
    let inner = panel(buffer, rect, palette.accent, palette.panel_bg)?;
    let mut rows = Vec::new();
    for (index, (label, action)) in items.iter().enumerate() {
        let row_y = inner.y.saturating_add(index as u16);
        if row_y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, row_y, inner.width, 1);
        let highlighted = index == menu.highlighted;
        let style = if highlighted {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.text).bg(palette.panel_bg)
        };
        buffer.set_style(row, style);
        let has_badge = super::super::global_menu::global_menu_item_has_badge(snapshot, *action);
        if has_badge {
            let badge_style = if highlighted {
                style
            } else {
                Style::default()
                    .fg(palette.accent)
                    .bg(palette.panel_bg)
                    .add_modifier(Modifier::BOLD)
            };
            put_text(buffer, row.x, row.y, row.width.min(2), " ●", badge_style);
            put_text(
                buffer,
                row.x.saturating_add(2),
                row.y,
                row.width.saturating_sub(2),
                &format!(" {label}"),
                style,
            );
        } else {
            put_text(buffer, row.x, row.y, row.width, &format!(" {label}"), style);
        }
        rows.push((row, index));
    }
    Some(OverlayRender {
        area: rect,
        menu_rows: rows,
        ..OverlayRender::default()
    })
}

pub(crate) fn render_context_menu(
    buffer: &mut Buffer,
    menu: &ClientContextMenuOverlay,
    palette: &Palette,
) -> Option<OverlayRender> {
    if let ClientContextMenuTarget::Sessions { view } = &menu.target {
        return render_sessions_menu(buffer, menu, view, palette);
    }
    if let ClientContextMenuTarget::Activity { view } = &menu.target {
        return render_activity_menu(buffer, menu, view, palette);
    }
    let items = menu.items();
    let screen = buffer.area;
    let max_item_width = items
        .iter()
        .map(|item| display_width(&item.label))
        .max()
        .unwrap_or(0);
    let width = max_item_width
        .saturating_add(4)
        .max(14)
        .min(screen.width.max(1));
    let height = (items.len() as u16)
        .saturating_add(2)
        .min(screen.height.max(1));
    let rect = if menu.centered() {
        centered(screen, width, height)
    } else {
        let x = menu
            .x
            .min(screen.x.saturating_add(screen.width.saturating_sub(width)));
        let y = menu.y.min(
            screen
                .y
                .saturating_add(screen.height.saturating_sub(height)),
        );
        Rect::new(x, y, width, height)
    };
    let inner = panel(buffer, rect, palette.accent, palette.panel_bg)?;
    let mut rows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let row_y = inner.y.saturating_add(index as u16);
        if row_y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, row_y, inner.width, 1);
        let highlighted = index == menu.highlighted;
        let style = if highlighted {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.text).bg(palette.panel_bg)
        };
        buffer.set_style(row, style);
        put_text(buffer, row.x, row.y, row.width, &item.label, style);
        rows.push((row, index));
    }
    Some(OverlayRender {
        area: rect,
        menu_rows: rows,
        ..OverlayRender::default()
    })
}

/// The Activity view: a centered panel titled " Activity ", its rows
/// (scrolled to keep the highlight visible) and the key hint below them.
fn render_activity_menu(
    buffer: &mut Buffer,
    menu: &ClientContextMenuOverlay,
    view: &super::super::activity::ActivityView,
    palette: &Palette,
) -> Option<OverlayRender> {
    use super::super::activity::HINT;
    let items = menu.items();
    let screen = buffer.area;
    let hint = if view.loading && view.loaded {
        " ↵ focus pane · refreshing… · esc close"
    } else {
        HINT
    };
    let content = items
        .iter()
        .map(|item| display_width(&item.label))
        .chain([display_width(hint), 12])
        .max()
        .unwrap_or(0);
    let cap = (u32::from(screen.width) * 9 / 10) as u16;
    let width = content.saturating_add(3).min(cap.max(24)).min(screen.width);
    // Two borders and the hint line around the rows.
    let height = (items.len() as u16)
        .max(1)
        .saturating_add(3)
        .min(screen.height);
    let rect = centered(screen, width, height);
    let inner = panel(buffer, rect, palette.accent, palette.panel_bg)?;
    let title_style = Style::default()
        .fg(palette.accent)
        .bg(palette.panel_bg)
        .add_modifier(Modifier::BOLD);
    put_text(
        buffer,
        rect.x.saturating_add(2),
        rect.y,
        rect.width.saturating_sub(4),
        " Activity ",
        title_style,
    );
    let dim = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    let text = Style::default().fg(palette.text).bg(palette.panel_bg);
    let visible = usize::from(inner.height.saturating_sub(1).max(1));
    let first = menu
        .highlighted
        .saturating_sub(visible - 1)
        .min(items.len().saturating_sub(visible));
    let mut rows = Vec::new();
    for (slot, (index, item)) in items
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
        .enumerate()
    {
        let row_y = inner.y.saturating_add(slot as u16);
        if row_y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, row_y, inner.width, 1);
        let is_row = matches!(item.action, ClientContextMenuAction::ActivityRow(_));
        let style = if is_row && index == menu.highlighted {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else if is_row {
            text
        } else {
            dim
        };
        buffer.set_style(row, style);
        put_text(buffer, row.x, row.y, row.width, &item.label, style);
        if is_row {
            rows.push((row, index));
        }
    }
    let hint_y = inner.bottom().saturating_sub(1);
    if inner.height > 1 {
        put_text(buffer, inner.x, hint_y, inner.width, hint, dim);
    }
    Some(OverlayRender {
        area: rect,
        menu_rows: rows,
        ..OverlayRender::default()
    })
}

/// Rows the Sessions dialog draws around its session rows: two borders, the
/// header, the separator, the detail line and the key hint.
const SESSIONS_CHROME_ROWS: u16 = 6;

/// The "Sessions…" list as a centered table: a dim header, the session rows
/// (scrolled to keep the highlight visible), a separator, the highlighted
/// session's detail line and the key hint. Only session rows are hit targets.
fn render_sessions_menu(
    buffer: &mut Buffer,
    menu: &ClientContextMenuOverlay,
    view: &super::super::sessions::SessionsView,
    palette: &Palette,
) -> Option<OverlayRender> {
    use super::super::sessions::{
        session_detail, session_table_header, SessionColumns, HINT, HINT_LOADING,
    };
    let items = menu.items();
    let screen = buffer.area;
    let header = session_table_header(SessionColumns::of(view));
    let hint = if view.loading { HINT_LOADING } else { HINT };
    let detail_width = items
        .iter()
        .map(|item| display_width(&session_detail(view, Some(item.action), usize::MAX)))
        .max()
        .unwrap_or(0);
    let content = items
        .iter()
        .map(|item| display_width(&item.label))
        .chain([display_width(&header), display_width(hint), detail_width])
        .max()
        .unwrap_or(0);
    let cap = (u32::from(screen.width) * 4 / 5) as u16;
    let width = content.saturating_add(3).min(cap.max(24)).min(screen.width);
    let wanted_rows = (items.len() as u16).max(1);
    let height = wanted_rows
        .saturating_add(SESSIONS_CHROME_ROWS)
        .min(screen.height);
    let rect = centered(screen, width, height);
    let inner = panel(buffer, rect, palette.accent, palette.panel_bg)?;
    let title_style = Style::default()
        .fg(palette.accent)
        .bg(palette.panel_bg)
        .add_modifier(Modifier::BOLD);
    put_text(
        buffer,
        rect.x.saturating_add(2),
        rect.y,
        rect.width.saturating_sub(4),
        " Sessions ",
        title_style,
    );
    let dim = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    let text = Style::default().fg(palette.text).bg(palette.panel_bg);
    put_text(buffer, inner.x, inner.y, inner.width, &header, dim);

    let visible = usize::from(inner.height.saturating_sub(SESSIONS_CHROME_ROWS - 2).max(1));
    let first = menu
        .highlighted
        .saturating_sub(visible - 1)
        .min(items.len().saturating_sub(visible));
    let rows_y = inner.y.saturating_add(1);
    let mut rows = Vec::new();
    for (slot, (index, item)) in items
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
        .enumerate()
    {
        let row_y = rows_y.saturating_add(slot as u16);
        if row_y >= inner.bottom() {
            break;
        }
        let row = Rect::new(inner.x, row_y, inner.width, 1);
        let style = if index == menu.highlighted {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            text
        };
        buffer.set_style(row, style);
        put_text(buffer, row.x, row.y, row.width, &item.label, style);
        rows.push((row, index));
    }
    // More rows above or below: an arrow at the right end of the edge row.
    let last_slot = rows_y.saturating_add(visible as u16 - 1);
    if inner.width > 0 && last_slot < inner.bottom() {
        let arrow_x = inner.right() - 1;
        if first > 0 {
            put_text(buffer, arrow_x, rows_y, 1, "↑", dim);
        }
        if first + visible < items.len() {
            put_text(buffer, arrow_x, last_slot, 1, "↓", dim);
        }
    }

    let separator_y = rows_y.saturating_add(visible as u16);
    if separator_y < inner.bottom() {
        let border = Style::default().fg(palette.accent).bg(palette.panel_bg);
        for x in rect.x..rect.right() {
            let symbol = if x == rect.x {
                "├"
            } else if x + 1 == rect.right() {
                "┤"
            } else {
                "─"
            };
            buffer[(x, separator_y)]
                .set_symbol(symbol)
                .set_style(border);
        }
    }
    let detail = session_detail(
        view,
        items.get(menu.highlighted).map(|item| item.action),
        usize::from(inner.width),
    );
    if separator_y + 1 < inner.bottom() {
        put_text(buffer, inner.x, separator_y + 1, inner.width, &detail, text);
    }
    if separator_y + 2 < inner.bottom() {
        put_text(buffer, inner.x, separator_y + 2, inner.width, hint, dim);
    }
    Some(OverlayRender {
        area: rect,
        menu_rows: rows,
        ..OverlayRender::default()
    })
}

fn panel(
    b: &mut Buffer,
    a: Rect,
    c: ratatui::style::Color,
    bg: ratatui::style::Color,
) -> Option<Rect> {
    if a.width < 2 || a.height < 2 {
        return None;
    }
    let background = Style::default().bg(bg).remove_modifier(Modifier::DIM);
    let border = Style::default().fg(c).bg(bg).remove_modifier(Modifier::DIM);
    for y in a.y..a.bottom() {
        for x in a.x..a.right() {
            b[(x, y)].set_symbol(" ").set_style(background);
        }
    }
    for x in a.x..a.right() {
        b[(x, a.y)]
            .set_symbol(if x == a.x {
                "┌"
            } else if x + 1 == a.right() {
                "┐"
            } else {
                "─"
            })
            .set_style(border);
        let y = a.bottom() - 1;
        b[(x, y)]
            .set_symbol(if x == a.x {
                "└"
            } else if x + 1 == a.right() {
                "┘"
            } else {
                "─"
            })
            .set_style(border);
    }
    for y in a.y + 1..a.bottom() - 1 {
        b[(a.x, y)].set_symbol("│").set_style(border);
        b[(a.right() - 1, y)].set_symbol("│").set_style(border);
    }
    Some(Rect::new(a.x + 1, a.y + 1, a.width - 2, a.height - 2))
}
fn popup(a: Rect, w: u16, h: u16) -> Option<Rect> {
    popup_with_width_cap(a, w, h, 4)
}

fn popup_with_width_cap(a: Rect, w: u16, h: u16, width_cap: u16) -> Option<Rect> {
    let w = w.min(a.width.saturating_sub(width_cap));
    let h = h.min(a.height.saturating_sub(2));
    if w < 4 || h < 4 {
        return None;
    }
    Some(centered(a, w, h))
}
/// A `w`×`h` rect centered in `a`, shrunk to fit it.
fn centered(a: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(a.width);
    let h = h.min(a.height);
    Rect::new(a.x + (a.width - w) / 2, a.y + (a.height - h) / 2, w, h)
}
fn button(b: &mut Buffer, r: Rect, t: &str, s: Style) {
    b.set_style(r, s);
    let w = display_width(t).min(r.width);
    put_text(b, r.x + (r.width - w) / 2, r.y, w, t, s)
}
fn row(i: Rect, ws: &[u16], gap: u16, off: u16) -> Vec<Rect> {
    let total = ws.iter().sum::<u16>() + gap * (ws.len().saturating_sub(1) as u16);
    let mut x = i.x + i.width.saturating_sub(total) / 2;
    ws.iter()
        .map(|w| {
            let r = Rect::new(
                x,
                i.y + off.min(i.height.saturating_sub(1)),
                (*w).min(i.width.saturating_sub(x - i.x)),
                1,
            );
            x += *w + gap;
            r
        })
        .collect()
}

fn render_onboarding_overlay(
    b: &mut Buffer,
    k: &LiveKeybindConfig,
    p: &Palette,
) -> Option<OverlayRender> {
    let prefix = k.primary_prefix_label();
    let hint_width = display_width("  ")
        + display_width(&prefix)
        + display_width(crate::ui::ONBOARDING_PREFIX_SUFFIX)
        + display_width(crate::ui::ONBOARDING_HELP_LABEL)
        + display_width(crate::ui::ONBOARDING_HELP_SUFFIX);
    let outer = popup_with_width_cap(b.area, (hint_width + 5).max(64), 16, 3)?;
    let inner = panel(b, outer, p.accent, p.panel_bg)?;
    if inner.height < 11 {
        return Some(OverlayRender {
            area: outer,
            ..OverlayRender::default()
        });
    }
    let stack = crate::ui::modal_stack_areas(inner, 2, 0, 1, 1);
    let base = Style::default()
        .bg(p.panel_bg)
        .remove_modifier(Modifier::DIM);
    let title = base.fg(p.text).add_modifier(Modifier::BOLD);
    let muted = base.fg(p.overlay0);
    let text = base.fg(p.overlay1);
    let accent = base.fg(p.accent).add_modifier(Modifier::BOLD);

    put_text(
        b,
        stack.header.x,
        stack.header.y,
        stack.header.width,
        crate::ui::ONBOARDING_TITLE,
        title,
    );
    put_text(
        b,
        stack.header.x,
        stack.header.y.saturating_add(1),
        stack.header.width,
        crate::ui::ONBOARDING_SUBTITLE,
        muted,
    );

    let content = stack.content;
    for (offset, line) in crate::ui::ONBOARDING_DESCRIPTION.iter().enumerate() {
        put_text(
            b,
            content.x,
            content.y.saturating_add(offset as u16),
            content.width,
            line,
            text,
        );
    }

    let key_y = content.y.saturating_add(4);
    let mut key_x = content.x;
    for (value, style) in [
        ("  ", base),
        (prefix.as_str(), accent),
        (crate::ui::ONBOARDING_PREFIX_SUFFIX, text),
        (crate::ui::ONBOARDING_HELP_LABEL, accent),
        (crate::ui::ONBOARDING_HELP_SUFFIX, text),
    ] {
        let width = display_width(value);
        put_text(
            b,
            key_x,
            key_y,
            content.right().saturating_sub(key_x),
            value,
            style,
        );
        key_x = key_x.saturating_add(width);
    }
    put_text(
        b,
        content.x,
        content.y.saturating_add(5),
        content.width,
        crate::ui::ONBOARDING_NEXT,
        text,
    );

    let primary = crate::ui::onboarding_welcome_continue_rect(stack.actions.unwrap_or_default());
    button(
        b,
        primary,
        " ↵ continue ",
        Style::default()
            .fg(p.accent_foreground())
            .bg(p.accent)
            .add_modifier(Modifier::BOLD)
            .remove_modifier(Modifier::DIM),
    );
    Some(OverlayRender {
        area: outer,
        primary,
        ..OverlayRender::default()
    })
}

fn render_rename_overlay(
    b: &mut Buffer,
    v: &ClientRenameOverlay,
    p: &Palette,
) -> Option<OverlayRender> {
    let q = popup(b.area, 56, 7)?;
    let i = panel(b, q, p.accent, p.panel_bg)?;
    put_text(
        b,
        i.x,
        i.y,
        i.width,
        v.title,
        Style::default()
            .fg(p.text)
            .bg(p.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    let input = Rect::new(i.x, i.y + 2, i.width, 1);
    b.set_style(input, Style::default().fg(p.text).bg(p.surface0));
    let cursor = text_editor::render(
        b,
        Rect::new(input.x + 1, input.y, input.width.saturating_sub(1), 1),
        &v.input,
        Style::default().fg(p.text).bg(p.surface0),
    );
    let rs = row(i, &[8, 10, 12], 2, 3);
    let [save, clear, cancel] = rs.as_slice() else {
        return None;
    };
    let primary = if matches!(
        v.target,
        super::state::ClientRenameTarget::SendToLead { .. }
    ) {
        " ↵ send "
    } else {
        " ↵ save "
    };
    button(
        b,
        *save,
        primary,
        Style::default()
            .fg(p.accent_foreground())
            .bg(p.accent)
            .add_modifier(Modifier::BOLD),
    );
    let n = Style::default()
        .fg(p.text)
        .bg(p.surface0)
        .add_modifier(Modifier::BOLD);
    button(b, *clear, " ^c clear ", n);
    button(b, *cancel, " esc cancel ", n);
    Some(OverlayRender {
        area: q,
        primary: *save,
        clear: *clear,
        cancel: *cancel,
        navigator_popup: Rect::default(),
        navigator_search: Rect::default(),
        navigator_rows: Vec::new(),
        worktree_search: Rect::default(),
        worktree_rows: Vec::new(),
        cursor,
        ..OverlayRender::default()
    })
}

fn render_navigator_overlay(
    b: &mut Buffer,
    n: &ClientNavigatorOverlay,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    p: &Palette,
) -> Option<OverlayRender> {
    let a = b.area;
    let width = a.width.saturating_sub(4).min(116);
    let height = a.height.saturating_sub(2).min(42);
    if width < 4 || height < 9 {
        return None;
    }
    let q = Rect::new(
        a.x + (a.width - width) / 2,
        a.y + (a.height - height) / 2,
        width,
        height,
    )
    .intersection(a);
    let i = panel(b, q, p.accent, p.panel_bg)?;
    put_text(
        b,
        q.x + 2,
        q.y,
        q.width.saturating_sub(4),
        " Go to ",
        Style::default().fg(p.accent).bg(p.panel_bg),
    );
    let rows = super::aggregate_navigation::navigator_rows(endpoints, active_endpoint_id, n);
    let search = if n.search_focused {
        " / ".to_owned()
    } else if let Some(f) = n.filter {
        format!(
            " / {}",
            match f {
                ClientNavigatorFilter::Blocked => "blocked",
                ClientNavigatorFilter::Working => "working",
                ClientNavigatorFilter::Idle => "idle",
                ClientNavigatorFilter::Done => "done",
            }
        )
    } else if n.query.is_empty() {
        " / search agents and terminals".to_owned()
    } else {
        format!(" / {}", n.query)
    };
    let terminal_count = rows
        .iter()
        .filter(|row| matches!(row.target, ClientNavigatorTarget::Pane { .. }))
        .count();
    let count = format!(
        "{terminal_count} {}",
        if terminal_count == 1 {
            "terminal"
        } else {
            "terminals"
        }
    );
    put_text(
        b,
        i.x,
        i.y,
        i.width.saturating_sub(display_width(&count) + 1),
        &search,
        Style::default()
            .fg(if n.search_focused { p.text } else { p.overlay0 })
            .bg(p.panel_bg),
    );
    let cursor = if n.search_focused {
        text_editor::render(
            b,
            Rect::new(
                i.x + 3,
                i.y,
                i.width.saturating_sub(4 + display_width(&count)),
                1,
            ),
            &n.query,
            Style::default().fg(p.text).bg(p.panel_bg),
        )
    } else {
        None
    };
    put_right_text(
        b,
        i,
        i.y,
        &count,
        Style::default().fg(p.overlay0).bg(p.panel_bg),
    );
    put_text(
        b,
        i.x,
        i.y + 1,
        i.width,
        &"─".repeat(i.width as usize),
        Style::default().fg(p.surface1).bg(p.panel_bg),
    );
    let body = Rect::new(i.x, i.y + 2, i.width, i.height.saturating_sub(5));
    let selected = super::aggregate_navigation::navigator_selected_index(&rows, n).unwrap_or(0);
    let max = rows.len().saturating_sub(body.height as usize);
    let scroll = n
        .scroll
        .max(selected.saturating_sub(body.height.saturating_sub(1) as usize))
        .min(selected)
        .min(max);
    let metrics = crate::pane::ScrollMetrics {
        offset_from_bottom: max.saturating_sub(scroll),
        max_offset_from_bottom: max,
        viewport_rows: usize::from(body.height),
    };
    let scrollbar =
        (max > 0 && body.width > 1).then_some(Rect::new(body.right() - 1, body.y, 1, body.height));
    let row_width = body.width.saturating_sub(u16::from(scrollbar.is_some()));
    let mut row_hits = Vec::new();
    if rows.is_empty() {
        put_text(
            b,
            body.x,
            body.y,
            body.width,
            " No matching agents or terminals",
            Style::default().fg(p.overlay0).bg(p.panel_bg),
        );
    }
    for (ix, r) in rows
        .iter()
        .enumerate()
        .skip(scroll)
        .take(body.height as usize)
    {
        let rect = Rect::new(body.x, body.y + (ix - scroll) as u16, row_width, 1);
        row_hits.push((rect, r.target.clone()));
        let st = if r.stale {
            Style::default()
                .fg(p.overlay0)
                .bg(if ix == selected {
                    p.surface0
                } else {
                    p.panel_bg
                })
                .add_modifier(Modifier::DIM)
        } else if ix == selected {
            Style::default()
                .fg(p.accent_foreground())
                .bg(p.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(
                    if matches!(r.target, ClientNavigatorTarget::Machine { .. }) {
                        p.subtext0
                    } else {
                        p.text
                    },
                )
                .bg(p.panel_bg)
        };
        let is_pane = matches!(r.target, ClientNavigatorTarget::Pane { .. });
        let connector = if !is_pane {
            ""
        } else if rows
            .get(ix + 1)
            .is_some_and(|next| matches!(next.target, ClientNavigatorTarget::Pane { .. }))
        {
            "├─ "
        } else {
            "└─ "
        };
        let padding = u16::from(r.depth.saturating_sub(u8::from(is_pane))) * 2 + 1;
        let connector_x = rect.x + padding;
        let indent = format!("{:width$}{connector}", "", width = usize::from(padding));
        let current = if r.current { "◆ " } else { "" };
        let status = r.status.map(status_dot).unwrap_or_default();
        let status_separator = if status.is_empty() { "" } else { " " };
        let label = format!("{indent}{current}{status}{status_separator}{}", r.label);
        let st = if r.status.is_none() {
            st.add_modifier(Modifier::BOLD)
        } else {
            st
        };
        b.set_style(rect, st);
        let columns = if r.status.is_some() {
            if rect.width >= 64 {
                24
            } else if rect.width >= 36 {
                12
            } else {
                0
            }
        } else {
            0
        };
        put_text(
            b,
            rect.x,
            rect.y,
            rect.width.saturating_sub(columns),
            &label,
            st,
        );
        if is_pane {
            put_text(
                b,
                connector_x,
                rect.y,
                rect.right().saturating_sub(connector_x).min(2),
                connector,
                if r.stale || ix == selected {
                    st
                } else {
                    st.fg(p.overlay0)
                },
            );
        }
        if let Some(status) = r.status {
            let prefix = format!("{indent}{current}");
            let status_style = if r.stale || ix == selected {
                st
            } else {
                Style::default().fg(status_color(status, p)).bg(p.panel_bg)
            };
            put_text(
                b,
                rect.x.saturating_add(display_width(&prefix)),
                rect.y,
                display_width(status_dot(status)),
                status_dot(status),
                status_style,
            );
            let meta_style = if r.stale || ix == selected {
                st
            } else {
                st.fg(p.overlay0)
            };
            if columns > 0 {
                put_text(
                    b,
                    rect.right() - columns + 1,
                    rect.y,
                    11,
                    r.agent.as_deref().unwrap_or("terminal"),
                    meta_style,
                );
            }
            if columns == 24 {
                put_text(
                    b,
                    rect.right() - 11,
                    rect.y,
                    11,
                    if r.agent.is_some() {
                        status_text(status)
                    } else {
                        "shell"
                    },
                    meta_style,
                );
            }
        }
        let machine_status = match &r.target {
            ClientNavigatorTarget::Machine { endpoint_id } if !endpoint_id.is_local() => endpoints
                .iter()
                .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
                .map(|endpoint| endpoint.status),
            _ => None,
        };
        if let Some(status) = machine_status {
            let (glyph, state, color) = endpoint_status_presentation(status, p);
            let signal = if status == ClientEndpointStatus::Online {
                glyph.to_owned()
            } else {
                format!("{glyph} {state}")
            };
            let signal_style = if ix == selected {
                st
            } else {
                Style::default()
                    .fg(color)
                    .bg(p.panel_bg)
                    .add_modifier(if r.stale {
                        Modifier::DIM
                    } else {
                        Modifier::empty()
                    })
            };
            put_right_text(b, rect, rect.y, &signal, signal_style);
        } else if r.status.is_none() && !r.meta.is_empty() {
            let label_width = display_width(&label).min(rect.width);
            let meta = Rect::new(
                rect.x.saturating_add(label_width).saturating_add(1),
                rect.y,
                rect.width.saturating_sub(label_width.saturating_add(1)),
                1,
            );
            put_right_text(b, meta, rect.y, &r.meta, st)
        }
    }
    if let Some(track) = scrollbar {
        crate::ui::render_scrollbar_buffer(b, metrics, track, p.overlay0, p.overlay1, "▐");
    }
    if let Some(r) = rows.get(selected) {
        put_text(
            b,
            i.x,
            i.bottom() - 3,
            i.width,
            &format!(" {}", r.detail),
            Style::default().fg(p.subtext0).bg(p.panel_bg),
        );
        put_text(
            b,
            i.x,
            i.bottom() - 2,
            i.width,
            &format!(" {}", r.meta),
            Style::default().fg(p.overlay0).bg(p.panel_bg),
        );
    }
    put_text(
        b,
        i.x,
        i.bottom() - 1,
        i.width,
        if n.search_focused {
            " search type · move ↑↓/ctrl+n/p · open enter · back esc"
        } else {
            " ↑↓/j/k rows · ←→ workspace · / search · a/b/w/i/d filter · enter open · esc close"
        },
        Style::default().fg(p.overlay0).bg(p.panel_bg),
    );
    Some(OverlayRender {
        area: q,
        primary: Rect::default(),
        clear: Rect::default(),
        cancel: Rect::default(),
        navigator_popup: q,
        navigator_search: Rect::new(i.x, i.y, i.width, 1),
        navigator_rows: row_hits,
        navigator_scrollbar: scrollbar.unwrap_or_default(),
        navigator_scroll_metrics: Some(metrics),
        worktree_search: Rect::default(),
        worktree_rows: Vec::new(),
        cursor,
        ..OverlayRender::default()
    })
}

fn help_lines(
    keybinds: &LiveKeybindConfig,
    query: &str,
    palette: &Palette,
) -> Vec<(usize, ratatui::text::Line<'static>)> {
    use crate::input::KeybindHelpSection;
    use ratatui::text::{Line, Span};

    let groups = crate::input::filter_keybind_help_groups(
        crate::input::keybind_help_groups(&keybinds.keybinds, &keybinds.prefix),
        query,
    );
    if groups.is_empty() {
        let message = " no matching keybinds";
        return vec![(
            message.chars().count(),
            Line::from(Span::styled(
                message,
                Style::default().fg(palette.overlay1).bg(palette.panel_bg),
            )),
        )];
    }

    let bg = Style::default().bg(palette.panel_bg);
    // One key column for the whole sheet; unusually long keys push their
    // own label instead of widening every row.
    let key_width = groups
        .iter()
        .flat_map(|(_, _, entries)| entries.iter())
        .map(|(key, _)| unicode_width::UnicodeWidthStr::width(key.as_str()))
        .filter(|width| *width <= 16)
        .max()
        .unwrap_or(8)
        .max(8);
    let mut lines = Vec::new();
    let mut section = None;
    for (group_section, group, entries) in groups {
        if section != Some(group_section) {
            section = Some(group_section);
            let (title, detail) = match group_section {
                KeybindHelpSection::Prefix => (
                    "PREFIX COMMANDS",
                    format!(" press {}, then", keybinds.primary_prefix_label()),
                ),
                KeybindHelpSection::Direct => ("DIRECT SHORTCUTS", " no prefix needed".to_owned()),
                KeybindHelpSection::Modes => ("MODES & MOUSE", String::new()),
            };
            if !lines.is_empty() {
                lines.push((0, Line::raw("")));
            }
            let title = format!(" {title} ");
            lines.push((
                title.chars().count() + detail.chars().count() + 1,
                Line::from(vec![
                    Span::raw(" "),
                    Span::styled(
                        title,
                        Style::default()
                            .fg(palette.accent_foreground())
                            .bg(palette.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(detail, bg.fg(palette.overlay0)),
                ]),
            ));
        }
        lines.push((
            group.chars().count() + 1,
            Line::from(Span::styled(
                format!(" {group}"),
                bg.fg(palette.accent).add_modifier(Modifier::BOLD),
            )),
        ));
        for (key, label) in entries {
            let pad = key_width.saturating_sub(unicode_width::UnicodeWidthStr::width(key.as_str()));
            let padded_key = format!("   {key}{} ", " ".repeat(pad));
            let width = padded_key.chars().count() + label.chars().count();
            lines.push((
                width,
                Line::from(vec![
                    Span::styled(
                        padded_key,
                        bg.fg(palette.mauve).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(label.into_owned(), bg.fg(palette.text)),
                ]),
            ));
        }
    }
    lines
}

fn render_help_overlay(
    b: &mut Buffer,
    h: &ClientHelpOverlay,
    k: &LiveKeybindConfig,
    p: &Palette,
) -> Option<OverlayRender> {
    use ratatui::widgets::{Paragraph, Widget, Wrap};

    let q = popup(b.area, 80, 34)?;
    let i = panel(b, q, p.accent, p.panel_bg)?;
    if i.width < 20 || i.height < 6 {
        return None;
    }
    put_text(
        b,
        i.x,
        i.y,
        i.width,
        " keybinds · cheat-sheet",
        Style::default()
            .fg(p.text)
            .bg(p.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    let close = Rect::new(i.right() - 13, i.y, 13, 1);
    button(
        b,
        close,
        if h.search_focused {
            " esc back "
        } else {
            " esc close "
        },
        Style::default()
            .fg(p.accent_foreground())
            .bg(p.accent)
            .add_modifier(Modifier::BOLD),
    );
    let sy = i.y + 1;
    put_text(
        b,
        i.x,
        sy,
        i.width,
        &if h.search_focused {
            " / ".to_owned()
        } else {
            " / press / to filter by command or shortcut".to_owned()
        },
        Style::default()
            .fg(if h.search_focused { p.text } else { p.overlay0 })
            .bg(p.panel_bg),
    );
    let cursor = if h.search_focused {
        text_editor::render(
            b,
            Rect::new(i.x + 3, sy, i.width.saturating_sub(3), 1),
            &h.query,
            Style::default().fg(p.text).bg(p.panel_bg),
        )
    } else {
        None
    };

    let body = Rect::new(i.x, i.y + 3, i.width, i.height.saturating_sub(5));
    let lines = help_lines(k, &h.query, p);
    let viewport_rows = usize::from(body.height.max(1));
    let wrapped_rows = |width: u16| {
        let width = usize::from(width.max(1));
        lines
            .iter()
            .map(|(line_width, _)| line_width.max(&1).div_ceil(width))
            .sum::<usize>()
    };
    let needs_scrollbar = wrapped_rows(body.width) > viewport_rows;
    let text_area = if needs_scrollbar {
        Rect::new(body.x, body.y, body.width.saturating_sub(1), body.height)
    } else {
        body
    };
    let total_rows = wrapped_rows(text_area.width);
    let max_scroll = total_rows.saturating_sub(viewport_rows);
    let scroll = h.scroll.min(max_scroll);
    let metrics = crate::pane::ScrollMetrics {
        offset_from_bottom: max_scroll.saturating_sub(scroll),
        max_offset_from_bottom: max_scroll,
        viewport_rows,
    };
    let scrollbar = needs_scrollbar.then_some(Rect::new(
        body.right().saturating_sub(1),
        body.y,
        1,
        body.height,
    ));
    Widget::render(
        Paragraph::new(lines.into_iter().map(|(_, line)| line).collect::<Vec<_>>())
            .wrap(Wrap { trim: false })
            .scroll((u16::try_from(scroll).unwrap_or(u16::MAX), 0)),
        text_area,
        b,
    );
    if let Some(track) = scrollbar {
        if let Some(thumb) = crate::ui::scrollbar_thumb(metrics, track) {
            for y in track.y..track.bottom() {
                b[(track.x, y)]
                    .set_symbol("▐")
                    .set_style(Style::default().fg(p.overlay0).bg(p.panel_bg));
            }
            for y in thumb.top..thumb.top.saturating_add(thumb.len) {
                b[(track.x, y)]
                    .set_symbol("▐")
                    .set_style(Style::default().fg(p.overlay1).bg(p.panel_bg));
            }
        }
    }

    put_text(
        b,
        i.x,
        i.bottom() - 1,
        i.width,
        if h.search_focused {
            " edit ←→/home/end · kill ^u/^k · yank ^y · scroll ↑↓ · back esc"
        } else {
            " search / · scroll j/k/↑↓/pgup/pgdn · close esc/q"
        },
        Style::default().fg(p.overlay0).bg(p.panel_bg),
    );
    Some(OverlayRender {
        area: q,
        cancel: close,
        help_popup: q,
        help_scrollbar: scrollbar.unwrap_or_default(),
        help_scroll_metrics: Some(metrics),
        help_max_scroll: max_scroll,
        cursor,
        ..OverlayRender::default()
    })
}
fn render_confirm_close_overlay(
    b: &mut Buffer,
    c: &ClientConfirmCloseOverlay,
    p: &Palette,
) -> Option<OverlayRender> {
    // A jonggrang team action lists one change per line, wrapped.
    let (width, lines) = match &c.jonggrang_confirm {
        Some(_) => {
            let width = 84.min(b.area.width.saturating_sub(4));
            let lines: Vec<String> = c
                .detail
                .lines()
                .flat_map(|l| wrap_words(l, width.saturating_sub(5) as usize))
                .collect();
            (width, lines)
        }
        // An open request: the full URL, hard-wrapped (it has no spaces),
        // as far as the screen allows.
        None if c.open_url.is_some() => {
            let width = 100.min(b.area.width.saturating_sub(4));
            let text_width = width.saturating_sub(4).max(8) as usize;
            let max_lines = b.area.height.saturating_sub(9).max(3) as usize;
            let mut lines: Vec<String> = Vec::new();
            for line in c.detail.lines() {
                if line.starts_with("  ") {
                    lines.extend(wrap_chars(line, text_width));
                } else {
                    lines.extend(wrap_plain(line, text_width));
                }
            }
            if lines.len() > max_lines {
                let hidden = lines.len() - max_lines + 1;
                lines.truncate(max_lines - 1);
                lines.push(format!("… ({hidden} more lines do not fit this window)"));
            }
            (width, lines)
        }
        // Any other confirm: its detail wrapped at word boundaries, so a
        // long one grows the dialog instead of being cut at its edge.
        None => {
            let width = 64.min(b.area.width.saturating_sub(4));
            let lines: Vec<String> = c
                .detail
                .lines()
                .flat_map(|l| wrap_plain(l, width.saturating_sub(4) as usize))
                .collect();
            (width, lines)
        }
    };
    let n = lines.len().max(1) as u16;
    let q = popup(b.area, width, 5 + n)?;
    let i = panel(b, q, p.red, p.panel_bg)?;
    put_text(
        b,
        i.x,
        i.y,
        i.width,
        &format!(" {}", c.title),
        Style::default()
            .fg(p.red)
            .bg(p.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    for (k, line) in lines.iter().enumerate() {
        let indent = if k > 0 && line.starts_with(' ') {
            ""
        } else {
            " "
        };
        put_text(
            b,
            i.x,
            i.y + 1 + k as u16,
            i.width,
            &format!("{indent}{line}"),
            Style::default().fg(p.text).bg(p.panel_bg),
        );
    }
    let label = c
        .jonggrang_confirm
        .as_ref()
        .map_or(" ↵ confirm ", |run| run.button);
    let clipboard = c.clipboard_write.is_some() || c.open_url.is_some();
    let label = if c.open_url.is_some() {
        " y open "
    } else if clipboard {
        " y copy "
    } else {
        label
    };
    let now = c
        .jonggrang_confirm
        .as_ref()
        .is_some_and(|run| run.now.is_some());
    let widths: &[u16] = if now { &[13, 13, 12] } else { &[13, 12] };
    let rs = row(i, widths, 2, 2 + n);
    let (ok, now_button, cancel) = match rs.as_slice() {
        [ok, cancel] => (ok, None, cancel),
        [ok, now, cancel] => (ok, Some(*now), cancel),
        _ => return None,
    };
    if let Some(r) = now_button {
        button(
            b,
            r,
            " n apply now ",
            Style::default()
                .fg(p.fill_foreground())
                .bg(p.peach)
                .add_modifier(Modifier::BOLD),
        );
    }
    button(
        b,
        *ok,
        label,
        Style::default()
            .fg(p.fill_foreground())
            .bg(p.red)
            .add_modifier(Modifier::BOLD),
    );
    button(
        b,
        *cancel,
        if clipboard {
            " n cancel "
        } else {
            " esc cancel "
        },
        Style::default()
            .fg(p.text)
            .bg(p.surface0)
            .add_modifier(Modifier::BOLD),
    );
    Some(OverlayRender {
        area: q,
        primary: *ok,
        // The "apply now" button, when offered (a click runs `now`).
        clear: now_button.unwrap_or_default(),
        cancel: *cancel,
        navigator_popup: Rect::default(),
        navigator_search: Rect::default(),
        navigator_rows: Vec::new(),
        worktree_search: Rect::default(),
        worktree_rows: Vec::new(),
        cursor: None,
        ..OverlayRender::default()
    })
}

/// Split `line` into pieces of at most `width` columns at spaces, with no
/// hanging indent (prose). A word longer than `width` keeps a line of its
/// own.
/// Split `line` into pieces of at most `width` characters, anywhere (URLs).
fn wrap_chars(line: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    chars
        .chunks(width.max(8))
        .map(|chunk| chunk.iter().collect())
        .collect()
}

fn wrap_plain(line: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in line.split(' ').filter(|word| !word.is_empty()) {
        let fits = display_width(&cur) as usize + 1 + display_width(word) as usize <= width;
        if !cur.is_empty() && !fits {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    out.push(cur);
    out
}

/// Split `line` into pieces of at most `width` columns at spaces;
/// continuation pieces are indented three columns.
fn wrap_words(line: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in line.split(' ') {
        let limit = if out.is_empty() { width } else { width - 3 };
        let fits = display_width(&cur) as usize + 1 + display_width(word) as usize <= limit;
        if !cur.is_empty() && !fits {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    out.push(cur);
    out.into_iter()
        .enumerate()
        .map(|(k, l)| if k == 0 { l } else { format!("   {l}") })
        .collect()
}

/// The "Open project" picker (`project_picker.rs`): a filter, Recent, the
/// fixed rows; or its Browse / New project view.
fn render_project_picker(
    b: &mut Buffer,
    v: &crate::client::shell::overlay_input::project_picker::ProjectPickerOverlay,
    p: &Palette,
) -> Option<OverlayRender> {
    use crate::client::shell::overlay_input::project_picker::{
        NewField, PickerRow, PickerView, RecentState,
    };
    let title_style = Style::default()
        .fg(p.text)
        .bg(p.panel_bg)
        .add_modifier(Modifier::BOLD);
    let text = Style::default().fg(p.text).bg(p.panel_bg);
    let dim = Style::default().fg(p.overlay0).bg(p.panel_bg);
    let input_style = Style::default().fg(p.text).bg(p.surface0);
    let picked = Style::default()
        .fg(p.accent_foreground())
        .bg(p.accent)
        .add_modifier(Modifier::BOLD);
    let error_style = Style::default().fg(p.red).bg(p.panel_bg);
    let home = v.home.clone();
    let short = |path: &str| super::super::sessions::shorten_home(path, &home);

    if let PickerView::ConfirmSwitch {
        name,
        session,
        path,
    } = &v.view
    {
        // "Already running in session X. Open it?": a small centered box.
        let question = format!("{name} is already running in session {session}. Open it?");
        let width = (display_width(&question) + 4).clamp(40, 72);
        let q = popup(b.area, width, 7)?;
        let i = panel(b, q, p.accent, p.panel_bg)?;
        put_text(b, i.x, i.y, i.width, "Open project", title_style);
        let shown = super::super::sessions::truncate_middle(&question, usize::from(i.width));
        put_text(b, i.x, i.y + 2, i.width, &shown, text);
        let dir = super::super::sessions::truncate_middle(
            &short(&path.to_string_lossy()),
            usize::from(i.width),
        );
        put_text(b, i.x, i.y + 3, i.width, &dir, dim);
        put_text(
            b,
            i.x,
            i.bottom() - 1,
            i.width,
            "↵ switch to that session  m move it here  esc cancel",
            dim,
        );
        return Some(OverlayRender {
            area: q,
            ..OverlayRender::default()
        });
    }

    // Lines of the body under the title and input. A path is cut from its
    // middle to fit beside the status, which is never cut (only shortened).
    struct Line<'a> {
        text: String,
        path: bool,
        project: Option<&'a crate::client::shell::overlay_input::project_picker::RecentProject>,
        style: Style,
    }
    let line = |text: String, style: Style| Line {
        text,
        path: false,
        project: None,
        style,
    };
    let mut lines: Vec<Line> = Vec::new();
    let (title, hint, input) = match &v.view {
        PickerView::List => {
            let rows = v.rows();
            let mut fixed_started = false;
            match &v.recent {
                RecentState::Loading => lines.push(line("Recent: loading…".into(), dim)),
                RecentState::Loaded(all) if !all.is_empty() => {
                    lines.push(line("Recent".into(), dim))
                }
                RecentState::Loaded(_) => lines.push(line(
                    "No recent projects yet: Browse folder… or New project…".into(),
                    dim,
                )),
                RecentState::Unavailable => {}
            }
            for (index, row) in rows.iter().enumerate() {
                let style = if index == v.selected { picked } else { text };
                match row {
                    PickerRow::Recent(at) => {
                        let Some(project) = v.recent_row(*at) else {
                            continue;
                        };
                        lines.push(Line {
                            text: short(&project.path),
                            path: true,
                            project: Some(project),
                            style,
                        });
                    }
                    PickerRow::Fixed(fixed) => {
                        if !fixed_started && !lines.is_empty() {
                            lines.push(line(String::new(), dim));
                        }
                        fixed_started = true;
                        lines.push(line(format!("  {}", fixed.label()), style));
                    }
                }
            }
            (
                "Open project",
                "↑↓ move  ↵ open  esc cancel",
                Some(("filter", &v.filter)),
            )
        }
        PickerView::Browse {
            input,
            matches,
            selected,
            listing,
        } => {
            for (index, path) in matches.iter().enumerate() {
                let style = if Some(index) == *selected {
                    picked
                } else {
                    text
                };
                lines.push(Line {
                    text: short(path),
                    path: true,
                    project: None,
                    style,
                });
            }
            if matches.is_empty() {
                let empty = if listing.is_some() || v.pending.is_none() {
                    "  no matching folders"
                } else {
                    "  looking…"
                };
                lines.push(line(empty.into(), dim));
            }
            (
                "Browse folder",
                "tab complete  ↑↓ choose  ↵ open  esc back",
                Some(("path", input)),
            )
        }
        PickerView::New { .. } => {
            lines.push(line(format!("  {}", v.new_hint()), dim));
            ("New project", "tab next field  ↵ create  esc back", None)
        }
        PickerView::Clone { input, .. } => {
            lines.push(line(format!("  {}", v.clone_hint()), dim));
            (
                "Clone from git: Repository URL or owner/repo",
                "↵ clone and open  esc back",
                Some(("repo", input)),
            )
        }
        PickerView::ConfirmSwitch { .. } => return None,
    };

    let body_cap: u16 = 14;
    let body_rows = (lines.len() as u16).min(body_cap);
    let fields = if input.is_some() { 1 } else { 2 };
    let error_rows = u16::from(v.error.is_some() || v.busy.is_some());
    let height = 2 + 1 + 1 + fields * 2 + body_rows + error_rows + 2;
    let q = popup(b.area, 72, height)?;
    let i = panel(b, q, p.accent, p.panel_bg)?;
    put_text(b, i.x, i.y, i.width, title, title_style);
    let mut y = i.y + 2;
    let mut cursor = None;
    let mut field = |b: &mut Buffer, y: u16, label: &str, editor: &TextEditor, focused: bool| {
        let label_w = 8u16.min(i.width);
        put_text(b, i.x, y, label_w, label, dim);
        let area = Rect::new(i.x + label_w, y, i.width.saturating_sub(label_w), 1);
        b.set_style(area, input_style);
        let c = text_editor::render(
            b,
            Rect::new(area.x + 1, y, area.width.saturating_sub(1), 1),
            editor,
            input_style,
        );
        if focused {
            cursor = c;
        }
    };
    match (&v.view, input) {
        (_, Some((label, editor))) => {
            field(b, y, label, editor, true);
            y += 2;
        }
        (
            PickerView::New {
                name,
                parent,
                focus,
                ..
            },
            None,
        ) => {
            field(b, y, "name", name, *focus == NewField::Name);
            field(b, y + 1, "in", parent, *focus == NewField::Parent);
            y += 3;
        }
        _ => {}
    }
    if let Some(error) = &v.error {
        put_text(b, i.x, y, i.width, error, error_style);
        y += 1;
    } else if let Some(busy) = v.busy {
        put_text(b, i.x, y, i.width, busy, dim);
        y += 1;
    }
    // Keep the selected line in view.
    let selected_line = lines
        .iter()
        .position(|line| line.style == picked)
        .unwrap_or(0);
    let skip = selected_line.saturating_sub(usize::from(body_rows).saturating_sub(1));
    // A path keeps at least this many columns beside its status.
    const PATH_MIN: usize = 16;
    for line in lines.iter().skip(skip).take(usize::from(body_rows)) {
        let style = &line.style;
        let row = Rect::new(i.x, y, i.width, 1);
        b.set_style(row, *style);
        let width = usize::from(i.width);
        let status = line
            .project
            .and_then(|project| {
                // Indent, path, a gap, then the status.
                let path_min = usize::from(display_width(&line.text)).min(PATH_MIN);
                project.status_fitted(width.saturating_sub(2 + path_min + 1))
            })
            .unwrap_or_default();
        let status_w = display_width(&status).min(i.width);
        let room = i.width.saturating_sub(status_w + u16::from(status_w > 0));
        let shown = if line.path {
            let path = crate::client::shell::overlay_input::project_picker::truncate_path(
                &line.text,
                usize::from(room).saturating_sub(2),
            );
            format!("  {path}")
        } else {
            super::super::sessions::truncate_middle(&line.text, usize::from(room))
        };
        put_text(b, i.x, y, room, &shown, *style);
        if status_w > 0 {
            let status_style = if *style == picked {
                *style
            } else {
                Style::default().fg(p.green).bg(p.panel_bg)
            };
            put_text(b, i.right() - status_w, y, status_w, &status, status_style);
        }
        y += 1;
    }
    put_text(b, i.x, i.bottom() - 1, i.width, hint, dim);
    Some(OverlayRender {
        area: q,
        cursor,
        ..OverlayRender::default()
    })
}

/// A local MCP tool call waiting for the user (`local_mcp_confirm.rs`): the
/// oldest request, who the server says asked, the argument summary, the
/// countdown to the broker's own deny and how many more wait.
fn render_local_mcp_confirm(
    b: &mut Buffer,
    v: &crate::client::shell::overlay_input::local_mcp_confirm::LocalMcpConfirmOverlay,
    now: std::time::Instant,
    p: &Palette,
) -> Option<OverlayRender> {
    use crate::client::shell::overlay_input::local_mcp_confirm::{
        CONFIRM_HINT_ALLOW, CONFIRM_HINT_ALLOW_OPERATOR, CONFIRM_HINT_DENY,
    };
    let ask = v.pending.first()?;
    let width = 72.min(b.area.width.saturating_sub(4));
    let wrap = width.saturating_sub(4) as usize;
    let text = Style::default().fg(p.text).bg(p.panel_bg);
    let dim = Style::default().fg(p.overlay0).bg(p.panel_bg);
    let mut lines: Vec<(String, Style)> = wrap_plain(&ask.requested_by(), wrap)
        .into_iter()
        .map(|l| (l, dim))
        .collect();
    let args = if ask.args.is_empty() {
        "(no arguments)"
    } else {
        ask.args.as_str()
    };
    lines.extend(
        args.lines()
            .flat_map(|l| wrap_plain(l, wrap))
            .take(6)
            .map(|l| (l, text)),
    );
    lines.push((String::new(), text));
    let secs = ask.secs_left(now);
    let more = v.pending.len() - 1;
    let status = if more > 0 {
        format!("denied in {secs}s unless you answer · {more} more")
    } else {
        format!("denied in {secs}s unless you answer")
    };
    lines.push((status, Style::default().fg(p.peach).bg(p.panel_bg)));
    let n = lines.len() as u16;
    let q = popup(b.area, width, 4 + n)?;
    let i = panel(b, q, p.peach, p.panel_bg)?;
    put_text(
        b,
        i.x,
        i.y,
        i.width,
        &format!(" {}", ask.title()),
        Style::default()
            .fg(p.peach)
            .bg(p.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    for (k, (line, style)) in lines.iter().enumerate() {
        put_text(
            b,
            i.x,
            i.y + 1 + k as u16,
            i.width,
            &format!(" {line}"),
            *style,
        );
    }
    // The allow keys are dead (and drawn dim) until the request is armed.
    let live = Style::default()
        .fg(p.text)
        .bg(p.panel_bg)
        .add_modifier(Modifier::BOLD);
    let armed = v.armed_at.is_some_and(|at| now >= at);
    let allow = if ask.operator {
        format!(" {CONFIRM_HINT_ALLOW_OPERATOR}   ")
    } else {
        format!(" {CONFIRM_HINT_ALLOW}   ")
    };
    put_text(
        b,
        i.x,
        i.y + 1 + n,
        i.width,
        &allow,
        if armed { live } else { dim },
    );
    let skip = (allow.chars().count() as u16).min(i.width);
    put_text(
        b,
        i.x + skip,
        i.y + 1 + n,
        i.width - skip,
        CONFIRM_HINT_DENY,
        live,
    );
    Some(OverlayRender {
        area: q,
        ..OverlayRender::default()
    })
}

/// "MCP servers…" (`local_mcp.rs`): the local MCP servers and their status
/// for this connection, or one of the dialog's sub-views.
fn render_local_mcp(
    b: &mut Buffer,
    v: &crate::client::shell::overlay_input::local_mcp::LocalMcpOverlay,
    p: &Palette,
) -> Option<OverlayRender> {
    use crate::client::shell::overlay_input::local_mcp::{
        mask_pair, McpRow, McpStatus, McpView, ENTRY_ACTIONS,
    };
    let title_style = Style::default()
        .fg(p.text)
        .bg(p.panel_bg)
        .add_modifier(Modifier::BOLD);
    let text = Style::default().fg(p.text).bg(p.panel_bg);
    let dim = Style::default().fg(p.overlay0).bg(p.panel_bg);
    let input_style = Style::default().fg(p.text).bg(p.surface0);
    let picked = Style::default()
        .fg(p.accent_foreground())
        .bg(p.accent)
        .add_modifier(Modifier::BOLD);
    let error_style = Style::default().fg(p.red).bg(p.panel_bg);
    let ok_style = Style::default().fg(p.green).bg(p.panel_bg);

    // (text, style, right-aligned status and its style)
    type Line = (String, Style, Option<(String, Style)>);
    let mut lines: Vec<Line> = Vec::new();
    let check = |on: bool| if on { "[x]" } else { "[ ]" };
    let pick = |selected: bool| if selected { picked } else { text };
    let mut add_editors: Vec<(&str, &TextEditor, bool, bool)> = Vec::new();
    match &v.view {
        McpView::List => {
            let connection = match (&v.connection.remote, &v.connection.machine) {
                (Some((target, session)), Some(machine)) => {
                    format!("attached to {session} on {machine} ({target})")
                }
                (Some((target, session)), None) => format!("attached to {session} on {target}"),
                (None, _) => "not attached to a remote team: nothing is forwarded from here".into(),
            };
            lines.push((connection, dim, None));
            lines.push((String::new(), dim, None));
            if v.entries.is_none() {
                lines.push(("loading…".into(), dim, None));
            } else if v.entries().is_empty() {
                lines.push((
                    "No local MCP servers yet: Add… or Import…".into(),
                    dim,
                    None,
                ));
            }
            for (index, row) in v.rows().iter().enumerate() {
                let selected = index == v.selected;
                match row {
                    McpRow::Entry(at) => {
                        let Some(entry) = v.entries().get(*at) else {
                            continue;
                        };
                        let status = v.status_of(entry);
                        let status_style = match status {
                            McpStatus::Forwarded => ok_style,
                            McpStatus::Error(_) => error_style,
                            _ => dim,
                        };
                        let tools = if entry.tools.is_empty() {
                            "all tools".to_owned()
                        } else {
                            format!("{} tool(s)", entry.tools.len())
                        };
                        lines.push((
                            format!(
                                "  {:<18} {:<5}  scope {}  {tools}",
                                entry.name,
                                entry.transport,
                                entry.scope.describe()
                            ),
                            pick(selected),
                            Some((
                                status.label().to_owned(),
                                if selected { picked } else { status_style },
                            )),
                        ));
                        if selected {
                            lines.push((format!("      {}", entry.target()), dim, None));
                            if let Some(secrets) = entry.secrets() {
                                lines.push((format!("      {secrets}"), dim, None));
                            }
                            if let McpStatus::Error(error) = status {
                                lines.push((format!("      {error}"), error_style, None));
                            }
                        }
                    }
                    McpRow::Add | McpRow::Import => {
                        if matches!(row, McpRow::Add) {
                            lines.push((String::new(), dim, None));
                        }
                        let label = if matches!(row, McpRow::Add) {
                            "  Add…"
                        } else {
                            "  Import from Claude Code…"
                        };
                        lines.push((label.into(), pick(selected), None));
                    }
                }
            }
        }
        McpView::Actions { name, selected } => {
            let enabled = v.entry(name).is_some_and(|e| e.enabled);
            for (index, action) in ENTRY_ACTIONS.iter().enumerate() {
                lines.push((
                    format!("  {}", action.label(enabled)),
                    pick(index == *selected),
                    None,
                ));
            }
        }
        McpView::Add {
            name,
            target,
            pairs,
            focus,
        } => {
            add_editors.push(("name", name, *focus == 0, false));
            add_editors.push(("run", target, *focus == 1, false));
            for (index, pair) in pairs.iter().enumerate() {
                add_editors.push(("K=V", pair, *focus == index + 2, true));
            }
            lines.push((
                "run: a command line (stdio), or an http(s):// URL".into(),
                dim,
                None,
            ));
            lines.push((
                "K=V: env for a command, headers for a URL; values stay on this machine".into(),
                dim,
                None,
            ));
        }
        McpView::Import { rows, selected } => {
            if rows.is_empty() {
                lines.push(("looking…".into(), dim, None));
            }
            for (index, row) in rows.iter().enumerate() {
                let style = pick(index == *selected);
                match &row.name {
                    Ok(name) => {
                        let renamed = if *name == row.original {
                            String::new()
                        } else {
                            format!(" (was {})", row.original)
                        };
                        lines.push((
                            format!("{} {name}{renamed}  {}", check(row.checked), row.detail),
                            style,
                            None,
                        ));
                    }
                    Err(why) => lines.push((
                        format!("  - {}  skipped: {why}", row.original),
                        if index == *selected { picked } else { dim },
                        None,
                    )),
                }
            }
        }
        McpView::Scope {
            choices, selected, ..
        } => {
            for (index, choice) in choices.iter().enumerate() {
                let on = index == *selected;
                lines.push((
                    format!("{} {}", if on { "(•)" } else { "( )" }, choice.label()),
                    pick(on),
                    None,
                ));
            }
            if v.connection.remote.is_none() {
                lines.push((
                    "attach to a remote team to scope to its machine or session".into(),
                    dim,
                    None,
                ));
            }
        }
        McpView::Tools {
            tools, selected, ..
        } => {
            if tools.is_empty() {
                lines.push(("starting the server…".into(), dim, None));
            }
            for (index, (tool, on)) in tools.iter().enumerate() {
                lines.push((
                    format!("{} {tool}", check(*on)),
                    pick(index == *selected),
                    None,
                ));
            }
        }
        McpView::ConfirmRemove { name } => {
            lines.push((
                format!("Remove the local MCP server {name}? Agents lose local-{name}."),
                text,
                None,
            ));
        }
    }

    let (title, hint) = v.title_and_hint();
    let body_cap: u16 = 16;
    let body_rows = (lines.len() as u16).min(body_cap);
    let field_rows = add_editors.len() as u16;
    let note_rows = u16::from(v.message.is_some() || v.busy.is_some());
    let hint_lines = wrap_hint(hint, 76);
    let hint_rows = hint_lines.len() as u16;
    let height =
        2 + 2 + field_rows + u16::from(field_rows > 0) + body_rows + note_rows + hint_rows + 1;
    let q = popup(b.area, 80, height)?;
    let i = panel(b, q, p.accent, p.panel_bg)?;
    put_text(b, i.x, i.y, i.width, &title, title_style);
    let mut y = i.y + 2;
    let mut cursor = None;
    for (label, editor, focused, masked) in &add_editors {
        let label_w = 6u16.min(i.width);
        put_text(b, i.x, y, label_w, label, dim);
        let area = Rect::new(i.x + label_w, y, i.width.saturating_sub(label_w), 1);
        b.set_style(area, input_style);
        let shown;
        let editor: &TextEditor = if *masked {
            // Values are masked one character for one, so the cursor stays right.
            shown = {
                let mut e = (*editor).clone();
                let masked = mask_pair(editor.as_str());
                if masked != editor.as_str() {
                    e = TextEditor::new(&masked, false);
                }
                e
            };
            &shown
        } else {
            editor
        };
        let c = text_editor::render(
            b,
            Rect::new(area.x + 1, y, area.width.saturating_sub(1), 1),
            editor,
            input_style,
        );
        if *focused {
            cursor = c;
        }
        y += 1;
    }
    if field_rows > 0 {
        y += 1;
    }
    let selected_line = lines.iter().position(|line| line.1 == picked).unwrap_or(0);
    let skip = selected_line.saturating_sub(usize::from(body_rows).saturating_sub(1));
    for (line, style, status) in lines.iter().skip(skip).take(usize::from(body_rows)) {
        b.set_style(Rect::new(i.x, y, i.width, 1), *style);
        let status_w = status
            .as_ref()
            .map_or(0, |(s, _)| display_width(s).min(i.width));
        let room = i.width.saturating_sub(status_w + u16::from(status_w > 0));
        let shown = super::super::sessions::truncate_middle(line, usize::from(room));
        put_text(b, i.x, y, room, &shown, *style);
        if let Some((s, s_style)) = status {
            put_text(b, i.right() - status_w, y, status_w, s, *s_style);
        }
        y += 1;
    }
    match (&v.message, &v.busy) {
        (_, Some(busy)) => put_text(b, i.x, y, i.width, busy, dim),
        (Some(Ok(message)), None) => {
            let shown = super::super::sessions::truncate_middle(message, usize::from(i.width));
            put_text(b, i.x, y, i.width, &shown, ok_style)
        }
        (Some(Err(error)), None) => {
            let shown = super::super::sessions::truncate_middle(error, usize::from(i.width));
            put_text(b, i.x, y, i.width, &shown, error_style)
        }
        (None, None) => {}
    }
    for (k, line) in hint_lines.iter().enumerate() {
        let row = i.bottom() - hint_rows + k as u16;
        put_text(b, i.x, row, i.width, line, dim);
    }
    Some(OverlayRender {
        area: q,
        cursor,
        ..OverlayRender::default()
    })
}

/// A key hint ("↵ open  esc close") in lines of at most `max` columns,
/// broken between its "  "-separated parts.
fn wrap_hint(hint: &str, max: u16) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in hint.split("  ") {
        match lines.last_mut() {
            Some(line) if display_width(line) + 2 + display_width(part) <= max => {
                line.push_str("  ");
                line.push_str(part);
            }
            _ => lines.push(part.to_owned()),
        }
    }
    lines
}
