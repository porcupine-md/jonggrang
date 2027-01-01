//! Operator lease requests (lease_requests, lease_release, lease_keep) and
//! task detail (team_status claimed_at/commit/files, task_get commit/gate,
//! task_list `[]`).
use crate::operator::*;
use crate::ToolOut;
use jg_proto::{AgentInfo, Inbox, Ledger, NewTask, Role, TaskStatus};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op".into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        webhook: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn no_cli(_: &[String]) -> ToolOut {
    Err("no CLI in this test".into())
}

fn agent(l: &jg_core::SqliteLedger, id: &str, name: &str) {
    l.register_agent(AgentInfo {
        id: id.into(),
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

fn task(l: &jg_core::SqliteLedger, id: &str, paths: &[&str]) {
    l.add_task(NewTask {
        id: Some(id.into()),
        title: id.into(),
        goal: String::new(),
        role: Role::Worker,
        paths: paths.iter().map(|p| p.to_string()).collect(),
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    })
    .unwrap();
}

/// A project: w1 holds t1 (`src/a/**`), w2 holds t2 (`src/b/**`, `src/c.rs`),
/// and w1 asked for `src/b/k.rs` (request 1).
fn setup(d: &Path) -> (PathBuf, jg_core::SqliteLedger, i64) {
    let root = d.join("alpha");
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    let l = jg_core::SqliteLedger::open(&root).unwrap();
    agent(&l, "a1", "w1");
    agent(&l, "a2", "w2");
    task(&l, "t1", &["src/a/**"]);
    task(&l, "t2", &["src/b/**", "src/c.rs"]);
    assert_eq!(l.next_task("a1").unwrap().unwrap().id, "t1");
    assert_eq!(l.next_task("a2").unwrap().unwrap().id, "t2");
    let r = l.request_lease("a1", "src/b/k.rs", "need it").unwrap();
    (root, l, r.request.id)
}

fn op_for(mode: Mode, root: &Path) -> Operator<'static> {
    Operator::new(cfg(mode, vec![root.to_path_buf()]), &no_cli)
}

fn unread(root: &Path, to: &str) -> Vec<String> {
    let inbox = jg_link::SqliteInbox::open(root).unwrap();
    inbox
        .unread(to)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn lease_requests_lists_open_requests_in_every_mode() {
    let d = tempfile::tempdir().unwrap();
    let (root, _l, id) = setup(d.path());
    let op = op_for(Mode::ReadOnly, &root);
    let v: Value = serde_json::from_str(&op.call("lease_requests", &Map::new()).unwrap()).unwrap();
    let r = &v["requests"][0];
    assert_eq!(r["id"], id);
    assert_eq!(r["path"], "src/b/k.rs");
    assert_eq!(r["from_task"], "t1");
    assert_eq!(r["from_agent"], "w1");
    assert_eq!(r["to_task"], "t2");
    assert_eq!(r["to_agent"], "w2");
    assert_eq!(r["glob"], "src/b/**");
    assert_eq!(r["reason"], "need it");
    assert!(r["at"].as_i64().unwrap() > 0);
    // Writes are refused in read-only mode.
    for (t, a) in [
        ("lease_release", json!({"task": "t2", "glob": "src/b/**"})),
        ("lease_keep", json!({"request_id": id, "reason": "no"})),
    ] {
        let e = op.call(t, &args(a)).unwrap_err();
        assert!(e.contains("read-only"), "{e}");
    }
}

#[test]
fn lease_tools_refuse_projects_outside_the_scope() {
    let d = tempfile::tempdir().unwrap();
    let (root, _l, id) = setup(d.path());
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let op = Operator::new(
        cfg(Mode::Full, vec![std::fs::canonicalize(&other).unwrap()]),
        &no_cli,
    );
    let p = root.display().to_string();
    for (t, a) in [
        ("lease_requests", json!({"project": p})),
        (
            "lease_release",
            json!({"project": p, "task": "t2", "glob": "src/b/**"}),
        ),
        (
            "lease_keep",
            json!({"project": p, "request_id": id, "reason": "no"}),
        ),
    ] {
        let e = op.call(t, &args(a)).unwrap_err();
        assert!(e.contains("scope"), "{t}: {e}");
    }
}

#[test]
fn lease_keep_declines_and_tells_both_sides() {
    let d = tempfile::tempdir().unwrap();
    let (root, l, id) = setup(d.path());
    let op = op_for(Mode::Control, &root);
    let e = op
        .call("lease_keep", &args(json!({"request_id": id})))
        .unwrap_err();
    assert!(e.contains("reason"), "{e}");
    let e = op
        .call(
            "lease_keep",
            &args(json!({"request_id": "x", "reason": "r"})),
        )
        .unwrap_err();
    assert!(e.contains("whole number"), "{e}");
    let v: Value = serde_json::from_str(
        &op.call(
            "lease_keep",
            &args(json!({"request_id": id, "reason": "w2 finishes first"})),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(v["kept"], true);
    assert_eq!(v["request"]["id"], id);
    let to_asker = unread(&root, "a1");
    assert!(
        to_asker
            .iter()
            .any(|m| m.contains("declined") && m.contains("w2 finishes first")),
        "{to_asker:?}"
    );
    let to_holder = unread(&root, "a2");
    assert!(
        to_holder.iter().any(|m| m.contains("no need to answer")),
        "{to_holder:?}"
    );
    assert!(l.open_lease_requests().unwrap().is_empty());
    assert!(l
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "lease.kept" && e.agent.as_deref() == Some(OPERATOR)));
    let e = op
        .call(
            "lease_keep",
            &args(json!({"request_id": id, "reason": "again"})),
        )
        .unwrap_err();
    assert!(e.contains("not open"), "{e}");
}

#[test]
fn lease_release_acts_for_the_holder_and_refuses_touched_files() {
    let d = tempfile::tempdir().unwrap();
    let (root, l, id) = setup(d.path());
    let op = op_for(Mode::Full, &root);
    // A file the holder touched stays leased.
    l.record_base("t2", "src/b/x.rs", None).unwrap();
    let e = op
        .call(
            "lease_release",
            &args(json!({"task": "t2", "glob": "src/b/**"})),
        )
        .unwrap_err();
    assert!(
        e.contains("already touched") && e.contains("commit: true"),
        "{e}"
    );
    assert!(!e.contains("your task"), "{e}");
    assert_eq!(l.open_lease_requests().unwrap().len(), 1);

    // An untouched lease is released, the request answered.
    let (root2, l2, id2) = setup(&d.path().join("second"));
    let op2 = op_for(Mode::Full, &root2);
    let v: Value = serde_json::from_str(
        &op2.call(
            "lease_release",
            &args(json!({"task": "t2", "glob": "src/b/**"})),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(v["released"], true);
    assert_eq!(v["holder"], "w2");
    assert_eq!(v["globs"], json!(["src/b/**"]));
    assert_eq!(v["answered"], json!([id2]));
    assert!(v["commit"].is_null());
    assert!(!l2.leases().unwrap().iter().any(|x| x.glob == "src/b/**"));
    assert!(unread(&root2, "a1").iter().any(|m| m.contains("answered")));
    assert!(unread(&root2, "a2")
        .iter()
        .any(|m| m.contains("The user released")));
    assert!(l2
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "lease.released"));

    // A task that is not running has no holder to act for.
    l.set_status("t1", TaskStatus::Blocked, Some("stuck"))
        .unwrap();
    let e = op
        .call(
            "lease_release",
            &args(json!({"task": "t1", "glob": "src/a/**"})),
        )
        .unwrap_err();
    assert!(e.contains("is blocked"), "{e}");
    let _ = id;
}

#[test]
fn lease_release_with_commit_needs_a_confirm_in_control_mode() {
    let c = args(json!({"task": "t2", "glob": "src/b/**", "commit": true}));
    assert!(needs_confirm("lease_release", &c));
    let plain = args(json!({"task": "t2", "glob": "src/b/**"}));
    assert!(!needs_confirm("lease_release", &plain));
    assert!(!needs_confirm("lease_keep", &plain));
    let d = tempfile::tempdir().unwrap();
    let (root, l, _) = setup(d.path());
    let deny = |_: &Ask| Verdict::Denied;
    let op = op_for(Mode::Control, &root).with_confirmer(&deny);
    let e = op.call("lease_release", &c).unwrap_err();
    assert!(e.contains("denied"), "{e}");
    assert!(l.leases().unwrap().iter().any(|x| x.glob == "src/b/**"));
}

#[test]
fn task_detail_claim_commit_files_and_gate() {
    let d = tempfile::tempdir().unwrap();
    let (root, l, _) = setup(d.path());
    let op = op_for(Mode::ReadOnly, &root);
    l.record_base("t2", "src/b/x.rs", None).unwrap();
    l.record_base("t2", "src/c.rs", None).unwrap();
    l.emit(
        "task.review",
        Some("t2"),
        Some("a2"),
        json!({"gate": "failed", "gate_run": "shared"}),
    )
    .unwrap();
    l.set_status(
        "t2",
        TaskStatus::Review,
        Some("gate failed: cargo test (exit 101)\nfailures:\n    it_works\n"),
    )
    .unwrap();
    l.emit(
        "task.done",
        Some("t1"),
        Some("a1"),
        json!({"commit": "abc1234", "gate_run": "isolated"}),
    )
    .unwrap();

    let v: Value = serde_json::from_str(&op.call("team_status", &Map::new()).unwrap()).unwrap();
    let tasks = v["tasks"].as_array().unwrap();
    let t1 = tasks.iter().find(|t| t["id"] == "t1").unwrap();
    let t2 = tasks.iter().find(|t| t["id"] == "t2").unwrap();
    assert!(t1["claimed_at"].as_i64().unwrap() > 0);
    assert_eq!(t1["commit"], "abc1234");
    assert_eq!(t1["files"], 0);
    assert!(t2["commit"].is_null());
    assert_eq!(t2["files"], 2);

    let g: Value =
        serde_json::from_str(&op.call("task_get", &args(json!({"id": "t2"}))).unwrap()).unwrap();
    assert_eq!(g["gate"]["passed"], false);
    assert!(g["gate"]["at"].as_i64().unwrap() > 0);
    let summary = g["gate"]["summary"].as_str().unwrap();
    assert!(summary.starts_with("gate failed: cargo test"), "{summary}");
    assert!(g["commit"].is_null());
    let g: Value =
        serde_json::from_str(&op.call("task_get", &args(json!({"id": "t1"}))).unwrap()).unwrap();
    assert_eq!(g["gate"]["passed"], true);
    assert!(g["gate"]["summary"].is_null());
    assert_eq!(g["commit"], "abc1234");
}

#[test]
fn task_list_answers_an_empty_array() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("empty");
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    let op = op_for(Mode::ReadOnly, &root);
    assert_eq!(op.call("task_list", &Map::new()).unwrap(), "[]");
    let v: Value = serde_json::from_str(&op.call("lease_requests", &Map::new()).unwrap()).unwrap();
    assert_eq!(v["requests"], json!([]));
    // With tasks but none of the status asked for: [] too.
    let (root, _l, _) = setup(&d.path().join("full"));
    let op = op_for(Mode::ReadOnly, &root);
    assert_eq!(
        op.call("task_list", &args(json!({"status": "done"})))
            .unwrap(),
        "[]"
    );
}
