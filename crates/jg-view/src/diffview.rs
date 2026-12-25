//! The one diff renderer every diff surface uses (the files viewer's
//! Changes tab and `d`, the Git view's preview, the board's task diff and
//! `jonggrang diff`), laid out like GitHub's diff view:
//!
//! - a header bar per file (path, `+added −removed`, a badge for new,
//!   deleted, renamed, binary files), collapsible;
//! - hunk headers (`@@ … @@` and the enclosing function) as a dim band;
//! - two line-number gutters (old, new);
//! - added lines on green, removed on red, the changed words inside a
//!   changed line on a darker shade;
//! - syntax highlighting of the code ([`crate::highlight`]);
//! - a unified view, or a split (side-by-side) view when wide enough.
//!
//! [`DiffDoc`] is the parsed diff (any number of files), [`layout`] turns it
//! into [`Row`]s (width-independent), [`render_row`] draws one row for a
//! width, and [`DiffView`] is the scrollable, keyboard-driven state the
//! surfaces embed.
use crate::highlight::{syntax_for, Highlighter};
use crate::hints::{accent, dim, Hint};
use crate::keys::{b, bar, Bind, DOWN, ENTER, ESC, K, UP};
use crate::patch::{parse_at, raw_lines, FileDiff};
use crate::text::{clip, overlay, sanitize, skip_cols, str_width, truncate, width, Spans};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::collections::BTreeSet;
use std::path::Path;

/// The split view needs at least this many columns; narrower shows unified.
pub const SPLIT_MIN: usize = 100;
/// Files with more diff lines are not syntax-highlighted.
const HL_FILE_MAX: usize = 5_000;
/// Nor is anything after this many highlighted lines in one diff.
const HL_DOC_MAX: usize = 40_000;
/// Longer lines get no word-level highlight.
const WORD_LINE_MAX: usize = 400;

const ADD_BG: Color = Color::Rgb(18, 48, 30);
const ADD_WORD: Color = Color::Rgb(38, 104, 56);
const ADD_GUTTER: Color = Color::Rgb(26, 66, 40);
const DEL_BG: Color = Color::Rgb(60, 22, 26);
const DEL_WORD: Color = Color::Rgb(128, 38, 46);
const DEL_GUTTER: Color = Color::Rgb(82, 28, 34);
const HUNK_BG: Color = Color::Rgb(24, 34, 54);
const HUNK_FG: Color = Color::Rgb(128, 156, 196);
const BAR_BG: Color = Color::Rgb(44, 46, 56);
const EMPTY_BG: Color = Color::Rgb(30, 31, 36);
const NUM_FG: Color = Color::Rgb(112, 120, 132);

// ───────────────────────────── word diff ─────────────────────────────

/// Character ranges `[start, end)` of a line.
pub type Ranges = Vec<(usize, usize)>;

/// One token of a line: a word (letters, digits, `_`), a run of
/// whitespace, or a single other character. `start`/`len` count chars.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tok {
    text: String,
    start: usize,
    len: usize,
    space: bool,
}

fn tokens(s: &str) -> Vec<Tok> {
    #[derive(PartialEq, Clone, Copy)]
    enum C {
        Word,
        Space,
        Other,
    }
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            C::Word
        } else if c.is_whitespace() {
            C::Space
        } else {
            C::Other
        }
    };
    let mut out: Vec<Tok> = Vec::new();
    let mut prev: Option<C> = None;
    for (i, c) in s.chars().enumerate() {
        let k = class(c);
        match out.last_mut() {
            Some(t) if prev == Some(k) && k != C::Other => {
                t.text.push(c);
                t.len += 1;
            }
            _ => out.push(Tok {
                text: c.to_string(),
                start: i,
                len: 1,
                space: k == C::Space,
            }),
        }
        prev = Some(k);
    }
    out
}

/// Character ranges `[start, end)` that differ between an old and a new
/// version of a line: `(old ranges, new ranges)`, from a longest common
/// subsequence of their tokens. `None` when the lines share too little for
/// a word highlight to help (GitHub shows such pairs as whole-line changes
/// too), or are too long to compare.
pub fn word_diff(old: &str, new: &str) -> Option<(Ranges, Ranges)> {
    if old.chars().count() > WORD_LINE_MAX || new.chars().count() > WORD_LINE_MAX {
        return None;
    }
    let a = tokens(old);
    let b = tokens(new);
    let (n, m) = (a.len(), b.len());
    // dp[i][j]: LCS length of a[i..] and b[j..].
    let mut dp = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[at(i, j)] = if a[i].text == b[j].text {
                dp[at(i + 1, j + 1)] + 1
            } else {
                dp[at(i + 1, j)].max(dp[at(i, j + 1)])
            };
        }
    }
    let (mut keep_a, mut keep_b) = (vec![false; n], vec![false; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i].text == b[j].text {
            keep_a[i] = true;
            keep_b[j] = true;
            i += 1;
            j += 1;
        } else if dp[at(i + 1, j)] >= dp[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let solid = |t: &[Tok], keep: &[bool], kept: bool| -> usize {
        t.iter()
            .zip(keep)
            .filter(|(t, k)| **k == kept && !t.space)
            .map(|(t, _)| t.len)
            .sum()
    };
    let common = solid(&a, &keep_a, true);
    let longest = (common + solid(&a, &keep_a, false)).max(common + solid(&b, &keep_b, false));
    if longest == 0 || common * 3 < longest {
        return None;
    }
    Some((ranges(&a, &keep_a), ranges(&b, &keep_b)))
}

/// Changed (not kept) tokens as merged char ranges; a kept whitespace run
/// between two changed tokens joins them.
fn ranges(t: &[Tok], keep: &[bool]) -> Vec<(usize, usize)> {
    let changed: Vec<bool> = (0..t.len())
        .map(|i| {
            !keep[i] || (t[i].space && i > 0 && i + 1 < t.len() && !keep[i - 1] && !keep[i + 1])
        })
        .collect();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, tok) in t.iter().enumerate() {
        if !changed[i] {
            continue;
        }
        let (s, e) = (tok.start, tok.start + tok.len);
        match out.last_mut() {
            Some(last) if last.1 == s => last.1 = e,
            _ => out.push((s, e)),
        }
    }
    out
}

// ───────────────────────────── model ─────────────────────────────

/// One file of a diff, with what drawing needs worked out once.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffFile {
    /// The path shown (the new path of a rename).
    pub path: String,
    /// The old path of a rename.
    pub old_path: Option<String>,
    /// `new`, `deleted`, `renamed`, `binary`, `mode`, `untouched`.
    pub badges: Vec<&'static str>,
    pub fd: FileDiff,
    pub added: usize,
    pub removed: usize,
    /// Lines shown under the header instead of (or after) hunks.
    pub notes: Vec<String>,
    /// Per hunk, per line: the text without its sign, tabs expanded.
    pub(crate) text: Vec<Vec<String>>,
    /// Per hunk, per line: (old number, new number).
    pub(crate) nums: Vec<Vec<(Option<usize>, Option<usize>)>>,
    /// Per hunk, per line: syntax-colored text, when highlighted.
    hl: Vec<Vec<Option<Spans>>>,
    /// Highlighting was tried (it runs when the file first shows).
    hl_tried: bool,
    /// Per hunk, per line: changed char ranges (word diff).
    words: Vec<Vec<Vec<(usize, usize)>>>,
}

/// A parsed diff: text before the first file (a commit header) and files.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DiffDoc {
    pub preamble: Vec<String>,
    pub files: Vec<DiffFile>,
    /// Digits of the widest line number (gutter width).
    pub numw: usize,
    /// The text it was parsed from (a refresh with the same text is no
    /// change).
    pub raw: String,
    /// Lines highlighted so far ([`HL_DOC_MAX`] caps it).
    hl_used: usize,
}

fn kind(raw: &str) -> char {
    raw.chars().next().unwrap_or(' ')
}

/// The sign of line `l` of hunk `h` of file `f`: `+`, `-`, ` ` or `\\`.
pub(crate) fn kind_of(doc: &DiffDoc, f: usize, h: usize, l: usize) -> char {
    kind(&doc.files[f].fd.hunks[h].lines[l])
}

fn is_header(l: &str) -> bool {
    [
        "index ",
        "old mode",
        "new mode",
        "new file",
        "deleted file",
        "similarity index",
        "dissimilarity index",
        "rename from",
        "rename to",
        "copy from",
        "copy to",
        "--- ",
        "+++ ",
        "Binary files",
        "GIT binary patch",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// `(path, old path if renamed)` from a file's header lines.
fn paths(header: &[String]) -> (String, Option<String>) {
    let strip = |s: &str| -> String {
        let s = s.split('\t').next().unwrap_or(s).trim_end();
        s.strip_prefix("a/")
            .or_else(|| s.strip_prefix("b/"))
            .unwrap_or(s)
            .to_string()
    };
    let (mut old, mut new, mut from, mut to, mut git_b) = (None, None, None, None, None);
    for l in header {
        if let Some(r) = l.strip_prefix("--- ") {
            old = Some(strip(r));
        } else if let Some(r) = l.strip_prefix("+++ ") {
            new = Some(strip(r));
        } else if let Some(r) = l
            .strip_prefix("rename from ")
            .or(l.strip_prefix("copy from "))
        {
            from = Some(r.to_string());
        } else if let Some(r) = l.strip_prefix("rename to ").or(l.strip_prefix("copy to ")) {
            to = Some(r.to_string());
        } else if let Some(r) = l.strip_prefix("diff --git ") {
            git_b = r.rfind(" b/").map(|k| r[k + 3..].to_string());
        }
    }
    let real = |p: &Option<String>| p.clone().filter(|p| p != "/dev/null");
    let path = to
        .clone()
        .or_else(|| real(&new))
        .or_else(|| real(&old))
        .or(git_b)
        .unwrap_or_else(|| "?".into());
    let old_path = from.or_else(|| match (real(&old), real(&new)) {
        (Some(o), Some(n)) if o != n => Some(o),
        _ => None,
    });
    (path, old_path)
}

impl DiffFile {
    /// A file from its diff text (one file's `diff --git …` or `--- …`).
    fn from_lines(lines: &[String], notes: Vec<String>) -> DiffFile {
        let fd = FileDiff::parse(&lines.join("\n"));
        let (path, old_path) = paths(&fd.header);
        let mut f = DiffFile::new(fd, path, old_path);
        for n in notes {
            if n.starts_with("untouched under lease") {
                f.badges.push("untouched");
            } else {
                f.notes.push(n);
            }
        }
        f
    }

    /// A file from a parsed [`FileDiff`] and the path to show.
    pub fn new(fd: FileDiff, path: String, old_path: Option<String>) -> DiffFile {
        let mut badges = Vec::new();
        let null = |p: &str| fd.header.iter().any(|l| l == p);
        if fd.new_file || null("--- /dev/null") {
            badges.push("new");
        }
        if fd.deleted || null("+++ /dev/null") {
            badges.push("deleted");
        }
        if fd.renamed || old_path.is_some() {
            badges.push("renamed");
        }
        if fd.binary {
            badges.push("binary");
        }
        let mode = fd.header.iter().any(|l| l.starts_with("old mode"));
        let mut notes = Vec::new();
        if fd.hunks.is_empty() {
            notes.push(
                if fd.binary {
                    "binary file not shown"
                } else if mode {
                    badges.push("mode");
                    "file mode changed"
                } else if fd.renamed {
                    "renamed without changes"
                } else {
                    "no textual changes"
                }
                .to_string(),
            );
        }
        let mut f = DiffFile {
            path,
            old_path,
            badges,
            added: 0,
            removed: 0,
            notes,
            text: vec![],
            nums: vec![],
            hl: vec![],
            hl_tried: false,
            words: vec![],
            fd,
        };
        f.analyse();
        f
    }

    fn analyse(&mut self) {
        for h in &self.fd.hunks {
            let text: Vec<String> = h
                .lines
                .iter()
                .map(|l| {
                    if kind(l) == '\\' {
                        l.trim_start_matches('\\').trim().to_string()
                    } else {
                        sanitize(l.get(1..).unwrap_or("").trim_end_matches('\r'))
                    }
                })
                .collect();
            let (mut o, mut n) = (h.old_start, h.new_start);
            let mut nums = Vec::with_capacity(h.lines.len());
            for l in &h.lines {
                nums.push(match kind(l) {
                    '-' => {
                        self.removed += 1;
                        o += 1;
                        (Some(o - 1), None)
                    }
                    '+' => {
                        self.added += 1;
                        n += 1;
                        (None, Some(n - 1))
                    }
                    '\\' => (None, None),
                    _ => {
                        o += 1;
                        n += 1;
                        (Some(o - 1), Some(n - 1))
                    }
                });
            }
            let mut words = vec![Vec::new(); h.lines.len()];
            for (d, a) in pairs(&h.lines) {
                if let Some((rd, ra)) = word_diff(&text[d], &text[a]) {
                    words[d] = rd;
                    words[a] = ra;
                }
            }
            self.hl.push(vec![None; h.lines.len()]);
            self.text.push(text);
            self.nums.push(nums);
            self.words.push(words);
        }
    }

    /// Syntax-color the lines (each hunk starts a fresh parse state per
    /// side). Returns the lines colored.
    fn highlight(&mut self, budget: usize) -> usize {
        let lines: usize = self.text.iter().map(Vec::len).sum();
        if lines > HL_FILE_MAX || lines > budget {
            return 0;
        }
        let first = self
            .text
            .first()
            .and_then(|t| t.first())
            .map_or("", String::as_str);
        let Some(syn) = syntax_for(Path::new(&self.path), first) else {
            return 0;
        };
        for (hi, h) in self.fd.hunks.iter().enumerate() {
            let (mut old, mut new) = (Highlighter::new(syn), Highlighter::new(syn));
            for (li, raw) in h.lines.iter().enumerate() {
                let t = &self.text[hi][li];
                self.hl[hi][li] = match kind(raw) {
                    '-' => Some(old.line(t)),
                    '+' => Some(new.line(t)),
                    '\\' => None,
                    _ => {
                        old.line(t);
                        Some(new.line(t))
                    }
                };
            }
        }
        lines
    }

    /// Hunk count.
    pub fn hunks(&self) -> usize {
        self.fd.hunks.len()
    }
}

/// Removed/added line pairs of a hunk: the k-th line of a run of `-` lines
/// with the k-th line of the run of `+` lines right after it.
fn pairs(lines: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if kind(&lines[i]) != '-' {
            i += 1;
            continue;
        }
        let mut dels = vec![];
        while i < lines.len() && matches!(kind(&lines[i]), '-' | '\\') {
            if kind(&lines[i]) == '-' {
                dels.push(i);
            }
            i += 1;
        }
        let mut adds = vec![];
        while i < lines.len() && matches!(kind(&lines[i]), '+' | '\\') {
            if kind(&lines[i]) == '+' {
                adds.push(i);
            }
            i += 1;
        }
        out.extend(dels.into_iter().zip(adds));
    }
    out
}

impl DiffDoc {
    /// Parse diff text with any number of files: `git diff`/`git show`
    /// output (`diff --git` headers, a commit header before them) or
    /// header-less unified diffs (`--- a/x` / `+++ b/x`), plus jonggrang's
    /// task-diff lines (`untouched under lease: p`, `new file p (empty)`).
    pub fn parse(text: &str) -> DiffDoc {
        let lines = raw_lines(text);
        let mut doc = DiffDoc::default();
        let mut chunk: Option<Vec<String>> = None;
        let (mut hunks, mut minus) = (false, false);
        let mut notes: Vec<String> = Vec::new();
        // Lines left in the open hunk: (old, new).
        let mut left = (0usize, 0usize);
        let finish =
            |doc: &mut DiffDoc, chunk: &mut Option<Vec<String>>, notes: &mut Vec<String>| {
                if let Some(c) = chunk.take() {
                    doc.files
                        .push(DiffFile::from_lines(&c, std::mem::take(notes)));
                }
            };
        for (i, l) in lines.iter().enumerate() {
            let next = lines.get(i + 1).map_or("", String::as_str);
            // A wrong hunk count must not swallow the next file.
            if left != (0, 0)
                && (l.starts_with("diff --git ")
                    || !(l.is_empty() || matches!(kind(l), ' ' | '+' | '-' | '\\')))
            {
                left = (0, 0);
            }
            if let (true, Some(c)) = (left != (0, 0), chunk.as_mut()) {
                match kind(l) {
                    '+' => left.1 = left.1.saturating_sub(1),
                    '-' => left.0 = left.0.saturating_sub(1),
                    '\\' => {}
                    _ => left = (left.0.saturating_sub(1), left.1.saturating_sub(1)),
                }
                c.push(l.clone());
                continue;
            }
            if let (true, Some(c)) = (l.starts_with('\\') && hunks, chunk.as_mut()) {
                c.push(l.clone());
                continue;
            }
            let starts = l.starts_with("diff --git ")
                || (l.starts_with("--- ")
                    && next.starts_with("+++ ")
                    && (chunk.is_none() || hunks || minus));
            if starts {
                finish(&mut doc, &mut chunk, &mut notes);
                chunk = Some(vec![l.clone()]);
                hunks = false;
                minus = l.starts_with("--- ");
                continue;
            }
            if let Some(c) = chunk.as_mut() {
                if let Some((_, b, _, d, _)) = parse_at(l) {
                    left = (b, d);
                    hunks = true;
                    c.push(l.clone());
                    continue;
                }
                if !hunks && is_header(l) && !l.ends_with(" (empty)") {
                    minus |= l.starts_with("--- ");
                    c.push(l.clone());
                    continue;
                }
            }
            finish(&mut doc, &mut chunk, &mut notes);
            let empty = |p: &str| {
                l.strip_prefix(p)
                    .and_then(|r| r.strip_suffix(" (empty)"))
                    .map(str::to_string)
            };
            if let Some(p) = empty("new file ") {
                let mut f = DiffFile::new(FileDiff::default(), p, None);
                f.badges = vec!["new"];
                f.notes = vec!["empty file".into()];
                doc.files.push(f);
            } else if let Some(p) = empty("deleted file ") {
                let mut f = DiffFile::new(FileDiff::default(), p, None);
                f.badges = vec!["deleted"];
                f.notes = vec!["empty file".into()];
                doc.files.push(f);
            } else if l.starts_with("untouched under lease: ") {
                notes.push(l.clone());
            } else if let Some(f) = doc.files.last_mut() {
                if !l.trim().is_empty() {
                    f.notes.push(sanitize(l));
                }
            } else {
                doc.preamble.push(sanitize(l.trim_end_matches('\r')));
            }
        }
        finish(&mut doc, &mut chunk, &mut notes);
        doc.raw = text.to_string();
        while doc.preamble.last().is_some_and(|l| l.trim().is_empty()) {
            doc.preamble.pop();
        }
        doc.finish();
        doc
    }

    /// A one-file doc (the Git view's preview).
    pub fn single(fd: FileDiff, path: &str) -> DiffDoc {
        let (p, old) = paths(&fd.header);
        let path = if p == "?" { path.to_string() } else { p };
        let mut doc = DiffDoc {
            raw: fd.raw.join("\n"),
            files: vec![DiffFile::new(fd, path, old)],
            ..DiffDoc::default()
        };
        doc.finish();
        doc.highlight_file(0);
        doc
    }

    /// Syntax-color file `i` if not tried yet (files are colored when they
    /// first show, so a big diff opens at once).
    pub fn highlight_file(&mut self, i: usize) {
        let budget = HL_DOC_MAX.saturating_sub(self.hl_used);
        if let Some(f) = self.files.get_mut(i).filter(|f| !f.hl_tried) {
            f.hl_tried = true;
            self.hl_used += f.highlight(budget);
        }
    }

    fn finish(&mut self) {
        let widest = self
            .files
            .iter()
            .flat_map(|f| f.nums.iter().flatten())
            .flat_map(|(o, n)| [o.unwrap_or(0), n.unwrap_or(0)])
            .max()
            .unwrap_or(0);
        self.numw = widest.to_string().len().max(3);
    }

    pub fn added(&self) -> usize {
        self.files.iter().map(|f| f.added).sum()
    }

    pub fn removed(&self) -> usize {
        self.files.iter().map(|f| f.removed).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.preamble.is_empty()
    }
}

// ───────────────────────────── layout ─────────────────────────────

/// One screen row of a laid-out diff. Indexes: file, hunk, hunk line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A line of text before the first file (a commit header).
    Preamble(usize),
    /// A file's header bar.
    File(usize),
    /// A note under a file's header (binary, empty, mode change).
    Note(usize, usize),
    /// A hunk header band.
    Hunk(usize, usize),
    /// A line, full width (unified view; `\ No newline` markers in split).
    Line(usize, usize, usize),
    /// Split view: the old side's line and the new side's.
    Pair(usize, usize, Option<usize>, Option<usize>),
    /// Space between files.
    Gap,
}

impl Row {
    pub fn file(&self) -> Option<usize> {
        match *self {
            Row::File(f)
            | Row::Note(f, _)
            | Row::Hunk(f, _)
            | Row::Line(f, _, _)
            | Row::Pair(f, _, _, _) => Some(f),
            Row::Preamble(_) | Row::Gap => None,
        }
    }

    /// `(file, hunk)` of a hunk header or a line.
    pub fn hunk(&self) -> Option<(usize, usize)> {
        match *self {
            Row::Hunk(f, h) | Row::Line(f, h, _) | Row::Pair(f, h, _, _) => Some((f, h)),
            _ => None,
        }
    }

    /// Does this row show line `li` of its hunk?
    pub fn shows(&self, li: usize) -> bool {
        match *self {
            Row::Line(_, _, l) => l == li,
            Row::Pair(_, _, a, b) => a == Some(li) || b == Some(li),
            _ => false,
        }
    }
}

/// The rows of `doc`: collapsed files show their header only.
pub fn layout(doc: &DiffDoc, collapsed: &BTreeSet<usize>, split: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = (0..doc.preamble.len()).map(Row::Preamble).collect();
    if !rows.is_empty() && !doc.files.is_empty() {
        rows.push(Row::Gap);
    }
    for (fi, f) in doc.files.iter().enumerate() {
        if fi > 0 {
            rows.push(Row::Gap);
        }
        rows.push(Row::File(fi));
        if collapsed.contains(&fi) {
            continue;
        }
        rows.extend((0..f.notes.len()).map(|k| Row::Note(fi, k)));
        for (hi, h) in f.fd.hunks.iter().enumerate() {
            rows.push(Row::Hunk(fi, hi));
            if !split {
                rows.extend((0..h.lines.len()).map(|li| Row::Line(fi, hi, li)));
                continue;
            }
            let ls = &h.lines;
            let mut i = 0;
            while i < ls.len() {
                match kind(&ls[i]) {
                    '-' | '+' => {
                        let (mut dels, mut adds, mut marks) = (vec![], vec![], vec![]);
                        while i < ls.len() && matches!(kind(&ls[i]), '-' | '\\') {
                            if kind(&ls[i]) == '-' {
                                dels.push(i);
                            } else {
                                marks.push(i);
                            }
                            i += 1;
                        }
                        while i < ls.len() && matches!(kind(&ls[i]), '+' | '\\') {
                            if kind(&ls[i]) == '+' {
                                adds.push(i);
                            } else {
                                marks.push(i);
                            }
                            i += 1;
                        }
                        for k in 0..dels.len().max(adds.len()) {
                            rows.push(Row::Pair(
                                fi,
                                hi,
                                dels.get(k).copied(),
                                adds.get(k).copied(),
                            ));
                        }
                        rows.extend(marks.into_iter().map(|m| Row::Line(fi, hi, m)));
                    }
                    '\\' => {
                        rows.push(Row::Line(fi, hi, i));
                        i += 1;
                    }
                    _ => {
                        rows.push(Row::Pair(fi, hi, Some(i), Some(i)));
                        i += 1;
                    }
                }
            }
        }
    }
    rows
}

// ───────────────────────────── drawing ─────────────────────────────

/// `spans` cut or padded to exactly `w` columns, the padding in `pad`.
fn fill(spans: Spans, w: usize, pad: Style) -> Spans {
    let mut s = clip(spans, w);
    let used = width(&s);
    if used < w {
        s.push(Span::styled(" ".repeat(w - used), pad));
    }
    s
}

fn badge_style(b: &str) -> Style {
    let bg = match b {
        "new" => Color::Green,
        "deleted" => Color::Red,
        "renamed" => Color::Yellow,
        "untouched" => Color::Magenta,
        _ => Color::Gray,
    };
    Style::new()
        .fg(Color::Black)
        .bg(bg)
        .add_modifier(Modifier::BOLD)
}

/// A file's header bar: fold glyph, path, badges; `+a −r` and a five-block
/// stat on the right.
pub fn file_bar(f: &DiffFile, w: usize, collapsed: bool) -> Line<'static> {
    let base = Style::new().bg(BAR_BG);
    let mut left: Spans = vec![
        Span::styled(if collapsed { " ▸ " } else { " ▾ " }, base.fg(NUM_FG)),
        Span::styled(f.path.clone(), base.add_modifier(Modifier::BOLD)),
    ];
    if let Some(o) = &f.old_path {
        left.push(Span::styled(format!(" ← {o}"), base.fg(NUM_FG)));
    }
    for b in &f.badges {
        left.push(Span::styled(" ", base));
        left.push(Span::styled(
            format!(" {} ", b.to_uppercase()),
            badge_style(b),
        ));
    }
    let total = f.added + f.removed;
    let (mut g, mut r) = (0, 0);
    if let Some(share) = (f.added * 5 + total / 2).checked_div(total) {
        g = share;
        r = 5 - g;
        if f.added > 0 && g == 0 {
            (g, r) = (1, 4);
        }
        if f.removed > 0 && r == 0 {
            (g, r) = (4, 1);
        }
    }
    let right: Spans = vec![
        Span::styled(
            format!(" +{}", f.added),
            base.fg(Color::Green).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" −{} ", f.removed),
            base.fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Span::styled("■".repeat(g), base.fg(Color::Green)),
        Span::styled("■".repeat(r), base.fg(Color::Red)),
        Span::styled("■".repeat(5 - g - r), base.fg(Color::DarkGray)),
        Span::styled(" ", base),
    ];
    let rw = width(&right);
    let left = truncate(left, w.saturating_sub(rw + 1));
    let mut spans = fill(left, w.saturating_sub(rw), base);
    spans.extend(right);
    Line::from(clip(spans, w))
}

fn hunk_band(f: &DiffFile, hi: usize, w: usize) -> Line<'static> {
    let h = &f.fd.hunks[hi];
    let st = Style::new().bg(HUNK_BG).fg(HUNK_FG);
    let range = |s: usize, l: usize| {
        if l == 1 {
            format!("{s}")
        } else {
            format!("{s},{l}")
        }
    };
    let mut spans: Spans = vec![Span::styled(
        format!(
            " @@ -{} +{} @@",
            range(h.old_start, h.old_len),
            range(h.new_start, h.new_len)
        ),
        st,
    )];
    let sec = sanitize(h.section.trim());
    if !sec.is_empty() {
        spans.push(Span::styled(
            format!(" {sec}"),
            st.fg(Color::Rgb(176, 196, 226)),
        ));
    }
    Line::from(fill(spans, w, st))
}

/// Colors of a line kind: (line background, gutter background, sign).
fn kind_colors(k: char) -> (Option<Color>, Option<Color>, &'static str) {
    match k {
        '+' => (Some(ADD_BG), Some(ADD_GUTTER), "+"),
        '-' => (Some(DEL_BG), Some(DEL_GUTTER), "-"),
        _ => (None, None, " "),
    }
}

fn with_bg(st: Style, bg: Option<Color>) -> Style {
    match bg {
        Some(c) => st.bg(c),
        None => st,
    }
}

/// The code of one hunk line: syntax colors, word highlight, line
/// background; scrolled by `hscroll`, exactly `w` columns.
fn code(f: &DiffFile, hi: usize, li: usize, w: usize, hscroll: usize) -> Spans {
    let k = kind(&f.fd.hunks[hi].lines[li]);
    let (bg, _, _) = kind_colors(k);
    let text = &f.text[hi][li];
    if k == '\\' {
        let st = dim().add_modifier(Modifier::ITALIC);
        return fill(
            vec![Span::styled(format!("\\ {text}"), st)],
            w,
            Style::new(),
        );
    }
    let spans: Spans = match &f.hl[hi][li] {
        Some(s) => s.clone(),
        None => vec![Span::raw(text.clone())],
    };
    let spans: Spans = spans
        .into_iter()
        .map(|s| Span::styled(s.content, with_bg(s.style, bg)))
        .collect();
    let word = match k {
        '+' => Style::new().bg(ADD_WORD),
        _ => Style::new().bg(DEL_WORD),
    };
    let spans = overlay(spans, &f.words[hi][li], word);
    fill(skip_cols(spans, hscroll), w, with_bg(Style::new(), bg))
}

fn num(n: Option<usize>, w: usize) -> String {
    match n {
        Some(n) => format!("{n:>w$}"),
        None => " ".repeat(w),
    }
}

fn unified_line(
    doc: &DiffDoc,
    fi: usize,
    hi: usize,
    li: usize,
    w: usize,
    hs: usize,
) -> Line<'static> {
    let f = &doc.files[fi];
    let k = kind(&f.fd.hunks[hi].lines[li]);
    let (bg, gbg, sign) = kind_colors(k);
    let (o, n) = f.nums[hi][li];
    let nw = doc.numw;
    let gst = with_bg(Style::new().fg(NUM_FG), gbg);
    let sign_st = with_bg(
        Style::new().fg(match k {
            '+' => Color::Green,
            '-' => Color::Red,
            _ => NUM_FG,
        }),
        bg,
    );
    let mut spans: Spans = vec![
        Span::styled(format!(" {} {} ", num(o, nw), num(n, nw)), gst),
        Span::styled(format!(" {sign} "), sign_st),
    ];
    let used = width(&spans);
    spans.extend(code(f, hi, li, w.saturating_sub(used), hs));
    Line::from(clip(spans, w))
}

/// One side of a split row, exactly `w` columns.
fn side(
    doc: &DiffDoc,
    fi: usize,
    hi: usize,
    li: Option<usize>,
    old: bool,
    w: usize,
    hs: usize,
) -> Spans {
    let Some(li) = li else {
        return vec![Span::styled(" ".repeat(w), Style::new().bg(EMPTY_BG))];
    };
    let f = &doc.files[fi];
    let k = kind(&f.fd.hunks[hi].lines[li]);
    let (bg, gbg, sign) = kind_colors(k);
    let (o, n) = f.nums[hi][li];
    let gst = with_bg(Style::new().fg(NUM_FG), gbg);
    let sign_st = with_bg(
        Style::new().fg(if k == '+' { Color::Green } else { Color::Red }),
        bg,
    );
    let mut spans: Spans = vec![
        Span::styled(format!(" {} ", num(if old { o } else { n }, doc.numw)), gst),
        Span::styled(format!("{sign} "), sign_st),
    ];
    let used = width(&spans);
    spans.extend(code(f, hi, li, w.saturating_sub(used), hs));
    clip(spans, w)
}

/// Draw `row` `w` columns wide (`hscroll` columns of code scrolled off).
pub fn render_row(
    doc: &DiffDoc,
    row: Row,
    w: usize,
    hscroll: usize,
    collapsed: bool,
) -> Line<'static> {
    match row {
        Row::Preamble(i) => {
            let l = &doc.preamble[i];
            let st = if l.starts_with("commit ") {
                Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
            } else if l.starts_with("    ") || l.is_empty() {
                Style::new()
            } else {
                dim()
            };
            Line::from(clip(vec![Span::styled(format!(" {l}"), st)], w))
        }
        Row::File(fi) => file_bar(&doc.files[fi], w, collapsed),
        Row::Note(fi, k) => Line::from(clip(
            vec![Span::styled(
                format!("   {}", doc.files[fi].notes[k]),
                dim().add_modifier(Modifier::ITALIC),
            )],
            w,
        )),
        Row::Hunk(fi, hi) => hunk_band(&doc.files[fi], hi, w),
        Row::Line(fi, hi, li) => unified_line(doc, fi, hi, li, w, hscroll),
        Row::Pair(fi, hi, a, b) => {
            let half = w.saturating_sub(1) / 2;
            let mut spans = side(doc, fi, hi, a, true, half, hscroll);
            spans.push(Span::styled("│", dim()));
            spans.extend(side(
                doc,
                fi,
                hi,
                b,
                false,
                w.saturating_sub(half + 1),
                hscroll,
            ));
            Line::from(spans)
        }
        Row::Gap => Line::raw(""),
    }
}

// ───────────────────────────── the view ─────────────────────────────

/// Keys every diff surface shares (surfaces add their own: quit, back …).
pub const KEYS: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "scroll",
        "scroll",
    ),
    b(&[K::Ch(']'), K::Ch('[')], "]/[", "next/prev file", "file"),
    b(&[K::Ch('n'), K::Ch('N')], "n/N", "next/prev hunk", "hunk"),
    b(&[ENTER], "⏎", "fold file", "fold"),
    b(&[K::Ch('s')], "s", "split/unified", "split"),
    b(&[K::Ch('f')], "f", "file list", "files"),
];
/// The file jump list (`f`).
pub const JUMP_KEYS: &[Bind] = &[
    b(&[K::Ch('j'), K::Ch('k'), DOWN, UP], "j/k", "select", "sel"),
    b(&[ENTER], "⏎", "jump", "jump"),
    b(&[ESC, K::Ch('f')], "Esc/f", "close", "close"),
];

/// Did [`DiffView::on_key`] use the key?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Handled,
    Ignored,
}

/// A scrollable diff: the state a surface embeds.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffView {
    pub doc: DiffDoc,
    /// Folded files (indexes).
    pub collapsed: BTreeSet<usize>,
    /// The split view is asked for (it shows when the width allows).
    pub split: bool,
    /// First row at the top.
    pub scroll: usize,
    pub hscroll: usize,
    /// The laid-out rows for the last width.
    pub rows: Vec<Row>,
    /// `rows` are split rows.
    pub split_on: bool,
    /// Body size of the last frame.
    pub w: usize,
    pub h: usize,
    /// The file jump list (`f`), with its selection.
    pub jump: Option<usize>,
    /// A one-line message for the surface's status line.
    pub flash: Option<String>,
    /// Select, comment and send to the lead ([`crate::review`]); on when
    /// the surface can send.
    pub review: Option<crate::review::Review>,
    /// Where the body was last drawn (mouse hit tests).
    pub body: std::cell::Cell<Rect>,
}

impl DiffView {
    pub fn new(doc: DiffDoc) -> DiffView {
        let rows = layout(&doc, &BTreeSet::new(), false);
        DiffView {
            doc,
            collapsed: BTreeSet::new(),
            split: false,
            scroll: 0,
            hscroll: 0,
            rows,
            split_on: false,
            w: 80,
            h: 20,
            jump: None,
            flash: None,
            review: None,
            body: std::cell::Cell::new(Rect::default()),
        }
    }

    pub fn parse(text: &str) -> DiffView {
        DiffView::new(DiffDoc::parse(text))
    }

    /// Show a new version of the diff, keeping position, folds and mode.
    pub fn set_doc(&mut self, doc: DiffDoc) {
        if doc.raw == self.doc.raw && doc.files.len() == self.doc.files.len() {
            return;
        }
        let n = doc.files.len();
        self.doc = doc;
        self.collapsed.retain(|f| *f < n);
        self.relayout();
    }

    /// Re-lay the rows, keeping the top row (or its file/hunk) at the top.
    fn relayout(&mut self) {
        let anchor = self.rows.get(self.scroll).copied();
        let sel = self.review.as_ref().and_then(|r| r.sel).map(|s| {
            (
                self.rows.get(s.anchor).copied(),
                self.rows.get(s.cursor).copied(),
            )
        });
        self.rows = layout(&self.doc, &self.collapsed, self.split_on);
        if let Some(a) = anchor {
            self.scroll = self.find(a).unwrap_or(self.scroll);
        }
        if let (Some((a, c)), Some(r)) = (sel, self.review.as_ref().and_then(|r| r.sel)) {
            let a = a.and_then(|a| self.find(a));
            let c = c.and_then(|c| self.find(c));
            let rv = self.review.as_mut().expect("review");
            rv.sel = match (a, c) {
                (Some(a), Some(c)) => Some(crate::review::Selection {
                    anchor: a,
                    cursor: c,
                    ..r
                }),
                _ => None,
            };
        }
        self.clamp();
    }

    /// The row index that best stands for `a` in the current rows.
    fn find(&self, a: Row) -> Option<usize> {
        if let Some(i) = self.rows.iter().position(|r| *r == a) {
            return Some(i);
        }
        let line = match a {
            Row::Line(_, _, l) => Some(l),
            Row::Pair(_, _, x, y) => x.or(y),
            _ => None,
        };
        if let (Some(fh), Some(l)) = (a.hunk(), line) {
            if let Some(i) = self
                .rows
                .iter()
                .position(|r| r.hunk() == Some(fh) && r.shows(l))
            {
                return Some(i);
            }
        }
        let f = a.file()?;
        self.rows.iter().position(|r| *r == Row::File(f))
    }

    /// Bring the view up to date for a `w`×`h` body.
    pub fn prepare(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        let on = self.split && w >= SPLIT_MIN;
        if on != self.split_on {
            self.split_on = on;
            self.relayout();
        }
        self.clamp();
        let shown: BTreeSet<usize> = self
            .rows
            .iter()
            .skip(self.scroll)
            .take(h.max(1))
            .filter_map(Row::file)
            .collect();
        for f in shown {
            self.doc.highlight_file(f);
        }
    }

    /// The last top row: the end of the diff on the last screen, or the
    /// last file or hunk header, so a jump can always put it on top.
    pub fn max_scroll(&self) -> usize {
        // A pinned file header takes the first body row.
        let end = self
            .rows
            .len()
            .saturating_sub(self.h.saturating_sub(1).max(1));
        let head = self
            .rows
            .iter()
            .rposition(|r| matches!(r, Row::File(_) | Row::Hunk(..)))
            .unwrap_or(0);
        end.max(head)
    }

    fn clamp(&mut self) {
        self.scroll = self.scroll.min(self.max_scroll());
    }

    pub fn scroll_by(&mut self, d: isize) {
        self.scroll = (self.scroll as isize + d).clamp(0, self.max_scroll() as isize) as usize;
    }

    /// The file at the top of the view.
    pub fn cur_file(&self) -> Option<usize> {
        self.rows[self.scroll.min(self.rows.len())..]
            .iter()
            .find_map(Row::file)
    }

    /// Move to the next (`d` > 0) or previous file header.
    pub fn next_file(&mut self, d: isize) {
        let heads: Vec<usize> = (0..self.rows.len())
            .filter(|&i| matches!(self.rows[i], Row::File(_)))
            .collect();
        self.goto_among(&heads, d, "file");
    }

    /// Move to the next or previous hunk header.
    pub fn next_hunk(&mut self, d: isize) {
        let heads: Vec<usize> = (0..self.rows.len())
            .filter(|&i| matches!(self.rows[i], Row::Hunk(..)))
            .collect();
        self.goto_among(&heads, d, "hunk");
    }

    fn goto_among(&mut self, heads: &[usize], d: isize, what: &str) {
        let s = self.scroll;
        let pick = if d > 0 {
            heads.iter().copied().find(|&i| i > s)
        } else {
            heads.iter().rev().copied().find(|&i| i < s)
        };
        match pick {
            Some(i) => self.scroll = i.min(self.max_scroll()),
            None => {
                self.flash = Some(format!(
                    "no {} {what}",
                    if d > 0 { "next" } else { "previous" }
                ))
            }
        }
        if self.scroll != s {
            self.flash = None;
        }
    }

    /// Fold or unfold the file at the top; its header goes to the top.
    pub fn toggle_fold(&mut self) {
        let Some(f) = self.cur_file() else {
            return;
        };
        if !self.collapsed.remove(&f) {
            self.collapsed.insert(f);
        }
        self.rows = layout(&self.doc, &self.collapsed, self.split_on);
        self.scroll = self
            .rows
            .iter()
            .position(|r| *r == Row::File(f))
            .unwrap_or(0);
        self.clamp();
    }

    /// Ask for the split view (or unified); says so when too narrow.
    pub fn toggle_split(&mut self) {
        self.split = !self.split;
        self.flash = Some(if self.split && self.w < SPLIT_MIN {
            format!("split view needs {SPLIT_MIN} columns: showing unified")
        } else if self.split {
            "split view".into()
        } else {
            "unified view".into()
        });
        let on = self.split && self.w >= SPLIT_MIN;
        if on != self.split_on {
            self.split_on = on;
            self.relayout();
        }
    }

    /// Jump the view to file `f`'s header.
    pub fn goto_file(&mut self, f: usize) {
        if let Some(i) = self.rows.iter().position(|r| *r == Row::File(f)) {
            self.scroll = i.min(self.max_scroll());
        }
    }

    /// The shared diff keys. Surfaces handle quit/back themselves.
    pub fn on_key(&mut self, k: KeyEvent) -> Outcome {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(sel) = self.jump {
            let n = self.doc.files.len();
            match k.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    self.jump = Some((sel + 1).min(n.saturating_sub(1)))
                }
                KeyCode::Char('k') | KeyCode::Up => self.jump = Some(sel.saturating_sub(1)),
                KeyCode::Char('g') | KeyCode::Home => self.jump = Some(0),
                KeyCode::Char('G') | KeyCode::End => self.jump = Some(n.saturating_sub(1)),
                KeyCode::Enter | KeyCode::Char('l') => {
                    self.jump = None;
                    self.goto_file(sel);
                }
                KeyCode::Esc | KeyCode::Char('f') | KeyCode::Char('q') => self.jump = None,
                _ => {}
            }
            return Outcome::Handled;
        }
        if let Some(o) = self.review_key(k) {
            return o;
        }
        let page = self.h.saturating_sub(1).max(1) as isize;
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::Char('d') if ctrl => self.scroll_by(page / 2),
            KeyCode::Char('u') if ctrl => self.scroll_by(-page / 2),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp | KeyCode::Char('b') => self.scroll_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => self.scroll = self.max_scroll(),
            KeyCode::Left => self.hscroll = self.hscroll.saturating_sub(8),
            KeyCode::Right => self.hscroll += 8,
            KeyCode::Char(']') => self.next_file(1),
            KeyCode::Char('[') => self.next_file(-1),
            KeyCode::Char('n') => self.next_hunk(1),
            KeyCode::Char('N') => self.next_hunk(-1),
            KeyCode::Enter => self.toggle_fold(),
            KeyCode::Char('s') => self.toggle_split(),
            KeyCode::Char('f') => {
                if self.doc.files.is_empty() {
                    self.flash = Some("no files".into());
                } else {
                    self.jump = Some(self.cur_file().unwrap_or(0));
                }
            }
            _ => return Outcome::Ignored,
        }
        Outcome::Handled
    }

    /// Hints for the current state: the jump list's, or [`HINTS`] plus
    /// the surface's own `extra`.
    pub fn hints(&self, extra: &[Hint]) -> Vec<Hint> {
        if self.jump.is_some() {
            return bar(JUMP_KEYS, false);
        }
        if let Some(v) = self.review_hints() {
            return v;
        }
        let mut v = bar(KEYS, false);
        if let Some(r) = &self.review {
            v.extend(bar(crate::review::REVIEW_KEYS, true));
            if !r.queue.is_empty() {
                v.extend(bar(crate::review::QUEUE_KEYS, true));
            }
        }
        v.extend_from_slice(extra);
        v
    }

    /// `file 2/5 · hunk 1/3 · split` for a status line.
    pub fn status(&self) -> String {
        let mut parts = vec![];
        let n = self.doc.files.len();
        if let Some(f) = self.cur_file() {
            parts.push(format!("file {}/{n}", f + 1));
            let hunks = self.doc.files[f].hunks();
            let cur = self.rows[..=self.scroll.min(self.rows.len().saturating_sub(1))]
                .iter()
                .rev()
                .find_map(|r| match r {
                    Row::Hunk(rf, h) if *rf == f => Some(*h),
                    Row::File(_) => Some(usize::MAX),
                    _ => None,
                });
            match cur {
                Some(h) if h != usize::MAX && hunks > 0 => {
                    parts.push(format!("hunk {}/{hunks}", h + 1))
                }
                _ if hunks == 1 => parts.push("1 hunk".into()),
                _ if hunks > 0 => parts.push(format!("{hunks} hunks")),
                _ => {}
            }
        }
        parts.push(if self.split_on { "split" } else { "unified" }.into());
        if self.split && !self.split_on {
            parts.push(format!("split needs {SPLIT_MIN} cols"));
        }
        if self.hscroll > 0 {
            parts.push(format!("col {}", self.hscroll + 1));
        }
        parts.extend(self.review_status());
        parts.join(" · ")
    }

    /// The visible body rows (pure; also used by tests): a pinned header of
    /// the file at the top when its own header has scrolled off.
    pub fn view_rows(&self) -> Vec<Line<'static>> {
        let (w, h) = (self.w, self.h);
        if self.rows.is_empty() {
            return vec![Line::raw(""), Line::styled("  no changes", dim())];
        }
        let mut out = Vec::with_capacity(h);
        let top = self.rows.get(self.scroll).copied();
        if let (Some(t), true) = (top, h > 1) {
            if let (Some(f), false) = (t.file(), matches!(t, Row::File(_))) {
                out.push(file_bar(&self.doc.files[f], w, false));
            }
        }
        for (i, r) in self.rows.iter().enumerate().skip(self.scroll) {
            if out.len() >= h {
                break;
            }
            let folded = matches!(r, Row::File(f) if self.collapsed.contains(f));
            let line = render_row(&self.doc, *r, w, self.hscroll, folded);
            out.push(self.paint_selection(i, line));
        }
        out
    }

    /// Draw the body into `r`, and the jump list over it when open.
    pub fn draw(&self, f: &mut Frame, r: Rect) {
        self.body.set(r);
        f.render_widget(Paragraph::new(self.view_rows()), r);
        if let Some(sel) = self.jump {
            self.draw_jump(f, r, sel);
        }
        self.draw_review(f, r);
    }

    fn draw_jump(&self, f: &mut Frame, area: Rect, sel: usize) {
        let n = self.doc.files.len();
        let w = 72.min(area.width.saturating_sub(4)).max(10);
        let h = (n as u16 + 2).min(area.height.saturating_sub(2)).max(3);
        let r = crate::draw::centered(area, w, h);
        f.render_widget(Clear, r);
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(accent())
            .title(Span::styled(
                format!(" files · {n} "),
                Style::new().add_modifier(Modifier::BOLD),
            ));
        let inner = block.inner(r);
        f.render_widget(block, r);
        let iw = inner.width as usize;
        let ih = inner.height as usize;
        let start = sel.saturating_sub(ih.saturating_sub(1));
        let mut lines = Vec::new();
        for (i, file) in self.doc.files.iter().enumerate().skip(start).take(ih) {
            let letter = if file.badges.contains(&"new") {
                ("A", Color::Green)
            } else if file.badges.contains(&"deleted") {
                ("D", Color::Red)
            } else if file.badges.contains(&"renamed") {
                ("R", Color::Yellow)
            } else {
                ("M", Color::Yellow)
            };
            let right: Spans = vec![
                Span::styled(format!(" +{}", file.added), Style::new().fg(Color::Green)),
                Span::styled(format!(" −{} ", file.removed), Style::new().fg(Color::Red)),
            ];
            let left: Spans = vec![
                Span::styled(
                    format!(" {} ", letter.0),
                    Style::new().fg(letter.1).add_modifier(Modifier::BOLD),
                ),
                Span::raw(file.path.clone()),
            ];
            let rw = width(&right);
            let mut spans = fill(
                truncate(left, iw.saturating_sub(rw)),
                iw.saturating_sub(rw),
                Style::new(),
            );
            spans.extend(right);
            let mut l = Line::from(clip(spans, iw));
            if i == sel {
                l = l.patch_style(Style::new().bg(Color::DarkGray));
            }
            lines.push(l);
        }
        f.render_widget(Paragraph::new(lines), inner);
    }
}

/// The rows of a full-screen diff page: title, body, status, hints.
fn page_areas(area: Rect) -> [Rect; 4] {
    use ratatui::layout::{Constraint, Layout};
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area)
}

/// Size `dv` for a page in `area` (call before [`draw_page`]). The hint
/// bar is always one row, so `_extra` (the page's own hints) no longer
/// changes the size; it stays for callers that pass the same hints to both.
pub fn prepare_page(dv: &mut DiffView, area: Rect, _extra: &[Hint]) {
    let [_, body, _, _] = page_areas(area);
    dv.prepare(body.width as usize, body.height as usize);
}

/// A full-screen page for one diff: a title row, the body, a status row,
/// the hint bar. `title` is drawn as given; `extra` hints follow the
/// shared ones. [`prepare_page`] sizes the view first.
pub fn draw_page(f: &mut Frame, area: Rect, dv: &DiffView, title: Line<'static>, extra: &[Hint]) {
    let [head, body, status, foot] = page_areas(area);
    f.render_widget(Paragraph::new(title), head);
    dv.draw(f, body);
    let mut st: Spans = vec![Span::styled(format!(" {}", dv.status()), dim())];
    if let Some(m) = &dv.flash {
        let used = width(&st) + str_width(m) + 1;
        if used < area.width as usize {
            st.push(Span::raw(" ".repeat(area.width as usize - used)));
        } else {
            st.push(Span::raw("  "));
        }
        st.push(Span::styled(m.clone(), Style::new().fg(Color::Yellow)));
    }
    f.render_widget(
        Paragraph::new(Line::from(clip(st, area.width as usize))),
        status,
    );
    f.render_widget(
        Paragraph::new(crate::hints::hint_bar(&dv.hints(extra), area.width)),
        foot,
    );
}

/// The title row of a diff page: `label` as a chip, then `text`, then the
/// totals.
pub fn page_title(label: &str, text: &str, doc: &DiffDoc, w: usize) -> Line<'static> {
    let right: Spans = vec![
        Span::styled(format!("  {} files", doc.files.len()), dim()),
        Span::styled(format!("  +{}", doc.added()), Style::new().fg(Color::Green)),
        Span::styled(format!(" −{} ", doc.removed()), Style::new().fg(Color::Red)),
    ];
    let mut left: Spans = vec![
        Span::styled(
            format!(" {label} "),
            Style::new()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    left.push(Span::styled(
        text.to_string(),
        Style::new().add_modifier(Modifier::BOLD),
    ));
    let rw = width(&right);
    let mut spans = truncate(left, w.saturating_sub(rw));
    spans.extend(right);
    Line::from(clip(spans, w))
}

/// Run a full-screen viewer for `text` until `q`/Esc (`jonggrang diff`).
pub fn run(label: &str, title: &str, text: &str) -> anyhow::Result<()> {
    run_review(label, title, text, None)
}

/// [`run`], with review on when `review` gives the task and the sink.
pub fn run_review(
    label: &str,
    title: &str,
    text: &str,
    review: Option<(Option<String>, crate::review::ReviewSink)>,
) -> anyhow::Result<()> {
    use ratatui::crossterm::event::{self, Event, KeyEventKind};
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        anyhow::bail!("the diff viewer needs a terminal");
    }
    let mut dv = DiffView::parse(text);
    if let Some((task, sink)) = review {
        dv.enable_review(task, sink);
    }
    let mut term = ratatui::init();
    let _ = ratatui::crossterm::execute!(
        std::io::stdout(),
        ratatui::crossterm::event::EnableMouseCapture
    );
    const EXTRA: &[Hint] = &[("q", "quit", "quit")];
    let res = (|| -> anyhow::Result<()> {
        loop {
            let size = term.size()?;
            prepare_page(&mut dv, Rect::new(0, 0, size.width, size.height), EXTRA);
            term.draw(|f| {
                let a = f.area();
                let t = page_title(label, title, &dv.doc, a.width as usize);
                draw_page(f, a, &dv, t, EXTRA);
            })?;
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    if ctrl && k.code == KeyCode::Char('c') {
                        return Ok(());
                    }
                    if !dv.captures_keys() && matches!(k.code, KeyCode::Char('q') | KeyCode::Esc) {
                        return Ok(());
                    }
                    dv.flash = None;
                    dv.on_key(k);
                }
                Event::Mouse(m) => {
                    dv.on_mouse(m);
                }
                _ => {}
            }
        }
    })();
    let _ = ratatui::crossterm::execute!(
        std::io::stdout(),
        ratatui::crossterm::event::DisableMouseCapture
    );
    ratatui::restore();
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    const DIFF: &str = "commit 1234abcd
Author: A <a@example.com>

    make it count

diff --git a/src/count.rs b/src/count.rs
index 1111111..2222222 100644
--- a/src/count.rs
+++ b/src/count.rs
@@ -1,7 +1,8 @@ mod count
 use std::io;
 
-fn count(items: &[u32]) -> usize {
-    items.len()
+fn count(items: &[u64]) -> usize {
+    let n = items.len();
+    n
 }
 
 fn main() {
@@ -20,3 +21,3 @@ fn main() {
     let v = vec![1, 2, 3];
-    println!(\"{}\", count(&v));
+    println!(\"total: {}\", count(&v));
 }
\\ No newline at end of file
diff --git a/notes.md b/notes.md
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/notes.md
@@ -0,0 +1,2 @@
+# Notes
+first line
diff --git a/old_name.py b/new_name.py
similarity index 90%
rename from old_name.py
rename to new_name.py
index 4444444..5555555 100644
--- a/old_name.py
+++ b/new_name.py
@@ -1,3 +1,3 @@
 def f():
-    return 1
+    return 2
 
diff --git a/logo.png b/logo.png
index 6666666..7777777 100644
Binary files a/logo.png and b/logo.png differ
";

    fn render(dv: &mut DiffView, w: u16, h: u16) -> String {
        let extra: &[Hint] = &[("q", "quit", "quit")];
        prepare_page(dv, Rect::new(0, 0, w, h), extra);
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| {
            let a = f.area();
            let title = page_title("DIFF", "t1 · make it count", &dv.doc, a.width as usize);
            draw_page(f, a, dv, title, extra);
        })
        .unwrap();
        let buf = t.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..h {
            let mut line = String::new();
            for x in 0..w {
                line.push_str(buf[(x, y)].symbol());
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    fn snapshot(name: &str, got: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/snapshots")
            .join(format!("{name}.txt"));
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
            std::fs::write(&path, got).unwrap();
            return;
        }
        let want = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            got, want,
            "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
        );
    }

    fn key(dv: &mut DiffView, c: KeyCode) {
        dv.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }

    #[test]
    fn word_diff_marks_the_changed_words() {
        let (a, b) = word_diff("let x = foo(1);", "let x = bar(1);").unwrap();
        assert_eq!(a, vec![(8, 11)]);
        assert_eq!(b, vec![(8, 11)]);
        // An insertion leaves the old side unmarked.
        let (a, b) = word_diff("println!(\"{}\", n);", "println!(\"total: {}\", n);").unwrap();
        assert!(a.is_empty(), "{a:?}");
        assert_eq!(b, vec![(10, 17)]);
        // Two changed words joined by a kept space are one range.
        let (_, b) = word_diff("a b c d e f", "a X Y d e f").unwrap();
        assert_eq!(b, vec![(2, 5)]);
        // Identical lines: nothing to mark.
        assert_eq!(word_diff("same", "same"), Some((vec![], vec![])));
        // Unicode counts characters, not bytes.
        let (a, b) = word_diff("héllo wörld", "héllo world").unwrap();
        assert_eq!((a, b), (vec![(6, 11)], vec![(6, 11)]));
    }

    #[test]
    fn word_diff_gives_up_on_unrelated_lines() {
        assert!(word_diff("fn count(items) {", "struct Totally { different }").is_none());
        assert!(word_diff("", "").is_none());
        let long = "x ".repeat(WORD_LINE_MAX);
        assert!(word_diff(&long, "x").is_none());
    }

    #[test]
    fn parses_files_badges_and_counts() {
        let mut doc = DiffDoc::parse(DIFF);
        doc.highlight_file(0);
        assert_eq!(doc.preamble[0], "commit 1234abcd");
        let paths: Vec<&str> = doc.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["src/count.rs", "notes.md", "new_name.py", "logo.png"]
        );
        let f = &doc.files[0];
        assert_eq!((f.added, f.removed, f.hunks()), (4, 3, 2));
        assert!(f.badges.is_empty());
        assert_eq!(doc.files[1].badges, ["new"]);
        assert_eq!(doc.files[2].badges, ["renamed"]);
        assert_eq!(doc.files[2].old_path.as_deref(), Some("old_name.py"));
        assert_eq!(doc.files[3].badges, ["binary"]);
        assert_eq!(doc.files[3].notes, ["binary file not shown"]);
        // Line numbers: old 3 / new 3 for the first change pair.
        assert_eq!(f.nums[0][2], (Some(3), None));
        assert_eq!(f.nums[0][4], (None, Some(3)));
        // The word diff pairs `u32` with `u64`.
        assert!(!f.words[0][2].is_empty());
        // Highlighted by the Rust syntax.
        assert!(f.hl[0][2].as_ref().is_some_and(|s| s.len() > 1));
        assert_eq!((doc.added(), doc.removed()), (7, 4));
    }

    #[test]
    fn a_wrong_hunk_count_does_not_swallow_the_next_file() {
        let text = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,5 +1,5 @@\n-x\n+y\ndiff --git a/b b/b\nnew file mode 100644\n--- /dev/null\n+++ b/b\n@@ -0,0 +1 @@\n+b\n";
        let doc = DiffDoc::parse(text);
        assert_eq!(doc.files.len(), 2);
        assert!(doc.files[0].notes.is_empty(), "{:?}", doc.files[0].notes);
        assert_eq!(doc.files[1].badges, ["new"]);
    }

    #[test]
    fn parses_headerless_task_diffs() {
        let text = "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n x\n---y\n+++y\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1 @@\n+b\nuntouched under lease: c.txt\n--- a/c.txt\n+++ b/c.txt\n@@ -1 +1 @@\n-c\n+C\nnew file e.txt (empty)\n";
        let doc = DiffDoc::parse(text);
        let paths: Vec<&str> = doc.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "b.txt", "c.txt", "e.txt"]);
        // `---y` / `+++y` are a removed and an added line, not headers.
        assert_eq!((doc.files[0].removed, doc.files[0].added), (1, 1));
        assert_eq!(doc.files[1].badges, ["new"]);
        assert_eq!(doc.files[2].badges, ["untouched"]);
        assert_eq!(doc.files[3].notes, ["empty file"]);
    }

    #[test]
    fn split_rows_pair_removed_with_added() {
        let doc = DiffDoc::parse(DIFF);
        let rows = layout(&doc, &BTreeSet::new(), true);
        assert!(rows.contains(&Row::Pair(0, 0, Some(2), Some(4))));
        assert!(rows.contains(&Row::Pair(0, 0, Some(3), Some(5))));
        assert!(rows.contains(&Row::Pair(0, 0, None, Some(6))));
        // The no-newline marker gets a full-width row.
        assert!(rows.contains(&Row::Line(0, 1, 4)));
        let unified = layout(&doc, &BTreeSet::new(), false);
        assert!(unified.len() > rows.len());
        // A folded file shows its header only.
        let folded = layout(&doc, &[0].into(), false);
        assert!(!folded.iter().any(|r| matches!(r, Row::Hunk(0, _))));
    }

    #[test]
    fn colors_lines_and_changed_words() {
        let doc = DiffDoc::parse(DIFF);
        let rows = layout(&doc, &BTreeSet::new(), false);
        let i = rows.iter().position(|r| *r == Row::Line(0, 0, 4)).unwrap();
        let l = render_row(&doc, rows[i], 100, 0, false);
        let bgs: Vec<Option<Color>> = l.spans.iter().map(|s| s.style.bg).collect();
        assert!(bgs.contains(&Some(ADD_BG)), "{l:?}");
        assert!(bgs.contains(&Some(ADD_WORD)), "{l:?}");
        assert!(bgs.contains(&Some(ADD_GUTTER)), "{l:?}");
        assert_eq!(crate::text::width(&l.spans), 100);
        let i = rows.iter().position(|r| *r == Row::Line(0, 0, 2)).unwrap();
        let l = render_row(&doc, rows[i], 100, 0, false);
        assert!(
            l.spans.iter().any(|s| s.style.bg == Some(DEL_WORD)),
            "{l:?}"
        );
    }

    #[test]
    fn snapshots_unified_and_split() {
        for w in [100u16, 160] {
            let mut dv = DiffView::parse(DIFF);
            let out = render(&mut dv, w, 44);
            snapshot(&format!("diffview_unified_{w}"), &out);
            assert!(
                out.contains("src/count.rs") && out.contains("+4 −3"),
                "{out}"
            );
            key(&mut dv, KeyCode::Char('s'));
            let out = render(&mut dv, w, 44);
            snapshot(&format!("diffview_split_{w}"), &out);
            assert!(dv.split_on, "split at {w}");
            assert!(out.contains("│"), "{out}");
        }
        // Too narrow: split falls back to unified and says so.
        let mut dv = DiffView::parse(DIFF);
        key(&mut dv, KeyCode::Char('s'));
        let out = render(&mut dv, 80, 30);
        assert!(!dv.split_on);
        assert!(out.contains("split needs 100 cols"), "{out}");
    }

    #[test]
    fn keys_move_between_files_and_hunks() {
        let mut dv = DiffView::parse(DIFF);
        render(&mut dv, 100, 12);
        key(&mut dv, KeyCode::Char(']'));
        assert_eq!(dv.rows[dv.scroll], Row::File(0));
        key(&mut dv, KeyCode::Char(']'));
        assert_eq!(dv.rows[dv.scroll], Row::File(1));
        key(&mut dv, KeyCode::Char('['));
        assert_eq!(dv.rows[dv.scroll], Row::File(0));
        key(&mut dv, KeyCode::Char('n'));
        assert_eq!(dv.rows[dv.scroll], Row::Hunk(0, 0));
        key(&mut dv, KeyCode::Char('n'));
        assert_eq!(dv.rows[dv.scroll], Row::Hunk(0, 1));
        assert!(dv.status().contains("hunk 2/2"), "{}", dv.status());
        // Scrolled inside the file: its header stays pinned on top.
        key(&mut dv, KeyCode::Char('j'));
        let out = render(&mut dv, 100, 12);
        assert!(
            out.lines().nth(1).unwrap().contains("src/count.rs"),
            "{out}"
        );
        // Enter folds the file at the top, again unfolds it.
        key(&mut dv, KeyCode::Enter);
        assert!(dv.collapsed.contains(&0));
        assert_eq!(dv.rows[dv.scroll], Row::File(0));
        assert!(render(&mut dv, 100, 12).contains("▸ src/count.rs"));
        key(&mut dv, KeyCode::Enter);
        assert!(dv.collapsed.is_empty());
        // f opens the jump list; Enter jumps to the file.
        key(&mut dv, KeyCode::Char('f'));
        assert_eq!(dv.jump, Some(0));
        key(&mut dv, KeyCode::Char('j'));
        key(&mut dv, KeyCode::Char('j'));
        let out = render(&mut dv, 100, 20);
        assert!(out.contains("files · 4"), "{out}");
        key(&mut dv, KeyCode::Enter);
        assert_eq!(dv.jump, None);
        assert_eq!(dv.cur_file(), Some(2));
    }

    #[test]
    fn split_toggle_keeps_the_place() {
        let mut dv = DiffView::parse(DIFF);
        render(&mut dv, 160, 12);
        key(&mut dv, KeyCode::Char('n'));
        key(&mut dv, KeyCode::Char('n'));
        assert_eq!(dv.rows[dv.scroll], Row::Hunk(0, 1));
        key(&mut dv, KeyCode::Char('s'));
        assert_eq!(dv.rows[dv.scroll], Row::Hunk(0, 1));
        key(&mut dv, KeyCode::Char('s'));
        assert_eq!(dv.rows[dv.scroll], Row::Hunk(0, 1));
    }
}
