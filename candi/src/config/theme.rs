use serde::Deserialize;
use tracing::warn;

pub const THEME_NAMES: &[&str] = &[
    "catppuccin",
    "catppuccin-latte",
    "terminal",
    "tokyo-night",
    "tokyo-night-day",
    "dracula",
    "nord",
    "gruvbox",
    "gruvbox-light",
    "one-dark",
    "one-light",
    "solarized",
    "solarized-light",
    "kanagawa",
    "kanagawa-lotus",
    "rose-pine",
    "rose-pine-dawn",
    "vesper",
];

pub(crate) fn canonical_theme_name(name: &str) -> Option<&'static str> {
    match name.to_lowercase().replace([' ', '_'], "-").as_str() {
        "catppuccin" | "catppuccin-mocha" => Some("catppuccin"),
        "catppuccin-latte" | "latte" | "light" => Some("catppuccin-latte"),
        "terminal" => Some("terminal"),
        "tokyo-night" | "tokyonight" => Some("tokyo-night"),
        "tokyo-night-day" | "tokyo-day" | "tokyonight-day" => Some("tokyo-night-day"),
        "dracula" => Some("dracula"),
        "nord" => Some("nord"),
        "gruvbox" | "gruvbox-dark" => Some("gruvbox"),
        "gruvbox-light" => Some("gruvbox-light"),
        "one-dark" | "onedark" => Some("one-dark"),
        "one-light" | "onelight" => Some("one-light"),
        "solarized" | "solarized-dark" => Some("solarized"),
        "solarized-light" => Some("solarized-light"),
        "kanagawa" => Some("kanagawa"),
        "kanagawa-lotus" | "lotus" => Some("kanagawa-lotus"),
        "rose-pine" | "rosepine" => Some("rose-pine"),
        "rose-pine-dawn" | "rosepine-dawn" | "dawn" => Some("rose-pine-dawn"),
        "vesper" => Some("vesper"),
        _ => None,
    }
}

/// Theme configuration: pick a built-in or override individual tokens.
///
/// ```toml
/// [theme]
/// name = "tokyo-night"  # built-in: catppuccin, terminal, dracula, nord, etc.
///
/// [theme.custom]        # override individual tokens on top of the base
/// accent = "#f5c2e7"
/// red = "#ff6188"
/// ```
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    /// Built-in theme name. Default: "catppuccin".
    pub name: Option<String>,
    /// Follow host terminal light/dark appearance and switch between theme names.
    pub auto_switch: bool,
    /// Theme name used when `auto_switch` selects a dark appearance.
    pub dark_name: Option<String>,
    /// Theme name used when `auto_switch` selects a light appearance.
    pub light_name: Option<String>,
    /// Custom overrides — applied on top of the selected base theme.
    pub custom: Option<CustomThemeColors>,
}

impl ThemeConfig {
    pub(crate) fn diagnostics(&self) -> Vec<String> {
        let valid = THEME_NAMES.join(", ");
        [
            ("theme.name", self.name.as_deref(), "catppuccin"),
            ("theme.dark_name", self.dark_name.as_deref(), "catppuccin"),
            (
                "theme.light_name",
                self.light_name.as_deref(),
                "catppuccin-latte",
            ),
        ]
        .into_iter()
        .filter_map(|(field, value, fallback)| {
            let value = value?;
            canonical_theme_name(value).is_none().then(|| {
                format!(
                    "unknown theme name {field} = {value:?}; using {fallback:?}; valid themes: {valid}"
                )
            })
        })
        .collect()
    }
}

/// Per-token color overrides. All fields optional — only set what you want to change.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CustomThemeColors {
    pub accent: Option<String>,
    pub panel_bg: Option<String>,
    pub sidebar_bg: Option<String>,
    pub active_row_bg: Option<String>,
    pub selection_bg: Option<String>,
    pub surface0: Option<String>,
    pub surface1: Option<String>,
    pub surface_dim: Option<String>,
    pub overlay0: Option<String>,
    pub overlay1: Option<String>,
    pub text: Option<String>,
    pub subtext0: Option<String>,
    pub mauve: Option<String>,
    pub green: Option<String>,
    pub yellow: Option<String>,
    pub red: Option<String>,
    pub blue: Option<String>,
    pub teal: Option<String>,
    pub peach: Option<String>,
    /// Overrides applied when `auto_switch` selects a light appearance.
    pub light: Option<ModeThemeColors>,
    /// Overrides applied when `auto_switch` selects a dark appearance.
    pub dark: Option<ModeThemeColors>,
}

/// Per-token color overrides for one auto-switch appearance.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ModeThemeColors {
    pub accent: Option<String>,
    pub panel_bg: Option<String>,
    pub sidebar_bg: Option<String>,
    pub active_row_bg: Option<String>,
    pub selection_bg: Option<String>,
    pub surface0: Option<String>,
    pub surface1: Option<String>,
    pub surface_dim: Option<String>,
    pub overlay0: Option<String>,
    pub overlay1: Option<String>,
    pub text: Option<String>,
    pub subtext0: Option<String>,
    pub mauve: Option<String>,
    pub green: Option<String>,
    pub yellow: Option<String>,
    pub red: Option<String>,
    pub blue: Option<String>,
    pub teal: Option<String>,
    pub peach: Option<String>,
}

// ---------------------------------------------------------------------------
// Public theme export: candi's own palettes, for embedders (jonggrang's board
// and viewer) that must follow the candi theme. The colours come from
// `app::state::Palette`, so there is one source of truth.
// ---------------------------------------------------------------------------

/// A renderer-neutral colour: the terminal default, an indexed colour
/// (0-15 are the 16 ANSI colours), or 24-bit RGB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeColor {
    Reset,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl From<ratatui::style::Color> for ThemeColor {
    fn from(color: ratatui::style::Color) -> Self {
        use ratatui::style::Color;
        match color {
            Color::Reset => Self::Reset,
            Color::Black => Self::Indexed(0),
            Color::Red => Self::Indexed(1),
            Color::Green => Self::Indexed(2),
            Color::Yellow => Self::Indexed(3),
            Color::Blue => Self::Indexed(4),
            Color::Magenta => Self::Indexed(5),
            Color::Cyan => Self::Indexed(6),
            Color::Gray => Self::Indexed(7),
            Color::DarkGray => Self::Indexed(8),
            Color::LightRed => Self::Indexed(9),
            Color::LightGreen => Self::Indexed(10),
            Color::LightYellow => Self::Indexed(11),
            Color::LightBlue => Self::Indexed(12),
            Color::LightMagenta => Self::Indexed(13),
            Color::LightCyan => Self::Indexed(14),
            Color::White => Self::Indexed(15),
            Color::Indexed(n) => Self::Indexed(n),
            Color::Rgb(r, g, b) => Self::Rgb(r, g, b),
        }
    }
}

/// The colour tokens of one resolved candi theme (the fields of candi's UI
/// palette, same names).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeTokens {
    /// Canonical theme name (e.g. `catppuccin`); an unknown configured name
    /// resolves to the theme candi falls back to.
    pub name: String,
    pub accent: ThemeColor,
    pub panel_bg: ThemeColor,
    pub sidebar_bg: ThemeColor,
    pub active_row_bg: ThemeColor,
    pub selection_bg: ThemeColor,
    pub surface0: ThemeColor,
    pub surface1: ThemeColor,
    pub surface_dim: ThemeColor,
    pub overlay0: ThemeColor,
    pub overlay1: ThemeColor,
    pub text: ThemeColor,
    pub subtext0: ThemeColor,
    pub mauve: ThemeColor,
    pub green: ThemeColor,
    pub yellow: ThemeColor,
    pub red: ThemeColor,
    pub blue: ThemeColor,
    pub teal: ThemeColor,
    pub peach: ThemeColor,
}

impl ThemeTokens {
    fn from_palette(name: String, p: &crate::app::state::Palette) -> Self {
        Self {
            name,
            accent: p.accent.into(),
            panel_bg: p.panel_bg.into(),
            sidebar_bg: p.sidebar_bg.into(),
            active_row_bg: p.active_row_bg.into(),
            selection_bg: p.selection_bg.into(),
            surface0: p.surface0.into(),
            surface1: p.surface1.into(),
            surface_dim: p.surface_dim.into(),
            overlay0: p.overlay0.into(),
            overlay1: p.overlay1.into(),
            text: p.text.into(),
            subtext0: p.subtext0.into(),
            mauve: p.mauve.into(),
            green: p.green.into(),
            yellow: p.yellow.into(),
            red: p.red.into(),
            blue: p.blue.into(),
            teal: p.teal.into(),
            peach: p.peach.into(),
        }
    }
}

/// Canonical name of a built-in theme or one of its aliases
/// (`catppuccin-mocha` → `catppuccin`); `None` when unknown.
pub fn canonical_theme(name: &str) -> Option<&'static str> {
    canonical_theme_name(name)
}

/// The tokens of a built-in theme, without any `[theme.custom]` overrides.
pub fn builtin_theme_tokens(name: &str) -> Option<ThemeTokens> {
    let canonical = canonical_theme_name(name)?;
    let palette = crate::app::state::Palette::from_name(canonical)?;
    Some(ThemeTokens::from_palette(canonical.to_string(), &palette))
}

/// The theme candi's UI would use, read from its config.toml the way candi
/// does: `[theme] name` (default catppuccin), or with `auto_switch` the
/// `dark_name`/`light_name` for the given appearance (`light`; candi assumes
/// dark when the host appearance is unknown), then `[theme.custom]` and the
/// appearance's `[theme.custom.dark|light]` overrides. See
/// [`theme_tokens_from_file`] for what a missing or broken file gives.
pub fn configured_theme_tokens(light: bool) -> ThemeTokens {
    theme_tokens_from_file(&crate::config::config_path(), light)
}

/// [`configured_theme_tokens`] for the config file at `path`. Never fails: a
/// missing, empty or unreadable file, no `[theme]` section, an unknown theme
/// name or a broken file all give candi's defaults (catppuccin). A file whose
/// other sections are broken still has its `[theme]` honoured.
pub fn theme_tokens_from_file(path: &std::path::Path, light: bool) -> ThemeTokens {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    theme_tokens_for_config(&config_from_str_lenient(&content), light)
}

fn config_from_str_lenient(content: &str) -> crate::config::Config {
    if let Ok(config) = toml::from_str::<crate::config::Config>(content) {
        return config;
    }
    let theme = content
        .parse::<toml::Table>()
        .ok()
        .and_then(|table| table.get("theme").cloned())
        .and_then(|theme| theme.try_into::<ThemeConfig>().ok())
        .unwrap_or_default();
    crate::config::Config {
        theme,
        ..Default::default()
    }
}

pub(crate) fn theme_tokens_for_config(config: &crate::config::Config, light: bool) -> ThemeTokens {
    let runtime = crate::app::client_theme_runtime_from_config(config);
    let (name, fallback, mode) = match (runtime.auto_switch, light) {
        (false, _) => (runtime.manual_name.clone(), "catppuccin", None),
        (true, false) => (
            runtime.dark_name.clone(),
            "catppuccin",
            runtime.custom.as_ref().and_then(|c| c.dark.as_ref()),
        ),
        (true, true) => (
            runtime.light_name.clone(),
            "catppuccin-latte",
            runtime.custom.as_ref().and_then(|c| c.light.as_ref()),
        ),
    };
    let resolved = if canonical_theme_name(&name).is_some() {
        name
    } else {
        fallback.to_string()
    };
    let host = crate::terminal_theme::TerminalTheme::default();
    let mut palette = crate::app::client_palette_for_theme(&runtime, &resolved, &host);
    if let Some(mode) = mode {
        palette = palette.with_mode_overrides(mode);
    }
    let canonical = canonical_theme_name(&resolved).unwrap_or("catppuccin");
    ThemeTokens::from_palette(canonical.to_string(), &palette)
}

/// Parse a color string into a ratatui Color.
/// Supports: hex (#rrggbb, #rgb), named colors, rgb(r,g,b), and reset aliases.
pub fn parse_color(s: &str) -> ratatui::style::Color {
    use ratatui::style::Color;
    let s = s.trim().to_lowercase();

    match s.as_str() {
        "reset" | "default" | "none" | "transparent" => return Color::Reset,
        _ => {}
    }

    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            ) {
                return Color::Rgb(r, g, b);
            }
        } else if hex.len() == 3 {
            let chars: Vec<u8> = hex
                .chars()
                .filter_map(|c| u8::from_str_radix(&c.to_string(), 16).ok())
                .collect();
            if chars.len() == 3 {
                return Color::Rgb(chars[0] * 17, chars[1] * 17, chars[2] * 17);
            }
        }
    }

    if let Some(inner) = s.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].trim().parse::<u8>(),
                parts[1].trim().parse::<u8>(),
                parts[2].trim().parse::<u8>(),
            ) {
                return Color::Rgb(r, g, b);
            }
        }
    }

    match s.as_str() {
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" | "purple" => Color::Magenta,
        "cyan" => Color::Cyan,
        "white" => Color::White,
        "gray" | "grey" => Color::Gray,
        "darkgray" | "darkgrey" => Color::DarkGray,
        "lightred" => Color::LightRed,
        "lightgreen" => Color::LightGreen,
        "lightyellow" => Color::LightYellow,
        "lightblue" => Color::LightBlue,
        "lightmagenta" => Color::LightMagenta,
        "lightcyan" => Color::LightCyan,
        _ => {
            warn!(color = s, "unknown color, defaulting to cyan");
            Color::Cyan
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn theme_name_parses() {
        let toml = r#"
[theme]
name = "dracula"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.theme.name.as_deref(), Some("dracula"));
    }

    #[test]
    fn unknown_theme_names_are_diagnosed() {
        let config: Config = toml::from_str(
            r#"
[theme]
name = "catppucin"
dark_name = "tokio-night"
light_name = "lattee"
"#,
        )
        .unwrap();

        let diagnostics = config.theme.diagnostics();
        assert_eq!(diagnostics.len(), 3);
        assert!(diagnostics[0].contains("theme.name = \"catppucin\""));
        assert!(diagnostics[0].contains("using \"catppuccin\""));
        assert!(diagnostics[1].contains("theme.dark_name = \"tokio-night\""));
        assert!(diagnostics[2].contains("theme.light_name = \"lattee\""));
        assert!(diagnostics[2].contains("using \"catppuccin-latte\""));
    }

    #[test]
    fn theme_name_aliases_are_valid() {
        for name in ["catppuccin-mocha", "tokyonight", "gruvbox-dark", "dawn"] {
            assert!(canonical_theme_name(name).is_some(), "alias: {name}");
        }
    }

    #[test]
    fn parse_color_accepts_reset_aliases() {
        use ratatui::style::Color;

        for value in ["reset", "default", "none", "transparent"] {
            assert_eq!(parse_color(value), Color::Reset, "value: {value}");
        }
    }

    #[test]
    fn theme_auto_switch_fields_parse() {
        let toml = r#"
[theme]
name = "catppuccin"
auto_switch = true
dark_name = "tokyo-night"
light_name = "catppuccin-latte"
"#;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.theme.name.as_deref(), Some("catppuccin"));
        assert!(config.theme.auto_switch);
        assert_eq!(config.theme.dark_name.as_deref(), Some("tokyo-night"));
        assert_eq!(config.theme.light_name.as_deref(), Some("catppuccin-latte"));
    }

    #[test]
    fn theme_custom_overrides_parse() {
        let toml = r##"
[theme]
name = "nord"

[theme.custom]
panel_bg = "#1e1e2e"
sidebar_bg = "#181825"
active_row_bg = "#313244"
selection_bg = "#45475a"
accent = "#ff79c6"
red = "rgb(255, 85, 85)"
"##;
        let config: Config = toml::from_str(toml).unwrap();
        assert_eq!(config.theme.name.as_deref(), Some("nord"));
        let custom = config.theme.custom.as_ref().unwrap();
        assert_eq!(custom.panel_bg.as_deref(), Some("#1e1e2e"));
        assert_eq!(custom.sidebar_bg.as_deref(), Some("#181825"));
        assert_eq!(custom.active_row_bg.as_deref(), Some("#313244"));
        assert_eq!(custom.selection_bg.as_deref(), Some("#45475a"));
        assert_eq!(custom.accent.as_deref(), Some("#ff79c6"));
        assert_eq!(custom.red.as_deref(), Some("rgb(255, 85, 85)"));
        assert!(custom.green.is_none());
    }

    #[test]
    fn theme_custom_mode_overrides_parse() {
        let toml = r##"
[theme.custom]
accent = "#010203"

[theme.custom.light]
accent = "#040506"
text = "#070809"
selection_bg = "#101112"

[theme.custom.dark]
panel_bg = "#0a0b0c"
sidebar_bg = "#0d0e0f"
active_row_bg = "#131415"
"##;
        let config: Config = toml::from_str(toml).unwrap();
        let custom = config.theme.custom.as_ref().unwrap();
        assert_eq!(custom.accent.as_deref(), Some("#010203"));
        let light = custom.light.as_ref().unwrap();
        assert_eq!(light.accent.as_deref(), Some("#040506"));
        assert_eq!(light.text.as_deref(), Some("#070809"));
        assert_eq!(light.selection_bg.as_deref(), Some("#101112"));
        let dark = custom.dark.as_ref().unwrap();
        assert_eq!(dark.panel_bg.as_deref(), Some("#0a0b0c"));
        assert_eq!(dark.sidebar_bg.as_deref(), Some("#0d0e0f"));
        assert_eq!(dark.active_row_bg.as_deref(), Some("#131415"));
    }

    #[test]
    fn every_builtin_theme_exports_tokens() {
        for name in THEME_NAMES {
            let tokens = builtin_theme_tokens(name).expect(name);
            assert_eq!(tokens.name, *name);
        }
        assert_eq!(
            builtin_theme_tokens("catppuccin-mocha").unwrap().name,
            "catppuccin"
        );
        assert!(builtin_theme_tokens("nope").is_none());
        assert_eq!(
            builtin_theme_tokens("terminal").unwrap().green,
            ThemeColor::Indexed(2)
        );
    }

    #[test]
    fn configured_tokens_follow_name_auto_switch_and_custom() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(theme_tokens_for_config(&config, false).name, "catppuccin");

        let config: Config = toml::from_str(
            r##"
[theme]
name = "nord"
[theme.custom]
red = "#010203"
"##,
        )
        .unwrap();
        let tokens = theme_tokens_for_config(&config, true);
        assert_eq!(tokens.name, "nord");
        assert_eq!(tokens.red, ThemeColor::Rgb(1, 2, 3));

        let config: Config = toml::from_str(
            r##"
[theme]
auto_switch = true
dark_name = "dracula"
light_name = "one-light"
[theme.custom.light]
text = "#000000"
"##,
        )
        .unwrap();
        assert_eq!(theme_tokens_for_config(&config, false).name, "dracula");
        let light = theme_tokens_for_config(&config, true);
        assert_eq!(light.name, "one-light");
        assert_eq!(light.text, ThemeColor::Rgb(0, 0, 0));

        let config: Config = toml::from_str("[theme]\nname = \"bogus\"\n").unwrap();
        assert_eq!(theme_tokens_for_config(&config, false).name, "catppuccin");
    }

    #[test]
    fn config_files_without_a_usable_theme_give_catppuccin() {
        let dir = std::env::temp_dir().join(format!("candi-theme-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let _ = std::fs::remove_file(&path);
        let name = |light| theme_tokens_from_file(&path, light).name;
        assert_eq!(name(false), "catppuccin", "missing file");
        for content in [
            "",
            "[keys]\nprefix = \"ctrl+b\"\n",
            "[theme]\nname = \"no-such-theme\"\n",
            "[theme\nname = ",
            "[theme]\nname = 5\n",
        ] {
            std::fs::write(&path, content).unwrap();
            assert_eq!(name(false), "catppuccin", "content: {content:?}");
            assert_eq!(name(true), "catppuccin", "content: {content:?}");
        }
        std::fs::write(&path, "[theme]\nname = \"nord\"\n[keys]\nprefix = 7\n").unwrap();
        assert_eq!(name(false), "nord", "a broken other section keeps [theme]");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_defaults_when_missing() {
        let config: Config = toml::from_str("").unwrap();
        assert!(config.theme.name.is_none());
        assert!(!config.theme.auto_switch);
        assert!(config.theme.dark_name.is_none());
        assert!(config.theme.light_name.is_none());
        assert!(config.theme.custom.is_none());
    }
}
