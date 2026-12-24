//! The "‹ Back" / "Next ›" buttons at the bottom of every onboard and `up`
//! wizard step: drawn in their own row, focused with Tab / Shift-Tab,
//! pressed with ↵ or a mouse click. The first step has no Back; the
//! Summary's Next is the write ("Apply").
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

/// A navigation button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Back,
    Next,
}

/// The buttons a step shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nav {
    /// Back is shown (not on the first step).
    pub back: bool,
    /// Next's label: "Next ›", or the Summary's "Apply".
    pub next: String,
}

pub const BACK: &str = "‹ Back";
pub const NEXT: &str = "Next ›";

fn label(text: &str) -> String {
    format!("[ {text} ]")
}

fn width(text: &str) -> u16 {
    label(text).chars().count() as u16
}

impl Nav {
    /// The rectangles of Back (when shown) and Next in `row`: Back on the
    /// left, Next on the right, one column in from the edges.
    pub fn rects(&self, row: Rect) -> (Option<Rect>, Rect) {
        let nw = width(&self.next).min(row.width);
        let next = Rect {
            x: row.x + row.width.saturating_sub(nw + 1),
            y: row.y,
            width: nw,
            height: row.height.min(1),
        };
        let back = self.back.then(|| Rect {
            x: row.x + 1.min(row.width),
            y: row.y,
            width: width(BACK).min(row.width.saturating_sub(1)),
            height: row.height.min(1),
        });
        (back, next)
    }

    /// The button at a click (`col`, `row` in terminal cells), if any.
    pub fn hit(&self, area: Rect, col: u16, row: u16) -> Option<Button> {
        let inside = |r: Rect| {
            r.width > 0 && col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height
        };
        let (back, next) = self.rects(area);
        if back.is_some_and(inside) {
            Some(Button::Back)
        } else if inside(next) {
            Some(Button::Next)
        } else {
            None
        }
    }

    /// Tab (or Shift-Tab when `rev`): rows → Back → Next → rows (Back
    /// skipped when not shown).
    pub fn tab(&self, focus: Option<Button>, rev: bool) -> Option<Button> {
        let ring: Vec<Option<Button>> = if self.back {
            vec![None, Some(Button::Back), Some(Button::Next)]
        } else {
            vec![None, Some(Button::Next)]
        };
        let i = ring.iter().position(|f| *f == focus).unwrap_or(0);
        let n = ring.len();
        ring[if rev { (i + n - 1) % n } else { (i + 1) % n }]
    }

    /// `focus` as it stays valid on this step (Back on a step without it
    /// moves to Next).
    pub fn fix(&self, focus: Option<Button>) -> Option<Button> {
        match focus {
            Some(Button::Back) if !self.back => Some(Button::Next),
            f => f,
        }
    }

    /// Draw the buttons in `row`; the focused one is highlighted.
    pub fn render(&self, f: &mut Frame, row: Rect, focus: Option<Button>, accent: Color) {
        let style = |b: Button| {
            if focus == Some(b) {
                Style::default()
                    .fg(Color::Black)
                    .bg(accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(accent).add_modifier(Modifier::BOLD)
            }
        };
        let (back, next) = self.rects(row);
        if let Some(r) = back {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(label(BACK), style(Button::Back)))),
                r,
            );
        }
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                label(&self.next),
                style(Button::Next),
            ))),
            next,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav(back: bool) -> Nav {
        Nav {
            back,
            next: NEXT.into(),
        }
    }

    #[test]
    fn tab_cycles_rows_back_next() {
        let n = nav(true);
        assert_eq!(n.tab(None, false), Some(Button::Back));
        assert_eq!(n.tab(Some(Button::Back), false), Some(Button::Next));
        assert_eq!(n.tab(Some(Button::Next), false), None);
        assert_eq!(n.tab(None, true), Some(Button::Next));
        let first = nav(false);
        assert_eq!(first.tab(None, false), Some(Button::Next));
        assert_eq!(first.tab(Some(Button::Next), false), None);
        assert_eq!(first.fix(Some(Button::Back)), Some(Button::Next));
    }

    #[test]
    fn clicks_hit_the_buttons() {
        let row = Rect::new(0, 20, 80, 1);
        let n = nav(true);
        // "[ ‹ Back ]" from column 1, "[ Next › ]" ending one column in.
        assert_eq!(n.hit(row, 1, 20), Some(Button::Back));
        assert_eq!(n.hit(row, 10, 20), Some(Button::Back));
        assert_eq!(n.hit(row, 11, 20), None);
        assert_eq!(n.hit(row, 78, 20), Some(Button::Next));
        assert_eq!(n.hit(row, 69, 20), Some(Button::Next));
        assert_eq!(n.hit(row, 68, 20), None);
        assert_eq!(n.hit(row, 78, 19), None);
        assert_eq!(nav(false).hit(row, 3, 20), None);
    }
}
