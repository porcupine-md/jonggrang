//! Terminal styling: ANSI colors when stdout is a tty (and NO_COLOR is unset),
//! padding that ignores escape codes, relative times, terminal width.
use jg_proto::palette::{self, Colour};
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

static COLOR: AtomicBool = AtomicBool::new(false);

/// Decide once whether to color: never for --json, never with NO_COLOR,
/// always with CLICOLOR_FORCE, else when stdout is a terminal.
pub fn init(json: bool) {
    let force = std::env::var_os("CLICOLOR_FORCE").is_some_and(|v| v != "0");
    let on = !json
        && std::env::var_os("NO_COLOR").is_none()
        && (force || std::io::stdout().is_terminal());
    COLOR.store(on, Ordering::Relaxed);
}

pub fn color_on() -> bool {
    COLOR.load(Ordering::Relaxed)
}

fn paint(code: &str, s: &str) -> String {
    if color_on() && !s.is_empty() {
        format!("\x1b[{code}m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn bold(s: &str) -> String {
    paint("1", s)
}
pub fn dim(s: &str) -> String {
    paint("2", s)
}
pub fn red(s: &str) -> String {
    paint("31", s)
}
pub fn green(s: &str) -> String {
    paint("32", s)
}
pub fn yellow(s: &str) -> String {
    paint("33", s)
}
pub fn blue(s: &str) -> String {
    paint("34", s)
}
pub fn magenta(s: &str) -> String {
    paint("35", s)
}
pub fn cyan(s: &str) -> String {
    paint("36", s)
}
/// The header badge: bold, the theme's base (black on `terminal`) on its
/// accent (cyan on `terminal`).
pub fn badge(s: &str) -> String {
    let p = palette::active();
    let on = match p.base {
        Colour::Rgb(..) => sgr(p.base, false),
        _ => "30".into(),
    };
    paint(&format!("1;{on};{}", sgr(p.accent, true)), s)
}

// ── palette roles (the candi theme, see docs/themes.md). On the `terminal`
// theme these are the plain ANSI colours above.

/// SGR parameters for a palette colour, as foreground or background.
pub fn sgr(c: Colour, bg: bool) -> String {
    let base = if bg { 40 } else { 30 };
    match c {
        Colour::Reset => format!("{}", base + 9),
        Colour::Indexed(n) if n < 8 => format!("{}", base + u16::from(n)),
        Colour::Indexed(n) if n < 16 => format!("{}", base + 60 + u16::from(n) - 8),
        Colour::Indexed(n) => format!("{};5;{n}", base + 8),
        Colour::Rgb(r, g, b) => format!("{};2;{r};{g};{b}", base + 8),
    }
}

fn role(c: Colour, s: &str) -> String {
    paint(&sgr(c, false), s)
}

/// Done, passed (green).
pub fn ok(s: &str) -> String {
    role(palette::active().ok, s)
}
/// Running, working (cyan on `terminal`).
pub fn info(s: &str) -> String {
    role(palette::active().info, s)
}
/// Waiting (amber).
pub fn warn(s: &str) -> String {
    role(palette::active().warn, s)
}
/// Blocked, failed, needs attention (red).
pub fn error(s: &str) -> String {
    role(palette::active().error, s)
}
/// Approval, review lanes (mauve).
pub fn review(s: &str) -> String {
    role(palette::active().review, s)
}
/// Headers, ready, keys (cyan on `terminal`).
pub fn accent(s: &str) -> String {
    role(palette::active().accent, s)
}
/// Agent names (magenta on `terminal`).
pub fn accent2(s: &str) -> String {
    role(palette::active().accent2, s)
}
/// Dim text: the theme's muted colour, plain faint on `terminal`.
pub fn muted(s: &str) -> String {
    match palette::active().muted {
        c @ Colour::Rgb(..) => role(c, s),
        _ => dim(s),
    }
}

/// Visible width (escape codes skipped; one column per char).
pub fn width(s: &str) -> usize {
    let mut n = 0;
    let mut esc = false;
    for c in s.chars() {
        if esc {
            if c == 'm' {
                esc = false;
            }
        } else if c == '\x1b' {
            esc = true;
        } else {
            n += 1;
        }
    }
    n
}

/// Pad `s` (possibly colored) with spaces to `w` visible columns.
pub fn pad(s: &str, w: usize) -> String {
    let n = width(s);
    if n >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

/// Widest task id column: longer ids are cut with an ellipsis.
pub const ID_MAX: usize = 20;

/// Id column width for a table of ids: the longest id, at least 2, at most `ID_MAX`.
pub fn id_width<'a>(ids: impl IntoIterator<Item = &'a str>) -> usize {
    ids.into_iter()
        .map(|i| i.chars().count())
        .max()
        .unwrap_or(2)
        .clamp(2, ID_MAX)
}

/// A task id fitted to `w` columns: cut with an ellipsis, then padded.
pub fn id_cell(id: &str, w: usize) -> String {
    pad(&trunc(id, w), w)
}

/// Plain text cut to `w` chars with an ellipsis.
pub fn trunc(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n <= w {
        s.to_string()
    } else if w == 0 {
        String::new()
    } else {
        format!("{}…", s.chars().take(w - 1).collect::<String>())
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// "12s", "3m", "2h", "4d".
pub fn ago(at: i64) -> String {
    let d = (now() - at).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m", d / 60),
        3600..=86_399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86_400),
    }
}

/// Terminal width: the tty's columns, else $COLUMNS, else 100.
pub fn term_width() -> usize {
    // SAFETY: TIOCGWINSZ fills a winsize struct we own; fd 1 may not be a tty,
    // in which case ioctl fails and we fall back.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    if ok && ws.ws_col > 0 {
        return ws.ws_col as usize;
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse().ok())
        .filter(|&c: &usize| c > 0)
        .unwrap_or(100)
}

/// Context-use meter: `▰▰▰▱▱▱▱▱ 37%`, ok / warn / error.
pub fn meter(frac: Option<f32>, cells: usize) -> String {
    let Some(f) = frac else {
        return muted("—");
    };
    let f = f.clamp(0.0, 1.0);
    let full = ((f * cells as f32).round() as usize).min(cells);
    let bar = format!("{}{}", "▰".repeat(full), "▱".repeat(cells - full));
    let pct = format!("{:>3.0}%", f * 100.0);
    let paint = if f > jg_proto::CONTEXT_WARN {
        error
    } else if f >= 0.6 {
        warn
    } else {
        ok
    };
    format!("{} {}", paint(&bar), paint(&pct))
}

/// Color a task status word by role: done ok, running info, waiting warn,
/// approval review, trouble error, queued and cancelled muted.
pub fn status_color(status: jg_proto::TaskStatus, s: &str) -> String {
    use jg_proto::TaskStatus::*;
    match status {
        Done => ok(s),
        Running | Claimed => info(s),
        Waiting => warn(s),
        Approval => review(s),
        Review | Blocked => error(s),
        Queued | Cancelled => muted(s),
    }
}

pub fn status_icon(status: jg_proto::TaskStatus) -> &'static str {
    use jg_proto::TaskStatus::*;
    match status {
        Done => "✔",
        Running => "◐",
        Claimed => "●",
        Waiting => "◔",
        Approval => "◇",
        Review => "✖",
        Blocked => "✖",
        Queued => "○",
        Cancelled => "⊘",
    }
}

/// Color an agent status word: working info, idle ok, blocked error, done
/// accent (as the board TUI does).
pub fn agent_status(s: &str) -> String {
    match s {
        "working" => info(s),
        "idle" => ok(s),
        "blocked" => error(s),
        "done" => accent(s),
        _ => muted(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_maps_palette_colours() {
        assert_eq!(sgr(Colour::Indexed(2), false), "32");
        assert_eq!(sgr(Colour::Indexed(6), true), "46");
        assert_eq!(sgr(Colour::Indexed(8), false), "90");
        assert_eq!(sgr(Colour::Indexed(15), true), "107");
        assert_eq!(sgr(Colour::Indexed(236), true), "48;5;236");
        assert_eq!(sgr(Colour::Rgb(1, 2, 3), false), "38;2;1;2;3");
        assert_eq!(sgr(Colour::Reset, false), "39");
        assert_eq!(sgr(Colour::Reset, true), "49");
    }

    #[test]
    fn terminal_roles_are_the_old_ansi_colours() {
        let p = palette::Palette::terminal();
        assert_eq!(sgr(p.ok, false), "32");
        assert_eq!(sgr(p.error, false), "31");
        assert_eq!(sgr(p.warn, false), "33");
        assert_eq!(sgr(p.review, false), "35");
        assert_eq!(sgr(p.accent, true), "46");
    }
}
