//! The viewer's colours, by role, from the shared [`Palette`]
//! (`jg_proto::palette`, built from the candi theme).
//!
//! Every view asks [`t`] for a role (`t().ok`, `t().sel_bg` …), never for a
//! hue. The `terminal` theme keeps the exact ANSI colours and diff
//! backgrounds the viewer drew before themes; every other theme derives its
//! tints (diff words and gutters, hunk headers, search hits, review
//! highlights) from the palette's base and status hues, so a light theme gets
//! light tints.
//!
//! Tests (`cfg(test)`) always use the `terminal` palette, so snapshots and
//! style assertions never depend on the developer's candi config.
use jg_proto::palette::{Colour, Palette};
use ratatui::style::{Color, Style};
use std::sync::OnceLock;

/// A palette colour as a ratatui colour (0-15 become the named ANSI colours).
pub fn color(c: Colour) -> Color {
    match c {
        Colour::Reset => Color::Reset,
        Colour::Rgb(r, g, b) => Color::Rgb(r, g, b),
        Colour::Indexed(n) => match n {
            0 => Color::Black,
            1 => Color::Red,
            2 => Color::Green,
            3 => Color::Yellow,
            4 => Color::Blue,
            5 => Color::Magenta,
            6 => Color::Cyan,
            7 => Color::Gray,
            8 => Color::DarkGray,
            9 => Color::LightRed,
            10 => Color::LightGreen,
            11 => Color::LightYellow,
            12 => Color::LightBlue,
            13 => Color::LightMagenta,
            14 => Color::LightCyan,
            15 => Color::White,
            n => Color::Indexed(n),
        },
    }
}

/// Every colour the viewer draws with, by role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Canonical theme name (`terminal`, `catppuccin` …).
    pub name: String,
    /// Dark background (pick a dark syntax theme).
    pub dark: bool,
    /// Whole-screen background (`Reset`: the terminal's own).
    pub base: Color,
    /// Body text (`Reset`: the terminal's own).
    pub text: Color,
    /// Secondary text: quotes, unknown statuses.
    pub subtext: Color,
    /// Dim text: separators, numbers, inactive tabs.
    pub muted: Color,
    /// Hint bar labels.
    pub hint: Color,
    /// Titles, keys, the current tab, focus.
    pub accent: Color,
    /// Text drawn on an accent or status-coloured background (chips, tabs).
    pub on_accent: Color,
    /// Directories and links.
    pub link: Color,
    /// Added, done, staged (green).
    pub ok: Color,
    /// Modified, waiting, messages (amber).
    pub warn: Color,
    /// Deleted, conflicts, errors (red).
    pub error: Color,
    /// Labels, stash, quotes bar, untouched (mauve).
    pub review: Color,
    /// Untracked files.
    pub untracked: Color,
    /// Selected row in the focused pane: background and text.
    pub sel_focus_bg: Color,
    pub sel_focus_fg: Color,
    /// Selected row in an unfocused pane, current line in a list.
    pub sel_bg: Color,
    /// Separators and pane borders.
    pub border: Color,
    /// Popup borders (finder, help).
    pub border_focus: Color,
    /// Popup background (`Reset` in `terminal`).
    pub popup_bg: Color,
    /// Diff: added / removed line backgrounds, changed words, gutters.
    pub add_bg: Color,
    pub add_word: Color,
    pub add_gutter: Color,
    pub del_bg: Color,
    pub del_word: Color,
    pub del_gutter: Color,
    /// Diff: hunk header background and text.
    pub hunk_bg: Color,
    pub hunk_fg: Color,
    /// Diff: file bar background.
    pub bar_bg: Color,
    /// Diff: the empty side of a split row.
    pub empty_bg: Color,
    /// Diff: line numbers.
    pub num_fg: Color,
    /// Diff: path text in a file bar.
    pub path_fg: Color,
    /// Search: the current hit (background), other hits (background).
    pub hit_bg: Color,
    pub hit_other_bg: Color,
    /// Review: selected lines, the cursor line, a selected span.
    pub review_sel_bg: Color,
    pub review_cur_bg: Color,
    pub review_span_bg: Color,
    /// Text on a review highlight.
    pub review_fg: Color,
    /// Markdown: code block background, inline code text.
    pub code_bg: Color,
    pub code_fg: Color,
    /// Branch graph lane colours.
    pub lanes: [Color; 6],
}

impl Theme {
    /// The viewer's roles for `p`. The `terminal` palette (no 24-bit base)
    /// gives the pre-theme colours exactly.
    pub fn from_palette(p: &Palette) -> Theme {
        let c = color;
        if p.base.rgb().is_none() {
            return Theme {
                name: p.name.clone(),
                dark: p.dark,
                base: Color::Reset,
                text: Color::Reset,
                subtext: Color::Gray,
                muted: Color::DarkGray,
                hint: Color::DarkGray,
                accent: Color::Cyan,
                on_accent: Color::Black,
                link: Color::Blue,
                ok: Color::Green,
                warn: Color::Yellow,
                error: Color::Red,
                review: Color::Magenta,
                untracked: Color::LightGreen,
                sel_focus_bg: Color::Cyan,
                sel_focus_fg: Color::Black,
                sel_bg: Color::DarkGray,
                border: Color::DarkGray,
                border_focus: Color::Cyan,
                popup_bg: Color::Reset,
                add_bg: Color::Rgb(18, 48, 30),
                add_word: Color::Rgb(38, 104, 56),
                add_gutter: Color::Rgb(26, 66, 40),
                del_bg: Color::Rgb(60, 22, 26),
                del_word: Color::Rgb(128, 38, 46),
                del_gutter: Color::Rgb(82, 28, 34),
                hunk_bg: Color::Rgb(24, 34, 54),
                hunk_fg: Color::Rgb(128, 156, 196),
                bar_bg: Color::Rgb(44, 46, 56),
                empty_bg: Color::Rgb(30, 31, 36),
                num_fg: Color::Rgb(112, 120, 132),
                path_fg: Color::Rgb(176, 196, 226),
                hit_bg: Color::Yellow,
                hit_other_bg: Color::Rgb(90, 80, 30),
                review_sel_bg: Color::Rgb(96, 84, 24),
                review_cur_bg: Color::Rgb(150, 128, 30),
                review_span_bg: Color::Rgb(120, 100, 28),
                review_fg: Color::White,
                code_bg: Color::Rgb(36, 40, 48),
                code_fg: Color::Rgb(230, 190, 120),
                lanes: [
                    Color::Cyan,
                    Color::Green,
                    Color::Yellow,
                    Color::Magenta,
                    Color::Blue,
                    Color::Red,
                ],
            };
        }
        let tint = |hue: Colour, w: f64| c(p.base.mix(hue, w));
        let green = p.ok;
        let red = p.error;
        Theme {
            name: p.name.clone(),
            dark: p.dark,
            base: c(p.base),
            text: c(p.text),
            subtext: c(p.subtext),
            muted: c(p.muted),
            hint: c(p.subtext),
            accent: c(p.accent),
            on_accent: c(p.base),
            link: c(p.info),
            ok: c(p.ok),
            warn: c(p.warn),
            error: c(p.error),
            review: c(p.review),
            untracked: c(p.accent2),
            sel_focus_bg: c(p.selection),
            sel_focus_fg: c(p.text),
            sel_bg: c(p.surface0),
            border: c(p.border),
            border_focus: c(p.border_focus),
            popup_bg: c(p.mantle),
            add_bg: c(p.diff_add_bg),
            add_word: tint(green, 0.45),
            add_gutter: tint(green, 0.3),
            del_bg: c(p.diff_remove_bg),
            del_word: tint(red, 0.45),
            del_gutter: tint(red, 0.3),
            hunk_bg: tint(p.info, 0.15),
            hunk_fg: c(p.info),
            bar_bg: c(p.surface0),
            empty_bg: c(p.mantle),
            num_fg: c(p.muted),
            path_fg: c(p.subtext),
            hit_bg: c(p.warn),
            hit_other_bg: tint(p.warn, 0.35),
            review_sel_bg: tint(p.warn, 0.25),
            review_cur_bg: tint(p.warn, 0.45),
            review_span_bg: tint(p.warn, 0.35),
            review_fg: c(p.text),
            code_bg: c(p.mantle),
            code_fg: c(p.warn),
            lanes: [
                c(p.accent),
                c(p.ok),
                c(p.warn),
                c(p.review),
                c(p.info),
                c(p.error),
            ],
        }
    }

    /// Dim text.
    pub fn dim(&self) -> Style {
        Style::new().fg(self.muted)
    }

    /// Accent text.
    pub fn accent(&self) -> Style {
        Style::new().fg(self.accent)
    }

    /// A popup's style: popup background, body text.
    pub fn popup(&self) -> Style {
        Style::new().bg(self.popup_bg).fg(self.text)
    }

    /// The whole-screen style: base background, body text.
    pub fn screen(&self) -> Style {
        Style::new().bg(self.base).fg(self.text)
    }
}

/// The viewer's theme: from `jg_proto::palette::active()` (candi's theme or
/// `JONGGRANG_THEME`), resolved once; always `terminal` in tests.
pub fn t() -> &'static Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    T.get_or_init(|| {
        if cfg!(test) {
            Theme::from_palette(&Palette::terminal())
        } else {
            Theme::from_palette(jg_proto::palette::active())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-made 24-bit palette (jg-view's tests build without candi).
    fn dark_rgb() -> Palette {
        let rgb = Colour::Rgb;
        Palette {
            name: "test-dark".into(),
            dark: true,
            crust: rgb(17, 17, 27),
            mantle: rgb(24, 24, 37),
            base: rgb(30, 30, 46),
            surface0: rgb(49, 50, 68),
            surface1: rgb(69, 71, 90),
            text: rgb(205, 214, 244),
            subtext: rgb(166, 173, 200),
            muted: rgb(108, 112, 134),
            accent: rgb(137, 180, 250),
            accent2: rgb(148, 226, 213),
            selection: rgb(69, 71, 90),
            border: rgb(69, 71, 90),
            border_focus: rgb(137, 180, 250),
            ok: rgb(166, 227, 161),
            info: rgb(137, 180, 250),
            warn: rgb(249, 226, 175),
            error: rgb(243, 139, 168),
            review: rgb(203, 166, 247),
            diff_add_bg: rgb(30, 60, 40),
            diff_remove_bg: rgb(60, 30, 40),
        }
    }

    #[test]
    fn terminal_keeps_the_pre_theme_colours() {
        let t = Theme::from_palette(&Palette::terminal());
        assert_eq!(t.base, Color::Reset);
        assert_eq!(t.text, Color::Reset);
        assert_eq!(
            (t.ok, t.warn, t.error),
            (Color::Green, Color::Yellow, Color::Red)
        );
        assert_eq!((t.accent, t.muted), (Color::Cyan, Color::DarkGray));
        assert_eq!(
            (t.sel_focus_bg, t.sel_focus_fg),
            (Color::Cyan, Color::Black)
        );
        assert_eq!(t.add_bg, Color::Rgb(18, 48, 30));
        assert_eq!(t.del_bg, Color::Rgb(60, 22, 26));
        assert_eq!(t.untracked, Color::LightGreen);
    }

    #[test]
    fn tests_always_use_terminal() {
        assert_eq!(t().name, "terminal");
    }

    #[test]
    fn rgb_palette_maps_roles() {
        let p = dark_rgb();
        let t = Theme::from_palette(&p);
        assert_eq!(t.base, color(p.base));
        assert_eq!(t.ok, color(p.ok));
        assert_eq!(t.error, color(p.error));
        assert_eq!(t.sel_focus_bg, color(p.selection));
        assert_eq!(t.add_bg, color(p.diff_add_bg));
        assert_eq!(t.hit_bg, color(p.warn));
        // Tints sit between base and their hue.
        let Color::Rgb(r, _, _) = t.del_word else {
            panic!("rgb tint")
        };
        assert!(r > 30 && r < 243);
    }

    #[test]
    fn ansi_indices_become_named_colours() {
        assert_eq!(color(Colour::Indexed(6)), Color::Cyan);
        assert_eq!(color(Colour::Indexed(8)), Color::DarkGray);
        assert_eq!(color(Colour::Indexed(200)), Color::Indexed(200));
        assert_eq!(color(Colour::Reset), Color::Reset);
    }
}
