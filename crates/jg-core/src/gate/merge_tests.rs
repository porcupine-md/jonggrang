use super::*;
use std::path::Path;
use std::process::Command;

fn sh(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(root: &Path, p: &str, s: &str) {
    std::fs::write(root.join(p), s).unwrap();
}

/// A repo on `main` with a conflicting branch `other` merged in: `a.txt`
/// conflicts, `b.txt` comes cleanly from `other`.
fn conflicted() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    sh(r, &["init", "-q", "-b", "main"]);
    sh(r, &["config", "user.name", "t"]);
    sh(r, &["config", "user.email", "t@t"]);
    write(r, ".gitignore", ".jonggrang/\n");
    write(r, "a.txt", "base\n");
    write(r, "c.txt", "c\n");
    sh(r, &["add", "-A"]);
    sh(r, &["commit", "-q", "-m", "init"]);
    sh(r, &["checkout", "-q", "-b", "other"]);
    write(r, "a.txt", "theirs\n");
    write(r, "b.txt", "new from other\n");
    sh(r, &["add", "-A"]);
    sh(r, &["commit", "-q", "-m", "other"]);
    sh(r, &["checkout", "-q", "main"]);
    write(r, "a.txt", "ours\n");
    sh(r, &["commit", "-q", "-am", "ours"]);
    sh(r, &["merge", "-q", "other"]);
    assert!(merge_in_progress(r));
    d
}

fn lease_a(p: &str) -> bool {
    p == "a.txt"
}

#[test]
fn resolved_merge_commits_with_two_parents() {
    let d = conflicted();
    let r = d.path();
    write(r, "a.txt", "resolved\n");
    // An unstaged change outside the lease stays unstaged and uncommitted.
    write(r, "c.txt", "dirty\n");
    let sha = commit_merge(r, &["a.txt".into()], &lease_a, "t1: merge")
        .unwrap()
        .unwrap();
    assert!(!merge_in_progress(r));
    let parents = sh(r, &["rev-list", "--parents", "-n1", &sha]);
    assert_eq!(parents.split(' ').count(), 3, "{parents}");
    assert_eq!(sh(r, &["log", "-1", "--format=%s"]), "t1: merge");
    assert_eq!(sh(r, &["show", "HEAD:a.txt"]), "resolved");
    assert_eq!(sh(r, &["show", "HEAD:b.txt"]), "new from other");
    assert_eq!(sh(r, &["show", "HEAD:c.txt"]), "c");
    assert_eq!(sh(r, &["status", "--porcelain"]), "M c.txt");
}

#[test]
fn staged_change_outside_lease_refuses() {
    let d = conflicted();
    let r = d.path();
    write(r, "a.txt", "resolved\n");
    sh(r, &["add", "a.txt"]);
    write(r, "c.txt", "someone else's\n");
    sh(r, &["add", "c.txt"]);
    let e = commit_merge(r, &["a.txt".into()], &lease_a, "t1: merge").unwrap_err();
    let msg = e.to_string();
    assert!(msg.contains("c.txt") && msg.contains("outside"), "{msg}");
    assert!(!msg.contains("b.txt"), "{msg}");
    // Nothing committed, nothing unstaged: the resolution is still staged.
    assert!(merge_in_progress(r));
    let staged = sh(r, &["diff", "--cached", "--name-only"]);
    assert!(
        staged.contains("a.txt") && staged.contains("c.txt"),
        "{staged}"
    );
}

#[test]
fn unresolved_conflict_refuses() {
    let d = conflicted();
    let r = d.path();
    let e = commit_merge(r, &["b.txt".into()], &|p| p == "b.txt", "t1").unwrap_err();
    assert!(e.to_string().contains("unmerged: a.txt"), "{e}");
    assert!(merge_in_progress(r));
}

#[test]
fn no_merge_is_not_in_progress() {
    let d = tempfile::tempdir().unwrap();
    sh(d.path(), &["init", "-q"]);
    assert!(!merge_in_progress(d.path()));
}
