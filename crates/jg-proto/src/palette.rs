//! One colour palette for every jonggrang screen, from the candi theme.
//!
//! [`Palette`] names colours by role (surfaces, text, accents, status hues,
//! diff backgrounds) so the board (jg-cli) and the viewer (jg-view) can follow
//! the theme candi draws its sidebar and tabs in. The palette is built from
//! candi's own theme tokens ([`ThemeTokens`]): there is no second table of
//! theme colours here.
//!
//! With the `candi` feature (the `jonggrang` binary enables it) [`active`]
//! resolves the theme the way candi does: `[theme] name` in candi's
//! config.toml, or `dark_name`/`light_name` with `auto_switch`, plus
//! `[theme.custom]` overrides; default catppuccin. `JONGGRANG_THEME=<name>`
//! overrides the config, for tests and previews. Without the feature
//! [`active`] is the [`Palette::terminal`] palette. Reading the config is the
//! only I/O, and it happens in candi.

use std::sync::OnceLock;

/// Environment variable that picks a built-in theme by name, over candi's
/// config. Unknown names are ignored.
pub const THEME_ENV: &str = "JONGGRANG_THEME";

/// A renderer-neutral colour. Screens convert it to their toolkit's colour
/// (ratatui `Color`: `Reset`, `Indexed(n)` / the named ANSI colours, `Rgb`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Colour {
    /// The terminal's default foreground or background.
    Reset,
    /// An indexed colour; 0-15 are the 16 ANSI colours (see [`ansi`]).
    Indexed(u8),
    /// 24-bit colour.
    Rgb(u8, u8, u8),
}

/// The 16 ANSI colour indices, named as ratatui names them.
pub mod ansi {
    pub const BLACK: u8 = 0;
    pub const RED: u8 = 1;
    pub const GREEN: u8 = 2;
    pub const YELLOW: u8 = 3;
    pub const BLUE: u8 = 4;
    pub const MAGENTA: u8 = 5;
    pub const CYAN: u8 = 6;
    pub const GRAY: u8 = 7;
    pub const DARK_GRAY: u8 = 8;
    pub const LIGHT_RED: u8 = 9;
    pub const LIGHT_GREEN: u8 = 10;
    pub const LIGHT_YELLOW: u8 = 11;
    pub const LIGHT_BLUE: u8 = 12;
    pub const LIGHT_MAGENTA: u8 = 13;
    pub const LIGHT_CYAN: u8 = 14;
    pub const WHITE: u8 = 15;
}

impl Colour {
    /// The RGB value, when this is a 24-bit colour.
    pub fn rgb(self) -> Option<(u8, u8, u8)> {
        match self {
            Colour::Rgb(r, g, b) => Some((r, g, b)),
            _ => None,
        }
    }

    /// WCAG relative luminance (0 black .. 1 white); `None` unless RGB.
    pub fn luminance(self) -> Option<f64> {
        let (r, g, b) = self.rgb()?;
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        Some(0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b))
    }

    /// WCAG contrast ratio (1..21) between two RGB colours.
    pub fn contrast(self, other: Colour) -> Option<f64> {
        let (a, b) = (self.luminance()?, other.luminance()?);
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        Some((hi + 0.05) / (lo + 0.05))
    }

    /// `self` moved `weight` (0..1) of the way to `other`. Non-RGB colours
    /// are returned unchanged.
    pub fn mix(self, other: Colour, weight: f64) -> Colour {
        match (self.rgb(), other.rgb()) {
            (Some((r1, g1, b1)), Some((r2, g2, b2))) => {
                let m = |a: u8, b: u8| {
                    (f64::from(a) + (f64::from(b) - f64::from(a)) * weight).round() as u8
                };
                Colour::Rgb(m(r1, r2), m(g1, g2), m(b1, b2))
            }
            _ => self,
        }
    }

    /// Perceptual ("redmean") distance between two RGB colours, 0..~765.
    pub fn distance(self, other: Colour) -> Option<f64> {
        let (r1, g1, b1) = self.rgb()?;
        let (r2, g2, b2) = other.rgb()?;
        let rm = (f64::from(r1) + f64::from(r2)) / 2.0;
        let (dr, dg, db) = (
            f64::from(r1) - f64::from(r2),
            f64::from(g1) - f64::from(g2),
            f64::from(b1) - f64::from(b2),
        );
        Some(
            ((2.0 + rm / 256.0) * dr * dr + 4.0 * dg * dg + (2.0 + (255.0 - rm) / 256.0) * db * db)
                .sqrt(),
        )
    }
}

/// The colour tokens of a candi theme, as candi names them (see
/// `candi::theme::ThemeTokens`). Input to [`Palette::from_tokens`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeTokens {
    pub name: String,
    pub accent: Colour,
    pub panel_bg: Colour,
    pub sidebar_bg: Colour,
    pub active_row_bg: Colour,
    pub selection_bg: Colour,
    pub surface0: Colour,
    pub surface1: Colour,
    pub surface_dim: Colour,
    pub overlay0: Colour,
    pub overlay1: Colour,
    pub text: Colour,
    pub subtext0: Colour,
    pub mauve: Colour,
    pub green: Colour,
    pub yellow: Colour,
    pub red: Colour,
    pub blue: Colour,
    pub teal: Colour,
    pub peach: Colour,
}

/// Every colour a jonggrang screen uses, by role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// Canonical candi theme name, e.g. `catppuccin`.
    pub name: String,
    /// Dark background: pick a dark syntax-highlight theme.
    pub dark: bool,
    /// Deepest surface (status bars, gutters).
    pub crust: Colour,
    /// Panels, overlays, popups.
    pub mantle: Colour,
    /// Main background.
    pub base: Colour,
    /// Raised surface: selected or focused items.
    pub surface0: Colour,
    /// Higher surface: hover, active states.
    pub surface1: Colour,
    /// Body text.
    pub text: Colour,
    /// Secondary text.
    pub subtext: Colour,
    /// Dim text: hints, numbers, inactive items.
    pub muted: Colour,
    /// Primary accent: titles, keys, the focused item.
    pub accent: Colour,
    /// Second accent: labels that must stand apart from `accent`.
    pub accent2: Colour,
    /// Background of the selected row or text.
    pub selection: Colour,
    /// Unfocused borders and separators.
    pub border: Colour,
    /// The focused border.
    pub border_focus: Colour,
    /// Done / ok / passed (green).
    pub ok: Colour,
    /// Working / info (blue or mint).
    pub info: Colour,
    /// Waiting / warning (amber).
    pub warn: Colour,
    /// Blocked / error / failed (red or coral).
    pub error: Colour,
    /// Review / approval (mauve).
    pub review: Colour,
    /// Background of an added diff line.
    pub diff_add_bg: Colour,
    /// Background of a removed diff line.
    pub diff_remove_bg: Colour,
}

/// Status hues closer than this ([`Colour::distance`]) count as one hue:
/// [`Palette::from_tokens`] then tries the role's next candidate token.
pub const MIN_STATUS_DISTANCE: f64 = 70.0;

/// Body text gets at least this contrast (WCAG AA) on `base` and `mantle`:
/// [`Palette::from_tokens`] moves a theme's text towards black or white
/// until it does (solarized-light and tokyo-night-day ship lower).
pub const MIN_TEXT_CONTRAST: f64 = 4.5;

impl Palette {
    /// The `terminal` theme: roles mapped to the 16 ANSI colours, so screens
    /// look as they did before themes (yellow, green, red, cyan, dark gray
    /// on the terminal's own background).
    pub fn terminal() -> Palette {
        use ansi::*;
        let i = Colour::Indexed;
        Palette {
            name: "terminal".into(),
            dark: true,
            crust: Colour::Reset,
            mantle: Colour::Reset,
            base: Colour::Reset,
            surface0: Colour::Reset,
            surface1: i(DARK_GRAY),
            text: Colour::Reset,
            subtext: i(GRAY),
            muted: i(DARK_GRAY),
            accent: i(CYAN),
            // Agent names were magenta on the board before themes.
            accent2: i(MAGENTA),
            // The board's selected-row background before themes (a dark
            // gray from the 256-colour cube: ANSI dark gray is too bright).
            selection: i(236),
            border: i(DARK_GRAY),
            border_focus: i(CYAN),
            ok: i(GREEN),
            info: i(CYAN),
            warn: i(YELLOW),
            error: i(RED),
            review: i(MAGENTA),
            // The viewer's diff backgrounds before themes.
            diff_add_bg: Colour::Rgb(18, 48, 30),
            diff_remove_bg: Colour::Rgb(60, 22, 26),
        }
    }

    /// The palette for a candi theme's tokens. The `terminal` theme (or any
    /// theme without a 24-bit background) maps to [`Palette::terminal`].
    pub fn from_tokens(t: &ThemeTokens) -> Palette {
        let base = match t.surface_dim {
            Colour::Rgb(..) => t.surface_dim,
            _ => t.panel_bg,
        };
        if t.name == "terminal" || base.rgb().is_none() || t.text.rgb().is_none() {
            return Palette {
                name: t.name.clone(),
                ..Palette::terminal()
            };
        }
        let dark = base.luminance() < t.text.luminance();
        let mantle = match t.panel_bg {
            Colour::Rgb(..) => t.panel_bg,
            _ => base,
        };
        let black = Colour::Rgb(0, 0, 0);
        let crust = mantle.mix(black, if dark { 0.3 } else { 0.07 });

        // Status hues: each role takes its first candidate that is far
        // enough from the hues already taken (some themes, e.g. vesper,
        // share one colour between several tokens).
        let mut taken: Vec<Colour> = Vec::new();
        let mut pick = |candidates: &[Colour]| {
            let c = candidates
                .iter()
                .copied()
                .find(|c| {
                    taken
                        .iter()
                        .all(|t| c.distance(*t).is_none_or(|d| d >= MIN_STATUS_DISTANCE))
                })
                .unwrap_or(candidates[0]);
            taken.push(c);
            c
        };
        let error = pick(&[t.red, t.peach]);
        let ok = pick(&[t.green, t.teal]);
        let warn = pick(&[t.yellow, t.peach]);
        let info = pick(&[t.blue, t.teal, t.accent]);
        let review = pick(&[t.mauve, t.teal, t.accent, t.blue]);

        let text = legible(t.text, &[base, mantle], dark);
        let tint = if dark { 0.2 } else { 0.25 };
        Palette {
            name: t.name.clone(),
            dark,
            crust,
            mantle,
            base,
            surface0: t.surface0,
            surface1: t.surface1,
            text,
            subtext: t.subtext0,
            muted: t.overlay0,
            accent: t.accent,
            accent2: t.teal,
            selection: t.selection_bg,
            border: t.surface1,
            border_focus: t.accent,
            ok,
            info,
            warn,
            error,
            review,
            diff_add_bg: base.mix(t.green, tint),
            diff_remove_bg: base.mix(t.red, tint),
        }
    }

    /// The status hues in a fixed order: ok, info, warn, error, review.
    pub fn status_hues(&self) -> [Colour; 5] {
        [self.ok, self.info, self.warn, self.error, self.review]
    }
}

/// `text` moved towards white (dark themes) or black (light ones) in small
/// steps until it has [`MIN_TEXT_CONTRAST`] on every background.
fn legible(text: Colour, backgrounds: &[Colour], dark: bool) -> Colour {
    let target = if dark {
        Colour::Rgb(255, 255, 255)
    } else {
        Colour::Rgb(0, 0, 0)
    };
    let ok = |c: Colour| {
        backgrounds
            .iter()
            .all(|bg| c.contrast(*bg).is_none_or(|r| r >= MIN_TEXT_CONTRAST))
    };
    (0..=20)
        .map(|step| text.mix(target, f64::from(step) * 0.05))
        .find(|c| ok(*c))
        .unwrap_or(target)
}

static ACTIVE: OnceLock<Palette> = OnceLock::new();

/// The process-wide palette: [`set_active`]'s value, else [`resolve`]d once.
pub fn active() -> &'static Palette {
    ACTIVE.get_or_init(resolve)
}

/// Fix the process-wide palette before the first [`active`] call (e.g. a
/// preview). Returns false when it was already set.
pub fn set_active(palette: Palette) -> bool {
    ACTIVE.set(palette).is_ok()
}

/// Resolve the palette now (no caching): `JONGGRANG_THEME`, else candi's
/// configured theme (with the `candi` feature), else [`Palette::terminal`].
pub fn resolve() -> Palette {
    if let Some(p) = std::env::var(THEME_ENV).ok().and_then(|n| builtin(&n)) {
        return p;
    }
    configured()
}

/// Is the host terminal light? From `COLORFGBG` (`fg;bg`, bg 7 or 15 =
/// light); unknown means dark, as candi assumes.
pub fn host_is_light() -> bool {
    colorfgbg_is_light(std::env::var("COLORFGBG").ok().as_deref())
}

fn colorfgbg_is_light(value: Option<&str>) -> bool {
    value
        .and_then(|v| v.rsplit(';').next())
        .and_then(|bg| bg.trim().parse::<u8>().ok())
        .is_some_and(|bg| bg == 7 || bg == 15)
}

#[cfg(feature = "candi")]
mod from_candi {
    use super::{Colour, Palette, ThemeTokens};
    use candi::theme as ct;

    fn colour(c: ct::ThemeColor) -> Colour {
        match c {
            ct::ThemeColor::Reset => Colour::Reset,
            ct::ThemeColor::Indexed(n) => Colour::Indexed(n),
            ct::ThemeColor::Rgb(r, g, b) => Colour::Rgb(r, g, b),
        }
    }

    pub(super) fn tokens(t: ct::ThemeTokens) -> ThemeTokens {
        ThemeTokens {
            name: t.name,
            accent: colour(t.accent),
            panel_bg: colour(t.panel_bg),
            sidebar_bg: colour(t.sidebar_bg),
            active_row_bg: colour(t.active_row_bg),
            selection_bg: colour(t.selection_bg),
            surface0: colour(t.surface0),
            surface1: colour(t.surface1),
            surface_dim: colour(t.surface_dim),
            overlay0: colour(t.overlay0),
            overlay1: colour(t.overlay1),
            text: colour(t.text),
            subtext0: colour(t.subtext0),
            mauve: colour(t.mauve),
            green: colour(t.green),
            yellow: colour(t.yellow),
            red: colour(t.red),
            blue: colour(t.blue),
            teal: colour(t.teal),
            peach: colour(t.peach),
        }
    }

    pub(super) fn builtin(name: &str) -> Option<Palette> {
        ct::builtin_theme_tokens(name).map(|t| Palette::from_tokens(&tokens(t)))
    }

    pub(super) fn configured(light: bool) -> Palette {
        Palette::from_tokens(&tokens(ct::configured_theme_tokens(light)))
    }

    pub(super) fn from_file(path: &std::path::Path, light: bool) -> Palette {
        Palette::from_tokens(&tokens(ct::theme_tokens_from_file(path, light)))
    }

    pub(super) fn names() -> &'static [&'static str] {
        ct::THEME_NAMES
    }
}

/// Names of every built-in theme (candi's list); just `terminal` without the
/// `candi` feature.
pub fn theme_names() -> &'static [&'static str] {
    #[cfg(feature = "candi")]
    {
        from_candi::names()
    }
    #[cfg(not(feature = "candi"))]
    {
        &["terminal"]
    }
}

/// The palette of a built-in theme or alias, without config overrides.
pub fn builtin(name: &str) -> Option<Palette> {
    #[cfg(feature = "candi")]
    {
        from_candi::builtin(name)
    }
    #[cfg(not(feature = "candi"))]
    {
        (name.trim().eq_ignore_ascii_case("terminal")).then(Palette::terminal)
    }
}

/// The palette of candi's configured theme (ignores `JONGGRANG_THEME`).
pub fn configured() -> Palette {
    #[cfg(feature = "candi")]
    {
        from_candi::configured(host_is_light())
    }
    #[cfg(not(feature = "candi"))]
    {
        Palette::terminal()
    }
}

/// The palette candi would pick from the config file at `path` (missing or
/// broken files give catppuccin). Needs the `candi` feature.
#[cfg(feature = "candi")]
pub fn from_config_file(path: &std::path::Path, light: bool) -> Palette {
    from_candi::from_file(path, light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_maps_roles_to_ansi() {
        let p = Palette::terminal();
        assert_eq!(p.ok, Colour::Indexed(ansi::GREEN));
        assert_eq!(p.warn, Colour::Indexed(ansi::YELLOW));
        assert_eq!(p.error, Colour::Indexed(ansi::RED));
        assert_eq!(p.info, Colour::Indexed(ansi::CYAN));
        assert_eq!(p.muted, Colour::Indexed(ansi::DARK_GRAY));
        assert_eq!(p.base, Colour::Reset);
        assert_eq!(p.text, Colour::Reset);
        for c in p.status_hues() {
            assert!(matches!(c, Colour::Indexed(0..=15)), "{c:?}");
        }
        let mut hues = p.status_hues().to_vec();
        hues.dedup();
        assert_eq!(hues.len(), 5, "status hues are distinct ANSI colours");
    }

    #[test]
    fn colorfgbg_light_detection() {
        assert!(!colorfgbg_is_light(None));
        assert!(!colorfgbg_is_light(Some("15;0")));
        assert!(colorfgbg_is_light(Some("0;15")));
        assert!(colorfgbg_is_light(Some("0;default;7")));
        assert!(!colorfgbg_is_light(Some("garbage")));
    }

    #[test]
    fn contrast_and_mix() {
        let (w, k) = (Colour::Rgb(255, 255, 255), Colour::Rgb(0, 0, 0));
        assert!((w.contrast(k).unwrap() - 21.0).abs() < 1e-9);
        assert_eq!(k.mix(w, 0.5), Colour::Rgb(128, 128, 128));
        assert_eq!(Colour::Reset.mix(w, 0.5), Colour::Reset);
        assert!(Colour::Reset.contrast(w).is_none());
    }

    #[cfg(feature = "candi")]
    mod with_candi {
        use super::super::*;

        fn all() -> Vec<Palette> {
            theme_names()
                .iter()
                .map(|n| builtin(n).unwrap_or_else(|| panic!("theme {n} resolves")))
                .collect()
        }

        #[test]
        fn every_builtin_theme_resolves() {
            assert!(theme_names().len() >= 18);
            for (name, p) in theme_names().iter().zip(all()) {
                assert_eq!(p.name, *name);
            }
            assert_eq!(builtin("catppuccin-mocha").unwrap().name, "catppuccin");
            assert!(builtin("no-such-theme").is_none());
        }

        #[test]
        fn text_on_base_meets_wcag_aa() {
            for p in all().into_iter().filter(|p| p.name != "terminal") {
                for (role, bg) in [("base", p.base), ("mantle", p.mantle)] {
                    let ratio = p.text.contrast(bg).unwrap();
                    assert!(ratio >= 4.5, "{}: text on {role} is {ratio:.2}:1", p.name);
                }
            }
        }

        #[test]
        fn status_hues_are_distinguishable() {
            for p in all().into_iter().filter(|p| p.name != "terminal") {
                let hues = p.status_hues();
                for (i, a) in hues.iter().enumerate() {
                    for b in &hues[i + 1..] {
                        let d = a.distance(*b).unwrap();
                        assert!(
                            d >= MIN_STATUS_DISTANCE,
                            "{}: {a:?} vs {b:?} only {d:.0} apart",
                            p.name
                        );
                    }
                }
            }
        }

        // The only test that touches these variables.
        #[test]
        fn env_override_then_candi_config() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("config.toml");
            std::fs::write(&path, "[theme]\nname = \"nord\"\n").unwrap();
            std::env::set_var("CANDI_CONFIG_PATH", &path);
            std::env::set_var(THEME_ENV, "Dracula");
            assert_eq!(resolve().name, "dracula");
            std::env::set_var(THEME_ENV, "no-such-theme");
            assert_eq!(resolve().name, "nord", "unknown override is ignored");
            std::env::remove_var(THEME_ENV);
            assert_eq!(resolve().name, "nord");
            std::env::remove_var("CANDI_CONFIG_PATH");
        }

        #[test]
        fn terminal_theme_maps_to_ansi() {
            assert_eq!(builtin("terminal").unwrap(), Palette::terminal());
        }

        #[test]
        fn dark_flag_follows_the_theme() {
            for (name, dark) in [
                ("catppuccin", true),
                ("catppuccin-latte", false),
                ("gruvbox-light", false),
                ("nord", true),
                ("rose-pine-dawn", false),
            ] {
                assert_eq!(builtin(name).unwrap().dark, dark, "{name}");
            }
        }

        #[test]
        fn config_files_without_a_usable_theme_give_catppuccin() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("config.toml");
            assert_eq!(from_config_file(&path, false).name, "catppuccin");
            for content in [
                "",
                "[keys]\nprefix = \"ctrl+b\"\n",
                "[theme]\nname = \"no-such-theme\"\n",
                "[theme\nbroken",
            ] {
                std::fs::write(&path, content).unwrap();
                assert_eq!(
                    from_config_file(&path, false).name,
                    "catppuccin",
                    "{content:?}"
                );
            }
            std::fs::write(&path, "[theme]\nname = \"dracula\"\n").unwrap();
            assert_eq!(from_config_file(&path, false).name, "dracula");
            std::fs::write(
                &path,
                "[theme]\nauto_switch = true\ndark_name = \"nord\"\nlight_name = \"one-light\"\n",
            )
            .unwrap();
            assert_eq!(from_config_file(&path, false).name, "nord");
            let light = from_config_file(&path, true);
            assert_eq!(light.name, "one-light");
            assert!(!light.dark);
        }
    }
}
