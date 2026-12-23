//! Terminal styling: ANSI colors when stdout is a tty (and NO_COLOR is unset),
//! padding that ignores escape codes, relative times, terminal width.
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
/// Black on cyan: the header badge.
pub fn badge(s: &str) -> String {
    paint("1;30;46", s)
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

/// Context-use meter: `▰▰▰▱▱▱▱▱ 37%`, green / yellow / red.
pub fn meter(frac: Option<f32>, cells: usize) -> String {
    let Some(f) = frac else {
        return dim("—");
    };
    let f = f.clamp(0.0, 1.0);
    let full = ((f * cells as f32).round() as usize).min(cells);
    let bar = format!("{}{}", "▰".repeat(full), "▱".repeat(cells - full));
    let pct = format!("{:>3.0}%", f * 100.0);
    let paint = if f > jg_proto::CONTEXT_WARN {
        red
    } else if f >= 0.6 {
        yellow
    } else {
        green
    };
    format!("{} {}", paint(&bar), paint(&pct))
}

/// Color a task status word.
pub fn status_color(status: jg_proto::TaskStatus, s: &str) -> String {
    use jg_proto::TaskStatus::*;
    match status {
        Done => green(s),
        Running | Claimed => yellow(s),
        Waiting => blue(s),
        Approval => magenta(s),
        Review | Blocked => red(s),
        Queued | Cancelled => dim(s),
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

/// Color an agent status word.
pub fn agent_status(s: &str) -> String {
    match s {
        "working" => yellow(s),
        "idle" => green(s),
        "blocked" => red(s),
        "done" => cyan(s),
        _ => dim(s),
    }
}
