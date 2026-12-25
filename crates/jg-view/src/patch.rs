//! One file's unified diff split into hunks, and patches built from one hunk
//! (or some of its lines) for `git apply`.
//!
//! Lines are kept byte-exact (a `\r` before the `\n` stays), so CRLF files
//! round-trip; `\ No newline at end of file` markers follow the line they
//! belong to. Hunks keep their context lines, so a patch anchors itself
//! without `--unidiff-zero`.
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    /// Text after the closing `@@` (function context), with its space.
    pub section: String,
    /// Body lines, raw: first char ` `, `+`, `-` or `\`.
    pub lines: Vec<String>,
    /// Index of the `@@` line in [`FileDiff::raw`].
    pub at: usize,
}

impl Hunk {
    /// Indexes of the `+`/`-` lines (what line mode can pick).
    pub fn changes(&self) -> Vec<usize> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with('+') || l.starts_with('-'))
            .map(|(i, _)| i)
            .collect()
    }
}

/// One file's diff (`git diff [--cached] -- <path>`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// Every line of the diff, raw (no `\n`).
    pub raw: Vec<String>,
    /// Lines before the first hunk.
    pub header: Vec<String>,
    pub hunks: Vec<Hunk>,
    pub new_file: bool,
    pub deleted: bool,
    pub renamed: bool,
    pub binary: bool,
}

/// Split on `\n` only (a `\r` stays part of its line).
pub fn raw_lines(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text.split('\n').map(String::from).collect();
    if v.last().is_some_and(String::is_empty) {
        v.pop();
    }
    v
}

/// `@@ -a[,b] +c[,d] @@ section` → (a, b, c, d, section).
pub(crate) fn parse_at(l: &str) -> Option<(usize, usize, usize, usize, String)> {
    let rest = l.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let (ranges, section) = (&rest[..end], &rest[end + 3..]);
    let (old, new) = ranges.split_once(" +")?;
    let range = |s: &str| -> Option<(usize, usize)> {
        match s.split_once(',') {
            Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (a, b) = range(old)?;
    let (c, d) = range(new)?;
    Some((a, b, c, d, section.to_string()))
}

impl FileDiff {
    pub fn parse(text: &str) -> FileDiff {
        let raw = raw_lines(text);
        let mut fd = FileDiff::default();
        let mut cur: Option<Hunk> = None;
        for (i, l) in raw.iter().enumerate() {
            if let Some((a, b, c, d, s)) = parse_at(l) {
                if let Some(h) = cur.take() {
                    fd.hunks.push(h);
                }
                cur = Some(Hunk {
                    old_start: a,
                    old_len: b,
                    new_start: c,
                    new_len: d,
                    section: s,
                    lines: vec![],
                    at: i,
                });
                continue;
            }
            match &mut cur {
                Some(h)
                    if matches!(l.chars().next(), Some(' ' | '+' | '-' | '\\')) || l.is_empty() =>
                {
                    // An empty line inside a hunk is an empty context line
                    // whose leading space some tools strip.
                    h.lines
                        .push(if l.is_empty() { " ".into() } else { l.clone() });
                }
                Some(_) => {
                    // Not hunk content: a second file's header (never with
                    // a pathspec of one file) or noise; stop the hunk.
                    if let Some(h) = cur.take() {
                        fd.hunks.push(h);
                    }
                    fd.header.push(l.clone());
                }
                None => {
                    if l.starts_with("new file mode") {
                        fd.new_file = true;
                    } else if l.starts_with("deleted file mode") {
                        fd.deleted = true;
                    } else if l.starts_with("rename from") || l.starts_with("copy from") {
                        fd.renamed = true;
                    } else if l.starts_with("Binary files") || l.starts_with("GIT binary patch") {
                        fd.binary = true;
                    }
                    fd.header.push(l.clone());
                }
            }
        }
        if let Some(h) = cur.take() {
            fd.hunks.push(h);
        }
        fd.raw = raw;
        fd
    }

    /// Why this file can only be staged as a whole, if so.
    pub fn whole_file_only(&self) -> Option<&'static str> {
        if self.binary {
            Some("binary file")
        } else if self.new_file {
            Some("new file")
        } else if self.deleted {
            Some("deleted file")
        } else if self.renamed {
            Some("renamed file")
        } else if self.hunks.is_empty() {
            Some("no hunks")
        } else {
            None
        }
    }

    /// The header lines `git apply` needs: `diff --git`, `---`, `+++`.
    fn patch_header(&self) -> String {
        let mut s = String::new();
        for l in &self.header {
            if l.starts_with("diff --git ") || l.starts_with("--- ") || l.starts_with("+++ ") {
                s.push_str(l);
                s.push('\n');
            }
        }
        s
    }

    /// A patch with hunk `h` alone. `picked` (indexes into the hunk's lines)
    /// keeps only those `+`/`-` lines; the others become context or vanish
    /// so the patch still applies: forward (`reverse` false: stage, the
    /// patch's old side is the target) an unpicked `-` stays as context and
    /// an unpicked `+` is dropped; reverse (unstage / discard, the new side
    /// is the target) the other way round. `None` if nothing is left.
    pub fn hunk_patch(
        &self,
        h: usize,
        picked: Option<&BTreeSet<usize>>,
        reverse: bool,
    ) -> Option<String> {
        let hunk = self.hunks.get(h)?;
        let mut body: Vec<String> = Vec::new();
        let mut kept_prev = false;
        let mut changes = 0;
        for (i, l) in hunk.lines.iter().enumerate() {
            let first = l.chars().next().unwrap_or(' ');
            let take = picked.is_none_or(|p| p.contains(&i));
            let out: Option<String> = match first {
                '\\' => kept_prev.then(|| l.clone()),
                ' ' => Some(l.clone()),
                '-' if take => Some(l.clone()),
                '+' if take => Some(l.clone()),
                '-' if !reverse => Some(format!(" {}", &l[1..])),
                '+' if reverse => Some(format!(" {}", &l[1..])),
                _ => None,
            };
            if first != '\\' {
                kept_prev = out.is_some();
                if out.as_ref().is_some_and(|o| o.starts_with(['+', '-'])) {
                    changes += 1;
                }
            }
            if let Some(o) = out {
                body.push(o);
            }
        }
        if changes == 0 {
            return None;
        }
        let count = |c: char| {
            body.iter()
                .filter(|l| l.starts_with(' ') || l.starts_with(c))
                .count()
        };
        let (ol, nl) = (count('-'), count('+'));
        // Start of the side `git apply` does not check, derived from the
        // one it does (a zero-length range names the line before it).
        let shift = |from_len: usize, to_len: usize, start: usize| -> usize {
            match (from_len, to_len) {
                (0, n) if n > 0 => start + 1,
                (n, 0) if n > 0 => start.saturating_sub(1),
                _ => start,
            }
        };
        let (os, ns) = if reverse {
            (shift(nl, ol, hunk.new_start), hunk.new_start)
        } else {
            (hunk.old_start, shift(ol, nl, hunk.old_start))
        };
        let mut s = self.patch_header();
        s.push_str(&format!("@@ -{os},{ol} +{ns},{nl} @@{}\n", hunk.section));
        for l in body {
            s.push_str(&l);
            s.push('\n');
        }
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "diff --git a/f.txt b/f.txt\nindex 1..2 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,4 +1,4 @@ fn x\n a\n-b\n+B\n c\n d\n@@ -10,3 +10,4 @@\n j\n k\n+new\n l\n";

    #[test]
    fn parses_hunks() {
        let fd = FileDiff::parse(D);
        assert_eq!(fd.hunks.len(), 2);
        assert_eq!(fd.hunks[0].section, " fn x");
        assert_eq!(fd.hunks[0].at, 4);
        assert_eq!(fd.hunks[1].new_len, 4);
        assert_eq!(fd.hunks[0].changes(), vec![1, 2]);
        assert!(fd.whole_file_only().is_none());
        let n = FileDiff::parse(
            "diff --git a/x b/x\nnew file mode 100644\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+x\n",
        );
        assert_eq!(n.whole_file_only(), Some("new file"));
        let b =
            FileDiff::parse("diff --git a/x b/x\nindex 1..2\nBinary files a/x and b/x differ\n");
        assert_eq!(b.whole_file_only(), Some("binary file"));
    }

    #[test]
    fn hunk_patch_whole_and_lines() {
        let fd = FileDiff::parse(D);
        let p = fd.hunk_patch(1, None, false).unwrap();
        assert_eq!(
            p,
            "diff --git a/f.txt b/f.txt\n--- a/f.txt\n+++ b/f.txt\n@@ -10,3 +10,4 @@\n j\n k\n+new\n l\n"
        );
        // Only the `-b` line, forward: `+B` is dropped.
        let pick: BTreeSet<usize> = [1].into();
        let p = fd.hunk_patch(0, Some(&pick), false).unwrap();
        assert!(p.ends_with("@@ -1,4 +1,3 @@ fn x\n a\n-b\n c\n d\n"), "{p}");
        // Only `+B`, reverse: `-b` is dropped, `+B` stays.
        let pick: BTreeSet<usize> = [2].into();
        let p = fd.hunk_patch(0, Some(&pick), true).unwrap();
        assert!(p.ends_with("@@ -1,3 +1,4 @@ fn x\n a\n+B\n c\n d\n"), "{p}");
        // Only `-b`, reverse: `+B` becomes context.
        let pick: BTreeSet<usize> = [1].into();
        let p = fd.hunk_patch(0, Some(&pick), true).unwrap();
        assert!(
            p.ends_with("@@ -1,5 +1,4 @@ fn x\n a\n-b\n B\n c\n d\n"),
            "{p}"
        );
        assert!(fd.hunk_patch(0, Some(&BTreeSet::new()), false).is_none());
    }

    #[test]
    fn keeps_cr_and_no_newline_markers() {
        let d = "diff --git a/w b/w\n--- a/w\n+++ b/w\n@@ -1,2 +1,2 @@\n a\r\n-b\r\n+c\r\n@@ -5 +5 @@\n-x\n\\ No newline at end of file\n+y\n\\ No newline at end of file\n";
        let fd = FileDiff::parse(d);
        assert_eq!(fd.hunks[0].lines[1], "-b\r");
        let p = fd.hunk_patch(0, None, false).unwrap();
        assert!(p.contains("-b\r\n+c\r\n"));
        // `-x` alone, forward: `+y` is dropped together with its marker.
        let p = fd.hunk_patch(1, Some(&[0].into()), false).unwrap();
        assert!(
            p.ends_with("@@ -5,1 +4,0 @@\n-x\n\\ No newline at end of file\n"),
            "{p}"
        );
    }
}
