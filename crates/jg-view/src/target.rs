//! `path[:LINE[:COL]]` arguments, as editors and compilers print them.
use std::path::{Path, PathBuf};

/// A file (or directory) to open, with an optional 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub line: Option<usize>,
}

/// Split a trailing `:LINE` or `:LINE:COL` off `s` (no filesystem access).
pub fn split_line_suffix(s: &str) -> (&str, Option<usize>) {
    let num = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let mut parts = s.rsplitn(3, ':');
    let last = parts.next().unwrap_or_default();
    let mid = parts.next();
    let rest = parts.next();
    match (rest, mid) {
        (Some(p), Some(l)) if num(l) && num(last) && !p.is_empty() => (p, l.parse().ok()),
        _ => match mid {
            Some(_) if num(last) => {
                let p = &s[..s.len() - last.len() - 1];
                if p.is_empty() {
                    (s, None)
                } else {
                    (p, last.parse().ok())
                }
            }
            _ => (s, None),
        },
    }
}

/// Resolve `s` against `cwd`: an existing path wins as written (a file may
/// really be called `a:1`), else a `:LINE[:COL]` suffix is split off.
pub fn parse_target(s: &str, cwd: &Path) -> Target {
    let s = s.trim();
    let abs = |p: &str| {
        let p = Path::new(p);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        }
    };
    let whole = abs(s);
    if whole.exists() {
        return Target {
            path: whole,
            line: None,
        };
    }
    let (p, line) = split_line_suffix(s);
    Target {
        path: normalize(&abs(p)),
        line: line.filter(|l| *l > 0),
    }
}

/// Lexically drop `.` and resolve `..` (no symlink lookup).
pub fn normalize(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        assert_eq!(split_line_suffix("a.rs"), ("a.rs", None));
        assert_eq!(split_line_suffix("a.rs:42"), ("a.rs", Some(42)));
        assert_eq!(split_line_suffix("src/a.rs:42:7"), ("src/a.rs", Some(42)));
        assert_eq!(split_line_suffix("a.rs:x"), ("a.rs:x", None));
        assert_eq!(split_line_suffix(":42"), (":42", None));
        assert_eq!(split_line_suffix("C:42:x"), ("C:42:x", None));
        assert_eq!(split_line_suffix("a.rs:"), ("a.rs:", None));
    }

    #[test]
    fn existing_path_wins() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("odd:3"), "x").unwrap();
        std::fs::write(d.path().join("b.py"), "x").unwrap();
        let t = parse_target("odd:3", d.path());
        assert_eq!((t.path, t.line), (d.path().join("odd:3"), None));
        let t = parse_target("./b.py:12", d.path());
        assert_eq!((t.path, t.line), (d.path().join("b.py"), Some(12)));
        let t = parse_target("/x/../y/z.rs:0", d.path());
        assert_eq!((t.path, t.line), (PathBuf::from("/y/z.rs"), None));
    }
}
