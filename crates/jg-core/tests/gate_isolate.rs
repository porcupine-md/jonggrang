//! Isolated gate re-run: a gate that fails in the shared tree runs again in
//! a temporary worktree with only the task's own files. Other tasks' work in
//! progress no longer fails it; the task's own bug still does.
use jg_core::gate::{GateConfig, IsolatedTree, ISOLATED_EVENT};
use jg_core::SqliteLedger;
use jg_proto::*;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

fn git(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@invalid"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn nt(id: &str, paths: &[&str], accept: &str) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: id.into(),
        goal: String::new(),
        role: Role::Worker,
        paths: paths.iter().map(|s| s.to_string()).collect(),
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some(accept.into()),
        preview: None,
        reviews: None,
    }
}

fn agent(l: &SqliteLedger, name: &str) {
    l.register_agent(AgentInfo {
        id: name.into(),
        name: name.into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
}

/// The gate: every `*.txt` under `a/` and `b/` must say `ok`.
const GATE: &str = "! grep -L '^ok$' a/*.txt b/*.txt | grep .";

/// A repo with a/x.txt and b/y.txt (both `ok`), a ledger, two workers:
/// w1 holds task A (a/**), w2 holds task B (b/**).
fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    for (p, c) in [("a/x.txt", "ok\n"), ("b/y.txt", "ok\n")] {
        std::fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
        std::fs::write(root.join(p), c).unwrap();
    }
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1");
    agent(&l, "w2");
    l.add_task(nt("A", &["a/**"], GATE)).unwrap();
    l.add_task(nt("B", &["b/**"], GATE)).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "A");
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "B");
    (d, l)
}

fn edit(l: &SqliteLedger, root: &Path, task: &str, path: &str, text: &str) {
    l.record_base(task, path, Some("ok\n".into())).unwrap();
    std::fs::write(root.join(path), text).unwrap();
}

/// No worktree of the repo but the main one, and no leftover dir.
fn no_leftovers(root: &Path) {
    let list = git(root, &["worktree", "list", "--porcelain"]);
    assert_eq!(list.matches("worktree ").count(), 1, "{list}");
    let base = root.join(".git/jg-gate");
    let left: Vec<_> = std::fs::read_dir(&base)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "left over: {left:?}");
}

#[test]
fn other_tasks_wip_no_longer_fails_the_gate() {
    let (d, l) = setup();
    let root = d.path();
    edit(&l, root, "A", "a/x.txt", "ok\n");
    std::fs::write(root.join("a/new.txt"), "ok\n").unwrap();
    // B's work in progress breaks the gate in the shared tree.
    edit(&l, root, "B", "b/y.txt", "broken\n");
    let (t, gate) = l.finish("A", "w1").unwrap();
    assert!(gate.passed, "{}", gate.output);
    assert_eq!(t.status, TaskStatus::Done);
    let iso = gate.isolated.clone().expect("isolated run");
    assert!(iso.passed && iso.error.is_none());
    assert!(iso.shared_output.contains("b/y.txt"));
    assert_eq!(iso.dirty, vec!["b/y.txt (task B)"]);
    assert_eq!(iso.holders, vec!["B"]);
    assert_eq!(jg_core::gate::decided_by(&gate), "isolated");
    // Only A's file is committed; B's WIP stays in the tree.
    let show = git(root, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(show.trim(), "a/new.txt");
    assert_eq!(
        std::fs::read_to_string(root.join("b/y.txt")).unwrap(),
        "broken\n"
    );
    let ev = l.last_gate_rerun("A").unwrap().unwrap();
    assert_eq!(ev["cause"], "other work in the tree");
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == ISOLATED_EVENT && e.task_id.as_deref() == Some("A")));
    no_leftovers(root);
}

#[test]
fn own_bug_fails_both_runs() {
    let (d, l) = setup();
    let root = d.path();
    edit(&l, root, "A", "a/x.txt", "bug\n");
    edit(&l, root, "B", "b/y.txt", "broken\n");
    let (t, gate) = l.finish("A", "w1").unwrap();
    assert!(!gate.passed);
    assert_eq!(t.status, TaskStatus::Review);
    let iso = gate.isolated.expect("isolated run");
    assert!(!iso.passed && iso.error.is_none());
    // The isolated output names A's file only.
    assert!(gate.output.contains("a/x.txt") && !gate.output.contains("b/y.txt"));
    assert_eq!(
        l.last_gate_rerun("A").unwrap().unwrap()["cause"],
        "the task's own change"
    );
    no_leftovers(root);
}

#[test]
fn config_off_changes_nothing() {
    let (d, l) = setup();
    let root = d.path();
    std::fs::write(
        root.join("jonggrang.yaml"),
        "gate:\n  isolate_on_fail: false\n",
    )
    .unwrap();
    // Committed: a config changed after the claim would be a stray change.
    git(root, &["add", "jonggrang.yaml"]);
    git(root, &["commit", "-qm", "config"]);
    edit(&l, root, "A", "a/x.txt", "ok\n");
    edit(&l, root, "B", "b/y.txt", "broken\n");
    let (t, gate) = l.finish("A", "w1").unwrap();
    assert!(!gate.passed && gate.isolated.is_none());
    assert_eq!(t.status, TaskStatus::Review);
    assert!(l.last_gate_rerun("A").unwrap().is_none());
}

#[test]
fn isolated_env_and_copy() {
    let (d, l) = setup();
    let root = d.path();
    // An ignored helper the gate needs, and an env var from the config.
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    std::fs::write(root.join(".jonggrang/check.sh"), "test \"$JG_T\" = yes\n").unwrap();
    std::fs::write(
        root.join("jonggrang.yaml"),
        "gate:\n  isolate_env: [\"JG_T=yes\"]\n",
    )
    .unwrap();
    l.add_task(nt("C", &["c/**"], "sh .jonggrang/check.sh"))
        .unwrap();
    agent(&l, "w3");
    assert_eq!(l.next_task("w3").unwrap().unwrap().id, "C");
    let (_, gate) = l.finish("C", "w3").unwrap();
    assert!(gate.passed, "{}", gate.output);
    assert!(gate.isolated.unwrap().passed);
    no_leftovers(root);
}

#[test]
fn cleanup_on_timeout() {
    let (d, _l) = setup();
    let root = d.path();
    let r = jg_core::gate::isolate::run_isolated(
        root,
        "A",
        "sleep 30",
        Duration::from_millis(300),
        &[],
        &GateConfig::default(),
    )
    .unwrap();
    assert!(!r.passed && r.output.contains("timed out"));
    no_leftovers(root);
}

#[test]
fn cleanup_on_panic() {
    let (d, _l) = setup();
    let root = d.path().to_path_buf();
    let r = std::panic::catch_unwind(|| {
        let tree = IsolatedTree::create(&root, "A").unwrap();
        assert!(tree.path().join("a/x.txt").is_file());
        panic!("boom");
    });
    assert!(r.is_err());
    no_leftovers(&root);
}

#[test]
fn other_worktrees_are_left_alone() {
    let (d, _l) = setup();
    let root = d.path();
    let other = tempfile::tempdir().unwrap();
    let wt = other.path().join("wt");
    git(
        root,
        &["worktree", "add", "-q", "--detach", wt.to_str().unwrap()],
    );
    // A stale worktree entry (its dir is gone) must stay registered too.
    let stale = other.path().join("stale");
    git(
        root,
        &["worktree", "add", "-q", "--detach", stale.to_str().unwrap()],
    );
    std::fs::remove_dir_all(&stale).unwrap();
    drop(IsolatedTree::create(root, "A").unwrap());
    let list = git(root, &["worktree", "list", "--porcelain"]);
    assert_eq!(list.matches("worktree ").count(), 3, "{list}");
    assert!(wt.join("a/x.txt").is_file());
}

#[test]
fn lines_for_task_get_and_done() {
    let (d, l) = setup();
    let root = d.path();
    edit(&l, root, "A", "a/x.txt", "ok\n");
    edit(&l, root, "B", "b/y.txt", "broken\n");
    let (_, gate) = l.finish("A", "w1").unwrap();
    let line = jg_core::gate::isolated_line(gate.isolated.as_ref().unwrap());
    assert!(line.starts_with("isolated: passed") && line.contains("b/y.txt (task B)"));
    let ev = l.last_gate_rerun("A").unwrap().unwrap();
    assert_eq!(jg_core::gate::rerun_line(&ev), line);
}
