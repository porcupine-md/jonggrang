//! bash-guard support: `git status` snapshots around a Bash command.
//!
//! pre_tool stores, per agent and tool call, every path `git status` reports
//! (dirty, deleted or untracked, including files in untracked directories)
//! with its size and mtime, in `.jonggrang/bash/<agent>.<key>.json`.
//! post_tool takes a second snapshot; a path changed during the command when
//! it is new in the list or its status/size/mtime differ.
//!
//! Limits: only git-visible changes (ignored files are invisible), paths that
//! became clean (equal to HEAD again) are not reported, and a change made by
//! another process during the command is indistinguishable from one the
//! command made (see `decide::bash_guard` for how that is handled).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

type Snap = BTreeMap<String, (String, u64, i64)>;

/// Snapshot files older than this are removed (their post_tool never came).
const STALE: Duration = Duration::from_secs(3600);

fn dir(root: &Path) -> PathBuf {
    root.join(".jonggrang").join("bash")
}

fn safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn file(root: &Path, agent: &str, key: &str) -> PathBuf {
    dir(root).join(format!("{}.{}.json", safe(agent), safe(key)))
}

/// `git status` of `root` as path -> (XY, size, mtime ns). None when `root`
/// is not a git work tree.
pub fn snapshot(root: &Path) -> Option<Snap> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
            "--ignore-submodules",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    let mut out = Snap::new();
    for e in o.stdout.split(|b| *b == 0) {
        if e.len() < 4 {
            continue;
        }
        let xy = String::from_utf8_lossy(&e[..2]).into_owned();
        let path = String::from_utf8_lossy(&e[3..]).into_owned();
        // Snapshot files live under .jonggrang/bash and would look like a
        // change on every command. Project memory is the exception: it is
        // committed with the code, and a Bash write there must be visible
        // even when a broad `/.jonggrang/*` gitignore would hide it (the
        // walk below adds those paths).
        if path == ".jonggrang" || path.starts_with(".jonggrang/") {
            continue;
        }
        let (len, mtime) = match std::fs::symlink_metadata(root.join(&path)) {
            Ok(m) => (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as i64)
                    .unwrap_or(0),
            ),
            Err(_) => (0, -1),
        };
        out.insert(path, (xy, len, mtime));
    }
    // Memory is not always git-visible (ignored, or a brand-new untracked
    // file a later `rm` deletes). Walk it so post_tool can see the change.
    walk_memory(root, &mut out);
    Some(out)
}

fn meta(path: &Path) -> (u64, i64) {
    match std::fs::symlink_metadata(path) {
        Ok(m) => (
            m.len(),
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0),
        ),
        Err(_) => (0, -1),
    }
}

/// Insert every file and directory under `.jonggrang/memory` (not the memory
/// directory itself). Existing git-status entries are left as they are.
fn walk_memory(root: &Path, out: &mut Snap) {
    let mem = root.join(".jonggrang").join("memory");
    if !mem.is_dir() {
        return;
    }
    let mut stack = vec![mem];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let path = e.path();
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if !is_memory_path(&rel) {
                continue;
            }
            let (len, mtime) = meta(&path);
            out.entry(rel).or_insert_with(|| ("M ".into(), len, mtime));
            if path.is_dir() {
                stack.push(path);
            }
        }
    }
}

/// Root-relative project memory (the directory or anything under it).
pub fn is_memory_path(path: &str) -> bool {
    let p = path.trim_matches('/');
    p == ".jonggrang/memory" || p.starts_with(".jonggrang/memory/")
}

/// pre_tool: store the snapshot for (agent, key). No-op outside git.
pub fn save_pre(root: &Path, agent: &str, key: &str) -> std::io::Result<()> {
    let Some(snap) = snapshot(root) else {
        return Ok(());
    };
    let d = dir(root);
    std::fs::create_dir_all(&d)?;
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > STALE);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let pre = Pre { at: now_ms(), snap };
    let body = serde_json::to_vec(&pre).map_err(std::io::Error::other)?;
    std::fs::write(file(root, agent, key), body)
}

/// The stored pre snapshot: when it was taken (ms since the epoch) and the
/// `git status` paths.
#[derive(serde::Serialize, serde::Deserialize)]
struct Pre {
    at: i64,
    snap: Snap,
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// How a path changed between the pre and post snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Not in the pre snapshot (a new untracked file, or newly dirty).
    Added,
    /// In both, with a different status, size or mtime.
    Modified,
    /// In the pre snapshot only (reported for project memory only: other
    /// paths leave `git status` when they are restored).
    Removed,
}

/// What changed while a Bash command ran.
pub struct Changes {
    /// When the pre snapshot was taken (ms since the epoch).
    pub pre_at: i64,
    /// Changed paths, sorted, with how each changed.
    pub paths: Vec<(String, Change)>,
}

/// post_tool: paths that changed since the pre snapshot for (agent, key).
/// None when there is no pre snapshot (or no git). The snapshot file is
/// consumed.
pub fn changes_since_pre(root: &Path, agent: &str, key: &str) -> std::io::Result<Option<Changes>> {
    let f = file(root, agent, key);
    let (pre_at, pre): (i64, Snap) = match std::fs::read(&f) {
        Ok(b) => match serde_json::from_slice::<Pre>(&b) {
            Ok(p) => (p.at, p.snap),
            // A snapshot written by an older binary: a bare map, timed by
            // its file's mtime.
            Err(_) => {
                let snap = serde_json::from_slice(&b).map_err(std::io::Error::other)?;
                let at = std::fs::metadata(&f)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                (at, snap)
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let _ = std::fs::remove_file(&f);
    let Some(post) = snapshot(root) else {
        return Ok(None);
    };
    let mut changed: Vec<(String, Change)> = Vec::new();
    for (p, v) in &post {
        match pre.get(p) {
            None => changed.push((p.clone(), Change::Added)),
            Some(old) if old != v => changed.push((p.clone(), Change::Modified)),
            Some(_) => {}
        }
    }
    // A deleted untracked memory file disappears from the snapshot entirely
    // (git status never shows it as deleted). Still report it.
    for p in pre.keys() {
        if is_memory_path(p) && !post.contains_key(p) {
            changed.push((p.clone(), Change::Removed));
        }
    }
    changed.sort_by(|a, b| a.0.cmp(&b.0));
    changed.dedup_by(|a, b| a.0 == b.0);
    Ok(Some(Changes {
        pre_at,
        paths: changed,
    }))
}

// ───────────────────────────── touch log ─────────────────────────────

/// A holder's recorded touch counts for a Bash command when it falls this
/// long before the command's pre snapshot or later: an Edit hook records its
/// touch just before the write lands.
pub const TOUCH_SLACK_MS: i64 = 2000;

fn touch_file(root: &Path, agent: &str) -> PathBuf {
    dir(root)
        .join("touched")
        .join(format!("{}.json", safe(agent)))
}

fn read_touches(root: &Path, agent: &str) -> BTreeMap<String, i64> {
    std::fs::read(touch_file(root, agent))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Record that `agent` changed `paths` (root-relative) now: an Edit/Write/
/// apply_patch through the lease guard, or its own Bash capture. Kept per
/// agent as path -> last touch (ms); entries older than an hour are dropped.
pub fn record_touch(root: &Path, agent: &str, paths: &[String]) -> std::io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let now = now_ms();
    let mut m = read_touches(root, agent);
    m.retain(|_, at| now - *at < STALE.as_millis() as i64);
    for p in paths {
        m.insert(p.clone(), now);
    }
    let f = touch_file(root, agent);
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = f.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(&m).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, &f)
}

/// Did `agent` record touching `path` at or after `since` (ms, minus
/// [`TOUCH_SLACK_MS`])?
pub fn touched_since(root: &Path, agent: &str, path: &str, since: i64) -> bool {
    read_touches(root, agent)
        .get(path)
        .is_some_and(|at| *at >= since - TOUCH_SLACK_MS)
}

/// The node id of a root-relative `.jonggrang/memory/nodes/<id>.md` path.
pub fn memory_node_id(path: &str) -> Option<&str> {
    let name = path
        .trim_matches('/')
        .strip_prefix(".jonggrang/memory/nodes/")?;
    let id = name.strip_suffix(".md")?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

/// `Some(root-relative path)` when `command` would create, modify or remove
/// something under `.jonggrang/memory`. Reads (`cat`, `grep`, `sed` without
/// `-i`, `cp` *out* of memory, `< file`) are not writes. `base` is the
/// session cwd; `root` is the project root.
pub fn memory_write(command: &str, base: &Path, root: &Path) -> Option<String> {
    // `split_segments` turns every `|` into a newline, which also splits the
    // noclobber redirect `>|`. Hide that operator until after the split.
    const NOCLOBBER: &str = "\u{1}noclobber\u{1}";
    let protected = command.replace(">|", NOCLOBBER);
    for seg in crate::security::split_segments(&protected) {
        let seg = seg.replace(NOCLOBBER, ">|");
        if let Some(p) = segment_memory_write(&seg, base, root) {
            return Some(p);
        }
    }
    None
}

fn segment_memory_write(seg: &str, base: &Path, root: &Path) -> Option<String> {
    segment_write_targets(seg)
        .iter()
        .find_map(|t| memory_rel(t, base, root))
}

/// Files one shell segment writes: redirect targets plus the write operands
/// of known commands (rm, cp, mv, tee, sed -i, …).
fn segment_write_targets(seg: &str) -> Vec<String> {
    let toks: Vec<String> = seg
        .split_whitespace()
        .map(|t| t.trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let refs: Vec<&str> = toks.iter().map(String::as_str).collect();
    let mut targets: Vec<&str> = redirect_files(&refs);
    if let Some((name, idx)) = command_name(&refs) {
        targets.extend(write_operands(name, &refs[idx + 1..]));
    }
    targets.into_iter().map(str::to_string).collect()
}

/// Does `command` explicitly write root-relative `path` (a redirect into it,
/// or a write operand of rm/cp/mv/tee/sed -i/…)? `base` is the session cwd.
pub fn writes_path(command: &str, base: &Path, root: &Path, path: &str) -> bool {
    const NOCLOBBER: &str = "\u{1}noclobber\u{1}";
    let protected = command.replace(">|", NOCLOBBER);
    crate::security::split_segments(&protected)
        .iter()
        .flat_map(|seg| segment_write_targets(&seg.replace(NOCLOBBER, ">|")))
        .filter(|t| !t.contains('$') && !t.contains('`'))
        .any(|t| {
            crate::decide::rel_to_root(&t, base, root).as_deref() == Some(path)
                || crate::decide::real_rel(&t, base, root).as_deref() == Some(path)
        })
}

/// `Some(None)`: the token is a redirect operator and the file is the next
/// token. `Some(Some(path))`: the file is attached (`>file`). `None`: not a
/// file redirect (`2>&1`, `< file`).
fn redir_file(tok: &str) -> Option<Option<&str>> {
    let rest = if let Some(r) = tok.strip_prefix("&>>") {
        r
    } else if let Some(r) = tok.strip_prefix("&>") {
        r
    } else {
        let mut i = 0;
        let b = tok.as_bytes();
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let rest = &tok[i..];
        if let Some(r) = rest.strip_prefix(">>") {
            r
        } else if let Some(r) = rest.strip_prefix(">|") {
            r
        } else if let Some(r) = rest.strip_prefix("<>") {
            r
        } else {
            rest.strip_prefix('>')?
        }
    };
    if rest.is_empty() {
        return Some(None);
    }
    if rest.starts_with('&') {
        return None;
    }
    Some(Some(rest))
}

fn redirect_files<'a>(toks: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match redir_file(toks[i]) {
            Some(Some(f)) => out.push(f),
            Some(None) => {
                if let Some(f) = toks.get(i + 1) {
                    if redir_file(f).is_none() {
                        out.push(*f);
                    }
                    i += 1;
                }
            }
            None => {}
        }
        i += 1;
    }
    out
}

fn command_name<'a>(toks: &[&'a str]) -> Option<(&'a str, usize)> {
    let mut i = 0;
    while i < toks.len()
        && (matches!(
            toks[i],
            "sudo" | "command" | "builtin" | "exec" | "env" | "nice" | "time" | "nohup"
        ) || (toks[i].contains('=') && !toks[i].starts_with('-')))
    {
        i += 1;
    }
    let cmd = toks.get(i)?;
    let name = cmd.rsplit('/').next().unwrap_or(cmd);
    Some((name, i))
}

/// Non-option operands, honouring `--`. A flag that takes a value (`-t DIR`)
/// is skipped with that value so it is not mistaken for a file.
fn file_operands<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut opts = true;
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if opts && a == "--" {
            opts = false;
            i += 1;
            continue;
        }
        if opts && a.starts_with('-') && a != "-" {
            // Flags whose next token is a value, not a file (`-t DIR`).
            // `-i` is not one of them: GNU sed attaches the suffix (`-i.bak`),
            // and consuming the next token would hide `sed -i file`.
            if matches!(a, "-t" | "--target-directory" | "-S") && args.get(i + 1).is_some() {
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        out.push(a);
        i += 1;
    }
    out
}

fn target_dir<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if a == "--" {
            break;
        }
        if let Some(d) = a.strip_prefix("--target-directory=") {
            return Some(d);
        }
        if a == "-t" || a == "--target-directory" {
            return args.get(i + 1).copied();
        }
        if let Some(d) = a.strip_prefix("-t") {
            if !d.is_empty() && !d.starts_with('-') {
                return Some(d);
            }
        }
        i += 1;
    }
    None
}

fn inplace(cmd: &str, args: &[&str]) -> bool {
    match cmd {
        "sed" => args.iter().any(|a| {
            *a == "-i" || *a == "--in-place" || a.starts_with("--in-place=") || a.starts_with("-i")
        }),
        "perl" | "ruby" => args.iter().any(|a| {
            if *a == "-i" || (a.starts_with("-i") && !a.starts_with("--")) {
                return true;
            }
            a.starts_with('-')
                && !a.starts_with("--")
                && a[1..].contains('i')
                && a[1..]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.')
        }),
        _ => false,
    }
}

/// Paths this command would write. Empty when the command only reads.
fn write_operands<'a>(cmd: &str, args: &[&'a str]) -> Vec<&'a str> {
    match cmd {
        "rm" | "unlink" | "rmdir" | "shred" | "touch" | "mkdir" | "truncate" | "tee" => {
            file_operands(args)
        }
        "cp" | "install" | "ln" => {
            if let Some(d) = target_dir(args) {
                return vec![d];
            }
            let ops = file_operands(args);
            ops.last().copied().into_iter().collect()
        }
        // Moving out of memory deletes a node; moving in creates one.
        // `-t DIR` is a destination too (file_operands skips that value).
        "mv" => {
            let mut ops = file_operands(args);
            if let Some(d) = target_dir(args) {
                ops.push(d);
            }
            ops
        }
        "sed" | "perl" | "ruby" => {
            if inplace(cmd, args) {
                file_operands(args)
            } else {
                Vec::new()
            }
        }
        "dd" => args
            .iter()
            .filter_map(|a| a.strip_prefix("of="))
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn memory_rel(path: &str, base: &Path, root: &Path) -> Option<String> {
    if path.contains('$') || path.contains('`') {
        return None;
    }
    let rels = [
        crate::decide::rel_to_root(path, base, root),
        crate::decide::real_rel(path, base, root),
    ];
    rels.into_iter().flatten().find(|r| is_memory_path(r))
}

/// Content of `path` at HEAD; None when not in HEAD (new/untracked file).
pub fn head_content(root: &Path, path: &str) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &format!("HEAD:{path}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Does `command` name `path`: the path itself, its file name, or one of its
/// parent directories (as `a/b`, at least two components)?
pub fn mentions(command: &str, path: &str) -> bool {
    if command.contains(path) {
        return true;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if let Some(name) = parts.last() {
        if name.len() >= 3 && command.contains(name) {
            return true;
        }
    }
    (2..parts.len()).any(|n| command.contains(&parts[..n].join("/")))
}

/// Paths that are build or tool output, never source: skipped by the Bash
/// guard even when they are not git-ignored.
pub fn is_build_artifact(path: &str) -> bool {
    const DIRS: &[&str] = &[
        "__pycache__",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".tox",
        ".venv",
        "node_modules",
        ".next",
        ".nuxt",
        ".turbo",
        ".parcel-cache",
        "dist",
        "build",
        "target",
        "coverage",
        ".gradle",
        ".DS_Store",
    ];
    const EXTS: &[&str] = &[
        ".pyc", ".pyo", ".o", ".obj", ".class", ".so", ".dylib", ".log",
    ];
    path.split('/').any(|seg| DIRS.contains(&seg)) || EXTS.iter().any(|e| path.ends_with(e))
}

// ───────────────────────── local-write classification ─────────────────────────

/// One shell word: its text with quotes removed, and whether any of it was
/// quoted (a quoted `>` is not a redirect).
struct Word {
    text: String,
    quoted: bool,
}

/// Split `command` into segments of words at unquoted `;`, `&`, `|`,
/// newlines and parentheses, honouring quotes and backslashes. None when it
/// holds a command substitution (`$(…)`, backticks) or an unterminated quote:
/// such a command cannot be classified.
fn shell_segments(command: &str) -> Option<Vec<Vec<Word>>> {
    let mut segs: Vec<Vec<Word>> = vec![Vec::new()];
    let mut cur = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = command.chars().peekable();
    fn flush(segs: &mut [Vec<Word>], cur: &mut String, quoted: &mut bool, started: &mut bool) {
        if *started {
            segs.last_mut().unwrap().push(Word {
                text: std::mem::take(cur),
                quoted: *quoted,
            });
        }
        *quoted = false;
        *started = false;
    }
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                quoted = true;
                started = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        ch => cur.push(ch),
                    }
                }
            }
            '"' => {
                quoted = true;
                started = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => cur.push(chars.next()?),
                        '`' => return None,
                        '$' if chars.peek() == Some(&'(') => return None,
                        ch => cur.push(ch),
                    }
                }
            }
            '\\' => {
                quoted = true;
                started = true;
                if let Some(ch) = chars.next() {
                    if ch != '\n' {
                        cur.push(ch);
                    }
                }
            }
            '`' => return None,
            '$' if chars.peek() == Some(&'(') => return None,
            ';' | '&' | '|' | '\n' | '(' | ')' => {
                // `2>&1`, `&>file` and `>&2` keep their `&`.
                if c == '&' && (cur.ends_with('>') || chars.peek() == Some(&'>')) {
                    cur.push(c);
                    started = true;
                    continue;
                }
                flush(&mut segs, &mut cur, &mut quoted, &mut started);
                segs.push(Vec::new());
            }
            c if c.is_whitespace() => flush(&mut segs, &mut cur, &mut quoted, &mut started),
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    flush(&mut segs, &mut cur, &mut quoted, &mut started);
    segs.retain(|s| !s.is_empty());
    Some(segs)
}

/// An scp/rsync operand on a remote host: `host:path` or `user@host:path`
/// (no `/` before the first `:`), or an `rsync://` URL.
fn is_remote(op: &str) -> bool {
    if op.starts_with("rsync://") || op.starts_with("scp://") {
        return true;
    }
    match op.find(':') {
        Some(i) => i > 0 && !op[..i].contains('/'),
        None => false,
    }
}

/// Non-option operands of a command whose options in `with_value` take the
/// next word as their value.
fn operands<'a>(args: &'a [String], with_value: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut opts = true;
    while i < args.len() {
        let a = args[i].as_str();
        if opts && a == "--" {
            opts = false;
        } else if opts && a.starts_with('-') && a != "-" {
            if with_value.contains(&a) {
                i += 1;
            }
        } else {
            out.push(a);
        }
        i += 1;
    }
    out
}

/// Commands that only read local files (given no redirect).
const READ_ONLY: &[&str] = &[
    "cat",
    "ls",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "ag",
    "head",
    "tail",
    "wc",
    "echo",
    "printf",
    "pwd",
    "which",
    "type",
    "sleep",
    "true",
    "false",
    "stat",
    "file",
    "du",
    "df",
    "ps",
    "date",
    "id",
    "whoami",
    "hostname",
    "uname",
    "jq",
    "less",
    "more",
    "tree",
    "realpath",
    "readlink",
    "basename",
    "dirname",
    "test",
    "[",
    "cd",
    "ping",
    "dig",
    "nslookup",
    "host",
    "diff",
    "cmp",
    "comm",
    "cut",
    "tr",
    "column",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "nproc",
    "uptime",
    "free",
    "top",
    "htop",
    "nvidia-smi",
    "lsof",
    "pgrep",
    "watch",
    "wait",
    ":",
];

/// One segment cannot write a local file.
fn segment_reads_only(words: &[Word]) -> bool {
    // An unquoted redirect writes, unless into /dev/null or a descriptor.
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if !w.quoted {
            match redir_file(&w.text) {
                Some(Some(f)) if f != "/dev/null" => return false,
                Some(None) => match words.get(i + 1) {
                    Some(n) if n.text == "/dev/null" => i += 1,
                    _ => return false,
                },
                _ => {}
            }
        }
        i += 1;
    }
    let texts: Vec<&str> = words
        .iter()
        .filter(|w| w.quoted || redir_file(&w.text).is_none())
        .map(|w| w.text.as_str())
        .collect();
    let Some((name, idx)) = command_name(&texts) else {
        // Only variable assignments.
        return true;
    };
    let args: Vec<String> = texts[idx + 1..].iter().map(|s| s.to_string()).collect();
    let has = |flags: &[&str]| args.iter().any(|a| flags.contains(&a.as_str()));
    match name {
        // The remote command runs on the remote host; -E/-y write a local log.
        "ssh" | "mosh" => !has(&["-E", "-y"]),
        "scp" => {
            let ops = operands(
                &args,
                &["-P", "-i", "-o", "-F", "-l", "-c", "-J", "-S", "-D", "-X"],
            );
            ops.len() >= 2 && ops.last().is_some_and(|d| is_remote(d))
        }
        "rsync" => {
            let ops = operands(
                &args,
                &[
                    "-e",
                    "--rsh",
                    "--port",
                    "-f",
                    "--filter",
                    "--exclude",
                    "--include",
                ],
            );
            ops.len() >= 2 && ops.last().is_some_and(|d| is_remote(d))
        }
        "curl" => !args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--output"
                    | "--remote-name"
                    | "--remote-name-all"
                    | "--dump-header"
                    | "--cookie-jar"
                    | "--output-dir"
                    | "--create-dirs"
                    | "--trace"
                    | "--trace-ascii"
                    | "--stderr"
                    | "--etag-save"
                    | "--hsts"
                    | "--alt-svc"
            ) || a.starts_with("--output=")
                || a.starts_with("--dump-header=")
                || a.starts_with("--cookie-jar=")
                || (a.starts_with('-')
                    && !a.starts_with("--")
                    && a[1..].chars().any(|c| matches!(c, 'o' | 'O' | 'D' | 'c')))
        }),
        "git" => {
            let ops = operands(&args, &["-C", "-c", "--git-dir", "--work-tree"]);
            let sub = ops.first().copied().unwrap_or("");
            matches!(
                sub,
                "fetch"
                    | "ls-remote"
                    | "status"
                    | "log"
                    | "diff"
                    | "show"
                    | "rev-parse"
                    | "describe"
                    | "blame"
                    | "grep"
                    | "shortlog"
                    | "cat-file"
                    | "ls-files"
                    | "ls-tree"
                    | "rev-list"
                    | "remote"
            ) && !args.iter().any(|a| a.starts_with("--output"))
                && !(sub == "remote" && ops.len() > 1 && !matches!(ops[1], "show" | "get-url"))
        }
        "find" => !has(&[
            "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf",
            "-fls",
        ]),
        "sort" => !args.iter().any(|a| a == "-o" || a.starts_with("--output")),
        n => READ_ONLY.contains(&n),
    }
}

/// `command` cannot write local files: every segment is a read-only tool, or
/// a remote-only transfer (ssh, scp/rsync to a remote destination, curl to
/// stdout, git fetch), with no redirect into a file. False when unsure.
pub fn no_local_writes(command: &str) -> bool {
    let protected = command.replace(">|", ">");
    match shell_segments(&protected) {
        Some(segs) => !segs.is_empty() && segs.iter().all(|s| segment_reads_only(s)),
        None => false,
    }
}

#[cfg(test)]
mod local_write_tests {
    use super::no_local_writes;

    #[test]
    fn remote_only_and_read_only_commands_write_nothing_locally() {
        for c in [
            "scp build_all.py schema.py l4:/srv/x/",
            "scp -P 2222 -i ~/.ssh/k a.py user@l4:x",
            "ssh l4 'cd /srv/x && python build_all.py > out.log'",
            "ssh l4 \"python build_example.py; ls\" 2>&1 | tail -20",
            "rsync -az -e ssh src/ l4:/srv/src/",
            "curl -s https://example.com/api",
            "git fetch origin && git status",
            "grep -rn foo src | head",
            "sleep 60; ssh l4 nvidia-smi",
            "ls >/dev/null 2>&1",
        ] {
            assert!(no_local_writes(c), "{c}");
        }
        for c in [
            "scp l4:/srv/x/out.json results/",
            "rsync -az l4:/srv/x/ ./x/",
            "ssh l4 cat x > local.txt",
            "curl -sSLo out.bin https://example.com",
            "curl https://example.com -o x",
            "sed -i s/a/b/ src/b/y.rs",
            "python gen.py",
            "./run.sh",
            "cat a | tee b",
            "echo $(rm -rf x)",
            "git pull",
            "git checkout -- x",
            "find . -name '*.pyc' -delete",
            "ssh l4 'unterminated",
        ] {
            assert!(!no_local_writes(c), "{c}");
        }
    }
}

#[cfg(test)]
mod artifact_tests {
    use super::is_build_artifact;

    #[test]
    fn build_output_is_skipped_but_sources_are_not() {
        for p in [
            "todo/__pycache__/cli.cpython-314.pyc",
            "node_modules/x/index.js",
            "target/debug/a",
            "app.log",
        ] {
            assert!(is_build_artifact(p), "{p}");
        }
        for p in ["todo/cli.py", "src/build.rs", "docs/targets.md", "dist.md"] {
            assert!(!is_build_artifact(p), "{p}");
        }
    }
}

#[cfg(test)]
mod memory_write_tests {
    use super::memory_write;
    use std::fs;

    fn root() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join(".jonggrang/memory/nodes")).unwrap();
        d
    }

    #[test]
    fn writes_are_named_reads_are_not() {
        let d = root();
        let root = d.path();
        let writes = [
            "echo hi > .jonggrang/memory/nodes/a.md",
            "echo hi >| .jonggrang/memory/nodes/a.md",
            "echo hi >> .jonggrang/memory/nodes/a.md",
            "tee -a .jonggrang/memory/nodes/a.md",
            "cp x.md .jonggrang/memory/nodes/a.md",
            "mv .jonggrang/memory/nodes/a.md /tmp/a.md",
            "sed -i s/a/b/ .jonggrang/memory/nodes/a.md",
            "rm -f .jonggrang/memory/nodes/a.md",
        ];
        for c in writes {
            assert!(memory_write(c, root, root).is_some(), "{c}");
        }
        let reads = [
            "cat .jonggrang/memory/nodes/a.md",
            "sed -n 1p .jonggrang/memory/nodes/a.md",
            "cp .jonggrang/memory/nodes/a.md /tmp/a.md",
            "echo .jonggrang/memory/nodes/a.md",
            "grep foo .jonggrang/memory/nodes/a.md",
        ];
        for c in reads {
            assert!(memory_write(c, root, root).is_none(), "{c}");
        }
    }
}
