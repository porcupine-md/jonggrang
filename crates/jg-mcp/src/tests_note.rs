//! Tests for `tools_note.rs` (task_note, the `checkpoint` in task JSON and
//! task_handoff reusing it), against a real `SqliteLedger` in a temp dir.
use crate::tests::*;
use jg_core::SqliteLedger;
use jg_proto::*;
use serde_json::json;

/// Tool names `tools_note::defs()` lists, in order.
pub(crate) const TOOLS: &[&str] = &["task_note"];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_note::defs()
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
        title: "parser".into(),
        goal: "g".into(),
        role: Role::Worker,
        paths: vec!["src/**".into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    })
    .unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    (d, l)
}

fn who(name: &str, role: Role) -> Identity {
    ident(Some(name), Some(role))
}

const NOTE: &str = "done: lexer (src/lex.rs)\nleft: emit path\nverify: cargo test -p parser";

#[test]
fn note_is_shown_to_the_next_holder_and_reused_by_handoff() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call(
        "task_note",
        json!({"text": NOTE}),
        &who("w1", Role::Worker),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert!(out.contains("checkpoint note stored on task t1"), "{out}");

    let (got, err) = call(
        "task_get",
        json!({"id": "t1"}),
        &who("w2", Role::Worker),
        &l,
        &i,
    );
    assert!(!err, "{got}");
    let v: serde_json::Value = serde_json::from_str(&got).unwrap();
    assert_eq!(v["checkpoint"]["text"], NOTE, "{got}");
    assert_eq!(v["checkpoint"]["by"], "w1", "shown by name: {got}");

    // No note: the checkpoint is reused.
    let (out, err) = call("task_handoff", json!({}), &who("w1", Role::Worker), &l, &i);
    assert!(!err, "{out}");
    assert_eq!(l.get_task("t1").unwrap().note.as_deref(), Some(NOTE));

    let (next, err) = call("task_next", json!({}), &who("w2", Role::Worker), &l, &i);
    assert!(!err, "{next}");
    assert!(next.contains("Claimed task t1"), "{next}");
    assert!(
        next.contains("\"checkpoint\"") && next.contains("left: emit path"),
        "{next}"
    );
}

#[test]
fn handoff_without_note_or_checkpoint_is_refused() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call("task_handoff", json!({}), &who("w1", Role::Worker), &l, &i);
    assert!(err, "{out}");
    assert!(
        out.contains("needs a note") && out.contains("task_note"),
        "{out}"
    );
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Claimed);
}

#[test]
fn only_the_holder_or_the_lead_notes_a_task() {
    let (_d, l) = setup();
    let i = FakeInbox::default();
    let (out, err) = call(
        "task_note",
        json!({"text": "x", "id": "t1"}),
        &who("w2", Role::Worker),
        &l,
        &i,
    );
    assert!(err && out.contains("not yours"), "{out}");
    let (out, err) = call(
        "task_note",
        json!({"text": "x"}),
        &who("w2", Role::Worker),
        &l,
        &i,
    );
    assert!(err && out.contains("no current task"), "{out}");
    let (out, err) = call(
        "task_note",
        json!({"text": "lead says: emit first", "id": "t1"}),
        &who("lead", Role::Lead),
        &l,
        &i,
    );
    assert!(!err, "{out}");
    assert_eq!(l.task_note("t1").unwrap().unwrap().by, "lead");
    let (out, err) = call(
        "task_note",
        json!({"text": "  "}),
        &who("w1", Role::Worker),
        &l,
        &i,
    );
    assert!(
        err && (out.contains("empty") || out.contains("missing required argument `text`")),
        "{out}"
    );
}

#[test]
fn a_fake_ledger_root_gets_no_database() {
    // task_get on a ledger whose root has no database must not create one.
    let l = FakeLedger::with_tasks(vec![task("t1", TaskStatus::Queued)]);
    let i = FakeInbox::default();
    let (out, err) = call("task_get", json!({"id": "t1"}), &worker(), &l, &i);
    assert!(!err, "{out}");
    assert!(!out.contains("checkpoint"), "{out}");
    assert!(!jg_core::db_path(l.root()).exists());
}
