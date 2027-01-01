use super::*;
use std::process::Command;
use std::sync::{Arc, Barrier};

fn nt(title: &str, paths: &[&str]) -> NewTask {
    NewTask {
        id: None,
        title: title.into(),
        goal: String::new(),
        role: Role::Worker,
        paths: paths.iter().map(|s| s.to_string()).collect(),
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    }
}

fn agent(l: &SqliteLedger, name: &str, role: Role, kind: &str) {
    l.register_agent(AgentInfo {
        id: name.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: kind.into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
}

fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    (d, l)
}

#[test]
fn open_creates_db_and_reopens() {
    let (d, l) = setup();
    assert!(db_path(d.path()).exists());
    l.add_task(nt("a", &[])).unwrap();
    drop(l);
    let l = SqliteLedger::open(d.path()).unwrap();
    assert_eq!(l.list_tasks(None).unwrap().len(), 1);
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<SqliteLedger>();
}

#[test]
fn task_added_names_the_agent_that_added_it() {
    let (_d, l) = setup();
    l.add_task(nt("by hand", &[])).unwrap();
    l.add_task_by(nt("planned", &[]), Some("lead")).unwrap();
    let who: Vec<Option<String>> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "task.added")
        .map(|e| e.agent)
        .collect();
    assert_eq!(who, [None, Some("lead".to_string())]);
}

#[test]
fn add_task_ids_and_validation() {
    let (_d, l) = setup();
    assert_eq!(l.add_task(nt("a", &[])).unwrap().id, "t1");
    let mut x = nt("x", &[]);
    x.id = Some("t2".into());
    l.add_task(x.clone()).unwrap();
    assert!(matches!(l.add_task(x), Err(Error::Conflict(_))));
    assert_eq!(l.add_task(nt("b", &[])).unwrap().id, "t3");
    assert!(matches!(l.add_task(nt("  ", &[])), Err(Error::Invalid(_))));
    let mut bad = nt("dep", &[]);
    bad.deps = vec!["nope".into()];
    assert!(matches!(l.add_task(bad), Err(Error::Invalid(_))));
    assert!(matches!(
        l.add_task(nt("g", &["src/["])),
        Err(Error::Invalid(_))
    ));
    let ev = l.events_since(0).unwrap();
    assert_eq!(ev.iter().filter(|e| e.kind == "task.added").count(), 3);
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Queued);
    assert!(matches!(l.get_task("zz"), Err(Error::NotFound(_))));
}

#[test]
fn deps_gate_ready() {
    let (_d, l) = setup();
    let a = l.add_task(nt("a", &[])).unwrap();
    let mut b = nt("b", &[]);
    b.deps = vec![a.id.clone()];
    let b = l.add_task(b).unwrap();
    let ready: Vec<_> = l.ready_tasks().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(ready, vec![a.id.clone()]);
    agent(&l, "w1", Role::Worker, "claude");
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, a.id);
    // b not ready while a is active
    assert!(l.ready_tasks().unwrap().is_empty());
    l.finish(&a.id, "w1").unwrap();
    let ready: Vec<_> = l.ready_tasks().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(ready, vec![b.id]);
}

#[test]
fn lifecycle_pass_and_fail() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    let mut p = nt("pass", &["src/a/**"]);
    p.accept = Some("echo ok".into());
    let p = l.add_task(p).unwrap();
    let mut f = nt("fail", &["src/b/**"]);
    f.accept = Some("echo broken >&2; exit 1".into());
    let f = l.add_task(f).unwrap();

    assert!(matches!(l.next_task("nobody"), Err(Error::NotFound(_))));
    let t = l.next_task("w1").unwrap().unwrap();
    assert_eq!(
        (t.id.as_str(), t.status),
        (p.id.as_str(), TaskStatus::Claimed)
    );
    assert_eq!(t.assignee.as_deref(), Some("w1"));
    assert_eq!(l.current_task("w1").unwrap().unwrap().id, p.id);
    assert!(matches!(l.next_task("w1"), Err(Error::Refused(_))));
    assert_eq!(l.leases().unwrap().len(), 1);
    assert_eq!(l.mark_running(&p.id).unwrap().status, TaskStatus::Running);
    assert_eq!(l.mark_running(&p.id).unwrap().status, TaskStatus::Running);
    assert!(matches!(l.finish(&p.id, "w2"), Err(Error::Refused(_))));
    let (t, g) = l.finish(&p.id, "w1").unwrap();
    assert!(g.passed && g.output.contains("ok"));
    assert_eq!(t.status, TaskStatus::Done);
    assert!(l.leases().unwrap().is_empty());
    assert!(l.current_task("w1").unwrap().is_none());

    let t = l.next_task("w1").unwrap().unwrap();
    assert_eq!(t.id, f.id);
    let (t, g) = l.finish(&f.id, "w1").unwrap();
    assert!(!g.passed);
    assert_eq!(t.status, TaskStatus::Review);
    assert!(t.note.unwrap().contains("broken"));
    assert!(l.leases().unwrap().is_empty());
    assert!(l.next_task("w1").unwrap().is_none());

    let t = l.retry(&f.id).unwrap();
    assert_eq!((t.status, t.assignee), (TaskStatus::Queued, None));
    assert!(matches!(l.retry(&f.id), Err(Error::Refused(_))));

    let kinds: Vec<String> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    for k in [
        "task.added",
        "task.claimed",
        "task.running",
        "task.done",
        "task.review",
        "task.queued",
    ] {
        assert!(kinds.iter().any(|x| x == k), "missing {k}: {kinds:?}");
    }
}

#[test]
fn finish_keeps_the_gate_output_in_the_ledger() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    let mut f = nt("fail", &["src/b/**"]);
    f.accept = Some("seq 1 20000; echo broken >&2; exit 3".into());
    let f = l.add_task(f).unwrap();
    assert!(l.last_gate_output(&f.id).unwrap().is_none());
    l.next_task("w1").unwrap().unwrap();
    let (_, g) = l.finish(&f.id, "w1").unwrap();
    assert!(!g.passed);
    // The log file may be cleaned: the ledger still has the tail.
    let _ = std::fs::remove_dir_all(l.root.join(gate::summary::LOG_DIR));
    let o = l.last_gate_output(&f.id).unwrap().expect("kept");
    assert!(!o.passed);
    assert_eq!((o.run.as_str(), o.exit.as_str()), ("shared", "exit code 3"));
    assert!(o.truncated && o.bytes > gate::output::KEEP_BYTES as u64);
    assert!(o.text.len() <= gate::output::KEEP_BYTES);
    assert!(
        o.text.ends_with("broken\n"),
        "{}",
        &o.text[o.text.len() - 40..]
    );
    assert!(!o.text.contains("\n1\n"), "the start is cut");
}

#[test]
fn routing_by_role_and_kind() {
    let (_d, l) = setup();
    agent(&l, "pi1", Role::Worker, "pi");
    agent(&l, "rev", Role::Reviewer, "claude");
    let mut c = nt("claude only", &[]);
    c.agent = Some("claude".into());
    l.add_task(c).unwrap();
    let mut r = nt("review", &[]);
    r.role = Role::Reviewer;
    let r = l.add_task(r).unwrap();
    let any = l.add_task(nt("any", &[])).unwrap();
    assert_eq!(l.next_task("pi1").unwrap().unwrap().id, any.id);
    assert_eq!(l.next_task("rev").unwrap().unwrap().id, r.id);
}

#[test]
fn overlapping_globs_skip_conflicting_task() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    agent(&l, "w2", Role::Worker, "pi");
    let a = l.add_task(nt("api", &["src/api/**"])).unwrap();
    let b = l.add_task(nt("api file", &["src/api/x.rs"])).unwrap();
    let c = l.add_task(nt("ui", &["src/ui/**"])).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, a.id);
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, c.id);
    agent(&l, "w3", Role::Worker, "pi");
    assert!(l.next_task("w3").unwrap().is_none());
    l.set_status(&a.id, TaskStatus::Blocked, Some("human"))
        .unwrap();
    assert_eq!(l.next_task("w3").unwrap().unwrap().id, b.id);
}

#[test]
fn check_path_and_extend_lease() {
    let (d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    agent(&l, "w2", Role::Worker, "claude");
    let a = l.next_task("w1").unwrap();
    assert!(a.is_none());
    let a = l.add_task(nt("a", &["src/api/**"])).unwrap();
    let b = l.add_task(nt("b", &["src/ui/**"])).unwrap();
    l.next_task("w1").unwrap();
    l.next_task("w2").unwrap();
    assert_eq!(
        l.check_path(Some(&a.id), "./src/api/x.rs").unwrap(),
        LeaseCheck::Own
    );
    let abs = d.path().join("src/api/x.rs");
    assert_eq!(
        l.check_path(Some(&a.id), abs.to_str().unwrap()).unwrap(),
        LeaseCheck::Own
    );
    match l.check_path(Some(&a.id), "src/ui/y.rs").unwrap() {
        LeaseCheck::Other(lease) => {
            assert_eq!((lease.task_id, lease.holder), (b.id.clone(), "w2".into()))
        }
        x => panic!("{x:?}"),
    }
    assert_eq!(
        l.check_path(Some(&a.id), "README.md").unwrap(),
        LeaseCheck::Free
    );
    assert!(matches!(
        l.check_path(None, "src/api/x.rs").unwrap(),
        LeaseCheck::Other(_)
    ));

    assert!(matches!(
        l.extend_lease(&a.id, "src/ui/z.rs"),
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        l.extend_lease(&a.id, "src/**"),
        Err(Error::Conflict(_))
    ));
    let lease = l.extend_lease(&a.id, "README.md").unwrap();
    assert_eq!(
        (lease.task_id.as_str(), lease.holder.as_str()),
        (a.id.as_str(), "w1")
    );
    l.extend_lease(&a.id, "README.md").unwrap(); // idempotent
    assert_eq!(
        l.check_path(Some(&a.id), "README.md").unwrap(),
        LeaseCheck::Own
    );
    assert_eq!(l.leases().unwrap().len(), 3);
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "lease.extended"));
    let q = l.add_task(nt("q", &[])).unwrap();
    assert!(matches!(
        l.extend_lease(&q.id, "docs/**"),
        Err(Error::Refused(_))
    ));
}

#[test]
fn set_status_rules() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    let a = l.add_task(nt("a", &["x/**"])).unwrap();
    assert!(matches!(
        l.set_status(&a.id, TaskStatus::Running, None),
        Err(Error::Refused(_))
    ));
    l.next_task("w1").unwrap();
    let t = l.set_status(&a.id, TaskStatus::Running, None).unwrap();
    assert_eq!(t.status, TaskStatus::Running);
    assert_eq!(l.leases().unwrap().len(), 1);
    let t = l
        .set_status(&a.id, TaskStatus::Queued, Some("back"))
        .unwrap();
    assert_eq!((t.assignee, t.note.as_deref()), (None, Some("back")));
    assert!(l.leases().unwrap().is_empty());
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "task.running"));
}

#[test]
fn record_base_first_touch_only() {
    let (_d, l) = setup();
    let a = l.add_task(nt("a", &[])).unwrap();
    l.record_base(&a.id, "./b.txt", Some("one".into())).unwrap();
    l.record_base(&a.id, "a.txt", None).unwrap();
    l.record_base(&a.id, "b.txt", Some("two".into())).unwrap();
    let t = l.touched(&a.id).unwrap();
    assert_eq!(
        t,
        vec![
            Touched {
                path: "b.txt".into(),
                base: Some("one".into())
            },
            Touched {
                path: "a.txt".into(),
                base: None
            },
        ]
    );
    assert!(matches!(
        l.record_base("nope", "x", None),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn agents_and_heartbeat() {
    let (_d, l) = setup();
    assert!(matches!(l.get_agent("w1"), Err(Error::NotFound(_))));
    assert!(matches!(
        l.heartbeat("w1", None, None),
        Err(Error::NotFound(_))
    ));
    agent(&l, "w1", Role::Worker, "claude");
    l.heartbeat("w1", Some("working"), Some(0.5)).unwrap();
    l.heartbeat("w1", None, None).unwrap();
    let a = l.get_agent("w1").unwrap();
    assert_eq!((a.status.as_str(), a.context_used), ("working", Some(0.5)));
    assert!(a.last_seen > 0);
    agent(&l, "w1", Role::Reviewer, "pi");
    let a = l.get_agent("w1").unwrap();
    assert_eq!((a.role, a.kind.as_str()), (Role::Reviewer, "pi"));
    assert_eq!(l.list_agents().unwrap().len(), 1);
}

#[test]
fn events_roundtrip() {
    let (_d, l) = setup();
    let s1 = l
        .emit("x.one", Some("t1"), Some("w"), json!({"a": 1}))
        .unwrap();
    let s2 = l.emit("x.two", None, None, json!(null)).unwrap();
    assert!(s2 > s1);
    let ev = l.events_since(s1).unwrap();
    assert_eq!(ev.len(), 1);
    assert_eq!((ev[0].kind.as_str(), ev[0].seq), ("x.two", s2));
    let ev = l.events_since(0).unwrap();
    assert_eq!(ev[0].data, json!({"a": 1}));
    assert_eq!(ev[0].task_id.as_deref(), Some("t1"));
}

/// Compaction is the harness's job: high context use never refuses `done`.
#[test]
fn finish_ignores_context_use() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    let a = l.add_task(nt("a", &[])).unwrap();
    l.next_task("w1").unwrap();
    l.heartbeat("w1", None, Some(0.95)).unwrap();
    assert_eq!(l.finish(&a.id, "w1").unwrap().0.status, TaskStatus::Done);
    // Still reported for the board.
    assert_eq!(l.get_agent("w1").unwrap().context_used, Some(0.95));
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn finish_commits_only_touched_paths() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::write(root.join("keep.txt"), "old\n").unwrap();
    std::fs::write(root.join("gone.txt"), "bye\n").unwrap();
    git(root, &["add", "-A"]);
    git(
        root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1", Role::Worker, "claude");
    let mut t = nt("edit things", &["src/**", "keep.txt", "gone.txt"]);
    t.accept = Some("test -f src/new.rs".into());
    let a = l.add_task(t).unwrap();
    l.next_task("w1").unwrap();
    // task edits
    l.record_base(&a.id, "keep.txt", Some("old\n".into()))
        .unwrap();
    std::fs::write(root.join("keep.txt"), "new\n").unwrap();
    l.record_base(&a.id, "src/new.rs", None).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/new.rs"), "fn main() {}\n").unwrap();
    l.record_base(&a.id, "gone.txt", Some("bye\n".into()))
        .unwrap();
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    l.record_base(&a.id, "src/tmp.rs", None).unwrap(); // created then deleted
                                                       // unrelated dirty + staged files
    std::fs::write(root.join("unrelated.txt"), "dirty\n").unwrap();
    std::fs::write(root.join("staged.txt"), "staged\n").unwrap();
    git(root, &["add", "staged.txt"]);

    let (t, g) = finish_allowing_stray(&l, &a.id).unwrap();
    assert!(g.passed, "{}", g.output);
    assert_eq!(t.status, TaskStatus::Done);
    let sha = t.note.clone().unwrap();
    assert!(git(root, &["rev-parse", "--short", "HEAD"]).trim() == sha);
    let msg = git(root, &["log", "-1", "--format=%s"]);
    assert_eq!(msg.trim(), format!("{}: edit things", a.id));
    let trailers = git(root, &["log", "-1", "--format=%(trailers:only,unfold)"]);
    assert!(
        trailers.contains(&format!("Jonggrang-Task: {}", a.id)),
        "{trailers}"
    );
    assert!(trailers.contains("Jonggrang-Agent: w1"), "{trailers}");
    assert!(
        trailers.contains("Co-authored-by: jonggrang-dev <koko@jonggrang.dev>"),
        "{trailers}"
    );
    let mut files: Vec<String> = git(root, &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .map(String::from)
        .collect();
    files.sort();
    assert_eq!(files, vec!["gone.txt", "keep.txt", "src/new.rs"]);
    let status = git(root, &["status", "--porcelain"]);
    assert!(status.contains("?? unrelated.txt"), "{status}");
    assert!(status.contains("A  staged.txt"), "{status}");

    // nothing to commit: done without sha
    let b = l.add_task(nt("noop", &["keep.txt"])).unwrap();
    l.next_task("w1").unwrap();
    l.record_base(&b.id, "keep.txt", Some("new\n".into()))
        .unwrap();
    let (t, _) = l.finish(&b.id, "w1").unwrap();
    assert_eq!((t.status, t.note), (TaskStatus::Done, None));
}

#[test]
fn task_diff_output() {
    let (d, l) = setup();
    let a = l.add_task(nt("a", &[])).unwrap();
    let root = d.path();
    std::fs::write(root.join("f.txt"), "1\n2\nTHREE\n4\n").unwrap();
    l.record_base(&a.id, "f.txt", Some("1\n2\n3\n4\n".into()))
        .unwrap();
    std::fs::write(root.join("new.txt"), "hello\n").unwrap();
    l.record_base(&a.id, "new.txt", None).unwrap();
    l.record_base(&a.id, "del.txt", Some("bye\n".into()))
        .unwrap();
    std::fs::write(root.join("same.txt"), "x\n").unwrap();
    l.record_base(&a.id, "same.txt", Some("x\n".into()))
        .unwrap();
    std::fs::write(root.join("empty.py"), "").unwrap();
    l.record_base(&a.id, "empty.py", None).unwrap();
    l.record_base(&a.id, "gone-empty.txt", Some(String::new()))
        .unwrap();
    l.record_base(&a.id, "never.txt", None).unwrap();
    let diff = task_diff(&l, &a.id).unwrap();
    assert_eq!(diff.source, DiffSource::Worktree);
    assert!(diff.untouched.is_empty());
    let diff = diff.text;
    let expected = "\
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,4 @@
 1
 2
-3
+THREE
 4
--- /dev/null
+++ b/new.txt
@@ -0,0 +1 @@
+hello
--- a/del.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
new file empty.py (empty)
deleted file gone-empty.txt (empty)
";
    assert_eq!(diff, expected);
    assert!(matches!(task_diff(&l, "nope"), Err(Error::NotFound(_))));
}

#[test]
fn parse_plan_shapes() {
    let list = "- title: one\n  paths: [\"src/**\"]\n- id: x\n  title: two\n  role: reviewer\n  deps: [t1]\n";
    let v = parse_plan(list).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].role, Role::Worker);
    assert_eq!(v[1].id.as_deref(), Some("x"));
    assert_eq!(v[1].role, Role::Reviewer);
    let map = "tasks:\n  - title: one\n    accept: \"cargo test\"\n    graph:\n      nodes: [a]\n      edges: [\"a -> b\"]\n    preview: { browser: /todos }\n";
    let v = parse_plan(map).unwrap();
    assert_eq!(v[0].accept.as_deref(), Some("cargo test"));
    assert_eq!(v[0].graph.as_ref().unwrap().edges, vec!["a -> b"]);
    assert_eq!(
        v[0].preview.as_ref().unwrap().browser.as_deref(),
        Some("/todos")
    );
    for bad in [
        "just text",
        "foo: 1",
        "tasks: 3",
        "- goal: no title",
        "[: bad",
    ] {
        match parse_plan(bad) {
            Err(Error::Invalid(m)) => assert!(!m.is_empty()),
            x => panic!("{bad}: {x:?}"),
        }
    }
    match parse_plan("- title: a\n- goal: no title\n") {
        Err(Error::Invalid(m)) => assert!(m.contains("#2"), "{m}"),
        x => panic!("{x:?}"),
    }
}

#[test]
fn concurrent_next_task_claims_each_once() {
    const N: usize = 8;
    let d = tempfile::tempdir().unwrap();
    let root = Arc::new(d.path().to_path_buf());
    // Phase 1: 8 threads open a brand-new db at once.
    // Phase 2 (after main adds tasks): each calls next_task.
    let open_barrier = Arc::new(Barrier::new(N));
    let go = Arc::new(Barrier::new(N + 1));
    let handles: Vec<_> = (0..N)
        .map(|i| {
            let (root, ob, go) = (root.clone(), open_barrier.clone(), go.clone());
            std::thread::spawn(move || {
                ob.wait();
                let l = SqliteLedger::open(&root).unwrap();
                agent(&l, &format!("w{i}"), Role::Worker, "claude");
                go.wait(); // ready
                go.wait(); // tasks added
                l.next_task(&format!("w{i}")).unwrap().map(|t| t.id)
            })
        })
        .collect();
    go.wait();
    let l = SqliteLedger::open(&root).unwrap();
    for i in 0..N {
        l.add_task(nt(&format!("task {i}"), &[&format!("mod{i}/**")]))
            .unwrap();
    }
    go.wait();
    let mut got: Vec<String> = handles
        .into_iter()
        .map(|h| h.join().unwrap().expect("each agent gets a task"))
        .collect();
    got.sort();
    got.dedup();
    assert_eq!(got.len(), N);
    assert_eq!(l.leases().unwrap().len(), N);
    for t in l.list_tasks(None).unwrap() {
        assert_eq!(t.status, TaskStatus::Claimed);
    }
}

// ───────────────────────── validator regressions ─────────────────────────

fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@t"]);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "init"]);
    d
}

/// D1: parallel `task done` must not collide on .git/index.lock.
#[test]
fn d1_concurrent_finish_all_commit() {
    let d = repo();
    let root = d.path().to_path_buf();
    let n = 8;
    {
        let l = SqliteLedger::open(&root).unwrap();
        for i in 0..n {
            agent(&l, &format!("w{i}"), Role::Worker, "claude");
            let t = l
                .add_task(nt(&format!("t{i}"), &[&format!("m{i}/**")]))
                .unwrap();
            l.next_task(&format!("w{i}")).unwrap();
            let f = format!("m{i}/f.rs");
            l.record_base(&t.id, &f, None).unwrap();
            std::fs::create_dir_all(root.join(format!("m{i}"))).unwrap();
            std::fs::write(root.join(&f), "x\n").unwrap();
        }
    }
    let barrier = Arc::new(Barrier::new(n));
    let hs: Vec<_> = (0..n)
        .map(|i| {
            let root = root.clone();
            let b = barrier.clone();
            std::thread::spawn(move || {
                let l = SqliteLedger::open(&root).unwrap();
                let id = l.current_task(&format!("w{i}")).unwrap().unwrap().id;
                b.wait();
                l.finish(&id, &format!("w{i}"))
            })
        })
        .collect();
    for h in hs {
        let (t, g) = h.join().unwrap().expect("finish");
        assert!(g.passed);
        assert_eq!(t.status, TaskStatus::Done);
    }
    let count = git(&root, &["rev-list", "--count", "HEAD"]);
    assert_eq!(count.trim(), (n + 1).to_string());
    assert_eq!(git(&root, &["diff", "--cached", "--name-only"]).trim(), "");
}

/// D1: a commit waits for a foreign index.lock instead of failing.
#[test]
fn d1_commit_waits_for_index_lock() {
    let d = repo();
    let root = d.path().to_path_buf();
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    let lock = root.join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();
    let l2 = lock.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        std::fs::remove_file(l2).unwrap();
    });
    let sha = gate::commit_paths(&root, &["a.txt".into()], "x").unwrap();
    h.join().unwrap();
    assert!(sha.is_some());
}

/// D1: a failed commit leaves nothing staged, the task stays active, and a
/// re-run succeeds.
#[test]
fn d1_failed_commit_unstages_and_can_rerun() {
    let d = repo();
    let root = d.path().to_path_buf();
    let hook = root.join(".git/hooks/pre-commit");
    crate::testexec::write_executable(&hook, "#!/bin/sh\nexit 1\n");
    let l = SqliteLedger::open(&root).unwrap();
    agent(&l, "w1", Role::Worker, "claude");
    let t = l.add_task(nt("a", &["a.txt"])).unwrap();
    l.next_task("w1").unwrap();
    l.record_base(&t.id, "a.txt", None).unwrap();
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    let e = l.finish(&t.id, "w1").unwrap_err().to_string();
    assert!(
        e.contains("commit failed") && e.contains("`task done` again"),
        "{e}"
    );
    assert_eq!(git(&root, &["diff", "--cached", "--name-only"]).trim(), "");
    let cur = l.get_task(&t.id).unwrap();
    assert!(cur.status.is_active());
    assert_eq!(l.leases().unwrap().len(), 1);
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "task.commit_failed"));
    std::fs::remove_file(&hook).unwrap();
    let (t, _) = l.finish(&t.id, "w1").unwrap();
    assert_eq!(t.status, TaskStatus::Done);
    assert!(t.note.is_some());
}

/// A repo with tracked `lib/{a,b,c}.rs` and `other/x.rs`, and a ledger where
/// `w1` holds task `t` leasing `lib/**`.
fn deletion_repo() -> (tempfile::TempDir, SqliteLedger, String) {
    let d = repo();
    let root = d.path();
    for f in ["lib/a.rs", "lib/b.rs", "lib/c.rs", "other/x.rs"] {
        std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
        std::fs::write(root.join(f), "x\n").unwrap();
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "files"]);
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1", Role::Worker, "claude");
    let t = l.add_task(nt("t", &["lib/**"])).unwrap();
    l.next_task("w1").unwrap();
    (d, l, t.id)
}

fn in_head(root: &Path, p: &str) -> bool {
    !git(root, &["ls-tree", "--name-only", "HEAD", "--", p])
        .trim()
        .is_empty()
}

/// A tracked file deleted in the worktree under the task's lease is
/// committed as a deletion though no hook recorded it as touched.
#[test]
fn finish_commits_worktree_deletion_under_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    std::fs::remove_file(root.join("lib/a.rs")).unwrap();
    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert!(!in_head(root, "lib/a.rs"));
    assert!(in_head(root, "lib/b.rs"));
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "");
}

/// A deletion already staged with `git rm` (gone from index and worktree)
/// is committed too, alongside an ordinary touched edit.
#[test]
fn finish_commits_staged_deletion_under_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    git(root, &["rm", "-q", "lib/a.rs"]);
    l.record_base(&id, "lib/b.rs", None).unwrap();
    std::fs::write(root.join("lib/b.rs"), "y\n").unwrap();
    l.finish(&id, "w1").unwrap();
    assert!(!in_head(root, "lib/a.rs"));
    assert_eq!(git(root, &["show", "HEAD:lib/b.rs"]), "y\n");
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "");
}

/// Deletions outside the task's leases stay out of its commit, as they were.
#[test]
fn finish_leaves_deletions_outside_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    std::fs::remove_file(root.join("other/x.rs")).unwrap();
    git(root, &["rm", "-q", "lib/c.rs"]);
    finish_allowing_stray(&l, &id).unwrap();
    assert!(!in_head(root, "lib/c.rs"));
    assert!(in_head(root, "other/x.rs"));
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "D other/x.rs");
}

/// A staged deletion outside every lease is left staged, not committed.
#[test]
fn finish_leaves_staged_deletion_outside_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    git(root, &["rm", "-q", "other/x.rs"]);
    std::fs::remove_file(root.join("lib/a.rs")).unwrap();
    finish_allowing_stray(&l, &id).unwrap();
    assert!(!in_head(root, "lib/a.rs"));
    assert!(in_head(root, "other/x.rs"));
    assert_eq!(
        git(root, &["status", "--porcelain"]).trim(),
        "D  other/x.rs"
    );
}

/// Finish with `allow_stray`: these tests leave changes outside every
/// lease on purpose, to check they stay out of the commit.
fn finish_allowing_stray(l: &SqliteLedger, id: &str) -> Result<(Task, GateResult)> {
    l.finish_opts(
        id,
        "w1",
        &CommitFields::default(),
        Some("unrelated work in the tree"),
    )
}

/// Paths listed by the `task.commit_extra` events, in order.
fn commit_extra(l: &SqliteLedger) -> Vec<String> {
    l.events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "task.commit_extra")
        .flat_map(|e| {
            e.data["paths"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A tracked file modified under the lease that no hook recorded (a Bash
/// command whose post hook never ran) is committed; one outside the lease is
/// not. The extra path is reported as `task.commit_extra`.
#[test]
fn finish_commits_unrecorded_modification_under_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    std::fs::write(root.join("lib/a.rs"), "changed\n").unwrap();
    std::fs::write(root.join("other/x.rs"), "changed\n").unwrap();
    l.record_base(&id, "lib/b.rs", None).unwrap();
    std::fs::write(root.join("lib/b.rs"), "y\n").unwrap();
    let (t, g) = finish_allowing_stray(&l, &id).unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(git(root, &["show", "HEAD:lib/a.rs"]), "changed\n");
    assert_eq!(git(root, &["show", "HEAD:lib/b.rs"]), "y\n");
    assert_eq!(git(root, &["show", "HEAD:other/x.rs"]), "x\n");
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "M other/x.rs");
    assert_eq!(commit_extra(&l), vec!["lib/a.rs".to_string()]);
}

/// A modification already staged (index only) under the lease is committed.
#[test]
fn finish_commits_staged_modification_under_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    std::fs::write(root.join("lib/c.rs"), "staged\n").unwrap();
    git(root, &["add", "lib/c.rs"]);
    l.finish(&id, "w1").unwrap();
    assert_eq!(git(root, &["show", "HEAD:lib/c.rs"]), "staged\n");
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "");
}

/// An untracked new file under the lease is committed; an ignored one, build
/// output, and an untracked file outside the lease are not.
#[test]
fn finish_commits_untracked_file_under_lease() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n*.tmp\n").unwrap();
    git(root, &["commit", "-q", "-am", "ignore tmp"]);
    std::fs::write(root.join("lib/new.rs"), "n\n").unwrap();
    std::fs::write(root.join("lib/scratch.tmp"), "t\n").unwrap();
    std::fs::create_dir_all(root.join("lib/__pycache__")).unwrap();
    std::fs::write(root.join("lib/__pycache__/m.pyc"), "b").unwrap();
    std::fs::write(root.join("other/new.rs"), "o\n").unwrap();
    finish_allowing_stray(&l, &id).unwrap();
    assert!(in_head(root, "lib/new.rs"));
    assert!(!in_head(root, "lib/scratch.tmp"));
    assert!(!in_head(root, "lib/__pycache__/m.pyc"));
    assert!(!in_head(root, "other/new.rs"));
    assert!(root.join("lib/scratch.tmp").exists());
    assert_eq!(commit_extra(&l), vec!["lib/new.rs".to_string()]);
}

/// A committed task shows its commit, including a path task_done committed
/// without a hook recording it as touched; memory nodes come last.
#[test]
fn task_diff_shows_commit_with_untouched_path() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    // As in a real project: state ignored, memory committed.
    std::fs::write(
        root.join(".gitignore"),
        "/.jonggrang/*\n!/.jonggrang/memory/\n",
    )
    .unwrap();
    git(root, &["commit", "-q", "-am", "ignore"]);
    std::fs::write(root.join("lib/a.rs"), "changed\n").unwrap();
    l.record_base(&id, "lib/b.rs", Some("x\n".into())).unwrap();
    std::fs::write(root.join("lib/b.rs"), "y\n").unwrap();
    std::fs::create_dir_all(root.join(memory::NODES_DIR)).unwrap();
    let node = format!("{}/n1.md", memory::NODES_DIR);
    std::fs::write(root.join(&node), "note\n").unwrap();
    l.record_base(&id, &node, None).unwrap();
    // Before done: worktree diff, the untouched path marked.
    let w = task_diff(&l, &id).unwrap();
    assert_eq!(w.source, DiffSource::Worktree);
    assert_eq!(w.untouched, vec!["lib/a.rs".to_string()]);
    assert!(w
        .text
        .contains("untouched under lease: lib/a.rs\n--- a/lib/a.rs\n+++ b/lib/a.rs"));
    assert!(w.text.contains("+y"));
    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    let sha = t.note.clone().unwrap();
    let c = task_diff(&l, &id).unwrap();
    assert_eq!(c.source, DiffSource::Commit);
    assert_eq!(c.commit.as_deref(), Some(sha.as_str()));
    let a = c
        .text
        .find("+++ b/lib/a.rs")
        .expect("commit diff lists lib/a.rs");
    assert!(c.text.contains("+++ b/lib/b.rs"));
    let m = c
        .text
        .find(&format!("+++ b/{node}"))
        .expect("memory node shown");
    assert!(a < m, "memory nodes come after the code");
    assert!(!c.text.contains("other/x.rs"));
}

/// An uncommitted task in `done` (nothing to commit) or with a bogus note
/// falls back to the touched-path diff.
#[test]
fn task_diff_without_commit_uses_worktree() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    l.record_base(&id, "lib/c.rs", Some("x\n".into())).unwrap();
    std::fs::write(root.join("lib/c.rs"), "z\n").unwrap();
    let w = task_diff(&l, &id).unwrap();
    assert_eq!((w.source, w.commit.clone()), (DiffSource::Worktree, None));
    assert!(w.untouched.is_empty());
    assert_eq!(
        w.text,
        "--- a/lib/c.rs\n+++ b/lib/c.rs\n@@ -1 +1 @@\n-x\n+z\n"
    );
    assert_eq!(gate::commit_diff(root, "not-a-sha"), None);
    assert_eq!(gate::commit_diff(root, "deadbeef"), None);
}

/// Nothing changed outside touched: no `task.commit_extra` event.
#[test]
fn finish_without_extras_emits_no_commit_extra() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    l.record_base(&id, "lib/b.rs", None).unwrap();
    std::fs::write(root.join("lib/b.rs"), "y\n").unwrap();
    l.finish(&id, "w1").unwrap();
    assert!(commit_extra(&l).is_empty());
}

fn ids(ts: &[Task]) -> Vec<&str> {
    ts.iter().map(|t| t.id.as_str()).collect()
}

/// D3: forward references within one plan resolve; an invalid plan adds
/// nothing; cycles are reported.
#[test]
fn d3_add_tasks_order_independent_and_atomic() {
    let (_d, l) = setup();
    let plan = parse_plan("- {id: f1, title: F1, deps: [f2]}\n- {id: f2, title: F2}\n").unwrap();
    let added = l.add_tasks(plan).unwrap();
    assert_eq!(ids(&added), vec!["f1", "f2"]);
    assert_eq!(l.get_task("f1").unwrap().deps, vec!["f2"]);
    assert_eq!(ids(&l.ready_tasks().unwrap()), vec!["f2"]);

    let plan = parse_plan("- {id: p1, title: P1}\n- {id: p2, title: P2, deps: [zzz]}\n").unwrap();
    let e = l.add_tasks(plan).unwrap_err().to_string();
    assert!(e.contains("zzz"), "{e}");
    assert!(l.get_task("p1").is_err(), "invalid plan must add nothing");

    let plan = parse_plan(
        "- {id: c1, title: C1, deps: [c3]}\n- {id: c2, title: C2, deps: [c1]}\n- {id: c3, title: C3, deps: [c2]}\n",
    )
    .unwrap();
    let e = l.add_tasks(plan).unwrap_err().to_string();
    assert!(
        e.contains("cycle") && e.contains("c1") && e.contains("c3"),
        "{e}"
    );
    assert!(l.get_task("c1").is_err());

    // deps on board tasks and auto ids work too
    let mut a = nt("auto", &[]);
    a.deps = vec!["f1".into()];
    let added = l.add_tasks(vec![a, nt("auto2", &[])]).unwrap();
    assert_eq!(added.len(), 2);
    assert_ne!(added[0].id, added[1].id);
    // id already on the board
    let mut x = nt("x", &[]);
    x.id = Some("f1".into());
    assert!(matches!(l.add_tasks(vec![x]), Err(Error::Conflict(_))));
}

/// D4: unknown fields are rejected, with the field name and task title.
#[test]
fn d4_plan_unknown_fields_rejected() {
    let e = parse_plan("- {id: u1, title: U, pathz: [\"x\"]}\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("pathz") && e.contains("\"U\""), "{e}");
    let e = parse_plan("- {title: G, graph: {nodez: [a]}}\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("nodez"), "{e}");
    let e = parse_plan("- {title: P, preview: {browsr: /x}}\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("browsr"), "{e}");
}

/// D8: unusable agent kinds, absolute / `..` globs and odd ids are rejected.
#[test]
fn d8_task_field_validation() {
    let (_d, l) = setup();
    let mut t = nt("x", &[]);
    t.agent = Some("nosuch".into());
    assert!(matches!(l.add_task(t), Err(Error::Invalid(_))));
    assert!(matches!(
        l.add_task(nt("x", &["/etc/**"])),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        l.add_task(nt("x", &["../**"])),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        l.add_task(nt("x", &["src/../../x"])),
        Err(Error::Invalid(_))
    ));
    let mut t = nt("x", &[]);
    t.id = Some("a b;rm".into());
    assert!(matches!(l.add_task(t.clone()), Err(Error::Invalid(_))));
    assert!(matches!(l.add_tasks(vec![t]), Err(Error::Invalid(_))));
    let mut ok = nt("ok", &["./src/**"]);
    ok.id = Some("T-1.a_b".into());
    ok.agent = Some("pi".into());
    assert_eq!(l.add_task(ok).unwrap().paths, vec!["src/**"]);
    assert!(l.list_tasks(None).unwrap().len() == 1);
}

/// D9: a duplicate id inside one plan is an error.
#[test]
fn d9_duplicate_id_in_plan() {
    let e = parse_plan("- {id: d1, title: A}\n- {id: d1, title: B}\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("d1") && e.contains("more than once"), "{e}");
    let (_d, l) = setup();
    let mut a = nt("a", &[]);
    a.id = Some("d1".into());
    let e = l.add_tasks(vec![a.clone(), a]).unwrap_err().to_string();
    assert!(e.contains("more than once"), "{e}");
    assert!(l.list_tasks(None).unwrap().is_empty());
}

#[test]
fn meta_take_is_once() {
    let (_d, l) = setup();
    assert_eq!(l.get_meta("kickoff:w1").unwrap(), None);
    l.set_meta("kickoff:w1", "hi").unwrap();
    assert_eq!(l.get_meta("kickoff:w1").unwrap().as_deref(), Some("hi"));
    let l2 = SqliteLedger::open(l.root()).unwrap();
    assert_eq!(l.take_meta("kickoff:w1").unwrap().as_deref(), Some("hi"));
    assert_eq!(l2.take_meta("kickoff:w1").unwrap(), None);
    assert_eq!(l.get_meta("kickoff:w1").unwrap(), None);
}

// ───────────────────────── project memory ─────────────────────────

fn learning(kind: &str, title: &str, about: &[&str]) -> Learning {
    Learning {
        kind: kind.into(),
        title: title.into(),
        body: format!("{title}. Why: it matters."),
        about: about.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

fn git_repo() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    std::fs::write(
        root.join(".gitignore"),
        "/.jonggrang/*\n!/.jonggrang/memory/\n",
    )
    .unwrap();
    git(root, &["add", "-A"]);
    git(
        root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    let l = SqliteLedger::open(root).unwrap();
    (d, l)
}

#[test]
fn memory_add_is_committed_with_the_task() {
    let (d, l) = git_repo();
    let root = d.path();
    agent(&l, "w1", Role::Worker, "claude");
    let a = l.add_task(nt("todo store", &["src/**"])).unwrap();
    l.next_task("w1").unwrap();
    l.record_base(&a.id, "src/a.rs", None).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
    let by = MemBy {
        agent: Some("w1".into()),
        task: Some(a.id.clone()),
        branch: None,
    };
    let ls = vec![
        learning("decision", "Todos live in SQLite", &["src/**"]),
        learning("gotcha", "IDs are strings", &["src/a.rs"]),
    ];
    let nodes = l.mem_add(&by, &ls).unwrap();
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|n| n.by.task.as_deref() == Some("t1")));
    assert_eq!(
        nodes[0].by.branch.as_deref(),
        memory::branch(root).as_deref()
    );
    // Re-running (e.g. task_done refused first) does not duplicate.
    let again = l.mem_add(&by, &ls).unwrap();
    assert_eq!(again, nodes);
    assert_eq!(memory::scan(root).1.len(), 2);
    // Secret-looking content is refused, nothing written.
    let mut bad = learning("fact", "creds", &[]);
    bad.body = "use AKIAABCDEFGHIJKLMNOP".into();
    assert!(matches!(l.mem_add(&by, &[bad]), Err(Error::Refused(_))));
    assert_eq!(memory::scan(root).1.len(), 2);

    let (t, g) = l.finish(&a.id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    let mut files: Vec<String> = git(root, &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .map(String::from)
        .collect();
    files.sort();
    let mut want: Vec<String> = nodes.iter().map(|n| memory::node_rel(&n.id)).collect();
    want.push("src/a.rs".into());
    want.sort();
    assert_eq!(files, want);
    // Not active any more: refused.
    assert!(matches!(
        l.mem_add(&by, &[learning("fact", "late", &[])]),
        Err(Error::Refused(_))
    ));
}

#[test]
fn memory_index_rebuilds_and_searches() {
    let (d, l) = setup();
    let root = d.path();
    let human = MemBy::default();
    let a = l
        .mem_add(
            &human,
            &[learning(
                "decision",
                "Use SQLite for todos",
                &["src/todos/**"],
            )],
        )
        .unwrap()
        .remove(0);
    let mut lb = learning("gotcha", "Handler retries twice", &["src/api/**"]);
    lb.links = vec![a.id.clone()];
    let b = l.mem_add(&human, &[lb]).unwrap().remove(0);
    assert!(!l.mem_sync().unwrap(), "index already current");

    // Text search (FTS5 in the bundled SQLite), prefix match, ranking.
    assert!(l.mem_fts());
    let hits = l.mem_search(Some("sqlit"), None, 10).unwrap();
    assert_eq!(hits[0].node.id, a.id);
    assert!(hits[0].via.is_none());
    // Neighbour of a hit comes along.
    assert!(hits
        .iter()
        .any(|h| h.node.id == b.id && h.via.as_deref() == Some(&a.id)));
    // Path search.
    let hits = l.mem_search(None, Some("src/api/x.rs"), 10).unwrap();
    assert_eq!(hits[0].node.id, b.id);
    assert_eq!(hits.len(), 2);
    assert!(l
        .mem_search(Some("nothing-like-this"), None, 10)
        .unwrap()
        .is_empty());

    // A file added behind the ledger's back (e.g. by `git merge`) is indexed.
    let ext = MemNode {
        id: memory::new_ulid(),
        kind: "convention".into(),
        title: "Errors use thiserror".into(),
        about: vec!["src/**".into()],
        created: memory::rfc3339(0),
        body: "Always.".into(),
        ..Default::default()
    };
    memory::write_node(root, &ext).unwrap();
    let hits = l.mem_search(Some("thiserror"), None, 10).unwrap();
    assert_eq!(hits[0].node.id, ext.id);
    assert!(!l.mem_sync().unwrap());

    // Supersede: old node leaves search, get shows the chain.
    let mut lc = learning("decision", "Use Postgres for todos", &["src/todos/**"]);
    lc.supersedes = vec![a.id[..20].to_string()];
    let c = l.mem_add(&human, &[lc]).unwrap().remove(0);
    let hits = l.mem_search(Some("todos"), None, 10).unwrap();
    assert!(hits.iter().all(|h| h.node.id != a.id));
    let v = l.mem_get(&c.id).unwrap();
    assert!(v.head);
    assert_eq!(v.chain[0].id, a.id);
    let v = l.mem_get(&a.id.to_lowercase()).unwrap();
    assert!(!v.head);
    assert_eq!(v.superseded_by, vec![c.id.clone()]);
    assert!(v.links.iter().any(|n| n.id == b.id));

    // Claim context: lease globs pick matching heads + neighbours.
    let ctx = l
        .mem_context(&["src/api/**".into()], memory::CONTEXT_CHARS)
        .unwrap()
        .unwrap();
    assert!(ctx.contains("Handler retries twice"), "{ctx}");
    assert!(ctx.contains("Errors use thiserror"), "{ctx}");
    assert!(ctx.contains("↳ linked decision: Use Postgres"), "{ctx}");
    assert!(!ctx.contains("Use SQLite"), "superseded: {ctx}");
    assert!(ctx.chars().count() <= memory::CONTEXT_CHARS);
    assert!(l.mem_context(&["web/**".into()], 1500).unwrap().is_none());

    // Deleting a file (e.g. checkout of another branch) drops it from the index.
    std::fs::remove_file(root.join(memory::node_rel(&ext.id))).unwrap();
    assert!(l
        .mem_search(Some("thiserror"), None, 10)
        .unwrap()
        .is_empty());
}

// ───────────────────────── task_wait ─────────────────────────

/// Two workers, t1 (src/a/**) for w1 and t2 (src/b/**) for w2, both claimed.
fn two_claimed() -> (tempfile::TempDir, SqliteLedger) {
    let (d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    agent(&l, "w2", Role::Worker, "claude");
    l.add_task(nt("a", &["src/a/**"])).unwrap();
    l.add_task(nt("b", &["src/b/**"])).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t2");
    (d, l)
}

#[test]
fn wait_keeps_task_and_leases_and_resumes() {
    let (_d, l) = two_claimed();
    let r = l
        .wait_task("w2", Some("t1"), None, "needs the store")
        .unwrap();
    let WaitResult::Waiting { wait } = r else {
        panic!("{r:?}")
    };
    assert_eq!(wait.task_id, "t2");
    assert_eq!(wait.on_task.as_deref(), Some("t1"));
    assert_eq!(wait.on_status, Some(TaskStatus::Claimed));
    let t2 = l.get_task("t2").unwrap();
    assert_eq!(t2.status, TaskStatus::Waiting);
    assert_eq!(t2.assignee.as_deref(), Some("w2"));
    // Still w2's current task: no other task for w2, leases kept.
    assert_eq!(l.current_task("w2").unwrap().unwrap().id, "t2");
    assert!(matches!(l.next_task("w2"), Err(Error::Refused(_))));
    assert!(l.leases().unwrap().iter().any(|x| x.task_id == "t2"));
    assert_eq!(l.waits().unwrap().len(), 1);
    // set_status cannot make a task wait.
    assert!(matches!(
        l.set_status("t1", TaskStatus::Waiting, None),
        Err(Error::Refused(_))
    ));
    let t = l.resume("t2", "t1 is done").unwrap();
    assert_eq!(t.status, TaskStatus::Running);
    assert!(l.waits().unwrap().is_empty());
    assert!(matches!(l.resume("t2", "again"), Err(Error::Refused(_))));
    let kinds: Vec<String> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert!(kinds.contains(&"task.waiting".to_string()));
    assert!(kinds.contains(&"task.resumed".to_string()));
}

#[test]
fn wait_validation_and_ready_answers() {
    let (_d, l) = two_claimed();
    agent(&l, "w3", Role::Worker, "claude");
    // No current task / nothing to wait on / own task / unknown task.
    assert!(matches!(
        l.wait_task("w3", Some("t1"), None, ""),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        l.wait_task("w2", None, None, ""),
        Err(Error::Invalid(_))
    ));
    let e = l.wait_task("w2", Some("t2"), None, "").unwrap_err();
    assert!(e.to_string().contains("your own task"), "{e}");
    assert!(matches!(
        l.wait_task("w2", Some("t9"), None, ""),
        Err(Error::Invalid(_))
    ));
    // Path not leased by another task: free now.
    match l.wait_task("w2", None, Some("src/c/x.rs"), "").unwrap() {
        WaitResult::Ready { message } => assert!(message.contains("free now"), "{message}"),
        r => panic!("{r:?}"),
    }
    // Own lease does not count as "held".
    assert!(matches!(
        l.wait_task("w2", None, Some("src/b/x.rs"), "").unwrap(),
        WaitResult::Ready { .. }
    ));
    // Done target: continue at once.
    l.finish("t1", "w1").unwrap();
    match l.wait_task("w2", Some("t1"), None, "").unwrap() {
        WaitResult::Ready { message } => {
            assert!(message.contains("t1 is already done"), "{message}")
        }
        r => panic!("{r:?}"),
    }
    assert_eq!(l.get_task("t2").unwrap().status, TaskStatus::Claimed);
    // Blocked target: refused (it would never end).
    l.add_task(nt("c", &["src/c/**"])).unwrap();
    l.next_task("w1").unwrap();
    l.set_status("t3", TaskStatus::Blocked, Some("stuck"))
        .unwrap();
    let e = l.wait_task("w2", Some("t3"), None, "").unwrap_err();
    assert!(e.to_string().contains("blocked (stuck)"), "{e}");
}

#[test]
fn path_wait_and_cycle_refusal() {
    let (_d, l) = two_claimed();
    // w2 waits on a path t1 holds.
    match l
        .wait_task("w2", None, Some("src/a/store.rs"), "needs store")
        .unwrap()
    {
        WaitResult::Waiting { wait } => {
            assert_eq!(wait.on_path.as_deref(), Some("src/a/store.rs"))
        }
        r => panic!("{r:?}"),
    }
    // w1 waiting on t2 would close t1 → t2 → t1 (t2 waits on t1's path).
    let e = l
        .wait_task("w1", Some("t2"), None, "needs b")
        .unwrap_err()
        .to_string();
    assert!(e.contains("deadlock: t1 → t2 → t1"), "{e}");
    assert!(e.contains("t2 (w2) waits on t1"), "{e}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Claimed);
    // Editing on its own (mark_running) resumes a waiting task.
    let t = l.mark_running("t2").unwrap();
    assert_eq!(t.status, TaskStatus::Running);
    assert!(l.waits().unwrap().is_empty());
    // Now the wait is fine; blocking/finishing clears it.
    assert!(matches!(
        l.wait_task("w1", Some("t2"), None, "").unwrap(),
        WaitResult::Waiting { .. }
    ));
    l.set_status("t1", TaskStatus::Blocked, Some("x")).unwrap();
    assert!(l.waits().unwrap().is_empty());
    assert!(l.leases().unwrap().iter().all(|x| x.task_id != "t1"));
}

#[test]
fn cas_meta_and_resume_with() {
    let (_d, l) = two_claimed();
    assert!(l.cas_meta("k", None, "1").unwrap());
    assert!(!l.cas_meta("k", None, "2").unwrap());
    assert!(l.cas_meta("k", Some("1"), "2").unwrap());
    assert_eq!(l.get_meta("k").unwrap().as_deref(), Some("2"));
    l.wait_task("w2", Some("t1"), None, "").unwrap();
    l.resume_with("t2", "t1 done", Some(("wake:w2", "hello")))
        .unwrap();
    assert_eq!(l.meta_keys("wake:").unwrap(), vec!["wake:w2".to_string()]);
    // A second resumer gets nothing and stores nothing.
    assert!(l
        .resume_with("t2", "again", Some(("wake:x", "no")))
        .is_err());
    assert!(l.get_meta("wake:x").unwrap().is_none());
}

#[test]
fn task_commit_message_wraps_goal_and_adds_trailers() {
    let (_d, l) = setup();
    agent(&l, "worker-1", Role::Worker, "claude");
    let mut n = nt("Todo store", &["a/**"]);
    n.id = Some("t9".into());
    n.goal = "word ".repeat(40);
    l.add_task(n).unwrap();
    let t = l.next_task("worker-1").unwrap().unwrap();
    let m = crate::task_commit_message(&t);
    let lines: Vec<&str> = m.lines().collect();
    assert_eq!(lines[0], "t9: Todo store");
    assert_eq!(lines[1], "");
    assert!(lines.iter().all(|l| l.len() <= 72), "{m}");
    assert!(m.ends_with(
        "\nJonggrang-Task: t9\nJonggrang-Agent: worker-1\nCo-authored-by: jonggrang-dev <koko@jonggrang.dev>\n"
    ), "{m}");
}

#[test]
fn task_commit_message_renders_commit_fields_in_order() {
    let (_d, l) = setup();
    agent(&l, "worker-1", Role::Worker, "claude");
    let mut n = nt("Todo store", &["a/**"]);
    n.id = Some("t9".into());
    n.goal = "Store todos.".into();
    l.add_task(n).unwrap();
    let t = l.next_task("worker-1").unwrap().unwrap();
    let c = CommitFields {
        // Given out of order and with a blank field: order is the
        // convention's, blanks are dropped, long text wraps indented.
        caveats: Some("None known.".into()),
        why: Some("Handlers need\n  a store.".into()),
        context: Some("t1 of the todo plan.".into()),
        what: Some("long ".repeat(30)),
        tradeoff: Some("   ".into()),
    };
    let m = crate::task_commit_message_with(&t, &c);
    assert!(
        m.starts_with(
            "t9: Todo store\n\nStore todos.\n\nContext: t1 of the todo plan.\nWhat: long"
        ),
        "{m}"
    );
    assert!(m.contains("\n  long"), "{m}");
    assert!(
        m.contains("\nWhy: Handlers need a store.\nCaveats: None known.\n\nJonggrang-Task: t9\n"),
        "{m}"
    );
    assert!(!m.contains("Tradeoff"), "{m}");
    assert!(m.lines().all(|l| l.len() <= 72), "{m}");
    // No fields: the plain message.
    assert_eq!(
        crate::task_commit_message_with(&t, &CommitFields::default()),
        crate::task_commit_message(&t)
    );
}

#[test]
fn finish_with_puts_commit_fields_in_the_commit() {
    let d = repo();
    let root = d.path();
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1", Role::Worker, "claude");
    let a = l.add_task(nt("fields", &["a.txt"])).unwrap();
    l.next_task("w1").unwrap();
    l.record_base(&a.id, "a.txt", None).unwrap();
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    let c = CommitFields {
        what: Some("Adds a.".into()),
        why: Some("Needed.".into()),
        ..CommitFields::default()
    };
    let (t, g) = l.finish_with(&a.id, "w1", &c).unwrap();
    assert!(g.passed && t.status == TaskStatus::Done);
    let body = git(root, &["log", "-1", "--format=%B"]);
    assert!(body.contains("\nWhat: Adds a.\nWhy: Needed.\n"), "{body}");
    assert!(body.contains("Jonggrang-Task: "), "{body}");
}

/// Cargo rewrites Cargo.lock when a Cargo.toml dependency changes; the
/// task commit takes it along (nearest lock above the manifest).
#[test]
fn commit_includes_cargo_lock_when_a_manifest_changed() {
    let d = repo();
    let root = d.path();
    std::fs::create_dir_all(root.join("crates/x")).unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    for f in [
        "Cargo.lock",
        "crates/x/Cargo.toml",
        "sub/Cargo.lock",
        "sub/Cargo.toml",
    ] {
        std::fs::write(root.join(f), "v1\n").unwrap();
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "crates"]);
    for f in ["Cargo.lock", "crates/x/Cargo.toml", "sub/Cargo.lock"] {
        std::fs::write(root.join(f), "v2\n").unwrap();
    }
    // Only crates/x/Cargo.toml was touched: the root lock comes along, the
    // unrelated sub/Cargo.lock does not.
    let sha = gate::commit_paths(root, &["crates/x/Cargo.toml".into()], "x").unwrap();
    assert!(sha.is_some());
    let mut files: Vec<String> = git(root, &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .map(String::from)
        .collect();
    files.sort();
    assert_eq!(files, vec!["Cargo.lock", "crates/x/Cargo.toml"]);
    // A manifest touch with a clean lock commits just the manifest.
    std::fs::write(root.join("sub/Cargo.toml"), "v3\n").unwrap();
    git(root, &["checkout", "--", "sub/Cargo.lock"]);
    gate::commit_paths(root, &["sub/Cargo.toml".into()], "y").unwrap();
    let files = git(root, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files.trim(), "sub/Cargo.toml");
}

// ───────────── agent identity: ids, names, aliases ─────────────

fn new_agent(l: &SqliteLedger, name: &str) -> String {
    l.register_agent(AgentInfo {
        id: String::new(),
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
    l.resolve_agent(name).unwrap().unwrap()
}

/// A ledger from before agent ids (`agents.name` was the key) opens with
/// id = old name, so stored assignees and old `JG_AGENT` values still work.
#[test]
fn old_schema_agents_migrate_to_id_equals_name() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join(".jonggrang")).unwrap();
    {
        let c = Connection::open(db_path(d.path())).unwrap();
        c.execute_batch(
            "CREATE TABLE agents (name TEXT PRIMARY KEY, role TEXT NOT NULL, kind TEXT NOT NULL,
                pane_id TEXT, status TEXT NOT NULL, context_used REAL, last_seen INTEGER NOT NULL);
             INSERT INTO agents VALUES ('worker-1', 'worker', 'claude', 'w1:p1', 'idle', 0.5, 7);
             INSERT INTO agents VALUES ('lead', 'lead', 'claude', NULL, 'idle', NULL, 7);",
        )
        .unwrap();
    }
    let l = SqliteLedger::open(d.path()).unwrap();
    let a = l.get_agent("worker-1").unwrap();
    assert_eq!((a.id.as_str(), a.name.as_str()), ("worker-1", "worker-1"));
    assert!(a.aliases.is_empty());
    assert_eq!(a.pane_id.as_deref(), Some("w1:p1"));
    assert_eq!(a.context_used, Some(0.5));
    // Works as before: claim, current task, assignee = the old name.
    let t = l.add_task(nt("x", &["x/**"])).unwrap();
    assert_eq!(l.next_task("worker-1").unwrap().unwrap().id, t.id);
    assert_eq!(
        l.get_task(&t.id).unwrap().assignee.as_deref(),
        Some("worker-1")
    );
    // New agents get a<N> ids next to the migrated ones; reopening is a no-op.
    assert_eq!(new_agent(&l, "worker-2"), "a1");
    drop(l);
    let l = SqliteLedger::open(d.path()).unwrap();
    assert_eq!(l.list_agents().unwrap().len(), 3);
}

#[test]
fn ids_are_allocated_and_names_aliases_resolve() {
    let (_d, l) = setup();
    let a = new_agent(&l, "worker-1");
    let b = new_agent(&l, "worker-2");
    assert_eq!((a.as_str(), b.as_str()), ("a1", "a2"));
    // Re-registering by name updates the same agent.
    assert_eq!(new_agent(&l, "worker-1"), "a1");
    assert_eq!(l.list_agents().unwrap().len(), 2);
    // Data stores the id; any of id/name resolves for the API.
    let t = l.add_task(nt("x", &["x/**"])).unwrap();
    l.next_task("worker-1").unwrap();
    assert_eq!(l.get_task(&t.id).unwrap().assignee.as_deref(), Some("a1"));
    assert_eq!(l.current_task("a1").unwrap().unwrap().id, t.id);

    let r = l.rename_agent("worker-1", "builder").unwrap();
    assert_eq!((r.id.as_str(), r.name.as_str()), ("a1", "builder"));
    assert_eq!(r.aliases, vec!["worker-1"]);
    for who in ["a1", "builder", "worker-1"] {
        assert_eq!(
            l.resolve_agent(who).unwrap().as_deref(),
            Some("a1"),
            "{who}"
        );
        assert_eq!(l.current_task(who).unwrap().unwrap().id, t.id, "{who}");
    }
    l.heartbeat("worker-1", Some("working"), None).unwrap();
    assert_eq!(l.get_agent("builder").unwrap().status, "working");
    // Duplicates (name, alias or id of another agent) and bad names refuse.
    for taken in ["worker-2", "a2", "a1"] {
        assert!(l.rename_agent("builder", taken).is_err(), "{taken}");
    }
    assert!(matches!(
        l.rename_agent("worker-2", "worker-1"),
        Err(Error::Conflict(_))
    ));
    for bad in ["*", "Bob", "", "-x", "a7", "has space"] {
        assert!(
            matches!(l.rename_agent("builder", bad), Err(Error::Invalid(_))),
            "{bad:?}"
        );
    }
    // A new agent can't take another's name or alias either.
    for taken in ["builder", "worker-1"] {
        let r = l.register_agent(AgentInfo {
            id: "a9".into(),
            name: taken.into(),
            ..l.get_agent("worker-2").unwrap()
        });
        assert!(matches!(r, Err(Error::Conflict(_))), "{taken}: {r:?}");
    }
    let renamed_back = l.rename_agent("a1", "worker-1").unwrap();
    assert_eq!(renamed_back.aliases, vec!["builder"]);
    assert_eq!(l.resolve_agent("nobody").unwrap(), None);
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "agent.renamed"));
}

/// The commit trailer names the agent by its current name.
#[test]
fn commit_trailer_uses_current_name() {
    let d = repo();
    let root = d.path();
    let l = SqliteLedger::open(root).unwrap();
    let id = new_agent(&l, "worker-1");
    let t = l.add_task(nt("named", &["a.txt"])).unwrap();
    l.next_task(&id).unwrap();
    l.rename_agent(&id, "builder").unwrap();
    l.record_base(&t.id, "a.txt", None).unwrap();
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    let (t, g) = l.finish(&t.id, "worker-1").unwrap();
    assert!(g.passed && t.status == TaskStatus::Done);
    let body = git(root, &["log", "-1", "--format=%B"]);
    assert!(body.contains("Jonggrang-Agent: builder\n"), "{body}");
}

#[test]
fn hidden_origin_is_remembered_until_shown() {
    let (_d, l) = setup();
    assert!(l.hidden_agents().unwrap().is_empty());
    l.hide_agent("a2", "team").unwrap();
    assert_eq!(l.hidden_origin("a2").unwrap().as_deref(), Some("team"));
    assert!(l.hidden_origin("a1").unwrap().is_none());
    assert_eq!(
        l.hidden_agents().unwrap(),
        vec![("a2".into(), "team".into())]
    );
    assert_eq!(l.unhide_agent("a2").unwrap().as_deref(), Some("team"));
    assert!(l.hidden_agents().unwrap().is_empty());
}

#[test]
fn agent_workspace_round_trips() {
    let (_d, l) = setup();
    assert_eq!(l.agent_workspace("a1").unwrap(), None);
    l.set_agent_workspace("a1", "w2").unwrap();
    assert_eq!(l.agent_workspace("a1").unwrap().as_deref(), Some("w2"));
}

#[test]
fn unhiding_drops_the_compact_mark() {
    let (_d, l) = setup();
    l.hide_agent("a2", "team").unwrap();
    l.mark_compact_hidden("a2").unwrap();
    l.hide_agent("a3", "team").unwrap();
    l.mark_compact_hidden("a3").unwrap();
    assert_eq!(l.compact_hidden().unwrap(), vec!["a2", "a3"]);
    l.unhide_agent("a2").unwrap();
    // Hidden again by hand: not compact's any more.
    l.hide_agent("a2", "team").unwrap();
    assert_eq!(l.compact_hidden().unwrap(), vec!["a3"]);
    assert!(l.take_compact_hidden("a3").unwrap());
    assert!(!l.take_compact_hidden("a3").unwrap());
    assert!(l.compact_hidden().unwrap().is_empty());
}

/// A touched path that another task leases now (a retried task's touched
/// list still names it) is left out of the commit and reported in
/// `left_out` and a `task.commit_left_out` event. A touched file back at
/// HEAD is not committed either.
#[test]
fn finish_leaves_out_paths_another_task_leases_now() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    // t touched other/x.rs earlier; t2 leases other/** and edits it now.
    l.record_base(&id, "other/x.rs", None).unwrap();
    agent(&l, "w2", Role::Worker, "claude");
    let t2 = l.add_task(nt("t2", &["other/**"])).unwrap();
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, t2.id);
    std::fs::write(root.join("other/x.rs"), "t2's work\n").unwrap();
    // Its own change, and a touched file restored to HEAD.
    l.record_base(&id, "lib/b.rs", None).unwrap();
    std::fs::write(root.join("lib/b.rs"), "mine\n").unwrap();
    l.record_base(&id, "lib/c.rs", None).unwrap();

    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(
        g.left_out,
        vec![format!("other/x.rs (leased by task {})", t2.id)]
    );
    let files = git(root, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files.trim(), "lib/b.rs");
    assert_eq!(git(root, &["show", "HEAD:other/x.rs"]), "x\n");
    assert_eq!(
        git(root, &["status", "--porcelain"]).trim(),
        "M other/x.rs",
        "t2's edit stays in the working tree"
    );
    let left: Vec<_> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "task.commit_left_out")
        .collect();
    assert_eq!(left.len(), 1);
}

/// When every touched path is foreign or back at HEAD, no commit is made.
#[test]
fn finish_makes_no_commit_when_only_foreign_or_unchanged_paths_remain() {
    let (d, l, id) = deletion_repo();
    let root = d.path();
    let head = git(root, &["rev-parse", "HEAD"]);
    l.record_base(&id, "other/x.rs", None).unwrap();
    l.record_base(&id, "lib/a.rs", None).unwrap();
    agent(&l, "w2", Role::Worker, "claude");
    l.add_task(nt("t2", &["other/**"])).unwrap();
    l.next_task("w2").unwrap();
    std::fs::write(root.join("other/x.rs"), "t2's work\n").unwrap();
    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.note, None, "no commit");
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(g.left_out.len(), 1);
}

/// task_done of a task that resolves a merge commits it with both parents,
/// even though `git commit -- <paths>` is refused during a merge.
#[test]
fn finish_commits_a_resolved_merge() {
    let d = repo();
    let root = d.path().to_path_buf();
    std::fs::write(root.join("a.txt"), "base\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "a"]);
    let main = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&root, &["checkout", "-q", "-b", "other"]);
    std::fs::write(root.join("a.txt"), "theirs\n").unwrap();
    git(&root, &["commit", "-q", "-am", "theirs"]);
    git(&root, &["checkout", "-q", main.trim()]);
    std::fs::write(root.join("a.txt"), "ours\n").unwrap();
    git(&root, &["commit", "-q", "-am", "ours"]);
    // Conflicts: exits non-zero and leaves MERGE_HEAD.
    let _ = Command::new("git")
        .args(["merge", "-q", "other"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(gate::merge_in_progress(&root));
    let l = SqliteLedger::open(&root).unwrap();
    agent(&l, "w", Role::Worker, "claude");
    let t = l.add_task(nt("merge", &["a.txt"])).unwrap();
    l.next_task("w").unwrap();
    l.record_base(&t.id, "a.txt", None).unwrap();
    std::fs::write(root.join("a.txt"), "resolved\n").unwrap();
    let (t, g) = l.finish(&t.id, "w").expect("finish");
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    let parents = git(&root, &["rev-list", "--parents", "-n1", "HEAD"]);
    assert_eq!(parents.split_whitespace().count(), 3, "{parents}");
    assert_eq!(git(&root, &["show", "HEAD:a.txt"]).trim(), "resolved");
}

#[test]
fn board_events_carry_the_state_their_write_left() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    l.add_task(nt("a", &["src/**"])).unwrap();
    let t = l.next_task("w1").unwrap().unwrap();
    let ev = l.events_since(0).unwrap();
    let added = ev.iter().find(|e| e.kind == "task.added").unwrap();
    // The write that added it saw it queued; the claim happened later.
    assert_eq!(added.data["delta"]["task"]["status"], "queued");
    assert_eq!(added.data["delta"]["task"]["paths"], json!(["src/**"]));
    let claimed = ev.iter().rev().find(|e| e.kind == "task.claimed").unwrap();
    let d = &claimed.data["delta"];
    assert_eq!(d["task"]["id"], json!(t.id));
    assert_eq!(d["task"]["status"], "claimed");
    assert_eq!(d["task"]["assignee"], "w1");
    assert_eq!(d["leases"][0]["glob"], "src/**");
    assert_eq!(d["agent"]["name"], "w1");
    // Other kinds are left alone.
    let s = l
        .emit("x.one", Some(&t.id), Some("w1"), json!({"a": 1}))
        .unwrap();
    let e = l.events_since(s - 1).unwrap();
    assert_eq!(e[0].data, json!({"a": 1}));
}

#[test]
fn events_page_walks_back_from_the_newest() {
    let (_d, l) = setup();
    let seqs: Vec<i64> = (0..5)
        .map(|i| l.emit("x.n", None, None, json!({ "i": i })).unwrap())
        .collect();
    let p = l.events_page(None, 2).unwrap();
    assert_eq!(
        p.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [seqs[4], seqs[3]]
    );
    let p = l.events_page(Some(seqs[3]), 10).unwrap();
    assert_eq!(
        p.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [seqs[2], seqs[1], seqs[0]]
    );
}

// ───────────────────────── agent state (agentstate.rs) ─────────────────────────

mod agent_state {
    use super::*;
    use crate::agentstate::{AgentState, EVENT};
    use jg_hook::harness::state::{from_event, from_notification, Signal};
    use serde_json::json;

    fn states(l: &SqliteLedger) -> Vec<String> {
        l.events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == EVENT)
            .map(|e| e.data["state"].as_str().unwrap_or("").to_string())
            .collect()
    }

    fn state(l: &SqliteLedger, a: &str) -> AgentState {
        l.agent_state(a).unwrap().unwrap().state
    }

    #[test]
    fn agent_state_claude_permission_prompt_then_answer() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "claude");
        let pre = json!({"hook_event_name": "PreToolUse", "tool_name": "Bash"});
        l.record_agent_signal("w1", &from_event(HookEvent::PreTool, &pre))
            .unwrap();
        assert_eq!(state(&l, "w1"), AgentState::Working);
        // Same state again: no write, no event.
        assert!(l
            .record_agent_signal("w1", &from_event(HookEvent::PostTool, &pre))
            .unwrap()
            .is_none());
        let n = json!({"message": "Claude needs your permission to use Bash",
                       "notification_type": "permission_prompt"});
        l.record_agent_signal("w1", &from_notification("claude", &n).unwrap())
            .unwrap();
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::NeedsInput);
        assert_eq!(r.detail.answer_keys, ["1", "2", "3"]);
        assert_eq!(
            r.detail.text.as_deref(),
            Some("Claude needs your permission to use Bash")
        );
        // The answer: the tool call runs (PreToolUse), needs_input clears.
        l.record_agent_signal("w1", &from_event(HookEvent::PreTool, &pre))
            .unwrap();
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::Working);
        assert!(r.detail.answer_keys.is_empty());
        l.record_agent_signal("w1", &from_event(HookEvent::Stop, &json!({})))
            .unwrap();
        assert_eq!(state(&l, "w1"), AgentState::Idle);
        // A later "waiting for your input" after a normal Stop stays idle.
        let idle = json!({"message": "Claude is waiting for your input",
                          "notification_type": "idle_prompt"});
        assert!(l
            .record_agent_signal("w1", &from_notification("claude", &idle).unwrap())
            .unwrap()
            .is_none());
        assert_eq!(states(&l), ["working", "needs_input", "working", "idle"]);
        let ev = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == EVENT && e.data["state"] == "needs_input")
            .unwrap();
        assert_eq!(ev.agent.as_deref(), Some("w1"));
        assert_eq!(ev.data["from"], "working");
        assert_eq!(ev.data["detail"]["answer_keys"], json!(["1", "2", "3"]));
    }

    #[test]
    fn agent_state_claude_interrupted_turn_then_idle_prompt() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "claude");
        l.record_agent_signal("w1", &from_event(HookEvent::PromptSubmit, &json!({})))
            .unwrap();
        // Esc interrupts the turn: no Stop; Claude then notifies idle.
        let idle = json!({"message": "Claude is waiting for your input",
                          "notification_type": "idle_prompt"});
        l.record_agent_signal("w1", &from_notification("claude", &idle).unwrap())
            .unwrap();
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::NeedsInput);
        assert!(r.detail.answer_keys.is_empty());
        l.record_agent_signal("w1", &from_event(HookEvent::PromptSubmit, &json!({})))
            .unwrap();
        assert_eq!(state(&l, "w1"), AgentState::Working);
    }

    #[test]
    fn agent_state_codex_stop_question_and_idle() {
        let (_d, l) = setup();
        agent(&l, "c1", Role::Worker, "codex");
        l.record_agent_signal("c1", &from_event(HookEvent::SessionStart, &json!({})))
            .unwrap();
        assert_eq!(state(&l, "c1"), AgentState::Idle);
        l.record_agent_signal("c1", &from_event(HookEvent::PreTool, &json!({})))
            .unwrap();
        assert_eq!(state(&l, "c1"), AgentState::Working);
        let ask = json!({"hook_event_name": "Stop",
                         "last_assistant_message": "Tests pass. Should I open a PR?"});
        l.record_agent_signal("c1", &from_event(HookEvent::Stop, &ask))
            .unwrap();
        let r = l.agent_state("c1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::NeedsInput);
        assert_eq!(
            r.detail.text.as_deref(),
            Some("Tests pass. Should I open a PR?")
        );
        l.record_agent_signal("c1", &from_event(HookEvent::PromptSubmit, &json!({})))
            .unwrap();
        let done = json!({"last_assistant_message": "Opened the PR."});
        l.record_agent_signal("c1", &from_event(HookEvent::Stop, &done))
            .unwrap();
        assert_eq!(state(&l, "c1"), AgentState::Idle);
    }

    #[test]
    fn agent_state_blocked_task_then_stop() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "pi");
        l.add_task(nt("a", &["a/**"])).unwrap();
        let t = l.next_task("w1").unwrap().unwrap();
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        l.set_status(&t.id, TaskStatus::Blocked, Some("needs the API key"))
            .unwrap();
        l.record_agent_signal("w1", &from_event(HookEvent::Stop, &json!({})))
            .unwrap();
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::Blocked);
        assert_eq!(r.detail.text.as_deref(), Some("needs the API key"));
    }

    #[test]
    fn agent_state_failed_from_liveness_and_exit() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "claude");
        agent(&l, "w2", Role::Worker, "claude");
        l.add_task(nt("a", &["a/**"])).unwrap();
        let t = l.next_task("w1").unwrap().unwrap();
        l.record_agent_signal("w1", &Signal::Working).unwrap();
        let mut a = l.get_agent("w1").unwrap();
        a.status = "gone".into();
        l.register_agent(a).unwrap();
        let r = l.agent_state("w1").unwrap().unwrap();
        assert_eq!(r.state, AgentState::Failed);
        assert!(r.detail.text.unwrap().contains(&t.id));
        // A non-zero exit reported by a caller is stored (and emitted).
        l.record_agent_signal("w2", &Signal::Working).unwrap();
        l.mark_agent_failed("w2", "exited with status 101").unwrap();
        assert_eq!(state(&l, "w2"), AgentState::Failed);
        assert_eq!(l.agent_states().unwrap().len(), 2);
        // Unknown agents are ignored, never an error in the hook path.
        assert!(l
            .record_agent_signal("nobody", &Signal::Working)
            .unwrap()
            .is_none());
    }
}

fn split_part(title: &str, paths: &[&str]) -> handoff::SplitPart {
    handoff::SplitPart {
        title: title.into(),
        goal: String::new(),
        paths: paths.iter().map(|s| s.to_string()).collect(),
        accept: "true".into(),
        deps: vec![],
    }
}

fn with_deps(mut t: NewTask, deps: &[&str]) -> NewTask {
    t.deps = deps.iter().map(|s| s.to_string()).collect();
    t
}

#[test]
fn split_adds_parts_to_open_dependents() {
    let (d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    let x = l.add_task(nt("x", &["src/**"])).unwrap();
    let rel = l.add_task(with_deps(nt("release", &[]), &[&x.id])).unwrap();
    let old = l.add_task(with_deps(nt("old", &[]), &[&x.id])).unwrap();
    let gone = l.add_task(with_deps(nt("gone", &[]), &[&x.id])).unwrap();
    let other = l.add_task(nt("other", &["other/**"])).unwrap();
    // A done dependent and a cancelled one are left alone.
    rusqlite::Connection::open(db_path(d.path()))
        .unwrap()
        .execute("UPDATE tasks SET status = 'done' WHERE id = ?1", [&old.id])
        .unwrap();
    l.cancel_task(&gone.id, "lead", "not needed").unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, x.id);
    let mut part = split_part("rest", &["src/rest/**"]);
    part.deps = vec![x.id.clone()];
    let r = l
        .split_task("w1", &["src/keep.rs".into()], &[part])
        .unwrap();
    let y = r.added[0].id.clone();
    assert_eq!(r.deps_added, vec![(rel.id.clone(), vec![y.clone()])]);
    assert!(
        r.line
            .contains(&format!("{} now also waits for {y}", rel.id)),
        "{}",
        r.line
    );
    assert_eq!(
        l.get_task(&rel.id).unwrap().deps,
        vec![x.id.clone(), y.clone()]
    );
    assert_eq!(l.get_task(&old.id).unwrap().deps, vec![x.id.clone()]);
    assert_eq!(l.get_task(&gone.id).unwrap().deps, vec![x.id.clone()]);
    assert!(l.get_task(&other.id).unwrap().deps.is_empty());
    // The part that depends on x is not made to depend on itself.
    assert_eq!(l.get_task(&y).unwrap().deps, vec![x.id.clone()]);
    let ev: Vec<_> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "task.deps_added")
        .collect();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].task_id.as_deref(), Some(rel.id.as_str()));
    let data = &ev[0].data;
    assert_eq!(data["because"], format!("split of {}", x.id));
    assert_eq!(data["added"], serde_json::json!([y]));
}

#[test]
fn split_dependent_waits_for_task_and_part_then_chains() {
    let (_d, l) = setup();
    agent(&l, "w1", Role::Worker, "claude");
    agent(&l, "w2", Role::Worker, "claude");
    let x = l.add_task(nt("x", &["src/**"])).unwrap();
    let rel = l.add_task(with_deps(nt("release", &[]), &[&x.id])).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, x.id);
    let r = l
        .split_task(
            "w1",
            &["src/a.rs".into()],
            &[split_part("b", &["src/b/**"])],
        )
        .unwrap();
    let y = r.added[0].id.clone();
    // w2 claims y and splits it again: release now waits for z too.
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, y);
    let r2 = l
        .split_task(
            "w2",
            &["src/b/one.rs".into()],
            &[split_part("c", &["src/b/two/**"])],
        )
        .unwrap();
    let z = r2.added[0].id.clone();
    assert_eq!(
        l.get_task(&rel.id).unwrap().deps,
        vec![x.id.clone(), y.clone(), z.clone()]
    );
}
