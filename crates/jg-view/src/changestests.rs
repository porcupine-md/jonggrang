//! The Changes view: task commits from git, live refresh, the board's
//! request file, and the Uncommitted view's empty state.
use crate::app::{App, Focus, Mode, Opts, Show};
use crate::changes::Entry;
use crate::tests::{app, fixture, git, key, render, snapshot, LIB_RS};
use ratatui::crossterm::event::KeyCode;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Commit everything in `r` as a jonggrang task commit at `date`.
fn task_commit(r: &Path, task: &str, title: &str, agent: &str, date: &str) {
    git(r, &["add", "-A"]);
    let mut c = Command::new("git");
    c.arg("-C").arg(r).args([
        "commit",
        "-qm",
        &format!("{task}: {title}"),
        "-m",
        &format!("Jonggrang-Task: {task}\nJonggrang-Agent: {agent}"),
    ]);
    for (k, v) in [
        ("GIT_AUTHOR_NAME", "t"),
        ("GIT_AUTHOR_EMAIL", "t@t"),
        ("GIT_COMMITTER_NAME", "t"),
        ("GIT_COMMITTER_EMAIL", "t@t"),
        ("GIT_AUTHOR_DATE", date),
        ("GIT_COMMITTER_DATE", date),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ] {
        c.env(k, v);
    }
    assert!(c.status().unwrap().success(), "commit {task}");
}

/// `demo/` with the fixture's changes committed as two task commits and a
/// plain commit between them; the tree is clean.
fn task_fixture() -> (tempfile::TempDir, PathBuf) {
    let (t, r) = fixture();
    task_commit(
        &r,
        "fix-main",
        "Print ok before exit",
        "worker-2",
        "2026-12-01T10:00:00Z",
    );
    std::fs::write(r.join("notes.txt"), "plain\n").unwrap();
    git(&r, &["add", "-A"]);
    git(&r, &["commit", "-qm", "chore: notes"]);
    std::fs::write(
        r.join("src/lib.rs"),
        LIB_RS.replace("a + b", "a.wrapping_add(b)"),
    )
    .unwrap();
    task_commit(&r, "t9", "Wrapping add", "worker-1", "2026-12-01T11:00:00Z");
    (t, r)
}

fn changes_app(root: &Path, select_file: Option<PathBuf>) -> App {
    let mut a = App::new(Opts {
        root: root.to_path_buf(),
        target: None,
        diffs: false,
        git: false,
        cwd: root.to_path_buf(),
        agents: Default::default(),
        review: None,
        changes: true,
        task: None,
        select_file,
        issues: false,
        jonggrang: None,
    });
    // 2026-12-01T12:00:00Z
    a.changes.clock = Some(1_796_126_400);
    a
}

fn keys_of(a: &App) -> Vec<String> {
    a.changes
        .entries
        .iter()
        .map(|e| match e {
            Entry::Uncommitted => "uncommitted".to_string(),
            Entry::Commit(c) => c.task.clone(),
        })
        .collect()
}

#[test]
fn changes_view_lists_task_commits_newest_first() {
    let (_t, r) = task_fixture();
    let mut a = changes_app(&r, None);
    assert_eq!(a.mode, Mode::Changes);
    assert_eq!(keys_of(&a), ["t9", "fix-main"]);
    let out = render(&mut a, 140, 24);
    // Hashes differ per run (the fixture's first commits have no fixed
    // date): mask them.
    let mut masked = out.clone();
    for e in &a.changes.entries {
        if let Entry::Commit(c) = e {
            masked = masked.replace(&c.sha, &"#".repeat(c.sha.len()));
            masked = masked.replace(&c.short, &"#".repeat(c.short.len()));
        }
    }
    snapshot("changes_140", &masked);
    assert!(out.contains("4 Changes"), "{out}");
    assert!(out.contains("t9 · Wrapping add"), "{out}");
    assert!(out.contains("a.wrapping_add(b)"), "{out}");
    // j selects and opens the next commit.
    key(&mut a, KeyCode::Char('j'));
    let dv = a.dv.as_ref().unwrap();
    let paths: Vec<&str> = dv.doc.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["old.txt", "todo/main.py", "todo/store.py"]);
    // ⏎ focuses the diff; Tab goes back to the list.
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.focus, Focus::Viewer);
    key(&mut a, KeyCode::Tab);
    assert_eq!(a.focus, Focus::Tree);
    // Narrow: one pane at a time, and it still renders.
    let narrow = render(&mut a, 80, 20);
    assert!(narrow.contains("fix-main"), "{narrow}");
    // `1` leaves the view: its diff goes.
    key(&mut a, KeyCode::Char('1'));
    assert_eq!(a.mode, Mode::Files);
    assert!(a.dv.is_none());
    assert_ne!(a.show, Show::Diff);
}

#[test]
fn changes_view_follows_new_commits_and_pins_uncommitted() {
    let (_t, r) = task_fixture();
    let mut a = changes_app(&r, None);
    render(&mut a, 140, 24);
    key(&mut a, KeyCode::Char('j'));
    // A dirty tree: Uncommitted shows on top, the selection stays.
    std::fs::write(r.join("wip.txt"), "draft\n").unwrap();
    a.tick();
    assert_eq!(keys_of(&a), ["uncommitted", "t9", "fix-main"]);
    assert_eq!(a.changes.sel, 2);
    key(&mut a, KeyCode::Char('g'));
    let out = render(&mut a, 140, 24);
    assert!(out.contains("Uncommitted"), "{out}");
    assert!(out.contains("draft"), "{out}");
    // A new task commit appears without a restart; the tree is clean again.
    task_commit(&r, "t10", "Add wip", "worker-3", "2026-12-01T11:30:00Z");
    a.tick();
    assert_eq!(keys_of(&a), ["t10", "t9", "fix-main"]);
}

#[test]
fn the_board_asks_for_a_task_through_the_request_file() {
    let (t, r) = task_fixture();
    let req = t.path().join("changes-select");
    let mut a = changes_app(&r, Some(req.clone()));
    render(&mut a, 140, 24);
    assert_eq!(a.changes.sel, 0);
    std::fs::write(&req, "fix-main\n").unwrap();
    a.poll_changes_request();
    assert!(!req.exists());
    assert_eq!(keys_of(&a)[a.changes.sel], "fix-main");
    assert_eq!(
        a.changes.shown.as_deref(),
        a.changes.selected().map(|e| e.key())
    );
    // A task with no commit yet: said so, picked when it lands.
    std::fs::write(&req, "t11").unwrap();
    a.poll_changes_request();
    assert!(a
        .flash
        .as_deref()
        .unwrap()
        .contains("t11 has no commit yet"));
    std::fs::write(r.join("x.txt"), "x\n").unwrap();
    task_commit(&r, "t11", "X", "worker-1", "2026-12-01T11:45:00Z");
    a.tick();
    assert_eq!(keys_of(&a)[a.changes.sel], "t11");
}

#[test]
fn uncommitted_view_points_to_the_changes_tab_when_clean() {
    let (_t, r) = task_fixture();
    let mut a = app(&r, None, true);
    let out = render(&mut a, 140, 20);
    assert!(
        out.contains("No uncommitted changes. Recent task commits are in the changes tab (4)."),
        "{out}"
    );
    assert!(out.contains("Recent task commits are in"), "{out}");
    let narrow = render(&mut a, 60, 20);
    assert!(narrow.contains("the changes tab (4)."), "{narrow}");
}
