//! Credential stores in the jonggrang config dir that no agent may read:
//!
//! - the repository bot's credentials (`jonggrang bot`, docs/bot.md):
//!   `<config>/jonggrang/bot/`, gh's and glab's config dirs
//!   ([`crate::botcreds`]);
//! - the local MCP registry (docs/local-mcp.md):
//!   `<config>/jonggrang/local-mcp.toml` and its atomic-write temp siblings
//!   (`.local-mcp.toml.<pid>.tmp`), which hold the user's MCP servers' env
//!   and headers (tokens);
//! - the tunnel keys (docs/tunnel.md): `<config>/jonggrang/tunnel/`, the
//!   host and device secret keys, the devices allowlist, saved tunnel
//!   machines, the tunnel log and the daemon's control socket.
//!
//! The Read/Edit/Write/Grep/Glob tools ([`check_path`]), Bash commands
//! ([`check_command`]) and the scripts they run ([`check_text`]) are denied
//! when they name a store, resolve into it, or search a directory that holds
//! it. jonggrang's own process (the CLI, `machine mcp …`, the MCP bridge) is
//! not an agent tool call and reads them freely. Other files in the config
//! dir (`jonggrang.yaml`, `projects.json`) stay readable; only the
//! `jonggrang` dir itself (listing it) is denied, as it always was for the
//! bot store.
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// `$XDG_CONFIG_HOME/jonggrang`, else `$HOME/.config/jonggrang`.
pub fn config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang"))
}

/// The local MCP registry's file name (`jg-cli`'s `localmcp::store::FILE`;
/// jg-hook cannot depend on jg-cli, keep the two in step).
pub const LOCAL_MCP_FILE: &str = "local-mcp.toml";

/// Which store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `<config>/jonggrang/bot/`: a directory, everything inside it.
    BotCreds,
    /// `<config>/jonggrang/local-mcp.toml` and every `local-mcp.toml*` /
    /// `.local-mcp.toml*` next to it.
    LocalMcp,
    /// `<config>/jonggrang/tunnel/`: a directory, everything inside it.
    Tunnel,
}

/// The bot dir as text: `.config/jonggrang/bot`, `$XDG_CONFIG_HOME/jonggrang/bot`
/// or a `jonggrang/bot/github|gitlab` path, in any case.
static BOT_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)((\.config|xdg_config_home\}?)/+jonggrang/+bot\b|jonggrang/+bot/+(github|gitlab)\b)",
    )
    .expect("botcreds regex")
});

/// The tunnel dir as text: `.config/jonggrang/tunnel`,
/// `$XDG_CONFIG_HOME/jonggrang/tunnel` or a `jonggrang/tunnel/<file>` with
/// one of its file names, in any case.
static TUNNEL_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)((\.config|xdg_config_home\}?)/+jonggrang/+tunnel\b|jonggrang/+tunnel/+\.?(host\.key|device\.key|devices\.json|machines\.json|tunnel\.log|ctl\.sock))",
    )
    .expect("tunnel regex")
});

/// The registry as text: `jonggrang/local-mcp.toml` (or a temp sibling
/// `jonggrang/.local-mcp.toml…`), in any case.
static LOCAL_MCP_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)jonggrang/+\.?local-mcp\.toml").expect("local-mcp regex"));

impl Kind {
    const ALL: [Kind; 3] = [Kind::BotCreds, Kind::LocalMcp, Kind::Tunnel];

    fn text(self) -> &'static Regex {
        match self {
            Kind::BotCreds => &BOT_TEXT,
            Kind::LocalMcp => &LOCAL_MCP_TEXT,
            Kind::Tunnel => &TUNNEL_TEXT,
        }
    }

    fn denial(self, what: &str) -> String {
        match self {
            Kind::BotCreds => format!(
                "DENIED: '{what}' is the repository bot's credential store (jonggrang bot, \
                 docs/bot.md). Agents may not read it, search it or list it."
            ),
            Kind::LocalMcp => format!(
                "DENIED: '{what}' is the local MCP registry (your MCP servers' env and tokens; \
                 docs/local-mcp.md). Agents may not read it, search it or list it."
            ),
            Kind::Tunnel => format!(
                "DENIED: '{what}' is the tunnel's key store (host and device keys, paired \
                 devices; docs/tunnel.md). Agents may not read it, search it or list it."
            ),
        }
    }

    /// Is `name` (a file name in the store's parent dir) part of the store?
    fn owns(self, name: &str) -> bool {
        match self {
            Kind::BotCreds => name == "bot",
            Kind::Tunnel => name == "tunnel",
            Kind::LocalMcp => name
                .strip_prefix('.')
                .unwrap_or(name)
                .starts_with(LOCAL_MCP_FILE),
        }
    }
}

/// One store and where it is.
#[derive(Debug, Clone)]
pub struct Store {
    pub kind: Kind,
    pub path: PathBuf,
}

impl Store {
    /// Both stores, from this process's environment.
    pub fn all() -> Vec<Store> {
        let Some(cfg) = config_dir() else {
            return Vec::new();
        };
        vec![
            Store {
                kind: Kind::BotCreds,
                path: cfg.join("bot"),
            },
            Store {
                kind: Kind::LocalMcp,
                path: cfg.join(LOCAL_MCP_FILE),
            },
            Store {
                kind: Kind::Tunnel,
                path: cfg.join("tunnel"),
            },
        ]
    }

    fn denial(&self, what: &str) -> String {
        self.kind.denial(what)
    }

    /// Names in the parent dir a pattern's last component is tried
    /// against: the store's own, a temp sibling, and the siblings that
    /// exist now.
    fn names(&self) -> Vec<String> {
        let own = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut v = vec![own.clone()];
        if self.kind == Kind::LocalMcp {
            v.push(format!(".{own}.1.tmp"));
            if let Some(Ok(rd)) = self.path.parent().map(std::fs::read_dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if self.kind.owns(&n) && !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
        }
        v
    }

    /// Does glob component `pat` match one of the store's names?
    fn last(&self, pat: &str) -> bool {
        self.names().iter().any(|n| comp(pat, n))
            || (!pat.contains(['*', '?', '[', ANY]) && self.kind.owns(pat))
    }

    /// Is the last component `pat`, after a pure-wildcard parent, too
    /// generic to mean this store (`*/*` for the bot, `*/*.toml` for the
    /// registry)?
    fn generic(&self, pat: &str) -> bool {
        match self.kind {
            Kind::BotCreds | Kind::Tunnel => wildcard(pat),
            Kind::LocalMcp => ["zz", "zz.toml", ".zz.tmp"].iter().any(|d| comp(pat, d)),
        }
    }
}

fn wildcard(p: &str) -> bool {
    p.chars().all(|c| matches!(c, '*' | '?' | ANY))
}

/// Code or a command line that names a store.
pub fn check_text(text: &str) -> Option<String> {
    Kind::ALL
        .iter()
        .find_map(|k| k.text().find(text).map(|m| k.denial(m.as_str())))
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

/// What touching `target` (resolved) means for a store: inside it or its
/// `jonggrang` parent itself (denied), an ancestor of an existing store
/// (denied for searches), or nothing.
#[derive(Debug, PartialEq)]
enum Hit {
    Inside,
    Ancestor,
    None,
}

fn hit(target: &Path, store: &Store) -> Hit {
    let s_real = real(&store.path);
    let t = real(target);
    for s in [store.path.clone(), s_real.clone()] {
        let parent = s.parent();
        if t.starts_with(&s) || parent.is_some_and(|p| t == p) {
            return Hit::Inside;
        }
        // A sibling of the registry file (`local-mcp.toml.bak`, a temp file).
        if store.kind == Kind::LocalMcp
            && t.parent() == parent
            && t.file_name()
                .is_some_and(|n| store.kind.owns(&n.to_string_lossy()))
        {
            return Hit::Inside;
        }
    }
    if s_real.exists() && s_real.starts_with(&t) {
        return Hit::Ancestor;
    }
    Hit::None
}

/// A tool's `path` (file or directory, relative to `base`) and `glob`:
/// denied when either names a store, the path resolves into one, or a
/// search (`search`: Grep, Glob) starts at a directory that holds one.
pub fn check_path(
    path: Option<&str>,
    glob: Option<&str>,
    base: &Path,
    search: bool,
) -> Option<String> {
    for t in [path, glob].into_iter().flatten() {
        if let Some(r) = check_text(t) {
            return Some(r);
        }
    }
    Store::all()
        .iter()
        .find_map(|s| check_path_in(path, glob, base, search, s))
}

fn check_path_in(
    path: Option<&str>,
    glob: Option<&str>,
    base: &Path,
    search: bool,
    store: &Store,
) -> Option<String> {
    for t in [path, glob].into_iter().flatten() {
        if let Some(r) = check_text(t) {
            return Some(r);
        }
    }
    // A glob (Glob's `pattern`, or a path with glob characters or a
    // variable) is matched against the store's own path.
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
            match glob_hit(&pat, Some(base), store) {
                Hit::Inside => return Some(store.denial(w)),
                Hit::Ancestor if search => return Some(store.denial(w)),
                _ => {}
            }
        }
    }
    let p = path.filter(|p| !p.is_empty())?;
    let target = absolute(&expand(p)?, base);
    match hit(&target, store) {
        Hit::Inside => Some(store.denial(p)),
        Hit::Ancestor if search => Some(store.denial(p)),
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
/// becomes [`ANY`]. `None`: a plain path.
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

/// The store's parent dir as components, as written and resolved.
fn parent_forms(store: &Store) -> Vec<Vec<String>> {
    let parent = |p: &Path| components(&p.parent().unwrap_or(p).to_string_lossy());
    let mut v = vec![parent(&store.path)];
    let r = parent(&real(&store.path));
    if r != v[0] {
        v.push(r);
    }
    v
}

/// Pattern components `w` from the filesystem root against a store whose
/// parent dir is `p`.
fn anchored(w: &[String], p: &[String], store: &Store) -> Hit {
    if !w.iter().zip(p).all(|(a, n)| comp(a, n)) {
        return Hit::None;
    }
    if w.len() < p.len() {
        return Hit::Ancestor;
    }
    // Reaching the `jonggrang` parent itself is denied, as for paths.
    if w.len() == p.len() || store.last(&w[p.len()]) {
        Hit::Inside
    } else {
        Hit::None
    }
}

/// Pattern components `w` relative to a directory we do not know: denied
/// when they can match `jonggrang/<store>` (not by a pure wildcard parent
/// and a generic name, so `*/*` and `*/*.toml` stay allowed), or, for
/// recursive programs, the `jonggrang` dir.
fn float_hit(w: &[String], store: &Store, recursive: bool) -> Hit {
    for p in parent_forms(store) {
        let Some(jg) = p.last() else { continue };
        for i in 0..w.len() {
            if !comp(&w[i], jg) {
                continue;
            }
            match w.get(i + 1) {
                Some(next) if store.last(next) && !(wildcard(&w[i]) && store.generic(next)) => {
                    return Hit::Inside;
                }
                None if recursive && !wildcard(&w[i]) => return Hit::Ancestor,
                _ => {}
            }
        }
    }
    Hit::None
}

/// A pattern (see [`pattern`]) against a store: relative ones from `base`
/// when it is known, and anywhere when they can match `jonggrang/<store>`
/// ([`float_hit`]).
fn glob_hit(pat: &str, base: Option<&Path>, store: &Store) -> Hit {
    let abs = if pat.starts_with('/') {
        Some(pat.to_string())
    } else {
        base.map(|b| format!("{}/{pat}", b.display()))
    };
    let mut best = Hit::None;
    if let Some(a) = abs {
        let w = components(&a);
        for p in parent_forms(store) {
            match anchored(&w, &p, store) {
                Hit::Inside => return Hit::Inside,
                Hit::Ancestor => best = Hit::Ancestor,
                Hit::None => {}
            }
        }
    }
    if !pat.starts_with('/') {
        match float_hit(&components(pat), store, true) {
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

/// A Bash command: denied when its text names a store, a word resolves
/// into one (or into the `jonggrang` config dir itself), or a recursive
/// program (`grep -r`, `rg`, `find`, `tar` …) starts at a directory that
/// holds one.
pub fn check_command(command: &str, base: &Path) -> Option<String> {
    if let Some(r) = check_text(command) {
        return Some(r);
    }
    Store::all()
        .iter()
        .find_map(|s| check_command_in(command, base, s))
}

fn check_command_in(command: &str, base: &Path, store: &Store) -> Option<String> {
    if let Some(r) = check_text(command) {
        return Some(r);
    }
    // Whole words first: segments are cut at `$(` and `)`, which would split
    // `$(echo jonggrang)/bot/…` into harmless-looking pieces.
    for w in command.split_whitespace() {
        let w: String = w
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\'))
            .collect();
        if let Some(pat) = pattern(&w) {
            if glob_hit(&pat, None, store) == Hit::Inside {
                return Some(store.denial(&w));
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
                    match glob_hit(&pat, here.as_deref(), store) {
                        Hit::Inside => return Some(store.denial(part)),
                        Hit::Ancestor if recursive => return Some(store.denial(part)),
                        _ => continue,
                    }
                }
                if here.is_none() && !Path::new(part).is_absolute() && !part.starts_with('~') {
                    // Relative to a directory we lost track of.
                    match float_hit(&components(part), store, recursive) {
                        Hit::None => continue,
                        _ => return Some(store.denial(part)),
                    }
                }
                let Some(e) = expand(part) else { continue };
                match hit(&absolute(&e, base), store) {
                    Hit::Inside => return Some(store.denial(part)),
                    Hit::Ancestor if recursive => return Some(store.denial(part)),
                    _ => {}
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
