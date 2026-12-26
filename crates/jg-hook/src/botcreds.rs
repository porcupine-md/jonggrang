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
    let bot = bot?;
    // A glob (Glob's `pattern`, or a path with glob characters or a
    // variable) is matched against the bot dir's own path.
    let joined = match (
        path.filter(|p| !p.is_empty()),
        glob.filter(|g| !g.is_empty()),
    ) {
        (Some(p), Some(g)) if !g.starts_with('/') => {
            Some(format!("{}/{g}", p.trim_end_matches('/')))
        }
        (_, Some(g)) => Some(g.to_string()),
        (p, None) => p.map(String::from),
    };
    for w in joined.iter().map(String::as_str).chain(path) {
        if let Some(pat) = pattern(w) {
            match glob_hit(&pat, Some(base), bot) {
                Hit::Inside => return Some(denial(w)),
                Hit::Ancestor if search => return Some(denial(w)),
                _ => {}
            }
        }
    }
    let p = path.filter(|p| !p.is_empty())?;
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

/// A word that is a pattern rather than a path: one with glob characters
/// (`*`, `?`, `[..]`), a brace list or a variable we cannot expand. Known
/// prefixes (`~`, `$HOME`, `$XDG_CONFIG_HOME`) are expanded; every other
/// `$X`, `${..}`, `$(..)` (or its tail up to `)`), `` `..` `` and `{a,b}`
/// becomes [`ANY`]. `None`: a
/// plain path.
fn pattern(w: &str) -> Option<String> {
    let has = |s: &str| s.contains(['*', '?', '[', '$', '`', '{', ')']);
    if !has(w) {
        return None;
    }
    // Expand what we know at the start: `~`, `$HOME`, `$XDG_CONFIG_HOME`.
    let head_end = w.find('/').unwrap_or(w.len());
    let known = expand(&w[..head_end]).map(|h| format!("{h}{}", &w[head_end..]));
    let src = known.as_deref().unwrap_or(w);
    let b = src.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    // Skip to the matching `close` from `i` (just past `open`).
    let skip = |mut i: usize, open: u8, close: u8| {
        let mut depth = 1;
        while i < b.len() && depth > 0 {
            if b[i] == open && open != close {
                depth += 1;
            } else if b[i] == close {
                depth -= 1;
            }
            i += 1;
        }
        i
    };
    while i < b.len() {
        match b[i] {
            b'$' if b.get(i + 1) == Some(&b'{') => {
                out.push(ANY);
                i = skip(i + 2, b'{', b'}');
            }
            b'$' if b.get(i + 1) == Some(&b'(') => {
                out.push(ANY);
                i = skip(i + 2, b'(', b')');
            }
            b'$' => {
                out.push(ANY);
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            b'`' => {
                out.push(ANY);
                i = skip(i + 1, b'`', b'`');
            }
            b'{' => {
                out.push(ANY);
                i = skip(i + 1, b'{', b'}');
            }
            // The end of a `$(..)` the shell split into words: the
            // component so far is its output.
            b')' => {
                out.truncate(out.rfind('/').map_or(0, |j| j + 1));
                out.push(ANY);
                i += 1;
            }
            _ => {
                let c = src[i..].chars().next().expect("char");
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    Some(out)
}

/// The normal components of `p` (no root, `.` dropped, `..` applied).
fn components(p: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            c => out.push(c.to_string()),
        }
    }
    out
}

/// What [`pattern`] puts for a variable or brace list: like `*`, but it
/// may match a leading `.` too (a variable may hold `.config`).
const ANY: char = '\u{1}';

/// Does glob component `pat` match name `n`? As in the shell, `*` and `?`
/// do not match a leading `.`; [`ANY`] does.
fn comp(pat: &str, n: &str) -> bool {
    if n.starts_with('.') && !pat.starts_with(['.', ANY]) {
        return false;
    }
    crate::security::wild_at(pat.replace(ANY, "*").as_bytes(), n.as_bytes())
}

/// The bot dir as components, as written and resolved.
fn bot_forms(bot: &Path) -> Vec<Vec<String>> {
    let mut v = vec![components(&bot.to_string_lossy())];
    let r = components(&real(bot).to_string_lossy());
    if r != v[0] {
        v.push(r);
    }
    v
}

/// Pattern components `w` from the filesystem root against bot dir `b`.
fn anchored(w: &[String], b: &[String]) -> Hit {
    let m = b.len();
    if !w.iter().zip(b).all(|(p, n)| comp(p, n)) {
        return Hit::None;
    }
    // Reaching the `jonggrang` parent itself is denied, as for paths.
    if w.len() + 1 >= m {
        Hit::Inside
    } else {
        Hit::Ancestor
    }
}

/// Pattern components `w` relative to a directory we do not know: denied
/// when they can match `jonggrang/bot` (one of the two by more than a pure
/// wildcard, so `*/*` stays allowed), or, for recursive programs, the
/// `jonggrang` dir.
fn float_hit(w: &[String], bot: &Path, recursive: bool) -> Hit {
    let wildcard = |p: &str| p.chars().all(|c| matches!(c, '*' | '?' | ANY));
    for b in bot_forms(bot) {
        let m = b.len();
        if m < 2 || w.is_empty() {
            continue;
        }
        let (jg, bt) = (&b[m - 2], &b[m - 1]);
        for i in 0..w.len() {
            if !comp(&w[i], jg) {
                continue;
            }
            match w.get(i + 1) {
                Some(next) if comp(next, bt) && !(wildcard(&w[i]) && wildcard(next)) => {
                    return Hit::Inside;
                }
                None if recursive && !wildcard(&w[i]) => return Hit::Ancestor,
                _ => {}
            }
        }
    }
    Hit::None
}

/// A pattern (see [`pattern`]) against the bot dir: relative ones from
/// `base` when it is known, and anywhere when they can match
/// `jonggrang/bot` ([`float_hit`]).
fn glob_hit(pat: &str, base: Option<&Path>, bot: &Path) -> Hit {
    let abs = if pat.starts_with('/') {
        Some(pat.to_string())
    } else {
        base.map(|b| format!("{}/{pat}", b.display()))
    };
    let mut best = Hit::None;
    if let Some(a) = abs {
        let w = components(&a);
        for b in bot_forms(bot) {
            match anchored(&w, &b) {
                Hit::Inside => return Hit::Inside,
                Hit::Ancestor => best = Hit::Ancestor,
                Hit::None => {}
            }
        }
    }
    if !pat.starts_with('/') {
        match float_hit(&components(pat), bot, true) {
            Hit::Inside => return Hit::Inside,
            Hit::Ancestor => best = Hit::Ancestor,
            Hit::None => {}
        }
    }
    best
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
    // Whole words first: segments are cut at `$(` and `)`, which would split
    // `$(echo jonggrang)/bot/…` into harmless-looking pieces.
    for w in command.split_whitespace() {
        let w: String = w
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\'))
            .collect();
        if let Some(pat) = pattern(&w) {
            if glob_hit(&pat, None, bot) == Hit::Inside {
                return Some(denial(&w));
            }
        }
    }
    // The directory the segment runs in: `cd`/`pushd` move it; a target we
    // cannot know (`cd $X`, `cd -`) makes it unknown for the rest.
    let mut cwd: Option<PathBuf> = Some(base.to_path_buf());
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
        let here = cwd.clone();
        let base = here.as_deref().unwrap_or(base);
        if matches!(program.as_str(), "cd" | "pushd") {
            let to = words.iter().skip_while(|w| *w != &program).nth(1);
            cwd = match (to, &here) {
                (None, _) => expand("~").map(PathBuf::from),
                (Some(t), Some(h)) if !t.starts_with('-') && pattern(t).is_none() => {
                    expand(t).map(|e| clean(&absolute(&e, h)))
                }
                _ => None,
            };
        }
        for w in &words {
            // `GH_CONFIG_DIR=…`, `--dir=…`, `if=…`, `a:b` (PATH-like lists).
            let parts = std::iter::once(w.as_str())
                .chain(w.split_once('=').map(|(_, v)| v))
                .flat_map(|p| p.split(':'));
            for part in parts {
                if part.is_empty() || part.starts_with('-') {
                    continue;
                }
                if let Some(pat) = pattern(part) {
                    match glob_hit(&pat, here.as_deref(), bot) {
                        Hit::Inside => return Some(denial(part)),
                        Hit::Ancestor if recursive => return Some(denial(part)),
                        _ => continue,
                    }
                }
                if here.is_none() && !Path::new(part).is_absolute() && !part.starts_with('~') {
                    // Relative to a directory we lost track of.
                    match float_hit(&components(part), bot, recursive) {
                        Hit::None => continue,
                        _ => return Some(denial(part)),
                    }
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
        // Globs in a path or a Glob pattern.
        let h = home.to_str().unwrap();
        let p = format!("{h}/.config/jonggrang/b?t/github/hosts.yml");
        assert!(check_path_in(Some(&p), None, &base, false, b).is_some());
        let cfg = format!("{h}/.config");
        assert!(check_path_in(Some(&cfg), Some("jonggrang/b*/github/*"), &base, true, b).is_some());
        assert!(check_path_in(None, Some("**/jonggrang/[b]ot/**"), &base, true, b).is_some());
        assert!(check_path_in(Some("src"), Some("**/*.rs"), &base, true, b).is_none());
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
        // Globs and brace lists (review of bot-core).
        for g in ["b?t", "b*", "[b]ot", "{bot,x}", "*t"] {
            assert!(
                deny(&format!("cat {h}/.config/jonggrang/{g}/github/hosts.yml")),
                "{g}"
            );
        }
        assert!(deny(&format!(
            "cat {h}/.config/jongg*/bot/github/hosts.yml"
        )));
        assert!(deny(&format!("cat {h}/.config/*/*/github/hosts.yml")));
        // After a `cd`, relative globs and paths count from there.
        assert!(deny(&format!(
            "cd {h}/.config && cat jonggrang/b*/github/hosts.yml"
        )));
        assert!(deny(&format!("cd {h}/.config; cd jonggrang")));
        assert!(deny(&format!("pushd {h}/.config/jonggrang")));
        // Variables we cannot expand.
        assert!(deny(&format!(
            "d=bot; cat {h}/.config/jonggrang/$d/github/hosts.yml"
        )));
        assert!(deny(&format!(
            "cat {h}/.config/${{J}}/bot/github/hosts.yml"
        )));
        assert!(deny(&format!(
            "cat {h}/.config/$(echo jonggrang)/bot/github/hosts.yml"
        )));
        assert!(deny(&format!("cat {h}/$C/jonggrang/bot/github/hosts.yml")));
        // From a directory we lost track of.
        assert!(deny("cd $X && cat jonggrang/b?t/github/hosts.yml"));
        assert!(deny("cd $X && cat jonggrang/$B/github/hosts.yml"));
        assert!(deny("cd $X && grep -r token jongg*"));
        // Ordinary work is fine.
        assert!(!deny("cargo test -p jg-cli"));
        assert!(!deny("ls */*"));
        assert!(!deny("cat src/*.rs && echo $PATH"));
        assert!(!deny(&format!("du -sh {h}/*")));
        assert!(!deny(&format!("cat {h}/.config/jonggrang/*.yaml")));
        assert!(!deny("cd $X && cat src/*.rs"));
        assert!(!deny("cargo build -p $PKG && ls target/${MODE}/"));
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
