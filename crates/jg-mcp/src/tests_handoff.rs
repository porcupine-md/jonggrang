//! Tests for `tools_handoff.rs`, against a real `SqliteLedger` in a temp dir
//! (split and handoff write there) and the `FakeInbox` from `tests.rs`.
use crate::tests::*;
use jg_core::SqliteLedger;
use jg_proto::*;
use serde_json::json;

/// Tool names `tools_handoff::defs()` lists, in order. `tests.rs` checks the full
/// `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &["task_split", "task_handoff"];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_handoff::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    for (id, name, role) in [
        ("a1", "w1", Role::Worker),
        ("a2", "w2", Role::Worker),
        ("a3", "w3", Role::Worker),
        ("lead", "lead", Role::Lead),
    ] {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    l.add_task(NewTask {
        id: Some("t1".into()),
        title: "split me".into(),
        goal: "do the whole thing".into(),
        role: Role::Worker,
        paths: vec!["src/**".into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("cargo test".into()),
        preview: None,
        reviews: None,
    })
    .unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    (d, l)
}

fn who(name: &str) -> Identity {
    ident(Some(name), Some(Role::Worker))
}

#[test]
fn split_narrows_lease_queues_parts_and_tells_the_lead() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    l.record_base("t1", "src/keep.rs", Some("old".into()))
        .unwrap();
    let (out, err) = call(
        "task_split",
        json!({
            "keep_paths": ["src/keep.rs"],
            "parts": [
                {
                    "title": "the rest",
                    "goal": "do src/rest",
                    "paths": ["src/rest/**"],
                    "accept": "cargo test -p rest",
                    "deps": ["t1"]
                }
            ]
        }),
        &who("w1"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(
        out.contains("now leases `src/keep.rs`") && out.contains("the rest"),
        "{out}"
    );
    let t = l.get_task("t1").unwrap();
    assert_eq!(t.paths, vec!["src/keep.rs".to_string()]);
    assert_eq!(t.assignee.as_deref(), Some("a1"));
    let leases = l.leases().unwrap();
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].glob, "src/keep.rs");
    assert_eq!(leases[0].task_id, "t1");
    let added = l.list_tasks(Some(TaskStatus::Queued)).unwrap();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].title, "the rest");
    assert_eq!(added[0].deps, vec!["t1".to_string()]);
    assert_eq!(added[0].accept.as_deref(), Some("cargo test -p rest"));
    assert_eq!(added[0].paths, vec!["src/rest/**".to_string()]);
    let msgs = i.msgs.borrow();
    let lead = msgs.iter().find(|m| m.to == "lead").expect("lead told");
    assert!(
        lead.body
            .starts_with("[jonggrang] board update:\n- ✂ t1 split"),
        "{}",
        lead.body
    );
    assert!(lead.body.contains("the rest"), "{}", lead.body);
}

#[test]
fn split_refuses_a_touched_file_outside_keep_paths() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    l.record_base("t1", "src/gone.rs", None).unwrap();
    let (out, err) = call(
        "task_split",
        json!({
            "keep_paths": ["src/keep.rs"],
            "parts": [{
                "title": "other",
                "goal": "g",
                "paths": ["src/other/**"],
                "accept": "true"
            }]
        }),
        &who("w1"),
        &l,
        &i,
    );
    assert!(err, "{out}");
    assert!(
        out.contains("src/gone.rs") && out.contains("keep_paths"),
        "{out}"
    );
    assert_eq!(l.get_task("t1").unwrap().paths, vec!["src/**".to_string()]);
    assert!(l.list_tasks(Some(TaskStatus::Queued)).unwrap().is_empty());
    assert!(i.msgs.borrow().is_empty(), "a refusal tells nobody");
}

#[test]
fn handoff_releases_leases_and_keeps_note_for_the_next_assignee() {
    let (d, l) = setup();
    let i = FakeInbox::default();
    let f = d.path().join("src/keep.rs");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, "uncommitted").unwrap();
    l.record_base("t1", "src/keep.rs", Some("base".into()))
        .unwrap();
    let (out, err) = call(
        "task_handoff",
        json!({"note": "parser is half done; finish the emit path"}),
        &who("w1"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(out.contains("back to the queue"), "{out}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "uncommitted");
    let t = l.get_task("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued);
    assert_eq!(t.assignee, None);
    assert_eq!(
        t.note.as_deref(),
        Some("parser is half done; finish the emit path")
    );
    assert_eq!(l.touched("t1").unwrap().len(), 1);
    assert!(
        l.leases()
            .unwrap()
            .iter()
            .all(|x| x.holder == jg_core::leases_park::PARKED),
        "a queued task holds no lease (only parked files): {:?}",
        l.leases().unwrap()
    );
    assert!(l.current_task("w1").unwrap().is_none());

    let (next, err) = call("task_next", json!({}), &who("w2"), &l, &i);
    assert!(!err, "{next}");
    assert!(next.contains("Claimed task t1"), "{next}");
    assert!(
        next.contains("parser is half done"),
        "task_next must show the handoff note: {next}"
    );
    let held = l.leases().unwrap();
    assert!(
        !held.is_empty() && held.iter().all(|x| x.holder == "a2"),
        "{held:?}"
    );
    assert_eq!(l.touched("t1").unwrap()[0].path, "src/keep.rs");
}

#[test]
fn handoff_to_names_the_agent_who_gets_it_first() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    l.add_task(NewTask {
        id: Some("t2".into()),
        title: "other".into(),
        goal: String::new(),
        role: Role::Worker,
        paths: vec!["docs/**".into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    })
    .unwrap();
    let (out, err) = call(
        "task_handoff",
        json!({"note": "yours", "to": "w2"}),
        &who("w1"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(out.contains("handed task t1 to w2"), "{out}");
    let told = i
        .msgs
        .borrow()
        .iter()
        .any(|m| (m.to == "a2" || m.to == "w2") && m.body.contains("yours"));
    assert!(told, "recipient is told: {:?}", i.msgs.borrow());
    // An older free task exists, but w2 is offered the handoff first.
    let (next, err) = call("task_next", json!({}), &who("w2"), &l, &i);
    assert!(!err, "{next}");
    assert!(next.contains("Claimed task t1"), "{next}");
    assert!(next.contains("yours"), "{next}");
    // w3 must not have been able to take it; t2 is still there for them.
    let (other, err) = call("task_next", json!({}), &who("w3"), &l, &i);
    assert!(!err, "{other}");
    assert!(other.contains("Claimed task t2"), "{other}");
}

#[test]
fn handoff_refuses_a_stranger_and_an_empty_note() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call(
        "task_handoff",
        json!({"note": "x", "to": "nobody"}),
        &who("w1"),
        &l,
        &i,
    );
    assert!(err && out.contains("nobody"), "{out}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Claimed);
    let (out, err) = call("task_handoff", json!({"note": "  "}), &who("w1"), &l, &i);
    assert!(err, "{out}");
    let (out, err) = call("task_handoff", json!({"note": "nope"}), &who("w2"), &l, &i);
    assert!(err && out.contains("no current task"), "{out}");
}

#[test]
fn handoff_giver_must_restart_fresh_before_task_next() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    l.heartbeat("w1", Some("working"), Some(0.94)).unwrap();
    let (out, err) = call("task_handoff", json!({"note": "full"}), &who("w1"), &l, &i);
    assert!(!err, "{out}");
    assert!(out.contains("End your turn now"), "{out}");
    // The giver cannot take its task (or any task) back.
    let (next, err) = call("task_next", json!({}), &who("w1"), &l, &i);
    assert!(err, "{next}");
    assert!(next.contains("restart first"), "{next}");
    assert!(next.contains("handed off t1 at 94% context"), "{next}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Queued);
    // Another free agent gets it.
    let (next, err) = call("task_next", json!({}), &who("w2"), &l, &i);
    assert!(!err && next.contains("Claimed task t1"), "{next}");
}

#[test]
fn split_makes_dependents_wait_for_the_parts_and_says_so() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let mut rel = NewTask {
        id: Some("release".into()),
        title: "release".into(),
        goal: String::new(),
        role: Role::Worker,
        paths: vec![],
        deps: vec!["t1".into()],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("true".into()),
        preview: None,
        reviews: None,
    };
    l.add_task(rel.clone()).unwrap();
    rel.id = Some("shipped".into());
    l.add_task(rel).unwrap();
    l.cancel_task("shipped", "lead", "dropped").unwrap();
    let (out, err) = call(
        "task_split",
        json!({
            "keep_paths": ["src/keep.rs"],
            "parts": [{"title": "the rest", "goal": "", "paths": ["src/rest/**"], "accept": "true"}]
        }),
        &who("w1"),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    let y = l
        .list_tasks(Some(TaskStatus::Queued))
        .unwrap()
        .into_iter()
        .find(|t| t.title == "the rest")
        .unwrap()
        .id;
    assert!(
        out.contains(&format!(
            "release depended on t1 and now also waits for {y}"
        )),
        "{out}"
    );
    assert_eq!(
        l.get_task("release").unwrap().deps,
        vec!["t1".to_string(), y.clone()]
    );
    assert_eq!(l.get_task("shipped").unwrap().deps, vec!["t1".to_string()]);
    let msgs = i.msgs.borrow();
    let lead = msgs.iter().find(|m| m.to == "lead").expect("lead told");
    assert!(
        lead.body
            .contains(&format!("release now also waits for {y}")),
        "{}",
        lead.body
    );
}
