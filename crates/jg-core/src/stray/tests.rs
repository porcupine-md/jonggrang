use super::*;
use jg_proto::{AgentInfo, CommitFields, NewTask, Role, TaskStatus};
use std::process::Command;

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

fn task(title: &str, paths: &[&str]) -> NewTask {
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

/// A repo with lib/{a,b}.rs, other/x.rs and gen/out.rs committed; `before`
/// runs before w1 claims a task leasing lib/**.
fn claimed(before: impl FnOnce(&Path)) -> (tempfile::TempDir, SqliteLedger, String) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@t"]);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n*.tmp\n").unwrap();
    for f in ["lib/a.rs", "lib/b.rs", "other/x.rs", "gen/out.rs"] {
        std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
        std::fs::write(root.join(f), "x\n").unwrap();
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "init"]);
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1");
    let t = l.add_task(task("t", &["lib/**"])).unwrap();
    before(root);
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, t.id);
    (d, l, t.id)
}

fn events(l: &SqliteLedger, kind: &str) -> Vec<serde_json::Value> {
    l.events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.data)
        .collect()
}

/// A file changed by a generator (no hook saw it), outside every lease, is
/// stray: task_done refuses, keeps the task and its leases, and commits
/// nothing. Its lease extended, task_done commits it with the task.
#[test]
fn stray_file_refused_then_lease_extend_passes() {
    let (d, l, id) = claimed(|_| {});
    let root = d.path();
    std::fs::write(root.join("lib/a.rs"), "mine\n").unwrap();
    std::fs::write(root.join("gen/out.rs"), "generated\n").unwrap();
    std::fs::write(root.join("gen/new.rs"), "new\n").unwrap();
    assert_eq!(l.stray(&id).unwrap(), ["gen/new.rs", "gen/out.rs"]);
    let head = git(root, &["rev-parse", "HEAD"]);

    let err = l.finish(&id, "w1").unwrap_err();
    let msg = err.to_string();
    assert!(matches!(err, Error::Refused(_)), "{msg}");
    assert!(msg.contains("gen/new.rs, gen/out.rs"), "{msg}");
    assert!(
        msg.contains("lease_extend") && msg.contains("allow_stray"),
        "{msg}"
    );
    let t = l.get_task(&id).unwrap();
    assert!(t.status.is_active());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(events(&l, REFUSED_EVENT).len(), 1);

    l.extend_lease(&id, "gen/**").unwrap();
    assert!(l.stray(&id).unwrap().is_empty());
    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(git(root, &["show", "HEAD:gen/out.rs"]), "generated\n");
    assert_eq!(git(root, &["show", "HEAD:gen/new.rs"]), "new\n");
    assert_eq!(git(root, &["status", "--porcelain"]).trim(), "");
    // The snapshot goes with the finished task.
    assert!(l.get_meta(&snapshot_key(&id)).unwrap().is_none());
}

/// A file already changed when the task was claimed is not the task's, as
/// long as its content stays as it was then. Changed again after the claim,
/// it is stray.
#[test]
fn file_dirty_before_claim_is_ignored_until_it_changes() {
    let (d, l, id) = claimed(|root| {
        std::fs::write(root.join("other/x.rs"), "someone's\n").unwrap();
        std::fs::write(root.join("other/u.rs"), "untracked\n").unwrap();
    });
    let root = d.path();
    assert!(l.stray(&id).unwrap().is_empty());
    std::fs::write(root.join("lib/a.rs"), "mine\n").unwrap();
    std::fs::write(root.join("other/u.rs"), "edited later\n").unwrap();
    assert_eq!(l.stray(&id).unwrap(), ["other/u.rs"]);
    std::fs::write(root.join("other/u.rs"), "untracked\n").unwrap();
    let (t, g) = l.finish(&id, "w1").unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(git(root, &["show", "HEAD:lib/a.rs"]), "mine\n");
    assert_eq!(git(root, &["show", "HEAD:other/x.rs"]), "x\n");
}

/// A file another active task leases is that task's work, never stray (the
/// hook blocks this task from editing it anyway). Ignored files, build
/// output and `.jonggrang/` runtime files are never stray either.
#[test]
fn foreign_leased_ignored_and_runtime_files_are_not_stray() {
    let (d, l, id) = claimed(|_| {});
    let root = d.path();
    agent(&l, "w2");
    let t2 = l.add_task(task("t2", &["other/**"])).unwrap();
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, t2.id);
    std::fs::write(root.join("other/x.rs"), "t2's work\n").unwrap();
    std::fs::write(root.join("lib/scratch.tmp"), "ignored\n").unwrap();
    std::fs::create_dir_all(root.join("gen/__pycache__")).unwrap();
    std::fs::write(root.join("gen/__pycache__/m.pyc"), "b").unwrap();
    std::fs::create_dir_all(root.join(".jonggrang/gates")).unwrap();
    std::fs::write(root.join(".jonggrang/gates/t-1.log"), "log").unwrap();
    std::fs::write(root.join("lib/a.rs"), "mine\n").unwrap();
    assert!(l.stray(&id).unwrap().is_empty());
    let (t, _) = l.finish(&id, "w1").unwrap();
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(git(root, &["show", "HEAD:other/x.rs"]), "x\n");
    assert_eq!(
        git(root, &["status", "--porcelain", "--", "other"]).trim(),
        "M other/x.rs"
    );
}

/// `allow_stray` with a reason finishes anyway: the stray file stays out of
/// the commit and the paths and reason are in the event log. A blank reason
/// does not count.
#[test]
fn allow_stray_finishes_and_records_the_reason() {
    let (d, l, id) = claimed(|_| {});
    let root = d.path();
    std::fs::write(root.join("lib/a.rs"), "mine\n").unwrap();
    std::fs::write(root.join("gen/out.rs"), "the human's\n").unwrap();
    let c = CommitFields::default();
    assert!(matches!(
        l.finish_opts(&id, "w1", &c, Some("  ")),
        Err(Error::Refused(_))
    ));
    let (t, g) = l
        .finish_opts(&id, "w1", &c, Some("the human edits gen/ by hand"))
        .unwrap();
    assert!(g.passed);
    assert_eq!(t.status, TaskStatus::Done);
    assert_eq!(git(root, &["show", "HEAD:lib/a.rs"]), "mine\n");
    assert_eq!(git(root, &["show", "HEAD:gen/out.rs"]), "x\n");
    let ev = events(&l, ALLOWED_EVENT);
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0]["paths"], serde_json::json!(["gen/out.rs"]));
    assert_eq!(ev[0]["reason"], "the human edits gen/ by hand");
}

/// A task claimed before snapshots existed (no snapshot) is never refused.
#[test]
fn no_snapshot_means_no_check() {
    let (d, l, id) = claimed(|_| {});
    let root = d.path();
    l.take_meta(&snapshot_key(&id)).unwrap();
    std::fs::write(root.join("gen/out.rs"), "generated\n").unwrap();
    assert!(l.stray(&id).unwrap().is_empty());
    let (t, _) = l.finish(&id, "w1").unwrap();
    assert_eq!(t.status, TaskStatus::Done);
}

/// The Cargo.lock that cargo rewrites for this task's Cargo.toml goes into
/// its commit, so it is not stray.
#[test]
fn cargo_lock_of_own_manifest_is_not_stray() {
    let (d, l, id) = claimed(|root| {
        std::fs::write(root.join("lib/Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(root.join("Cargo.lock"), "v1\n").unwrap();
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "cargo"]);
    });
    let root = d.path();
    std::fs::write(root.join("lib/Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    std::fs::write(root.join("Cargo.lock"), "v2\n").unwrap();
    assert!(l.stray(&id).unwrap().is_empty());
}
