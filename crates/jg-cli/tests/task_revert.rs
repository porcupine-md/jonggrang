//! `jonggrang task revert <id>`: revert a done task's commits into one
//! commit, refuse dirty files, warn about later tasks, abort on conflict.
#![cfg(target_os = "linux")]
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// `jonggrang args` in `root` as a human (no agent).
fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn must(o: Output, what: &str) -> Output {
    assert!(o.status.success(), "{what}: {}", text(&o));
    o
}

fn git(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A git project with jonggrang set up and one commit.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@example.invalid"]);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    git(root, &["add", ".gitignore"]);
    git(root, &["commit", "-q", "-m", "init"]);
    must(run(root, &["up", "--no-start"]), "up");
    d
}

/// Add task `id` with `deps`.
fn add_task(root: &Path, id: &str, deps: &str) {
    let mut args = vec![
        "task", "add", "--id", id, "--title", "T", "--paths", "src/**", "--accept", "true",
    ];
    if !deps.is_empty() {
        args.extend(["--deps", deps]);
    }
    must(run(root, &args), "task add");
}

/// One commit of task `id` writing `files` (path, content).
fn commit(root: &Path, id: &str, files: &[(&str, &str)]) {
    for (f, c) in files {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, c).unwrap();
        git(root, &["add", f]);
    }
    let msg = format!("{id}: T\n\nJonggrang-Task: {id}\nJonggrang-Agent: w1");
    git(root, &["commit", "-q", "-m", &msg]);
}

fn set_done(root: &Path, id: &str) {
    let db = rusqlite::Connection::open(root.join(".jonggrang/state.db")).unwrap();
    db.execute("UPDATE tasks SET status = 'done' WHERE id = ?1", [id])
        .unwrap();
}

fn task(root: &Path, id: &str) -> serde_json::Value {
    let o = must(run(root, &["--json", "task", "get", id]), "task get");
    serde_json::from_slice(&o.stdout).unwrap()
}

fn status(root: &Path, id: &str) -> String {
    let v = task(root, id);
    let t = if v.get("task").is_some() {
        &v["task"]
    } else {
        &v
    };
    t["status"].as_str().unwrap_or_default().to_string()
}

fn read(root: &Path, f: &str) -> Option<String> {
    std::fs::read_to_string(root.join(f)).ok()
}

fn head(root: &Path) -> String {
    git(root, &["rev-parse", "HEAD"])
}

#[test]
fn reverts_a_single_commit_task() {
    let d = project();
    let root = d.path();
    add_task(root, "t1", "");
    commit(root, "t1", &[("src/a.rs", "a\n")]);
    set_done(root, "t1");

    let o = must(run(root, &["task", "revert", "t1"]), "revert");
    assert!(text(&o).contains("t1 reverted"), "{}", text(&o));
    assert_eq!(read(root, "src/a.rs"), None);
    let msg = git(root, &["log", "-1", "--format=%B"]);
    assert!(msg.starts_with("revert t1: T"), "{msg}");
    assert!(msg.contains("Jonggrang-Reverts: t1"), "{msg}");
    assert!(msg.contains("Co-authored-by: "), "{msg}");
    assert!(!msg.contains("Jonggrang-Task:"), "{msg}");
    assert_eq!(status(root, "t1"), "cancelled");
    assert!(task(root, "t1").to_string().contains("reverted"));

    // Not done any more: a second revert is refused.
    let o = run(root, &["task", "revert", "t1"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("only a done task"), "{}", text(&o));
}

#[test]
fn reverts_a_two_commit_task_into_one_commit() {
    let d = project();
    let root = d.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/keep.rs"), "old\n").unwrap();
    git(root, &["add", "src/keep.rs"]);
    git(root, &["commit", "-q", "-m", "base"]);
    add_task(root, "t1", "");
    commit(root, "t1", &[("src/a.rs", "1\n"), ("src/keep.rs", "new\n")]);
    commit(root, "t1", &[("src/a.rs", "2\n"), ("src/b.rs", "b\n")]);
    set_done(root, "t1");
    let before: usize = git(root, &["rev-list", "--count", "HEAD"]).parse().unwrap();

    let o = must(
        run(root, &["--json", "task", "revert", "t1", "--dry-run"]),
        "dry run",
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["commits"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(
        v["files"],
        serde_json::json!(["src/a.rs", "src/b.rs", "src/keep.rs"])
    );
    assert_eq!(read(root, "src/a.rs").as_deref(), Some("2\n"), "dry run");

    must(run(root, &["task", "revert", "t1"]), "revert");
    let after: usize = git(root, &["rev-list", "--count", "HEAD"]).parse().unwrap();
    assert_eq!(after, before + 1, "one revert commit");
    assert_eq!(read(root, "src/a.rs"), None);
    assert_eq!(read(root, "src/b.rs"), None);
    assert_eq!(read(root, "src/keep.rs").as_deref(), Some("old\n"));
    assert_eq!(git(root, &["status", "--porcelain", "--", "src"]), "");
}

#[test]
fn refuses_when_touched_files_are_dirty() {
    let d = project();
    let root = d.path();
    add_task(root, "t1", "");
    commit(root, "t1", &[("src/a.rs", "a\n")]);
    set_done(root, "t1");
    std::fs::write(root.join("src/a.rs"), "local edit\n").unwrap();
    let h = head(root);

    let o = run(root, &["task", "revert", "t1", "--yes"]);
    assert!(!o.status.success());
    let t = text(&o);
    assert!(
        t.contains("uncommitted changes") && t.contains("src/a.rs"),
        "{t}"
    );
    assert_eq!(head(root), h);
    assert_eq!(read(root, "src/a.rs").as_deref(), Some("local edit\n"));
    assert_eq!(status(root, "t1"), "done");
}

#[test]
fn warns_about_later_tasks_and_needs_yes() {
    let d = project();
    let root = d.path();
    add_task(root, "t1", "");
    add_task(root, "t2", "t1");
    add_task(root, "t3", "");
    commit(root, "t1", &[("src/a.rs", "a\n"), ("src/c.rs", "c\n")]);
    set_done(root, "t1");
    commit(root, "t2", &[("src/b.rs", "b\n")]);
    set_done(root, "t2");
    commit(root, "t3", &[("src/c.rs", "c3\n")]);
    set_done(root, "t3");

    let o = must(run(root, &["task", "revert", "t1", "--dry-run"]), "dry run");
    let t = text(&o);
    assert!(t.contains("t2") && t.contains("depends on t1"), "{t}");
    assert!(t.contains("t3") && t.contains("touched src/c.rs"), "{t}");

    // No terminal to ask on: refused without --yes, nothing changed.
    let h = head(root);
    let o = run(root, &["task", "revert", "t1"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("--yes"), "{}", text(&o));
    assert_eq!(head(root), h);
    assert_eq!(status(root, "t1"), "done");
}

#[test]
fn a_conflict_aborts_and_leaves_the_tree_as_it_was() {
    let d = project();
    let root = d.path();
    add_task(root, "t1", "");
    add_task(root, "t2", "");
    commit(root, "t1", &[("src/a.rs", "one\n")]);
    set_done(root, "t1");
    commit(root, "t2", &[("src/a.rs", "two\n")]);
    set_done(root, "t2");
    // Someone else's uncommitted work elsewhere must survive.
    std::fs::write(root.join("notes.txt"), "mine\n").unwrap();
    let h = head(root);

    let o = run(root, &["task", "revert", "t1", "--yes"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("conflicts"), "{}", text(&o));
    assert_eq!(head(root), h);
    assert_eq!(read(root, "src/a.rs").as_deref(), Some("two\n"));
    assert_eq!(read(root, "notes.txt").as_deref(), Some("mine\n"));
    assert_eq!(git(root, &["status", "--porcelain", "--", "src"]), "");
    assert!(!root.join(".git/REVERT_HEAD").exists());
    assert!(!root.join(".git/sequencer").exists());
    assert_eq!(status(root, "t1"), "done");
}
