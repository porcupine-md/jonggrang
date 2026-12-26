//! Syntax highlighting with syntect's bundled syntaxes plus TOML and
//! TypeScript (compiled in by `build.rs` from `syntaxes/`) and a syntect
//! theme that fits the viewer's palette ([`theme_name`]; foreground colors
//! only: the background stays the palette's). Colours too faint on the
//! palette's background are nudged towards its text colour. Highlighting is incremental: lines are colored on
//! demand, top to bottom, so opening a big file costs only the visible part.
use crate::text::Spans;
use jg_proto::palette::Colour;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::path::Path;
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

/// Longer lines are shown plain (regex highlighting is quadratic-ish there).
const MAX_LINE: usize = 2_000;
/// Files with more lines are shown plain.
pub const MAX_LINES: usize = 50_000;

fn syntaxes() -> &'static SyntaxSet {
    static S: OnceLock<SyntaxSet> = OnceLock::new();
    S.get_or_init(|| {
        syntect::dumps::from_binary(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/syntaxes.packdump"
        )))
    })
}

/// The bundled syntect theme for a palette: `base16-ocean.dark` for
/// `terminal` (as before themes), the Solarized pair for the solarized
/// themes, else `base16-eighties.dark` on dark backgrounds and
/// `InspiredGitHub` on light ones.
pub fn theme_name(palette: &str, dark: bool) -> &'static str {
    match (palette, dark) {
        ("terminal", _) => "base16-ocean.dark",
        (p, true) if p.starts_with("solarized") => "Solarized (dark)",
        (p, false) if p.starts_with("solarized") => "Solarized (light)",
        (_, true) => "base16-eighties.dark",
        (_, false) => "InspiredGitHub",
    }
}

fn theme() -> &'static Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    T.get_or_init(|| {
        let v = crate::theme::t();
        let mut ts = ThemeSet::load_defaults();
        ts.themes
            .remove(theme_name(&v.name, v.dark))
            .or_else(|| ts.themes.remove("base16-ocean.dark"))
            .unwrap_or_else(|| ts.themes.into_values().next().unwrap_or_default())
    })
}

/// Minimum contrast of highlighted code on the palette's background.
const MIN_CODE_CONTRAST: f64 = 3.0;

/// `fg` moved towards `text` until it has [`MIN_CODE_CONTRAST`] on `base`;
/// unchanged when either is not 24-bit (the `terminal` theme).
pub fn legible(fg: Color, base: Color, text: Color) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(br, bg, bb), Color::Rgb(tr, tg, tb)) = (fg, base, text)
    else {
        return fg;
    };
    let (fg, base, text) = (
        Colour::Rgb(r, g, b),
        Colour::Rgb(br, bg, bb),
        Colour::Rgb(tr, tg, tb),
    );
    (0..=10)
        .map(|i| fg.mix(text, f64::from(i) * 0.1))
        .find(|c| c.contrast(base).is_some_and(|x| x >= MIN_CODE_CONTRAST))
        .unwrap_or(text)
        .rgb()
        .map_or(Color::Reset, |(r, g, b)| Color::Rgb(r, g, b))
}

/// Extensions the bundled set lacks, mapped to a close syntax.
fn alias(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "ini" | "cfg" | "conf" => "TOML",
        "tsx" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "jsonc" | "json5" => "JSON",
        "zsh" | "fish" | "envrc" => "Bourne Again Shell (bash)",
        "kts" => "Java",
        "svelte" | "vue" => "HTML",
        _ => return None,
    })
}

/// The syntax for a file: by extension, then by name, then by first line.
pub fn syntax_for(path: &Path, first_line: &str) -> Option<&'static SyntaxReference> {
    let ss = syntaxes();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let name = path.file_name().and_then(|e| e.to_str()).unwrap_or("");
    ss.find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_extension(name))
        .or_else(|| alias(&ext.to_ascii_lowercase()).and_then(|n| ss.find_syntax_by_name(n)))
        .or_else(|| match name {
            "Dockerfile" | "Containerfile" => ss.find_syntax_by_name("Bourne Again Shell (bash)"),
            _ => None,
        })
        .or_else(|| ss.find_syntax_by_first_line(first_line))
        .filter(|s| s.name != "Plain Text")
}

/// The syntax for a fenced code block's info string (`rust`, `py`, `sh` …).
pub fn syntax_for_token(token: &str) -> Option<&'static SyntaxReference> {
    let t = token.split([',', ' ', '{']).next().unwrap_or("").trim();
    if t.is_empty() {
        return None;
    }
    let ss = syntaxes();
    ss.find_syntax_by_token(t)
        .or_else(|| alias(t).and_then(|n| ss.find_syntax_by_name(n)))
        .or_else(|| match t {
            "shell" | "console" | "zsh" => ss.find_syntax_by_name("Bourne Again Shell (bash)"),
            "typescript" => ss.find_syntax_by_name("TypeScript"),
            _ => None,
        })
}

fn to_style(s: syntect::highlighting::Style) -> Style {
    let v = crate::theme::t();
    let fg = Color::Rgb(s.foreground.r, s.foreground.g, s.foreground.b);
    let mut st = Style::new().fg(legible(fg, v.base, v.text));
    if s.font_style.contains(FontStyle::BOLD) {
        st = st.add_modifier(Modifier::BOLD);
    }
    if s.font_style.contains(FontStyle::ITALIC) {
        st = st.add_modifier(Modifier::ITALIC);
    }
    if s.font_style.contains(FontStyle::UNDERLINE) {
        st = st.add_modifier(Modifier::UNDERLINED);
    }
    st
}

/// Incremental highlighter for one document.
pub struct Highlighter {
    hl: HighlightLines<'static>,
    pub name: String,
    /// Colored lines so far (index = line).
    pub done: Vec<Spans>,
}

impl Highlighter {
    pub fn new(syntax: &'static SyntaxReference) -> Self {
        Highlighter {
            hl: HighlightLines::new(syntax, theme()),
            name: syntax.name.clone(),
            done: Vec::new(),
        }
    }

    /// Color lines up to (excluding) `upto`.
    pub fn ensure(&mut self, src: &[String], upto: usize) {
        let upto = upto.min(src.len());
        while self.done.len() < upto {
            let spans = self.line(&src[self.done.len()]);
            self.done.push(spans);
        }
    }

    /// Color the next line of the document (the parse state carries on to
    /// the line after); `done` is left alone.
    pub fn line(&mut self, l: &str) -> Spans {
        if l.len() > MAX_LINE {
            return vec![Span::raw(l.to_string())];
        }
        let with_nl = format!("{l}\n");
        match self.hl.highlight_line(&with_nl, syntaxes()) {
            Ok(regions) => regions
                .into_iter()
                .filter_map(|(st, t)| {
                    let t = t.trim_end_matches('\n');
                    (!t.is_empty()).then(|| Span::styled(t.to_string(), to_style(st)))
                })
                .collect(),
            Err(_) => vec![Span::raw(l.to_string())],
        }
    }
}

/// Highlight a whole snippet (markdown code blocks).
pub fn highlight_block(syntax: &'static SyntaxReference, lines: &[String]) -> Vec<Spans> {
    let mut h = Highlighter::new(syntax);
    h.ensure(lines, lines.len());
    h.done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_syntaxes_and_colors() {
        assert_eq!(syntax_for(Path::new("a.rs"), "").unwrap().name, "Rust");
        assert_eq!(syntax_for(Path::new("a.py"), "").unwrap().name, "Python");
        assert_eq!(
            syntax_for(Path::new("x"), "#!/bin/bash").unwrap().name,
            "Bourne Again Shell (bash)"
        );
        assert!(syntax_for(Path::new("notes.txt"), "hello").is_none());
        for (f, want) in [
            ("Cargo.toml", "TOML"),
            ("Cargo.lock", "TOML"),
            ("a.ts", "TypeScript"),
            ("a.mts", "TypeScript"),
            ("a.tsx", "JavaScript"),
            ("setup.cfg", "TOML"),
        ] {
            assert_eq!(
                syntax_for(Path::new(f), "").map(|s| s.name.as_str()),
                Some(want),
                "{f}"
            );
        }
        assert_eq!(syntax_for_token("toml").unwrap().name, "TOML");
        assert_eq!(syntax_for_token("ts").unwrap().name, "TypeScript");
        assert_eq!(syntax_for_token("typescript").unwrap().name, "TypeScript");
        assert_eq!(syntax_for_token("py").unwrap().name, "Python");
        assert_eq!(syntax_for_token("rust,ignore").unwrap().name, "Rust");
        let src = vec!["fn main() {}".to_string()];
        let out = highlight_block(syntax_for_token("rust").unwrap(), &src);
        assert_eq!(crate::text::plain(&out[0]), "fn main() {}");
        assert!(out[0].len() > 1, "colored in several runs");
        let ts = vec!["interface A { x: number }".to_string()];
        let out = highlight_block(syntax_for_token("ts").unwrap(), &ts);
        assert!(out[0].len() > 3, "TypeScript types colored: {:?}", out[0]);
        let toml = vec!["name = \"x\" # c".to_string()];
        let out = highlight_block(syntax_for_token("toml").unwrap(), &toml);
        assert!(out[0].len() > 2, "TOML colored: {:?}", out[0]);
    }

    #[test]
    fn syntax_theme_follows_the_palette() {
        let names: Vec<String> = ThemeSet::load_defaults().themes.into_keys().collect();
        for (p, dark) in [
            ("terminal", true),
            ("catppuccin", true),
            ("catppuccin-latte", false),
            ("solarized", true),
            ("solarized-light", false),
        ] {
            let n = theme_name(p, dark);
            assert!(names.iter().any(|x| x == n), "{n} is bundled");
        }
        assert_eq!(theme_name("terminal", true), "base16-ocean.dark");
        assert_eq!(theme_name("catppuccin-latte", false), "InspiredGitHub");
        assert_eq!(theme_name("solarized-light", false), "Solarized (light)");
        assert_ne!(theme_name("nord", true), theme_name("one-light", false));
    }

    #[test]
    fn faint_code_colours_are_nudged_to_the_text() {
        let base = Color::Rgb(250, 250, 250);
        let text = Color::Rgb(40, 40, 40);
        let faint = Color::Rgb(240, 240, 200);
        let Color::Rgb(r, g, b) = legible(faint, base, text) else {
            panic!("rgb")
        };
        let c = Colour::Rgb(r, g, b)
            .contrast(Colour::Rgb(250, 250, 250))
            .unwrap();
        assert!(c >= MIN_CODE_CONTRAST, "{c}");
        let strong = Color::Rgb(20, 60, 160);
        assert_eq!(legible(strong, base, text), strong);
        // The terminal theme (Reset background) keeps syntect's colours.
        assert_eq!(legible(faint, Color::Reset, Color::Reset), faint);
    }
}
