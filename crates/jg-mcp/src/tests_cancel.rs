//! Tests for `tools_cancel.rs`, against a real `SqliteLedger` in a temp dir
//! and the `FakeInbox` from `tests.rs`.
use crate::tests::*;
use jg_core::SqliteLedger;
use jg_proto::*;
use serde_json::json;

/// Tool names `tools_cancel::defs()` lists, in order. `tests.rs` checks the
/// full `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &["task_cancel"];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_cancel::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    for (id, name, role) in [("a1", "w1", Role::Worker), ("lead", "lead", Role::Lead)] {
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
    for (id, deps) in [("t1", vec![]), ("t2", vec!["t1".to_string()])] {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: format!("task {id}"),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![format!("src/{id}/**")],
            deps,
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    }
    assert_eq!(l.next_task("a1").unwrap().unwrap().id, "t1");
    (d, l)
}

#[test]
fn only_the_lead_may_cancel() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let w = ident(Some("w1"), Some(Role::Worker));
    let (out, err) = call(
        "task_cancel",
        json!({"task": "t1", "reason": "x"}),
        &w,
        &l,
        &i,
    );
    assert!(err && out.contains("only the lead"), "{out}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Claimed);
}

#[test]
fn lead_cancels_tells_the_assignee_and_blocks_dependents() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let (out, err) = call(
        "task_cancel",
        json!({"task": "t1", "reason": "replaced by t9"}),
        &lead,
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(out.contains("⊘ t1 cancelled (was claimed)"), "{out}");
    assert!(out.contains("w1 is idle now and was told"), "{out}");
    assert!(out.contains("Blocked (dep t1 cancelled): t2"), "{out}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Cancelled);
    assert_eq!(l.get_task("t2").unwrap().status, TaskStatus::Blocked);
    assert!(l.leases().unwrap().is_empty());
    let info = l.cancel_info("t1").unwrap().unwrap();
    assert_eq!(info.by, "lead");
    let msgs = i.msgs.borrow();
    let m = msgs.iter().find(|m| m.to == "a1").expect("assignee told");
    assert_eq!(m.from, "jonggrang");
    assert!(
        m.body
            .contains("Your task t1 was cancelled by lead: replaced by t9"),
        "{}",
        m.body
    );
    drop(msgs);
    let (out, err) = call(
        "task_cancel",
        json!({"task": "t1", "reason": "again"}),
        &lead,
        &l,
        &i,
    );
    assert!(err && out.contains("already cancelled"), "{out}");
    let (out, err) = call("task_cancel", json!({"task": "t2"}), &lead, &l, &i);
    assert!(err && out.contains("reason"), "{out}");
}
