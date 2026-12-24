//! Tests for `tools_lease.rs`, against a real `SqliteLedger` in a temp dir
//! (the lease requests live there) and the `FakeInbox` from `tests.rs`.
use crate::tests::*;
use jg_core::SqliteLedger;
use jg_proto::*;
use serde_json::json;

/// Tool names `tools_lease::defs()` lists, in order. `tests.rs` checks the full
/// `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &["lease_request", "lease_release", "lease_requests"];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_lease::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

/// w1 (a1) runs t1 on `src/a/**`; w2 (a2) runs t2 on `src/b/**` and `src/c.rs`.
fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    for (id, name) in [("a1", "w1"), ("a2", "w2")] {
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
    for (id, paths) in [
        ("t1", vec!["src/a/**"]),
        ("t2", vec!["src/b/**", "src/c.rs"]),
    ] {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: id.into(),
            goal: String::new(),
            role: Role::Worker,
            paths: paths.into_iter().map(String::from).collect(),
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
    l.next_task("a1").unwrap().unwrap();
    l.next_task("a2").unwrap().unwrap();
    (d, l)
}

fn as_agent(name: &str) -> Identity {
    ident(Some(name), Some(Role::Worker))
}

#[test]
fn request_then_release_answers_requester() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call(
        "lease_request",
        json!({"path": "src/c.rs", "reason": "add a helper"}),
        &as_agent("w1"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(
        out.contains("request #1 sent to w2") && out.contains("task_wait"),
        "{out}"
    );
    let msgs = i.msgs.borrow().clone();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "a2");
    let b = &msgs[0].body;
    assert!(
        b.contains("w1 (task t1)")
            && b.contains("`src/c.rs`")
            && b.contains("lease_release {glob: \"src/c.rs\"}")
            && b.contains("add a helper"),
        "{b}"
    );

    // Asking again does not message the holder again.
    let (out, err) = call(
        "lease_request",
        json!({"path": "src/c.rs", "reason": "x"}),
        &as_agent("w1"),
        &l,
        &i,
    );
    assert!(!err && out.contains("already asked w2"), "{out}");
    assert_eq!(i.msgs.borrow().len(), 1);

    let (out, err) = call("lease_requests", json!({}), &as_agent("w2"), &l, &i);
    assert!(!err, "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["to_me"][0]["from"], "w1");
    assert_eq!(v["to_me"][0]["path"], "src/c.rs");
    assert_eq!(v["from_me"].as_array().unwrap().len(), 0);

    let (out, err) = call(
        "lease_release",
        json!({"glob": "src/c.rs"}),
        &as_agent("w2"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(
        out.contains("released `src/c.rs`") && out.contains("#1 (w1)"),
        "{out}"
    );
    let msgs = i.msgs.borrow().clone();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1].to, "a1");
    assert!(
        msgs[1].body.contains("lease_request #1 answered"),
        "{}",
        msgs[1].body
    );
    assert!(matches!(
        l.check_path(Some("t1"), "src/c.rs").unwrap(),
        LeaseCheck::Free
    ));
    let (out, _) = call("lease_requests", json!({}), &as_agent("w1"), &l, &i);
    assert!(out.contains("no open lease requests"), "{out}");
}

#[test]
fn release_refuses_touched_files() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    l.record_base("t2", "src/b/x.rs", None).unwrap();
    let (out, err) = call(
        "lease_release",
        json!({"glob": "src/b/**"}),
        &as_agent("w2"),
        &l,
        &i,
    );
    assert!(
        err && out.contains("`src/b/x.rs`") && out.contains("already touched"),
        "{out}"
    );
    let (out, err) = call(
        "lease_release",
        json!({"glob": "src/b/y.rs"}),
        &as_agent("w2"),
        &l,
        &i,
    );
    assert!(
        err && out.contains("part of your lease `src/b/**`"),
        "{out}"
    );
    assert!(i.msgs.borrow().is_empty());
}

#[test]
fn request_refused_for_free_or_own_paths() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call(
        "lease_request",
        json!({"path": "src/a/k.rs", "reason": ""}),
        &as_agent("w1"),
        &l,
        &i,
    );
    assert!(err && out.contains("already leases"), "{out}");
    let (out, err) = call(
        "lease_request",
        json!({"path": "README.md", "reason": ""}),
        &as_agent("w1"),
        &l,
        &i,
    );
    assert!(err && out.contains("no task leases"), "{out}");
    assert!(i.msgs.borrow().is_empty());
}

/// With a ledger whose root is not a jonggrang project (a fake's empty root
/// resolves to the test's working directory, the crate dir), the tools
/// refuse instead of creating `.jonggrang/state.db` there.
#[test]
fn no_state_db_outside_a_project() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    for (name, args) in [
        ("lease_request", json!({"path": "src/c.rs", "reason": "x"})),
        ("lease_release", json!({"glob": "src/c.rs"})),
        ("lease_requests", json!({})),
    ] {
        let (out, err) = call(name, args, &as_agent("w1"), &l, &i);
        assert!(
            err && out.contains("not a jonggrang project"),
            "{name}: {out}"
        );
    }
    let stray = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".jonggrang");
    assert!(!stray.exists(), "{} left behind", stray.display());
    // Nor in a plain directory given as root.
    let d = tempfile::tempdir().unwrap();
    let mut l = FakeLedger::new();
    l.root = d.path().to_path_buf();
    let (out, err) = call("lease_requests", json!({}), &as_agent("w1"), &l, &i);
    assert!(err && out.contains("not a jonggrang project"), "{out}");
    assert!(!d.path().join(".jonggrang").exists());
}
