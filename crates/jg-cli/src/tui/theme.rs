//! The board's colours: roles of the shared palette (`jg_proto::palette`,
//! from the candi theme) as ratatui colours and styles. Drawing code asks for
//! a role here and never names a hue.

use jg_proto::palette::{self, Colour, Palette};
use jg_proto::TaskStatus;
use ratatui::style::{Color, Style};

pub fn pal() -> &'static Palette {
    palette::active()
}

/// A palette colour as a ratatui colour (ANSI indices as the named colours,
/// so the `terminal` theme draws exactly what the board drew before). The
/// viewer's mapping, shared so the board and the viewer agree.
pub use jg_view::theme::color as col;

pub fn text() -> Color {
    col(pal().text)
}
pub fn subtext() -> Color {
    col(pal().subtext)
}
pub fn muted() -> Color {
    col(pal().muted)
}
pub fn accent() -> Color {
    col(pal().accent)
}
pub fn accent2() -> Color {
    col(pal().accent2)
}
pub fn border() -> Color {
    col(pal().border)
}
pub fn border_focus() -> Color {
    col(pal().border_focus)
}
pub fn selection() -> Color {
    col(pal().selection)
}
pub fn ok() -> Color {
    col(pal().ok)
}
pub fn info() -> Color {
    col(pal().info)
}
pub fn warn() -> Color {
    col(pal().warn)
}
pub fn error() -> Color {
    col(pal().error)
}
pub fn review() -> Color {
    col(pal().review)
}

/// The board's background and body text: the theme's `base` and `text`.
/// The `terminal` theme keeps the terminal's own colours (all `Reset`).
pub fn screen() -> Style {
    Style::new().bg(col(pal().base)).fg(text())
}

/// Popups (help, prompts): the theme's `mantle` behind body text.
pub fn panel() -> Style {
    Style::new().bg(col(pal().mantle)).fg(text())
}

/// Text on a filled `bg` (badges, banners): the theme's darkest surface on
/// dark themes, its base on light ones; black on the `terminal` theme.
pub fn on(bg: Color) -> Style {
    let p = pal();
    let fg = match (p.crust, p.base) {
        (Colour::Rgb(..), Colour::Rgb(..)) if p.dark => col(p.crust),
        (_, Colour::Rgb(..)) => col(p.base),
        _ => Color::Black,
    };
    Style::new().fg(fg).bg(bg)
}

/// The status colour of a task: done ok, running info, waiting warn,
/// trouble error, approval review, queued subtext, cancelled muted.
pub fn status(s: TaskStatus) -> Color {
    match s {
        TaskStatus::Queued => subtext(),
        TaskStatus::Running | TaskStatus::Claimed => info(),
        TaskStatus::Waiting => warn(),
        TaskStatus::Approval => review(),
        TaskStatus::Done => ok(),
        TaskStatus::Cancelled => muted(),
        TaskStatus::Review | TaskStatus::Blocked => error(),
    }
}

/// An agent's live status: working info, idle ok, blocked error, done accent.
pub fn agent(st: &str) -> Color {
    match st {
        "working" => info(),
        "idle" => ok(),
        "blocked" => error(),
        "done" => accent(),
        _ => muted(),
    }
}

/// Context use: error past the warning line, warn from 60%, else ok.
pub fn context(frac: f32) -> Color {
    if frac > jg_proto::CONTEXT_WARN {
        error()
    } else if frac >= 0.6 {
        warn()
    } else {
        ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_indices_map_to_named_colours() {
        assert_eq!(col(Colour::Indexed(2)), Color::Green);
        assert_eq!(col(Colour::Indexed(8)), Color::DarkGray);
        assert_eq!(col(Colour::Indexed(236)), Color::Indexed(236));
        assert_eq!(col(Colour::Rgb(1, 2, 3)), Color::Rgb(1, 2, 3));
        assert_eq!(col(Colour::Reset), Color::Reset);
    }

    #[test]
    fn terminal_palette_keeps_the_old_board_colours() {
        let p = Palette::terminal();
        assert_eq!(col(p.ok), Color::Green);
        assert_eq!(col(p.error), Color::Red);
        assert_eq!(col(p.review), Color::Magenta);
        assert_eq!(col(p.accent), Color::Cyan);
        assert_eq!(col(p.accent2), Color::Magenta);
        assert_eq!(col(p.muted), Color::DarkGray);
        assert_eq!(col(p.selection), Color::Indexed(236));
    }
}
