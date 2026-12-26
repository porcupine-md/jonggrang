//! Task size hints: does a new task look too big for one agent context?
//!
//! `task add` and the MCP `task_add` call [`size_warnings`] and show the lead
//! what it returns. They never refuse a task because of it.

use std::path::Path;

/// A lease glob matching more files than this is "broad".
pub const MAX_GLOB_FILES: usize = 40;
/// More distinct lease globs than this is "many paths".
pub const MAX_PATHS: usize = 8;
/// A goal longer than this (in characters) …
pub const MAX_GOAL_CHARS: usize = 2500;
/// … that lists at least this many parts is "many independent parts".
pub const MIN_GOAL_PARTS: usize = 5;

/// Files that mark the root of a crate or package.
const MANIFESTS: &[&str] = &["Cargo.toml", "package.json", "pyproject.toml", "go.mod"];

/// The reasons a task with these lease globs and goal looks too big for one
/// context, one line each; empty when it looks fine. `root` is the project
/// root: the file count uses git's tracked and untracked (not ignored) files,
/// and is skipped outside a git work tree.
pub fn size_warnings(root: &Path, paths: &[String], goal: &str) -> Vec<String> {
    let files = project_files(root);
    size_warnings_in(root, &files, paths, goal)
}

/// [`size_warnings`] over a given file list (root-relative paths).
pub fn size_warnings_in(
    root: &Path,
    files: &[String],
    paths: &[String],
    goal: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    let globs: Vec<String> = {
        let mut v: Vec<String> = paths
            .iter()
            .map(|p| crate::glob::normalize(p))
            .filter(|p| !p.is_empty())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    for g in &globs {
        if let Some(what) = whole_package(root, g) {
            out.push(format!("lease `{g}` covers {what}"));
            continue;
        }
        if let Ok(m) = crate::glob::matcher(g) {
            // A fully literal glob also covers everything below it.
            let dir = format!("{}/", g.trim_end_matches('/'));
            let literal = !g.contains(['*', '?', '[', '{']);
            let n = files
                .iter()
                .filter(|f| m.is_match(f.as_str()) || (literal && f.starts_with(&dir)))
                .count();
            if n > MAX_GLOB_FILES {
                out.push(format!(
                    "lease `{g}` matches {n} files (more than {MAX_GLOB_FILES})"
                ));
            }
        }
    }
    if globs.len() > MAX_PATHS {
        out.push(format!(
            "{} lease globs (more than {MAX_PATHS})",
            globs.len()
        ));
    }
    let chars = goal.chars().count();
    let parts = goal_parts(goal);
    if chars > MAX_GOAL_CHARS && parts >= MIN_GOAL_PARTS && !docs_only(&globs) {
        out.push(format!(
            "goal is {chars} characters (more than {MAX_GOAL_CHARS}) and lists {parts} parts"
        ));
    }
    out
}

/// The warning text for `task add` / `task_add`, or None when `reasons` is
/// empty.
pub fn warning_text(task: &str, reasons: &[String]) -> Option<String> {
    if reasons.is_empty() {
        return None;
    }
    Some(format!(
        "⚠ task {task} may be too big for one context: {}. It was added anyway; \
         consider splitting it into smaller tasks (one concern each, narrow leases) \
         or let its assignee task_split it.",
        reasons.join("; ")
    ))
}

/// `"the whole crate `x`"` when `glob` is `<dir>/**` (or `**`, `*`-only)
/// and `<dir>` holds a crate or package manifest; `"the whole project"` for a
/// root-wide glob.
fn whole_package(root: &Path, glob: &str) -> Option<String> {
    let base = glob
        .strip_suffix("/**/*")
        .or_else(|| glob.strip_suffix("/**"))
        .or_else(|| glob.strip_suffix("/*"))
        .unwrap_or(glob);
    if matches!(base, "**" | "**/*" | "*" | "") || glob == "**" {
        return Some("the whole project".into());
    }
    if base == glob && glob.contains(['*', '?', '[', '{']) {
        return None;
    }
    if base.contains(['*', '?', '[', '{']) {
        return None;
    }
    let dir = root.join(base);
    if !dir.is_dir() {
        return None;
    }
    // `<crate>/*` only covers the top level, which is narrow enough.
    if glob.ends_with("/*") && !glob.ends_with("/**/*") {
        return None;
    }
    MANIFESTS
        .iter()
        .any(|m| dir.join(m).is_file())
        .then(|| format!("the whole crate/package `{base}`"))
}

/// How many list items (`- x`, `* x`, `1. x`, `1) x`) or inline `(1)`,
/// `(2)` markers the goal has.
fn goal_parts(goal: &str) -> usize {
    let mut n = 0;
    for line in goal.lines() {
        let l = line.trim_start();
        let digits = l.chars().take_while(|c| c.is_ascii_digit()).count();
        if l.starts_with("- ")
            || l.starts_with("* ")
            || (digits > 0 && (l[digits..].starts_with(". ") || l[digits..].starts_with(") ")))
        {
            n += 1;
        }
    }
    let inline = (1..=50)
        .take_while(|i| goal.contains(&format!("({i})")))
        .count();
    n.max(inline)
}

/// Every glob is documentation (`docs/…`, `*.md`): long goals are fine there.
fn docs_only(globs: &[String]) -> bool {
    !globs.is_empty()
        && globs
            .iter()
            .all(|g| g.starts_with("docs/") || g == "docs" || g.ends_with(".md"))
}

/// Root-relative files git tracks or sees as untracked and not ignored.
/// Empty outside a git work tree.
pub fn project_files(root: &Path) -> Vec<String> {
    let Ok(o) = crate::gate::git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    ) else {
        return Vec::new();
    };
    if !o.status.success() {
        return Vec::new();
    }
    let mut v: Vec<String> = o
        .stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(n: usize, dir: &str) -> Vec<String> {
        (0..n).map(|i| format!("{dir}/f{i}.rs")).collect()
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn small_task_is_fine() {
        let d = tempfile::tempdir().unwrap();
        let f = files(10, "src");
        assert!(size_warnings_in(d.path(), &f, &s(&["src/a.rs", "src/b/**"]), "short").is_empty());
    }

    #[test]
    fn whole_crate_glob_warns() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("crates/x/src")).unwrap();
        std::fs::write(d.path().join("crates/x/Cargo.toml"), "").unwrap();
        let w = size_warnings_in(d.path(), &[], &s(&["crates/x/**"]), "");
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("whole crate/package `crates/x`"), "{w:?}");
        // A sub-folder of the crate is fine.
        assert!(size_warnings_in(d.path(), &[], &s(&["crates/x/src/**"]), "").is_empty());
        // So is the literal crate dir itself (it covers everything below).
        let w = size_warnings_in(d.path(), &[], &s(&["crates/x"]), "");
        assert_eq!(w.len(), 1, "{w:?}");
        let w = size_warnings_in(d.path(), &[], &s(&["**"]), "");
        assert!(w[0].contains("whole project"), "{w:?}");
    }

    #[test]
    fn broad_glob_warns_with_count() {
        let d = tempfile::tempdir().unwrap();
        let mut f = files(41, "src/big");
        f.extend(files(5, "src/small"));
        let w = size_warnings_in(d.path(), &f, &s(&["src/big/**", "src/small/**"]), "");
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("`src/big/**` matches 41 files"), "{w:?}");
        // A literal directory counts what is below it.
        let w = size_warnings_in(d.path(), &f, &s(&["src/big"]), "");
        assert!(w[0].contains("41 files"), "{w:?}");
        assert!(size_warnings_in(d.path(), &files(40, "a"), &s(&["a/**"]), "").is_empty());
    }

    #[test]
    fn many_paths_warn() {
        let d = tempfile::tempdir().unwrap();
        let p: Vec<String> = (0..9).map(|i| format!("src/f{i}.rs")).collect();
        let w = size_warnings_in(d.path(), &[], &p, "");
        assert_eq!(w, vec!["9 lease globs (more than 8)".to_string()]);
        // Duplicates count once.
        let mut p8: Vec<String> = p[..8].to_vec();
        p8.push("./src/f0.rs".into());
        assert!(size_warnings_in(d.path(), &[], &p8, "").is_empty());
    }

    #[test]
    fn long_goal_with_many_parts_warns_unless_docs() {
        let d = tempfile::tempdir().unwrap();
        let filler = "x".repeat(MAX_GOAL_CHARS);
        let listed = format!("{filler}\n- a\n- b\n* c\n1. d\n2) e\n");
        let w = size_warnings_in(d.path(), &[], &s(&["src/a.rs"]), &listed);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("lists 5 parts"), "{w:?}");
        // Long but one part: fine.
        assert!(size_warnings_in(d.path(), &[], &s(&["src/a.rs"]), &filler).is_empty());
        // Short with many parts: fine.
        assert!(
            size_warnings_in(d.path(), &[], &s(&["src/a.rs"]), "- a\n- b\n- c\n- d\n- e")
                .is_empty()
        );
        // Inline (1) … (5) markers count too.
        let inline = format!("{filler} (1) a (2) b (3) c (4) d (5) e");
        assert_eq!(
            size_warnings_in(d.path(), &[], &s(&["src/a.rs"]), &inline).len(),
            1
        );
        // Docs-only tasks may have long goals.
        assert!(size_warnings_in(d.path(), &[], &s(&["docs/**", "README.md"]), &listed).is_empty());
    }

    #[test]
    fn warning_text_names_reasons_and_task_split() {
        assert!(warning_text("t1", &[]).is_none());
        let t = warning_text("t1", &s(&["a", "b"])).unwrap();
        assert!(
            t.contains("task t1") && t.contains("a; b") && t.contains("task_split"),
            "{t}"
        );
    }
}
