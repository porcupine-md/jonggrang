//! The repository bot's credentials (`jonggrang bot`, docs/bot.md): gh and
//! glab keep the bot account's token in their config dir, which jonggrang
//! points at `<config>/jonggrang/bot/<forge>/` ([`dir`]). No agent may
//! read it: the guard lives in [`crate::protected`], which also covers the
//! local MCP registry; [`check_path`], [`check_command`] and [`check_text`]
//! check every protected store.
use std::path::PathBuf;

pub use crate::protected::{check_command, check_path, check_text};

/// The bot's config dir: `$XDG_CONFIG_HOME/jonggrang/bot`, else
/// `$HOME/.config/jonggrang/bot`. One subdirectory per forge (`github`,
/// `gitlab`) is gh's `GH_CONFIG_DIR` or glab's `GLAB_CONFIG_DIR`.
pub fn dir() -> Option<PathBuf> {
    crate::protected::config_dir().map(|c| c.join("bot"))
}

/// The bot's config dir for one forge (`github` or `gitlab`).
pub fn forge_dir(forge: &str) -> Option<PathBuf> {
    dir().map(|d| d.join(forge))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dir_follows_xdg_config_home() {
        // Read-only: compare with what the environment says.
        let d = dir();
        if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            assert_eq!(d, Some(PathBuf::from(x).join("jonggrang/bot")));
        } else if let Some(h) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            assert_eq!(d, Some(PathBuf::from(h).join(".config/jonggrang/bot")));
        }
        assert_eq!(
            forge_dir("github").map(|p| p.ends_with("jonggrang/bot/github")),
            d.map(|_| true)
        );
    }
}
