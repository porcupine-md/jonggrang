//! large-read-hint: a whole read of a large file is allowed and answered
//! with a hint, at most once per file per task.
mod fakes;

use fakes::{task, FakeInbox, FakeLedger};
use jg_hook::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn setup() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(d.path()).unwrap();
    let big: String = (0..900).map(|i| format!("line {i}\n")).collect();
    std::fs::write(root.join("big.rs"), big).unwrap();
    std::fs::write(root.join("small.rs"), "a\nb\n").unwrap();
    (d, root)
}

fn ident(agent: Option<&str>, root: &Path) -> Identity {
    Identity {
        agent: agent.map(Into::into),
        role: Some(Role::Worker),
        root: root.to_path_buf(),
    }
}

fn post(kind: &str, raw: Value, id: &Identity, l: &FakeLedger) -> Option<String> {
    let i = FakeInbox::default();
    let input = normalize(kind, HookEvent::PostTool, &raw.to_string()).unwrap();
    match decide_with_notes(&input, id, l, &i).decision {
        HookDecision::Allow { context } => context,
        HookDecision::Block { reason } => panic!("large reads must never block: {reason}"),
    }
}

fn read(root: &Path, input: Value) -> Value {
    json!({"cwd": root, "hook_event_name": "PostToolUse", "tool_name": "Read",
           "tool_input": input, "tool_response": "..."})
}

fn ledger(root: &Path, t: &str) -> FakeLedger {
    FakeLedger::new(root).with_task(task(t, Some("w1"), TaskStatus::Running, &["**"]))
}

#[test]
fn whole_read_hints_once_per_file_per_task() {
    let (_d, root) = setup();
    let l = ledger(&root, "t1");
    let id = ident(Some("w1"), &root);
    let c = post(
        "claude",
        read(&root, json!({"file_path": "big.rs"})),
        &id,
        &l,
    )
    .unwrap();
    assert!(
        c.contains("LARGE READ") && c.contains("'big.rs' (900 lines)"),
        "{c}"
    );
    assert!(c.contains("offset and limit"), "{c}");
    // Same file again in the same task: silent.
    let abs = root.join("big.rs");
    assert!(post("claude", read(&root, json!({"file_path": abs})), &id, &l).is_none());
    // A new task hints again.
    l.tasks.borrow_mut()[0].id = "t2".into();
    assert!(post(
        "claude",
        read(&root, json!({"file_path": "big.rs"})),
        &id,
        &l
    )
    .is_some());
}

#[test]
fn ranged_small_and_unmanaged_reads_get_no_hint() {
    let (_d, root) = setup();
    let l = ledger(&root, "t1");
    let id = ident(Some("w1"), &root);
    let ranged = read(
        &root,
        json!({"file_path": "big.rs", "offset": 100, "limit": 50}),
    );
    assert!(post("claude", ranged, &id, &l).is_none());
    assert!(post(
        "claude",
        read(&root, json!({"file_path": "small.rs"})),
        &id,
        &l
    )
    .is_none());
    let none = ident(None, &root);
    assert!(post(
        "claude",
        read(&root, json!({"file_path": "big.rs"})),
        &none,
        &l
    )
    .is_none());
}

#[test]
fn threshold_from_jonggrang_yaml() {
    let (_d, root) = setup();
    let l = ledger(&root, "t1");
    let id = ident(Some("w1"), &root);
    std::fs::write(root.join("jonggrang.yaml"), "large_read_lines: 0\n").unwrap();
    assert!(post(
        "claude",
        read(&root, json!({"file_path": "big.rs"})),
        &id,
        &l
    )
    .is_none());
    std::fs::write(root.join("jonggrang.yaml"), "large_read_lines: 1\n").unwrap();
    let c = post(
        "claude",
        read(&root, json!({"file_path": "small.rs"})),
        &id,
        &l,
    )
    .unwrap();
    assert!(c.contains("'small.rs' (2 lines)"), "{c}");
}

#[test]
fn bash_cat_and_pi_read_hint() {
    let (_d, root) = setup();
    let l = ledger(&root, "t1");
    let id = ident(Some("w1"), &root);
    let bash = |cmd: &str| {
        json!({"cwd": root, "hook_event_name": "PostToolUse", "tool_name": "Bash",
               "tool_input": {"command": cmd}, "tool_response": "..."})
    };
    assert!(post("claude", bash("cat big.rs | head -20"), &id, &l).is_none());
    assert!(post("claude", bash("grep -n foo big.rs"), &id, &l).is_none());
    let c = post("claude", bash("cat -n big.rs"), &id, &l).unwrap();
    assert!(c.contains("'big.rs'"), "{c}");

    // pi `read` tool, another agent (state is per agent).
    let id2 = ident(Some("p1"), &root);
    let l2 = FakeLedger::new(&root).with_task(task("t1", Some("p1"), TaskStatus::Running, &["**"]));
    let pi = |input: Value| json!({"event": "tool_result", "tool": "read", "input": input, "output": "...", "cwd": root});
    assert!(post(
        "pi",
        pi(json!({"path": "big.rs", "offset": 1, "limit": 40})),
        &id2,
        &l2
    )
    .is_none());
    assert!(post("pi", pi(json!({"path": "big.rs"})), &id2, &l2).is_some());
}
