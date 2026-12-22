//! Width-aware operations on styled spans: cut columns, split into rows,
//! word-wrap, overlay highlight ranges, truncate with an ellipsis.
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

/// One styled run of text that owns its content.
pub type Spans = Vec<Span<'static>>;

pub fn cw(c: char) -> usize {
    c.width().unwrap_or(0)
}

pub fn width(spans: &[Span]) -> usize {
    spans
        .iter()
        .map(|s| s.content.chars().map(cw).sum::<usize>())
        .sum()
}

pub fn str_width(s: &str) -> usize {
    s.chars().map(cw).sum()
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

/// Tabs to spaces (4-column stops) and other control characters to `·`
/// (a stray `\r` or escape must not reach the terminal).
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0;
    for c in s.chars() {
        match c {
            '\t' => {
                let n = 4 - col % 4;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            c if c.is_control() => {
                out.push('·');
                col += 1;
            }
            c => {
                out.push(c);
                col += cw(c);
            }
        }
    }
    out
}

/// Drop the first `n` columns.
pub fn skip_cols(spans: Spans, n: usize) -> Spans {
    if n == 0 {
        return spans;
    }
    let mut left = n;
    let mut out = Vec::new();
    for s in spans {
        if left == 0 {
            out.push(s);
            continue;
        }
        let mut kept = String::new();
        for c in s.content.chars() {
            if left > 0 {
                left = left.saturating_sub(cw(c).max(1));
            } else {
                kept.push(c);
            }
        }
        if !kept.is_empty() {
            out.push(Span::styled(kept, s.style));
        }
    }
    out
}

/// Split into rows of at most `w` columns (character wrap).
pub fn split_rows(spans: Spans, w: usize) -> Vec<Spans> {
    let w = w.max(1);
    let mut rows = vec![Vec::new()];
    let mut col = 0;
    for s in spans {
        let mut cur = String::new();
        for c in s.content.chars() {
            let cwid = cw(c);
            if col + cwid > w && col > 0 {
                if !cur.is_empty() {
                    rows.last_mut()
                        .unwrap()
                        .push(Span::styled(std::mem::take(&mut cur), s.style));
                }
                rows.push(Vec::new());
                col = 0;
            }
            cur.push(c);
            col += cwid;
        }
        if !cur.is_empty() {
            rows.last_mut().unwrap().push(Span::styled(cur, s.style));
        }
    }
    rows
}

/// Rows `s` takes under [`split_rows`] at width `w` (at least 1), and the
/// row holding character `at` (if given and inside `s`).
pub fn wrap_rows(s: &str, w: usize, at: Option<usize>) -> (usize, Option<usize>) {
    let w = w.max(1);
    let (mut row, mut col, mut found) = (0, 0, None);
    for (k, c) in s.chars().enumerate() {
        let cwid = cw(c);
        if col + cwid > w && col > 0 {
            row += 1;
            col = 0;
        }
        if at == Some(k) {
            found = Some(row);
        }
        col += cwid;
    }
    (row + 1, found)
}

/// Word-wrap to rows of at most `w` columns; words longer than a row are
/// split. Leading spaces of continuation rows are dropped.
pub fn wrap_words(spans: &[Span], w: usize) -> Vec<Spans> {
    let w = w.max(1);
    // Tokens: (text, style, is_space).
    let mut toks: Vec<(String, Style, bool)> = Vec::new();
    for s in spans {
        for c in s.content.chars() {
            let sp = c == ' ';
            match toks.last_mut() {
                Some((t, st, isp)) if *st == s.style && *isp == sp => t.push(c),
                _ => toks.push((c.to_string(), s.style, sp)),
            }
        }
    }
    // Group adjacent non-space tokens into words so a styled word part does
    // not break from its neighbour.
    let mut rows: Vec<Spans> = vec![Vec::new()];
    let mut col = 0;
    let mut i = 0;
    while i < toks.len() {
        if toks[i].2 {
            let tw = str_width(&toks[i].0);
            if col > 0 && col + tw < w {
                rows.last_mut()
                    .unwrap()
                    .push(Span::styled(toks[i].0.clone(), toks[i].1));
                col += tw;
            } else if col > 0 {
                rows.push(Vec::new());
                col = 0;
            }
            i += 1;
            continue;
        }
        let mut j = i;
        let mut ww = 0;
        while j < toks.len() && !toks[j].2 {
            ww += str_width(&toks[j].0);
            j += 1;
        }
        if col > 0 && col + ww > w {
            // Trailing space of the previous row is not needed.
            if let Some(last) = rows.last_mut() {
                if last
                    .last()
                    .is_some_and(|s| s.content.chars().all(|c| c == ' '))
                {
                    last.pop();
                }
            }
            rows.push(Vec::new());
            col = 0;
        }
        for (t, st, _) in &toks[i..j] {
            for c in t.chars() {
                let c_w = cw(c);
                if col + c_w > w && col > 0 {
                    rows.push(Vec::new());
                    col = 0;
                }
                let row = rows.last_mut().unwrap();
                match row.last_mut() {
                    Some(sp) if sp.style == *st => sp.content.to_mut().push(c),
                    _ => row.push(Span::styled(c.to_string(), *st)),
                }
                col += c_w;
            }
        }
        i = j;
    }
    rows
}

/// Keep at most `w` columns; when cut, the last kept column becomes `…`.
pub fn truncate(spans: Spans, w: usize) -> Spans {
    if width(&spans) <= w {
        return spans;
    }
    let mut out = Vec::new();
    let mut col = 0;
    let limit = w.saturating_sub(1);
    for s in spans {
        let mut kept = String::new();
        for c in s.content.chars() {
            if col + cw(c) > limit {
                break;
            }
            kept.push(c);
            col += cw(c);
        }
        let full = kept.len() == s.content.len();
        if !kept.is_empty() {
            out.push(Span::styled(kept, s.style));
        }
        if !full {
            break;
        }
    }
    if w > 0 {
        out.push(Span::raw("…"));
    }
    out
}

/// Keep at most `w` columns (no ellipsis).
pub fn clip(spans: Spans, w: usize) -> Spans {
    let mut out = Vec::new();
    let mut col = 0;
    for s in spans {
        if col >= w {
            break;
        }
        let mut kept = String::new();
        for c in s.content.chars() {
            if col + cw(c) > w {
                col = w;
                break;
            }
            kept.push(c);
            col += cw(c);
        }
        if !kept.is_empty() {
            out.push(Span::styled(kept, s.style));
        }
    }
    out
}

/// Patch `style` over the character ranges `[start, end)`.
pub fn overlay(spans: Spans, ranges: &[(usize, usize)], style: Style) -> Spans {
    if ranges.is_empty() {
        return spans;
    }
    let inside = |i: usize| ranges.iter().any(|(a, b)| i >= *a && i < *b);
    let mut out: Spans = Vec::new();
    let mut idx = 0;
    for s in spans {
        for c in s.content.chars() {
            let st = if inside(idx) {
                s.style.patch(style)
            } else {
                s.style
            };
            match out.last_mut() {
                Some(sp) if sp.style == st => sp.content.to_mut().push(c),
                _ => out.push(Span::styled(c.to_string(), st)),
            }
            idx += 1;
        }
    }
    out
}

/// Character ranges where `needle` occurs in `hay` (smart case: an
/// all-lowercase needle matches any case).
pub fn find_all(hay: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let fold = !needle.chars().any(char::is_uppercase);
    let h: Vec<char> = if fold {
        hay.chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect()
    } else {
        hay.chars().collect()
    };
    let n: Vec<char> = needle.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n.len() <= h.len() {
        if h[i..i + n.len()] == n[..] {
            out.push((i, i + n.len()));
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

pub fn line(spans: Spans) -> Line<'static> {
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    fn s(t: &str) -> Span<'static> {
        Span::raw(t.to_string())
    }

    #[test]
    fn cut_split_wrap() {
        assert_eq!(sanitize("\ta\tb\r"), "    a   b·");
        assert_eq!(plain(&skip_cols(vec![s("ab"), s("cdef")], 3)), "def");
        let rows = split_rows(vec![s("abcdefg")], 3);
        assert_eq!(
            rows.iter().map(|r| plain(r)).collect::<Vec<_>>(),
            ["abc", "def", "g"]
        );
        let rows = wrap_words(&[s("the quick brown fox jumps")], 10);
        assert_eq!(
            rows.iter().map(|r| plain(r)).collect::<Vec<_>>(),
            ["the quick", "brown fox", "jumps"]
        );
        let rows = wrap_words(&[s("a verylongwordhere b")], 6);
        assert_eq!(
            rows.iter().map(|r| plain(r)).collect::<Vec<_>>(),
            ["a", "verylo", "ngword", "here b"]
        );
        assert_eq!(plain(&truncate(vec![s("hello world")], 6)), "hello…");
        assert_eq!(plain(&clip(vec![s("hello world")], 6)), "hello ");
    }

    #[test]
    fn wrap_rows_matches_split_rows() {
        for (t, w) in [
            ("", 4),
            ("abcd", 4),
            ("abcde", 4),
            ("ab漢字cd", 3),
            ("x", 1),
        ] {
            let rows = split_rows(vec![s(t)], w);
            assert_eq!(wrap_rows(t, w, None).0, rows.len(), "{t:?} at {w}");
        }
        assert_eq!(wrap_rows("abcdefghij", 4, Some(0)).1, Some(0));
        assert_eq!(wrap_rows("abcdefghij", 4, Some(4)).1, Some(1));
        assert_eq!(wrap_rows("abcdefghij", 4, Some(9)).1, Some(2));
        assert_eq!(wrap_rows("abc", 4, Some(7)).1, None);
        // A wide char that does not fit moves to the next row.
        assert_eq!(wrap_rows("ab漢", 3, Some(2)).1, Some(1));
    }

    #[test]
    fn overlay_and_find() {
        assert_eq!(find_all("Foo foo FOO", "foo"), [(0, 3), (4, 7), (8, 11)]);
        assert_eq!(find_all("Foo foo", "Foo"), [(0, 3)]);
        let st = Style::new().bg(Color::Yellow);
        let out = overlay(vec![s("abcdef")], &[(1, 3)], st);
        assert_eq!(out.len(), 3);
        assert_eq!(out[1].content, "bc");
        assert_eq!(out[1].style.bg, Some(Color::Yellow));
    }
}
