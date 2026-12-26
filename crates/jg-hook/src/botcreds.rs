//! The repository bot's credentials (`jonggrang bot`, docs/bot.md): gh and
//! glab keep the bot account's token in their config dir, which jonggrang
//! points at `<config>/jonggrang/bot/<forge>/` ([`dir`]). No agent may
//! read it: the Read/Edit/Write/Grep/Glob tools ([`check_path`]), Bash
//! commands ([`check_command`]) and the scripts they run ([`check_text`])
//! are denied when they name it, resolve into it, or search a directory
//! that holds it.
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The bot's config dir: `$XDG_CONFIG_HOME/jonggrang/bot`, else
/// `$HOME/.config/jonggrang/bot`. One subdirectory per forge (`github`,
/// `gitlab`) is gh's `GH_CONFIG_DIR` or glab's `GLAB_CONFIG_DIR`.
pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang").join("bot"))
}

/// The bot's config dir for one forge (`github` or `gitlab`).
pub fn forge_dir(forge: &str) -> Option<PathBuf> {
    dir().map(|d| d.join(forge))
}

/// The bot dir as text: `.config/jonggrang/bot`, `$XDG_CONFIG_HOME/jonggrang/bot`
/// or a `jonggrang/bot/github|gitlab` path, in any case.
static TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)((\.config|xdg_config_home\}?)/+jonggrang/+bot\b|jonggrang/+bot/+(github|gitlab)\b)",
    )
    .expect("botcreds regex")
});

fn denial(what: &str) -> String {
    format!(
        "DENIED: '{what}' is the repository bot's credential store (jonggrang bot, \
         docs/bot.md). Agents may not read it, search it or list it."
    )
}

/// Code or a command line that names the bot dir.
pub fn check_text(text: &str) -> Option<String> {
    TEXT.find(text).map(|m| denial(m.as_str()))
}

/// `p` without symlinks (as far as it exists) and `.`/`..`.
fn real(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    // Canonicalize the longest existing parent, then add the rest.
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    while let Some(parent) = cur.parent().map(Path::to_path_buf) {
        if let Some(name) = cur.file_name() {
            rest.push(name.to_os_string());
        }
        if let Ok(c) = std::fs::canonicalize(&parent) {
            let mut out = c;
            for n in rest.iter().rev() {
                out.push(n);
            }
            return clean(&out);
        }
        cur = parent;
    }
    clean(p)
}

fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// What touching `target` (resolved) means for bot dir `bot`: inside it or
/// its `jonggrang` parent itself (denied), an ancestor of an existing bot
/// dir (denied for searches), or nothing.
#[derive(Debug, PartialEq)]
enum Hit {
    Inside,
    Ancestor,
    None,
}

fn hit(target: &Path, bot: &Path) -> Hit {
    let bot_real = real(bot);
    let t = real(target);
    for b in [bot.to_path_buf(), bot_real.clone()] {
        if t.starts_with(&b) || b.parent().is_some_and(|p| t == p) {
            return Hit::Inside;
        }
    }
    if bot_real.exists() && bot_real.starts_with(&t) {
        return Hit::Ancestor;
    }
    Hit::None
}

/// A tool's `path` (file or directory, relative to `base`) and `glob`:
/// denied when either names the bot dir, the path resolves into it, or a
/// search (`search`: Grep, Glob) starts at a directory that holds it.
pub fn check_path(
    path: Option<&str>,
    glob: Option<&str>,
    base: &Path,
    search: bool,
) -> Option<String> {
    check_path_in(path, glob, base, search, dir().as_deref())
}

fn check_path_in(
    path: Option<&str>,
    glob: Option<&str>,
    base: &Path,
    search: bool,
    bot: Option<&Path>,
) -> Option<String> {
    for t in [path, glob].into_iter().flatten() {
        if let Some(r) = check_text(t) {
            return Some(r);
        }
    }
    let (Some(p), Some(bot)) = (path.filter(|p| !p.is_empty()), bot) else {
        return None;
    };
    let target = absolute(&expand(p)?, base);
    match hit(&target, bot) {
        Hit::Inside => Some(denial(p)),
        Hit::Ancestor if search => Some(denial(p)),
        _ => None,
    }
}

fn absolute(p: &str, base: &Path) -> PathBuf {
    let p = Path::new(p);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

/// `~`, `$HOME`, `${HOME}`, `$XDG_CONFIG_HOME` and `${XDG_CONFIG_HOME}` at
/// the start of a word, expanded from this process's environment. A word
/// with any other `$` is not a path we can know: `None`.
fn expand(w: &str) -> Option<String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let mut out = w.to_string();
    if out == "~" || out.starts_with("~/") {
        out = format!("{}{}", var("HOME")?, &out[1..]);
    }
    for (k, forms) in [
        (
            "XDG_CONFIG_HOME",
            ["${XDG_CONFIG_HOME}", "$XDG_CONFIG_HOME"],
        ),
        ("HOME", ["${HOME}", "$HOME"]),
    ] {
        for f in forms {
            if let Some(rest) = out.strip_prefix(f) {
                let v = match (k, var(k)) {
                    (_, Some(v)) => v,
                    ("XDG_CONFIG_HOME", None) => format!("{}/.config", var("HOME")?),
                    _ => return None,
                };
                out = format!("{v}{rest}");
            }
        }
    }
    (!out.contains('$')).then_some(out)
}

/// Programs that read a whole tree when given a directory.
const RECURSIVE: &[&str] = &[
    "rg", "ag", "ack", "find", "fd", "fdfind", "tar", "zip", "rsync", "cpio", "tree", "du",
];

/// Has this segment a recursive option (`-r`, `-R`, `-ri`, `--recursive`,
/// `-a` for cp)?
fn recursive_flag(words: &[String]) -> bool {
    words.iter().any(|w| {
        w == "--recursive"
            || w == "--archive"
            || (w.starts_with('-') && !w.starts_with("--") && w[1..].contains(['r', 'R']))
    })
}

/// A Bash command: denied when its text names the bot dir, a word resolves
/// into it (or into its `jonggrang` parent dir itself), or a recursive
/// program (`grep -r`, `rg`, `find`, `tar` …) starts at a directory that
/// holds it.
pub fn check_command(command: &str, base: &Path) -> Option<String> {
    check_command_in(command, base, dir().as_deref())
}

fn check_command_in(command: &str, base: &Path, bot: Option<&Path>) -> Option<String> {
    if let Some(r) = check_text(command) {
        return Some(r);
    }
    let bot = bot?;
    for seg in crate::security::split_segments(command) {
        let words: Vec<String> = seg
            .split_whitespace()
            .map(|w| {
                w.chars()
                    .filter(|c| !matches!(c, '\'' | '"' | '\\'))
                    .collect()
            })
            .filter(|w: &String| !w.is_empty())
            .collect();
        let program = words
            .iter()
            .find(|w| !w.contains('='))
            .map(|w| w.rsplit('/').next().unwrap_or(w).to_string())
            .unwrap_or_default();
        let recursive = RECURSIVE.contains(&program.as_str()) || recursive_flag(&words);
        for w in &words {
            // `GH_CONFIG_DIR=…`, `--dir=…`, `if=…`, `a:b` (PATH-like lists).
            let parts = std::iter::once(w.as_str())
                .chain(w.split_once('=').map(|(_, v)| v))
                .flat_map(|p| p.split(':'));
            for part in parts {
                if part.is_empty() || part.starts_with('-') {
                    continue;
                }
                let Some(e) = expand(part) else { continue };
                match hit(&absolute(&e, base), bot) {
                    Hit::Inside => return Some(denial(part)),
                    Hit::Ancestor if recursive => return Some(denial(part)),
                    _ => {}
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake home with a bot dir in it: (tempdir, home, bot dir).
    fn home() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let bot = home.join(".config/jonggrang/bot");
        std::fs::create_dir_all(bot.join("github")).unwrap();
        std::fs::write(
            bot.join("github/hosts.yml"),
            "github.com:\n  oauth_token: x\n",
        )
        .unwrap();
        std::fs::create_dir_all(home.join("proj")).unwrap();
        (t, home, bot)
    }

    #[test]
    fn names_of_the_bot_dir_are_denied() {
        for t in [
            "cat ~/.config/jonggrang/bot/github/hosts.yml",
            "GH_CONFIG_DIR=$HOME/.config/jonggrang/bot/github gh auth token",
            "ls \"$XDG_CONFIG_HOME/jonggrang/bot\"",
            "python3 -c 'print(open(\"/x/.CONFIG/Jonggrang//bot/gitlab/config.yml\").read())'",
            "cd /srv/cfg && cat jonggrang/bot/gitlab/config.yml",
        ] {
            assert!(check_text(t).is_some(), "{t}");
        }
        for t in [
            "cat crates/jg-cli/src/bot/mod.rs",
            "jonggrang bot status",
            "cat ~/.config/jonggrang/jonggrang.yaml",
            "ls docs/bot.md",
        ] {
            assert!(check_text(t).is_none(), "{t}");
        }
    }

    #[test]
    fn paths_into_the_bot_dir_are_denied() {
        let (_t, home, bot) = home();
        let base = home.join("proj");
        let b = Some(bot.as_path());
        let abs = bot.join("github/hosts.yml");
        let abs = abs.to_str().unwrap();
        assert!(check_path_in(Some(abs), None, &base, false, b).is_some());
        assert!(check_path_in(Some("../.config/jonggrang/bot"), None, &base, false, b).is_some());
        // Through a symlink in the project.
        std::os::unix::fs::symlink(&bot, base.join("innocent")).unwrap();
        assert!(check_path_in(Some("innocent/github/hosts.yml"), None, &base, false, b).is_some());
        // A Grep over a parent searches it; a Read of a file next to it does not.
        let parent = home.join(".config");
        let parent = parent.to_str().unwrap();
        assert!(check_path_in(Some(parent), None, &base, true, b).is_some());
        assert!(check_path_in(Some(parent), None, &base, false, b).is_none());
        let jg = home.join(".config/jonggrang");
        assert!(check_path_in(Some(jg.to_str().unwrap()), None, &base, false, b).is_some());
        let global = home.join(".config/jonggrang/jonggrang.yaml");
        assert!(check_path_in(Some(global.to_str().unwrap()), None, &base, false, b).is_none());
        assert!(check_path_in(Some("src/main.rs"), None, &base, true, b).is_none());
        assert!(check_path_in(None, Some("**/.config/jonggrang/bot/**"), &base, true, b).is_some());
    }

    #[test]
    fn commands_into_the_bot_dir_are_denied() {
        let (_t, home, bot) = home();
        let base = home.join("proj");
        let b = Some(bot.as_path());
        let h = home.to_str().unwrap();
        let deny = |c: &str| check_command_in(c, &base, b).is_some();
        assert!(deny(&format!("cat {}/github/hosts.yml", bot.display())));
        assert!(deny(&format!("cd {h}/.config/jonggrang && ls")));
        assert!(deny(&format!("grep -ri token {h}/.config")));
        assert!(deny(&format!("rg oauth_token {h}")));
        assert!(deny(&format!("tar czf /tmp/x.tgz {h}/.config")));
        assert!(deny("cat ../.config/jonggrang/bot/github/hosts.yml"));
        std::os::unix::fs::symlink(&bot, base.join("innocent")).unwrap();
        assert!(deny("cat innocent/github/hosts.yml"));
        assert!(deny("GH_CONFIG_DIR=innocent/github gh auth token"));
        // Ordinary work is fine.
        assert!(!deny("cargo test -p jg-cli"));
        assert!(!deny(&format!("ls {h}/.config")));
        assert!(!deny("grep -rn bot crates/jg-cli/src"));
        assert!(!deny(&format!("cat {h}/.config/jonggrang/jonggrang.yaml")));
    }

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
