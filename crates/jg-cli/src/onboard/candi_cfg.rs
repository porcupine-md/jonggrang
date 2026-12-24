//! candi's `config.toml`: the few preferences `jonggrang onboard` asks
//! about (`[theme] name`, `[keys] prefix`, `[session] auto_upgrade`), read
//! and edited in place with `toml_edit` so every other line and comment
//! stays as it is.
//!
//! candi's config module is private to candi, so its path rule is mirrored
//! here: `$CANDI_CONFIG_PATH`, else `$XDG_CONFIG_HOME/<app>/config.toml`,
//! else `~/.config/<app>/config.toml`, where `<app>` is `candi-dev` in a
//! debug build (candi's own `app_dir_name`).
use anyhow::Context;
use std::path::{Path, PathBuf};
use toml_edit::{value, DocumentMut, Item, Table};

/// candi's built-in themes (candi `config::theme::THEME_NAMES`).
pub const THEMES: &[&str] = &[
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

/// candi's defaults when the file leaves a key out.
pub const DEFAULT_THEME: &str = "catppuccin";
pub const DEFAULT_PREFIX: &str = "ctrl+b";

/// What onboard asks about. `None` = the file leaves it out (candi's
/// default applies).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Prefs {
    pub theme: Option<String>,
    /// The prefix key as the file has it; a list is shown joined with `, `
    /// and only replaced when changed.
    pub prefix: Option<String>,
    /// `None` = default (on).
    pub auto_upgrade: Option<bool>,
}

impl Prefs {
    pub fn theme_shown(&self) -> &str {
        self.theme.as_deref().unwrap_or(DEFAULT_THEME)
    }
    pub fn prefix_shown(&self) -> &str {
        self.prefix.as_deref().unwrap_or(DEFAULT_PREFIX)
    }
    pub fn auto_upgrade_on(&self) -> bool {
        self.auto_upgrade.unwrap_or(true)
    }
}

/// The file as loaded.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub path: PathBuf,
    /// Its text (empty when there is none).
    pub src: String,
    pub exists: bool,
    pub prefs: Prefs,
    /// It exists but does not parse: onboard leaves it alone.
    pub broken: Option<String>,
}

fn app_dir_name() -> &'static str {
    if cfg!(debug_assertions) {
        "candi-dev"
    } else {
        "candi"
    }
}

/// Where candi reads its config (see the module docs). `var` reads an
/// environment variable (injectable for tests).
pub fn path_with(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(p) = var("CANDI_CONFIG_PATH").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = var("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            var("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join(app_dir_name()).join("config.toml"))
}

pub fn path() -> Option<PathBuf> {
    path_with(|k| std::env::var(k).ok())
}

/// The prefs in `src` (an error when it is not TOML).
pub fn read(src: &str) -> anyhow::Result<Prefs> {
    let doc: DocumentMut = src.parse().context("candi config.toml is not valid TOML")?;
    let get = |table: &str, key: &str| doc.get(table).and_then(|t| t.get(key));
    let theme = get("theme", "name")
        .and_then(Item::as_str)
        .map(str::to_string);
    let prefix = get("keys", "prefix").and_then(|i| match i.as_value() {
        Some(v) if v.is_str() => v.as_str().map(str::to_string),
        Some(v) => v.as_array().map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }),
        None => None,
    });
    let auto_upgrade = get("session", "auto_upgrade").and_then(Item::as_bool);
    Ok(Prefs {
        theme,
        prefix,
        auto_upgrade,
    })
}

pub fn load(path: &Path) -> anyhow::Result<Loaded> {
    let (src, exists) = match std::fs::read_to_string(path) {
        Ok(s) => (s, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let (prefs, broken) = match read(&src) {
        Ok(p) => (p, None),
        Err(e) => (Prefs::default(), Some(format!("{e:#}"))),
    };
    Ok(Loaded {
        path: path.to_path_buf(),
        src,
        exists,
        prefs,
        broken,
    })
}

fn table<'a>(doc: &'a mut DocumentMut, name: &str) -> &'a mut Table {
    if !doc.contains_table(name) {
        doc.insert(name, Item::Table(Table::new()));
    }
    doc[name].as_table_mut().expect("a table")
}

/// `src` with the prefs that differ between `old` and `new` set (or, set
/// back to `None`, removed); everything else is kept byte for byte.
pub fn edit(src: &str, old: &Prefs, new: &Prefs) -> anyhow::Result<String> {
    if old == new {
        return Ok(src.to_string());
    }
    let mut doc: DocumentMut = src.parse().context("candi config.toml is not valid TOML")?;
    fn put<T: Into<toml_edit::Value>>(doc: &mut DocumentMut, t: &str, k: &str, v: Option<T>) {
        match v {
            Some(v) => {
                table(doc, t)[k] = value(v);
            }
            None => {
                if let Some(t) = doc.get_mut(t).and_then(Item::as_table_mut) {
                    t.remove(k);
                }
            }
        }
    }
    if old.theme != new.theme {
        put(&mut doc, "theme", "name", new.theme.clone());
    }
    if old.prefix != new.prefix {
        put(&mut doc, "keys", "prefix", new.prefix.clone());
    }
    if old.auto_upgrade != new.auto_upgrade {
        put(&mut doc, "session", "auto_upgrade", new.auto_upgrade);
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
# my candi
[theme]
# the look
name = \"nord\"

[keys]
prefix = [\"ctrl+a\", \"f12\"]
new_tab = \"prefix+c\"
";

    #[test]
    fn onboard_candi_cfg_reads_prefs() {
        let p = read(SRC).unwrap();
        assert_eq!(p.theme.as_deref(), Some("nord"));
        assert_eq!(p.prefix.as_deref(), Some("ctrl+a, f12"));
        assert_eq!(p.auto_upgrade, None);
        assert!(p.auto_upgrade_on());
        let empty = read("").unwrap();
        assert_eq!(empty, Prefs::default());
        assert_eq!(empty.theme_shown(), DEFAULT_THEME);
        assert_eq!(empty.prefix_shown(), DEFAULT_PREFIX);
        assert!(read("[theme\nname=").is_err());
    }

    #[test]
    fn onboard_candi_cfg_edit_keeps_comments_and_other_keys() {
        let old = read(SRC).unwrap();
        assert_eq!(edit(SRC, &old, &old).unwrap(), SRC);
        let new = Prefs {
            theme: Some("dracula".into()),
            auto_upgrade: Some(false),
            ..old.clone()
        };
        let out = edit(SRC, &old, &new).unwrap();
        assert!(out.contains("# my candi\n[theme]\n# the look\nname = \"dracula\""));
        assert!(
            out.contains("prefix = [\"ctrl+a\", \"f12\"]"),
            "unchanged list kept"
        );
        assert!(out.contains("new_tab = \"prefix+c\""));
        assert!(out.contains("[session]\nauto_upgrade = false"));
        assert_eq!(read(&out).unwrap(), new);
        // A new file, and back to the default (removed).
        let fresh = edit(
            "",
            &Prefs::default(),
            &Prefs {
                prefix: Some("ctrl+space".into()),
                ..Prefs::default()
            },
        )
        .unwrap();
        assert_eq!(fresh.trim(), "[keys]\nprefix = \"ctrl+space\"");
        let back = Prefs {
            theme: None,
            ..old.clone()
        };
        assert!(!edit(SRC, &old, &back).unwrap().contains("name ="));
    }

    #[test]
    fn onboard_candi_cfg_path_rule() {
        let v = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            path_with(v(&[("CANDI_CONFIG_PATH", "/x/c.toml"), ("HOME", "/h")])),
            Some(PathBuf::from("/x/c.toml"))
        );
        let app = app_dir_name();
        assert_eq!(
            path_with(v(&[("XDG_CONFIG_HOME", "/cfg"), ("HOME", "/h")])),
            Some(PathBuf::from(format!("/cfg/{app}/config.toml")))
        );
        assert_eq!(
            path_with(v(&[("HOME", "/h")])),
            Some(PathBuf::from(format!("/h/.config/{app}/config.toml")))
        );
        assert_eq!(path_with(v(&[])), None);
    }
}
