//! Short summary of a failed gate's output; the full output goes to a log
//! file under `.jonggrang/gates/`.
//!
//! The summary names the command and its exit code, the failing tests or
//! steps it recognises (cargo test / clippy / fmt, pytest, jest/vitest,
//! go test, a generic fallback), error lines and panics with a few lines of
//! context, and the last [`TAIL_LINES`] lines. It stays under about
//! [`MAX_LINES`] lines.

use std::path::{Path, PathBuf};

/// Directory of the full gate logs, relative to the project root.
pub const LOG_DIR: &str = ".jonggrang/gates";
/// Lines of the output's end always shown.
pub const TAIL_LINES: usize = 40;
/// Rough cap of the whole summary.
pub const MAX_LINES: usize = 150;
/// Longest line kept in the summary, in chars.
const LINE_CHARS: usize = 300;
/// Most failing tests/steps listed.
const MAX_FAILURES: usize = 25;
/// Most lines in one error block.
const BLOCK_LINES: usize = 14;

/// How a gate run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal,
    TimedOut(u64),
}

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Exit::Code(c) => write!(f, "exit code {c}"),
            Exit::Signal => write!(f, "killed by a signal"),
            Exit::TimedOut(s) => write!(f, "timed out after {s}s"),
        }
    }
}

/// Save `output` as the next log of `task` under `<root>/.jonggrang/gates/`.
/// Returns the root-relative path, or None when it could not be written.
pub fn save_log(root: &Path, task: &str, header: &str, output: &[u8]) -> Option<String> {
    let dir = root.join(LOG_DIR);
    std::fs::create_dir_all(&dir).ok()?;
    let name = log_name(task);
    let next = last_log_number(&dir, &name).unwrap_or(0) + 1;
    let mut n = next;
    loop {
        let rel = format!("{LOG_DIR}/{name}-{n}.log");
        let path: PathBuf = root.join(&rel);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(header.as_bytes()).ok()?;
                f.write_all(output).ok()?;
                return Some(rel);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < next + 100 => n += 1,
            Err(_) => return None,
        }
    }
}

/// The file-name stem of `task`'s gate logs.
fn log_name(task: &str) -> String {
    let name: String = task
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "gate".into()
    } else {
        name
    }
}

/// The highest `<name>-<n>.log` number in `dir`.
fn last_log_number(dir: &Path, name: &str) -> Option<u64> {
    let prefix = format!("{name}-");
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let f = e.file_name().to_string_lossy().into_owned();
            f.strip_prefix(&prefix)?
                .strip_suffix(".log")?
                .parse::<u64>()
                .ok()
        })
        .max()
}

/// The newest gate log of `task`, root-relative (`.jonggrang/gates/<task>-<n>.log`).
pub fn latest_log(root: &Path, task: &str) -> Option<String> {
    let name = log_name(task);
    let n = last_log_number(&root.join(LOG_DIR), &name)?;
    Some(format!("{LOG_DIR}/{name}-{n}.log"))
}

/// The end of a task's newest gate log ([`tail_log`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogTail {
    /// Root-relative path of the log.
    pub path: String,
    /// The log's whole size in bytes.
    pub bytes: u64,
    /// Only the last `max_bytes` were read (cut at a line start).
    pub truncated: bool,
    /// The text read (lossy UTF-8, not redacted).
    pub text: String,
}

/// The last `max_bytes` of `task`'s newest gate log (from the first line
/// start inside them when cut); None when the task has none.
pub fn tail_log(root: &Path, task: &str, max_bytes: u64) -> Option<LogTail> {
    use std::io::{Read, Seek, SeekFrom};
    let path = latest_log(root, task)?;
    let mut f = std::fs::File::open(root.join(&path)).ok()?;
    let bytes = f.metadata().ok()?.len();
    let start = bytes.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let truncated = start > 0;
    if truncated {
        if let Some(i) = buf.iter().position(|b| *b == b'\n') {
            buf.drain(..=i);
        }
    }
    Some(LogTail {
        path,
        bytes,
        truncated,
        text: String::from_utf8_lossy(&buf).into_owned(),
    })
}

/// What the recognisers found.
#[derive(Default)]
struct Found {
    /// Tools recognised in the output, in first-seen order.
    tools: Vec<&'static str>,
    /// Failing tests or steps, one line each.
    failures: Vec<String>,
    /// Line ranges (start, end exclusive) worth showing with context.
    blocks: Vec<(usize, usize)>,
}

impl Found {
    fn tool(&mut self, t: &'static str) {
        if !self.tools.contains(&t) {
            self.tools.push(t);
        }
    }
    fn fail(&mut self, s: impl Into<String>) {
        let s = s.into();
        if !self.failures.contains(&s) {
            self.failures.push(s);
        }
    }
}

/// Strip ANSI colour escapes (pytest, jest and cargo colour their output).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if ('@'..='~').contains(&d) {
                        break;
                    }
                }
            }
            continue;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn clip(s: &str) -> String {
    if s.chars().count() <= LINE_CHARS {
        return s.to_string();
    }
    let mut t: String = s.chars().take(LINE_CHARS).collect();
    t.push('…');
    t
}

/// Is `l` a passing or neutral line that only looks like an error
/// (a test named `..._error ... ok`)?
fn is_pass_line(l: &str) -> bool {
    let t = l.trim_end();
    t.ends_with("... ok")
        || t.ends_with("... ignored")
        || t.ends_with(" PASSED")
        || t.contains(" PASSED ")
        || t.trim_start().starts_with('✓')
        || t.trim_start().starts_with("--- PASS")
        || t.starts_with("ok  ")
        || t.trim_start().starts_with("test result: ok")
}

/// The end (exclusive) of a block starting at `i`: up to the first blank
/// line, at most [`BLOCK_LINES`] lines.
fn until_blank(lines: &[&str], i: usize) -> usize {
    let mut j = i + 1;
    while j < lines.len() && j < i + BLOCK_LINES && !lines[j].trim().is_empty() {
        j += 1;
    }
    j
}

fn recognise(lines: &[&str]) -> Found {
    let mut f = Found::default();
    let n = lines.len();
    let mut i = 0;
    while i < n {
        let l = lines[i];
        let t = l.trim();
        // cargo test
        if let Some(name) = t
            .strip_prefix("test ")
            .and_then(|r| r.strip_suffix(" ... FAILED"))
        {
            f.tool("cargo test");
            f.fail(format!("test {name}"));
        } else if t.starts_with("---- ") && t.ends_with(" stdout ----") {
            f.tool("cargo test");
            let mut j = i + 1;
            while j < n && j < i + BLOCK_LINES && !lines[j].trim_start().starts_with("---- ") {
                if lines[j].trim() == "failures:" {
                    break;
                }
                j += 1;
            }
            f.blocks.push((i, j));
            i = j;
            continue;
        } else if t.starts_with("error: test failed") || t.starts_with("error: doctest failed") {
            f.tool("cargo test");
            f.fail(t.to_string());
        } else if t.starts_with("thread '") && t.contains("panicked at") {
            f.blocks.push((i, (i + 5).min(n)));
        }
        // rustc / clippy
        else if (t.starts_with("error[") || t.starts_with("error:")) && !is_pass_line(t) {
            if t.starts_with("error: could not compile") {
                f.tool("cargo build/clippy");
                f.fail(t.to_string());
            } else if !t.starts_with("error: test failed") {
                let located = lines.get(i + 1).is_some_and(|x| x.contains("-->"));
                if t.starts_with("error[") || located {
                    f.tool("rustc/clippy");
                }
                let j = until_blank(lines, i);
                f.blocks.push((i, j));
                i = j;
                continue;
            }
        }
        // cargo fmt --check
        else if let Some(rest) = t.strip_prefix("Diff in ") {
            f.tool("cargo fmt");
            f.fail(format!("fmt: {}", fmt_file(rest)));
        }
        // pytest
        else if (t.starts_with("FAILED ") || t.starts_with("ERROR ")) && t.contains("::") {
            f.tool("pytest");
            f.fail(t.to_string());
        } else if l.starts_with("E  ") {
            f.tool("pytest");
            f.blocks.push((i.saturating_sub(1), (i + 1).min(n)));
        }
        // go test
        else if t.starts_with("--- FAIL: ") {
            f.tool("go test");
            f.fail(t.to_string());
        } else if t.starts_with("FAIL\t") || t.starts_with("FAIL ") {
            f.tool(if is_js_fail(t) {
                "jest/vitest"
            } else {
                "go test"
            });
            f.fail(t.to_string());
        } else if t.starts_with("panic: ") {
            f.blocks.push((i, (i + 8).min(n)));
        }
        // jest / vitest
        else if t.starts_with('●') && !t.starts_with("● Console") {
            f.tool("jest/vitest");
            f.fail(t.to_string());
            f.blocks
                .push((i, until_blank(lines, i + 1).min(i + BLOCK_LINES)));
        } else if t.starts_with('✕') || t.starts_with('×') {
            f.tool("jest/vitest");
            f.fail(t.to_string());
        }
        // generic fallback
        else if !is_pass_line(t) && generic_hit(t) {
            f.blocks.push((i.saturating_sub(2), (i + 4).min(n)));
        }
        i += 1;
    }
    f
}

/// `Diff in /p/file.rs:12:` (or `... at line 12:`) → the file.
fn fmt_file(rest: &str) -> &str {
    let r = rest.trim_end_matches(':');
    if let Some((a, _)) = r.split_once(" at line") {
        return a;
    }
    match r.rsplit_once(':') {
        Some((a, b)) if !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()) => a,
        _ => r,
    }
}

/// A `FAIL ...` line from jest/vitest (a test file) rather than go test.
fn is_js_fail(t: &str) -> bool {
    let first = t[4..].split_whitespace().next().unwrap_or("");
    t.contains(" > ")
        || [".js", ".ts", ".jsx", ".tsx", ".mjs", ".cjs"]
            .iter()
            .any(|e| first.ends_with(e))
}

fn generic_hit(t: &str) -> bool {
    let lo = t.to_ascii_lowercase();
    [
        "error",
        "failed",
        "failure",
        "panic",
        "traceback",
        "exception",
        "fatal",
    ]
    .iter()
    .any(|w| lo.contains(w))
        // "0 failed", "failures: 0", "warnings: 0 errors" summaries are noise.
        && !lo.contains(" 0 failed")
        && !lo.contains("0 errors")
}

/// The summary of a failed gate. `log` is the root-relative path of the
/// full output, when it was saved.
pub fn summarize(cmd: &str, exit: Exit, output: &[u8], log: Option<&str>) -> String {
    let text = strip_ansi(&String::from_utf8_lossy(output));
    let lines: Vec<&str> = text.lines().collect();
    let n = lines.len();
    let f = recognise(&lines);
    let mut out: Vec<String> = Vec::new();
    let cmd_line = cmd.lines().map(str::trim).collect::<Vec<_>>().join(" ");
    out.push(format!("$ {}", clip(&cmd_line)));
    out.push(format!("{exit}, {n} lines of output."));
    match log {
        Some(p) => out.push(format!("Full output: {p} (read or grep it for more).")),
        None => out.push("Full output: not saved.".into()),
    }
    if !f.tools.is_empty() {
        out.push(format!("Recognised: {}.", f.tools.join(", ")));
    }
    if !f.failures.is_empty() {
        out.push(String::new());
        out.push(format!("Failed ({}):", f.failures.len()));
        for x in f.failures.iter().take(MAX_FAILURES) {
            out.push(format!("  {}", clip(x)));
        }
        if f.failures.len() > MAX_FAILURES {
            out.push(format!("  … {} more", f.failures.len() - MAX_FAILURES));
        }
    }
    // The tail: the last TAIL_LINES lines that are not passing-test lines.
    let mut tail_idx: Vec<usize> = Vec::new();
    let mut tail_start = n;
    let mut passing = 0;
    while tail_start > 0 && tail_idx.len() < TAIL_LINES {
        tail_start -= 1;
        if is_pass_line(lines[tail_start]) {
            passing += 1;
        } else {
            tail_idx.push(tail_start);
        }
    }
    tail_idx.reverse();
    // Blocks before the tail, merged, within the line budget.
    let budget = MAX_LINES.saturating_sub(out.len() + TAIL_LINES + 4);
    let mut blocks: Vec<(usize, usize)> = f
        .blocks
        .iter()
        .map(|&(a, b)| (a, b.min(tail_start)))
        .filter(|&(a, b)| a < b)
        .collect();
    blocks.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in blocks {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let mut shown = Vec::new();
    let mut used = 0;
    let mut skipped = 0;
    for (a, b) in merged {
        let len = b - a + 1;
        if used + len > budget {
            skipped += 1;
            continue;
        }
        used += len;
        shown.push((a, b));
    }
    if !shown.is_empty() {
        out.push(String::new());
        out.push("Errors and panics (line numbers in the full output):".into());
        for (a, b) in shown {
            out.push(format!("@@ line {}", a + 1));
            for l in &lines[a..b] {
                out.push(format!("  {}", clip(l)));
            }
        }
        if skipped > 0 {
            out.push(format!(
                "… {skipped} more error block(s) in the full output"
            ));
        }
    }
    out.push(String::new());
    let skipped_pass = if passing > 0 {
        format!(" ({passing} passing-test lines left out)")
    } else {
        String::new()
    };
    if tail_start > 0 {
        out.push(format!("Last {TAIL_LINES} lines{skipped_pass}:"));
    } else {
        out.push(format!("Output{skipped_pass}:"));
    }
    for &i in &tail_idx {
        out.push(clip(lines[i]));
    }
    out.join("\n")
}

#[cfg(test)]
#[path = "summary_tests.rs"]
mod tests;
