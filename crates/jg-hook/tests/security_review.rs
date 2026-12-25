//! The read-only policy of a security review: a reviewer that holds the
//! `security` lane of a task may read, write only its reply files, and run
//! only the read-only shell commands (`jg_hook::review_guard`).
mod fakes;

use fakes::{FakeInbox, FakeLedger};
use jg_hook::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::Path;

fn reviewer(root: &Path) -> Identity {
    Identity {
        agent: Some("sec-1".into()),
        role: Some(Role::Reviewer),
        root: root.to_path_buf(),
    }
}

fn pre(tool: &str, input: Value, cwd: &Path) -> String {
    json!({
        "session_id": "s1",
        "transcript_path": "/nonexistent/t.jsonl",
        "cwd": cwd,
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string()
}

fn decide(raw: &str, id: &Identity, l: &FakeLedger) -> Outcome {
    let i = FakeInbox::default();
    decide_with_notes(
        &normalize("claude", HookEvent::PreTool, raw).unwrap(),
        id,
        l,
        &i,
    )
}

fn blocked(o: &Outcome) -> Option<String> {
    match &o.decision {
        HookDecision::Block { reason } => Some(reason.clone()),
        HookDecision::Allow { .. } => None,
    }
}

fn setup(lane: &str) -> (tempfile::TempDir, std::path::PathBuf, FakeLedger) {
    let d = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(d.path()).unwrap();
    let l = FakeLedger::new(&root);
    l.claims.borrow_mut().push(ReviewClaim {
        task_id: "t3".into(),
        lane: lane.into(),
        reviewer: "sec-1".into(),
        since: 0,
    });
    (d, root, l)
}

#[test]
fn a_security_review_is_read_only() {
    let (_d, root, l) = setup("security");
    let id = reviewer(&root);
    let reply = root.join(".jonggrang/reviews/t3/review-output.txt");
    // Allowed: reads, the reply file, the review and read-only commands.
    for raw in [
        pre("Read", json!({"file_path": root.join("src/lib.rs")}), &root),
        pre("Grep", json!({"pattern": "fn", "path": "src"}), &root),
        pre("Write", json!({"file_path": reply, "content": "{}"}), &root),
        pre(
            "Write",
            json!({"file_path": ".jonggrang/reviews/t3/review-verdicts.txt", "content": "{}"}),
            &root,
        ),
        pre(
            "Bash",
            json!({"command": "jonggrang security packet t3"}),
            &root,
        ),
        pre(
            "Bash",
            json!({"command": "jonggrang security gate t3"}),
            &root,
        ),
        pre("Bash", json!({"command": "jonggrang diff t3"}), &root),
        pre(
            "Bash",
            json!({"command": "git show HEAD~1:src/lib.rs | head -50"}),
            &root,
        ),
        pre("Bash", json!({"command": "rg -n unsafe crates"}), &root),
    ] {
        let o = decide(&raw, &id, &l);
        assert_eq!(blocked(&o), None, "{raw}");
    }
    // Blocked: other edits (even another task's reply), writes, programs.
    for raw in [
        pre(
            "Write",
            json!({"file_path": root.join("src/lib.rs"), "content": "x"}),
            &root,
        ),
        pre(
            "Edit",
            json!({"file_path": ".jonggrang/reviews/t4/review-output.txt", "old_string": "a", "new_string": "b"}),
            &root,
        ),
        pre("Bash", json!({"command": "cat src/lib.rs > /tmp/x"}), &root),
        pre(
            "Bash",
            json!({"command": "sed -i s/a/b/ src/lib.rs"}),
            &root,
        ),
        pre("Bash", json!({"command": "cargo test"}), &root),
        pre("Bash", json!({"command": "jonggrang task done"}), &root),
        pre(
            "Bash",
            json!({"command": "git diff --output=/tmp/x"}),
            &root,
        ),
        // Replacing the skill the gate runs with the reviewed commit's code.
        pre(
            "Bash",
            json!({"command": "jonggrang security install --from . --ref HEAD --force"}),
            &root,
        ),
        pre(
            "Bash",
            json!({"command": "git -C vendored-repo log"}),
            &root,
        ),
    ] {
        let o = decide(&raw, &id, &l);
        let r = blocked(&o).unwrap_or_else(|| panic!("allowed: {raw}"));
        assert!(r.contains("SECURITY REVIEW"), "{r}");
        assert!(r.contains("jonggrang security gate t3"), "{r}");
        assert!(!r.contains("  "), "no runs of spaces: {r:?}");
        assert_eq!(o.policy, Some("security-review"));
    }
}

#[test]
fn a_symlinked_reply_path_is_not_the_reply_file() {
    let (_d, root, l) = setup("security");
    let dir = root.join(".jonggrang/reviews/t3");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("src/lib.rs"), dir.join("review-output.txt")).unwrap();
    let raw = pre(
        "Write",
        json!({"file_path": dir.join("review-output.txt"), "content": "x"}),
        &root,
    );
    #[cfg(unix)]
    assert!(blocked(&decide(&raw, &reviewer(&root), &l)).is_some());
}

#[test]
fn other_lanes_and_released_claims_are_not_restricted() {
    // A code review: the usual rules (a reviewer may run cargo test).
    let (_d, root, l) = setup("code");
    let raw = pre("Bash", json!({"command": "cargo test"}), &root);
    assert_eq!(blocked(&decide(&raw, &reviewer(&root), &l)), None);
    // No claim at all.
    l.claims.borrow_mut().clear();
    assert_eq!(blocked(&decide(&raw, &reviewer(&root), &l)), None);
}
