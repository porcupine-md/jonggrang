//! The house hint bar, shared by `jonggrang board` and the file viewer:
//! `key label · key label …`, wrapped greedily so no hint is ever cut off.
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// `(key, long label, short label)`.
pub type Hint = (&'static str, &'static str, &'static str);

pub fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

pub fn accent() -> Style {
    Style::new().fg(Color::Cyan)
}

fn hint_line(items: &[Hint], short: bool, sep: &'static str) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (k, long, s)) in items.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep, dim()));
        }
        spans.push(Span::styled(*k, accent().bold()));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(if short { *s } else { *long }, dim()));
    }
    Line::from(spans)
}

/// The hint bar for `w` columns: one line when it fits (long, then short
/// labels), else short labels packed greedily onto as many lines as needed,
/// so no hint is ever cut off at the pane edge.
pub fn hints(items: &[Hint], w: u16) -> Vec<Line<'static>> {
    for (short, sep) in [(false, " · "), (true, " · "), (true, "  ")] {
        let l = hint_line(items, short, sep);
        if l.width() <= w as usize {
            return vec![l];
        }
    }
    let mut lines = Vec::new();
    let mut start = 0;
    while start < items.len() {
        let mut end = start + 1;
        while end < items.len() && hint_line(&items[start..=end], true, "  ").width() <= w as usize
        {
            end += 1;
        }
        lines.push(hint_line(&items[start..end], true, "  "));
        start = end;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &[Hint] = &[
        ("j/k", "scroll", "scroll"),
        ("w", "soft wrap", "wrap"),
        ("q", "quit", "quit"),
    ];

    #[test]
    fn fits_or_wraps_without_clipping() {
        assert_eq!(hints(H, 80).len(), 1);
        let ls = hints(H, 12);
        assert!(ls.len() > 1);
        assert!(ls.iter().all(|l| l.width() <= 12 || l.spans.len() <= 4));
    }
}
