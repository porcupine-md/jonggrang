//! Parked leases: a task in review or blocked keeps a lease on the touched
//! files that are still uncommitted, so no other task claims them.
use jg_core::{is_parked, SqliteLedger, PARKED_HOLDER};
use jg_proto::*;
use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@invalid"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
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

/// A repository with src/a.txt and src/b.txt committed, a ledger, two workers.
fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.txt"), "a\n").unwrap();
    std::fs::write(root.join("src/b.txt"), "b\n").unwrap();
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1");
    agent(&l, "w2");
    (d, l)
}

/// `w1` claims `t1` (src/**, gate `false`), edits src/a.txt and fails the
/// gate: t1 is in review with src/a.txt uncommitted.
fn failed_review(d: &tempfile::TempDir, l: &SqliteLedger) {
    l.add_task(nt("t1", &["src/**"], "false")).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    std::fs::write(d.path().join("src/a.txt"), "a edited\n").unwrap();
    l.record_base("t1", "src/a.txt", Some("a\n".into()))
        .unwrap();
    let (t, gate) = l.finish("t1", "w1").unwrap();
    assert!(!gate.passed);
    assert_eq!(t.status, TaskStatus::Review);
}

fn parked(l: &SqliteLedger) -> Vec<(String, String)> {
    l.leases()
        .unwrap()
        .into_iter()
        .filter(is_parked)
        .map(|x| (x.task_id, x.glob))
        .collect()
}

#[test]
fn review_with_dirty_files_parks_them() {
    let (d, l) = setup();
    failed_review(&d, &l);
    // Only the dirty touched file, not the whole src/** glob.
    assert_eq!(parked(&l), [("t1".to_string(), "src/a.txt".to_string())]);
    let ev = l.events_since(0).unwrap();
    assert!(ev.iter().any(|e| e.kind == "lease.parked"));
    let all = l.leases().unwrap();
    assert!(all.iter().all(|x| x.holder == PARKED_HOLDER), "{all:?}");
}

#[test]
fn other_task_cannot_claim_overlapping_paths() {
    let (d, l) = setup();
    failed_review(&d, &l);
    l.add_task(nt("t2", &["src/a.txt"], "true")).unwrap();
    assert!(l.next_task("w2").unwrap().is_none());
    // A path the parked file does not overlap is free.
    l.add_task(nt("t3", &["src/b.txt"], "true")).unwrap();
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t3");
    // The lease guard sees the parked file too.
    assert!(matches!(
        l.check_path(Some("t3"), "src/a.txt").unwrap(),
        LeaseCheck::Other(_)
    ));
    // Asking for it is refused with what to do instead.
    let e = l.request_lease("w2", "src/a.txt", "need it").unwrap_err();
    assert!(e.to_string().contains("parked"), "{e}");
}

#[test]
fn retry_lets_the_task_reclaim_its_files() {
    let (d, l) = setup();
    failed_review(&d, &l);
    l.add_task(nt("t2", &["src/a.txt"], "true")).unwrap();
    l.retry("t1").unwrap();
    // Still parked while t1 is queued.
    assert_eq!(parked(&l).len(), 1);
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    assert!(parked(&l).is_empty());
    let own: Vec<String> = l.leases().unwrap().into_iter().map(|x| x.glob).collect();
    assert_eq!(own, ["src/**"]);
    // t2 still waits: t1 holds src/** again.
    assert!(l.next_task("w2").unwrap().is_none());
}

#[test]
fn blocked_parks_and_cancel_releases_and_lists_dirty_files() {
    let (d, l) = setup();
    l.add_task(nt("t1", &["src/**"], "true")).unwrap();
    l.next_task("w1").unwrap().unwrap();
    std::fs::write(d.path().join("src/b.txt"), "b edited\n").unwrap();
    l.record_base("t1", "src/b.txt", Some("b\n".into()))
        .unwrap();
    l.set_status("t1", TaskStatus::Blocked, Some("stuck"))
        .unwrap();
    assert_eq!(parked(&l), [("t1".to_string(), "src/b.txt".to_string())]);
    let r = l.cancel_task("t1", "human", "not needed").unwrap();
    assert_eq!(r.left_dirty, ["src/b.txt"]);
    assert!(l.leases().unwrap().is_empty());
}

#[test]
fn files_back_at_head_release_the_parked_lease() {
    let (d, l) = setup();
    failed_review(&d, &l);
    l.add_task(nt("t2", &["src/a.txt"], "true")).unwrap();
    assert!(l.next_task("w2").unwrap().is_none());
    git(d.path(), &["checkout", "--", "src/a.txt"]);
    // next_task prunes first.
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t2");
    assert!(parked(&l).is_empty());
}

#[test]
fn clean_review_parks_nothing_and_lead_can_free_parked() {
    let (d, l) = setup();
    // A failed gate with nothing dirty parks nothing.
    l.add_task(nt("t0", &["docs/**"], "false")).unwrap();
    l.next_task("w2").unwrap().unwrap();
    l.finish("t0", "w2").unwrap();
    assert!(parked(&l).is_empty());
    failed_review(&d, &l);
    let freed = l.free_leases(None, Some("t1"), false, false, None).unwrap();
    assert_eq!(freed.len(), 1);
    assert!(parked(&l).is_empty());
}

/// A handoff releases the task's leases at once but parks the touched files
/// that are still uncommitted: another task cannot take src/a.txt, the next
/// claimer of t1 gets everything back.
#[test]
fn handoff_releases_leases_and_parks_uncommitted_files() {
    let (d, l) = setup();
    l.add_task(nt("t1", &["src/**"], "true")).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    std::fs::write(d.path().join("src/a.txt"), "a edited\n").unwrap();
    l.record_base("t1", "src/a.txt", Some("a\n".into()))
        .unwrap();
    l.handoff_task("w1", "half done", None).unwrap();
    let all = l.leases().unwrap();
    assert!(all.iter().all(|x| x.holder == PARKED_HOLDER), "{all:?}");
    assert_eq!(parked(&l), vec![("t1".into(), "src/a.txt".into())]);
    l.add_task(nt("t2", &["src/a.txt"], "true")).unwrap();
    // w1 must restart fresh first; w2 gets t1 (t2 is blocked by the park).
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    assert!(parked(&l).is_empty());
    let held: Vec<_> = l
        .leases()
        .unwrap()
        .into_iter()
        .map(|x| (x.task_id, x.holder))
        .collect();
    assert_eq!(held, vec![("t1".into(), "w2".into())]);
}
