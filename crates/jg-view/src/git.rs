//! Git, read-only: `status --porcelain -z`, `diff HEAD` per file, gutter
//! marks from `-U0` hunks. Every call uses `--no-optional-locks` so the
//! viewer never contends with agents committing in the same repository.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Git's id of the empty tree: the base when the repository has no commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Per-file status, as shown in the tree and the diffs list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    Modified,
    Added,
    Untracked,
    Deleted,
}

impl Mark {
    pub fn letter(self) -> char {
        match self {
            Mark::Modified => 'M',
            Mark::Added => 'A',
            Mark::Untracked => 'U',
            Mark::Deleted => 'D',
        }
    }

    /// Two marks under one folder: equal stays, mixed is "modified".
    pub fn merge(self, other: Mark) -> Mark {
        if self == other {
            self
        } else {
            Mark::Modified
        }
    }
}

/// Parse `git status --porcelain=v1 -z` into (path, mark); paths are
/// relative to the repository top. Ignored entries (`!!`) are skipped; a
/// rename or copy keeps its new path (the old one follows as an extra field).
pub fn parse_status(z: &[u8]) -> Vec<(String, Mark)> {
    let mut out = Vec::new();
    let mut fields = z.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(f) = fields.next() {
        if f.len() < 4 {
            continue;
        }
        let (x, y) = (f[0], f[1]);
        let path = String::from_utf8_lossy(&f[3..]).into_owned();
        if matches!(x, b'R' | b'C') {
            fields.next();
        }
        let mark = match (x, y) {
            (b'!', b'!') => continue,
            (b'?', b'?') => Mark::Untracked,
            (b'D', _) | (_, b'D') => Mark::Deleted,
            (b'A' | b'R' | b'C', _) => Mark::Added,
            _ => Mark::Modified,
        };
        out.push((path, mark));
    }
    out
}

/// What a gutter cell shows for one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gutter {
    Added,
    Modified,
    /// Lines were removed right after this one.
    Deleted,
}

/// Gutter marks (1-based new-file line → mark) from a `-U0` unified diff.
pub fn parse_hunks(diff: &str) -> BTreeMap<usize, Gutter> {
    let mut out = BTreeMap::new();
    for l in diff.lines().filter(|l| l.starts_with("@@ ")) {
        let mut it = l.split_whitespace().skip(1);
        let (Some(old), Some(new)) = (it.next(), it.next()) else {
            continue;
        };
        let range = |s: &str| -> Option<(usize, usize)> {
            let s = &s[1..];
            let mut p = s.splitn(2, ',');
            let start = p.next()?.parse().ok()?;
            let len = p.next().map_or(Some(1), |n| n.parse().ok())?;
            Some((start, len))
        };
        let (Some((_, olen)), Some((ns, nlen))) = (range(old), range(new)) else {
            continue;
        };
        if nlen == 0 {
            out.entry(ns.max(1)).or_insert(Gutter::Deleted);
            continue;
        }
        let g = if olen == 0 {
            Gutter::Added
        } else {
            Gutter::Modified
        };
        for n in ns..ns + nlen {
            out.insert(n, g);
        }
    }
    out
}

/// A unified diff that adds every line of `text` (untracked files).
pub fn added_diff(rel: &str, text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut s = format!(
        "diff --git a/{rel} b/{rel}\nnew file (untracked)\n--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for l in lines {
        s.push('+');
        s.push_str(l);
        s.push('\n');
    }
    s
}

/// A repository the viewer reads from.
#[derive(Debug, Clone)]
pub struct Repo {
    pub top: PathBuf,
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("--no-optional-locks").arg("-C").arg(dir);
    c.env("GIT_PAGER", "cat").env("LC_ALL", "C");
    c.stdin(std::process::Stdio::null());
    c.stderr(std::process::Stdio::null());
    c
}

impl Repo {
    /// The repository containing `dir`, if git knows one.
    pub fn discover(dir: &Path) -> Option<Repo> {
        let o = git(dir)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .ok()?;
        if !o.status.success() {
            return None;
        }
        let top = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (!top.is_empty()).then(|| Repo {
            top: PathBuf::from(top),
        })
    }

    /// Current branch name (or short commit when detached).
    pub fn branch(&self) -> Option<String> {
        let o = git(&self.top)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok()?;
        let b = String::from_utf8_lossy(&o.stdout).trim().to_string();
        (o.status.success() && !b.is_empty()).then_some(b)
    }

    /// Changed files: absolute path → mark.
    pub fn status(&self) -> HashMap<PathBuf, Mark> {
        let Ok(o) = git(&self.top)
            .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
            .output()
        else {
            return HashMap::new();
        };
        parse_status(&o.stdout)
            .into_iter()
            .map(|(p, m)| (self.top.join(p), m))
            .collect()
    }

    fn base(&self) -> &'static str {
        let ok = git(&self.top)
            .args(["rev-parse", "--verify", "-q", "HEAD"])
            .output()
            .is_ok_and(|o| o.status.success());
        if ok {
            "HEAD"
        } else {
            EMPTY_TREE
        }
    }

    /// `git diff <HEAD> -- path` (working tree vs HEAD), `context` lines.
    pub fn diff(&self, path: &Path, context: usize) -> String {
        let o = git(&self.top)
            .args(["diff", "--no-color", "--no-ext-diff", "--no-renames"])
            .arg(format!("-U{context}"))
            .arg(self.base())
            .arg("--")
            .arg(path)
            .output();
        match o {
            Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
            Err(_) => String::new(),
        }
    }
}

/// Folder marks: every ancestor of a changed file (up to, not including,
/// `root`) gets the merged mark of what changed below it.
pub fn folder_marks(status: &HashMap<PathBuf, Mark>, root: &Path) -> HashMap<PathBuf, Mark> {
    let mut out: HashMap<PathBuf, Mark> = HashMap::new();
    for (p, m) in status {
        for a in p.ancestors().skip(1) {
            if a == root || !a.starts_with(root) {
                break;
            }
            out.entry(a.to_path_buf())
                .and_modify(|x| *x = x.merge(*m))
                .or_insert(*m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_records() {
        let z = b" M src/a.rs\0A  new.rs\0?? notes/todo.md\0 D gone.rs\0R  b.rs\0old b.rs\0!! target/\0MM both.rs\0UU conflict.rs\0";
        let s = parse_status(z);
        assert_eq!(
            s,
            vec![
                ("src/a.rs".into(), Mark::Modified),
                ("new.rs".into(), Mark::Added),
                ("notes/todo.md".into(), Mark::Untracked),
                ("gone.rs".into(), Mark::Deleted),
                ("b.rs".into(), Mark::Added),
                ("both.rs".into(), Mark::Modified),
                ("conflict.rs".into(), Mark::Modified),
            ]
        );
        assert!(parse_status(b"").is_empty());
    }

    #[test]
    fn hunks_to_gutter() {
        let d = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3 +3 @@\n-a\n+b\n@@ -10,0 +11,2 @@\n+c\n+d\n@@ -20,2 +21,0 @@\n-e\n-f\n@@ -1,2 +0,0 @@\n";
        let g = parse_hunks(d);
        assert_eq!(g.get(&3), Some(&Gutter::Modified));
        assert_eq!(g.get(&11), Some(&Gutter::Added));
        assert_eq!(g.get(&12), Some(&Gutter::Added));
        assert_eq!(g.get(&21), Some(&Gutter::Deleted));
        assert_eq!(g.get(&1), Some(&Gutter::Deleted));
        assert_eq!(g.len(), 5);
    }

    #[test]
    fn folders_merge_marks() {
        let root = Path::new("/r");
        let st: HashMap<PathBuf, Mark> = [
            ("/r/src/a/x.rs", Mark::Added),
            ("/r/src/a/y.rs", Mark::Added),
            ("/r/src/b.rs", Mark::Deleted),
        ]
        .into_iter()
        .map(|(p, m)| (PathBuf::from(p), m))
        .collect();
        let f = folder_marks(&st, root);
        assert_eq!(f[Path::new("/r/src/a")], Mark::Added);
        assert_eq!(f[Path::new("/r/src")], Mark::Modified);
        assert!(!f.contains_key(root));
    }

    #[test]
    fn real_repo_status_and_diff() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let run = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(r)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q"]);
        std::fs::write(r.join("a.txt"), "1\n2\n3\n").unwrap();
        let repo = Repo::discover(r).unwrap();
        // No commit yet: the diff is against the empty tree.
        run(&["add", "a.txt"]);
        assert!(repo.diff(&r.join("a.txt"), 0).contains("+3"));
        run(&["commit", "-qm", "init"]);
        std::fs::write(r.join("a.txt"), "1\ntwo\n3\n4\n").unwrap();
        std::fs::write(r.join("b.txt"), "new\n").unwrap();
        let st = repo.status();
        let top = repo.top.clone();
        assert_eq!(st[&top.join("a.txt")], Mark::Modified);
        assert_eq!(st[&top.join("b.txt")], Mark::Untracked);
        let g = parse_hunks(&repo.diff(&top.join("a.txt"), 0));
        assert_eq!(g.get(&2), Some(&Gutter::Modified));
        assert_eq!(g.get(&4), Some(&Gutter::Added));
    }
}
