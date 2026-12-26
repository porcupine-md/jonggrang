//! The house hint bar, shared by `jonggrang board` and the file viewer:
//! `key label · key label …`, wrapped greedily so no hint is ever cut off.
use crate::theme::t;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

/// `(key, long label, short label)`.
pub type Hint = (&'static str, &'static str, &'static str);

pub fn dim() -> Style {
    Style::new().fg(t().muted)
}

pub fn accent() -> Style {
    Style::new().fg(t().accent)
}

fn hint_line(items: &[Hint], short: bool, sep: &'static str) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (k, long, s)) in items.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(sep, dim()));
        }
        spans.push(Span::styled(*k, accent().bold()));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            if short { *s } else { *long },
            Style::new().fg(t().hint),
        ));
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

/// The viewer's one-line hint bar for `w` columns. Tables list hints by
/// priority with the ways out (`? help`, `Esc back`, `q quit`) last: when
/// even short labels do not fit, the hints just before those are dropped
/// first, so the bar stays one line and always shows help and the exit.
pub fn hint_bar(items: &[Hint], w: u16) -> Line<'static> {
    let tail = items
        .iter()
        .rposition(|h| !(h.0 == "?" || h.0 == "q" || h.0.starts_with("Esc")))
        .map_or(0, |i| i + 1);
    let mut keep: Vec<Hint> = items.to_vec();
    let mut drop_at = tail;
    loop {
        for (short, sep) in [(false, " · "), (true, " · "), (true, "  ")] {
            let l = hint_line(&keep, short, sep);
            if l.width() <= w as usize || keep.len() <= 1 {
                return l;
            }
        }
        if drop_at == 0 {
            keep.remove(0);
        } else {
            drop_at -= 1;
            keep.remove(drop_at);
        }
    }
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

    #[test]
    fn the_viewer_bar_is_one_line_and_keeps_help() {
        let h: &[Hint] = &[
            ("j/k", "scroll", "scroll"),
            ("w", "soft wrap", "wrap"),
            ("d", "diff", "diff"),
            ("?", "help", "help"),
            ("q", "quit", "quit"),
        ];
        let text = |l: Line| {
            l.spans
                .iter()
                .map(|s| s.content.to_string())
                .collect::<String>()
        };
        assert_eq!(
            text(hint_bar(h, 80)),
            " j/k scroll · w soft wrap · d diff · ? help · q quit"
        );
        let t = text(hint_bar(h, 30));
        assert!(
            t.chars().count() <= 30 && t.contains("? help") && t.starts_with(" j/k"),
            "{t}"
        );
        assert!(!t.contains("d diff"), "the hint before ? goes first: {t}");
    }
}
