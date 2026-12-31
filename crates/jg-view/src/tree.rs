//! The file tree: lazily listed directories (respecting .gitignore unless
//! `show_all`), flattened into visible rows.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub expanded: bool,
}

fn walker(dir: &Path, show_all: bool) -> ignore::WalkBuilder {
    let mut b = ignore::WalkBuilder::new(dir);
    let respect = !show_all;
    b.hidden(respect)
        .ignore(respect)
        .git_ignore(respect)
        .git_global(respect)
        .git_exclude(respect)
        .parents(respect)
        .follow_links(false)
        .filter_entry(|e| e.file_name() != ".git");
    b
}

/// Children of `dir`: folders first, then files, case-insensitive by name.
pub fn list_dir(dir: &Path, show_all: bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = walker(dir, show_all)
        .max_depth(Some(1))
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.depth() == 1)
        .map(|e| {
            let path = e.path().to_path_buf();
            Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                is_dir: path.is_dir(),
                path,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// Every file under `root` (relative paths), for the fuzzy finder.
pub fn all_files(root: &Path, show_all: bool, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for e in walker(root, show_all).build().filter_map(Result::ok) {
        if e.file_type().is_some_and(|t| t.is_file() || t.is_symlink()) {
            if let Ok(rel) = e.path().strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out.sort();
    out
}

pub struct Tree {
    pub root: PathBuf,
    pub show_all: bool,
    pub expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, Vec<Entry>>,
    pub rows: Vec<Row>,
    pub sel: usize,
    pub scroll: usize,
}

impl Tree {
    pub fn new(root: &Path, show_all: bool) -> Self {
        let mut t = Tree {
            root: root.to_path_buf(),
            show_all,
            expanded: HashSet::new(),
            cache: HashMap::new(),
            rows: Vec::new(),
            sel: 0,
            scroll: 0,
        };
        t.rebuild();
        t
    }

    fn children(&mut self, dir: &Path) -> Vec<Entry> {
        if let Some(c) = self.cache.get(dir) {
            return c.clone();
        }
        let c = list_dir(dir, self.show_all);
        self.cache.insert(dir.to_path_buf(), c.clone());
        c
    }

    /// Recompute the visible rows, keeping the selected path when it is
    /// still visible.
    pub fn rebuild(&mut self) {
        let keep = self.selected().map(|r| r.path.clone());
        let mut rows = Vec::new();
        // Depth-first, preserving order: expand children in reverse onto a stack.
        let mut out_stack: Vec<Row> = Vec::new();
        let root = self.root.clone();
        for e in self.children(&root).into_iter().rev() {
            out_stack.push(Row {
                expanded: false,
                depth: 0,
                path: e.path,
                name: e.name,
                is_dir: e.is_dir,
            });
        }
        while let Some(mut r) = out_stack.pop() {
            if r.is_dir && self.expanded.contains(&r.path) {
                r.expanded = true;
                let kids = self.children(&r.path.clone());
                for e in kids.into_iter().rev() {
                    out_stack.push(Row {
                        expanded: false,
                        depth: r.depth + 1,
                        path: e.path,
                        name: e.name,
                        is_dir: e.is_dir,
                    });
                }
            }
            rows.push(r);
        }
        self.rows = rows;
        if let Some(p) = keep {
            if let Some(i) = self.rows.iter().position(|r| r.path == p) {
                self.sel = i;
            }
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    /// Forget cached listings (files changed on disk) and rebuild.
    pub fn refresh(&mut self) {
        self.cache.clear();
        self.expanded.retain(|p| p.is_dir());
        self.rebuild();
    }

    pub fn set_show_all(&mut self, on: bool) {
        self.show_all = on;
        self.refresh();
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    /// Expand or collapse the selected folder.
    pub fn toggle(&mut self) {
        if let Some(r) = self.selected().cloned() {
            if r.is_dir {
                if !self.expanded.remove(&r.path) {
                    self.expanded.insert(r.path);
                }
                self.rebuild();
            }
        }
    }

    pub fn expand(&mut self) {
        if let Some(r) = self.selected().cloned() {
            if r.is_dir && self.expanded.insert(r.path) {
                self.rebuild();
            }
        }
    }

    /// Collapse the selected folder, or go to the parent row.
    pub fn collapse_or_parent(&mut self) {
        let Some(r) = self.selected().cloned() else {
            return;
        };
        if r.is_dir && self.expanded.remove(&r.path) {
            self.rebuild();
            return;
        }
        if let Some(parent) = r.path.parent() {
            if let Some(i) = self.rows.iter().position(|x| x.path == parent) {
                self.sel = i;
            }
        }
    }

    /// Expand every ancestor of `path` and select it (when it is listed).
    pub fn reveal(&mut self, path: &Path) -> bool {
        // The root is canonical (app.rs); a path spelled through a symlink
        // (macOS /var → /private/var) is compared as its canonical form.
        let canon;
        let path = if path.starts_with(&self.root) {
            path
        } else {
            match path.canonicalize() {
                Ok(p) if p.starts_with(&self.root) => {
                    canon = p;
                    canon.as_path()
                }
                _ => return false,
            }
        };
        for a in path.ancestors().skip(1) {
            if a == self.root || !a.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(a.to_path_buf());
        }
        self.rebuild();
        if let Some(i) = self.rows.iter().position(|r| r.path == path) {
            self.sel = i;
            true
        } else {
            false
        }
    }

    pub fn move_by(&mut self, d: isize) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        self.sel = (self.sel as isize + d).clamp(0, n as isize - 1) as usize;
    }

    /// Keep the selection inside a window of `h` rows.
    pub fn follow(&mut self, h: usize) {
        let h = h.max(1);
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + h {
            self.scroll = self.sel + 1 - h;
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::process::Command::new("git")
            .arg("-C")
            .arg(r)
            .args(["init", "-q"])
            .status()
            .unwrap();
        std::fs::create_dir_all(r.join("src/inner")).unwrap();
        std::fs::create_dir_all(r.join("target")).unwrap();
        std::fs::write(r.join(".gitignore"), "target/\n").unwrap();
        std::fs::write(r.join("src/inner/deep.rs"), "").unwrap();
        std::fs::write(r.join("src/Main.rs"), "").unwrap();
        std::fs::write(r.join("b.md"), "").unwrap();
        std::fs::write(r.join("a.txt"), "").unwrap();
        std::fs::write(r.join("target/x"), "").unwrap();
        d
    }

    fn names(t: &Tree) -> Vec<String> {
        t.rows
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.name))
            .collect()
    }

    #[test]
    fn lists_lazily_and_respects_gitignore() {
        let d = fixture();
        let mut t = Tree::new(d.path(), false);
        assert_eq!(names(&t), ["src", "a.txt", "b.md"]);
        t.toggle();
        assert_eq!(names(&t), ["src", "  inner", "  Main.rs", "a.txt", "b.md"]);
        assert!(t.reveal(&d.path().join("src/inner/deep.rs")));
        assert_eq!(t.selected().unwrap().name, "deep.rs");
        t.collapse_or_parent();
        assert_eq!(t.selected().unwrap().name, "inner");
        t.collapse_or_parent();
        assert_eq!(
            names(&t)[1..3],
            ["  inner".to_string(), "  Main.rs".to_string()]
        );
        t.set_show_all(true);
        assert!(names(&t).contains(&"target".to_string()));
        assert!(names(&t).contains(&".gitignore".to_string()));
        assert!(!names(&t).contains(&".git".to_string()));
        let files = all_files(d.path(), false, 100);
        assert_eq!(files, ["a.txt", "b.md", "src/Main.rs", "src/inner/deep.rs"]);
    }

    /// macOS temp dirs live under /var, a symlink to /private/var: the tree
    /// root is canonical, so a path spelled through the link must still reveal.
    #[cfg(unix)]
    #[test]
    fn reveal_follows_a_symlinked_spelling_of_the_root() {
        let d = fixture();
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("via");
        std::os::unix::fs::symlink(d.path(), &link).unwrap();
        let mut t = Tree::new(&d.path().canonicalize().unwrap(), false);
        assert!(t.reveal(&link.join("src/inner/deep.rs")));
        assert_eq!(t.selected().unwrap().name, "deep.rs");
        assert!(!t.reveal(&links.path().join("elsewhere.rs")));
    }
}
