mod fakes;

use fakes::{task, FakeInbox, FakeLedger};
use jg_hook::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

fn ident(agent: Option<&str>, role: Option<Role>, root: &Path) -> Identity {
    Identity {
        agent: agent.map(Into::into),
        role,
        root: root.to_path_buf(),
    }
}

fn claude(tool: &str, input: Value, cwd: &Path) -> String {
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

fn decide_raw(
    kind: &str,
    ev: HookEvent,
    raw: &str,
    id: &Identity,
    l: &FakeLedger,
    i: &FakeInbox,
) -> Outcome {
    decide_with_notes(&normalize(kind, ev, raw).unwrap(), id, l, i)
}

fn is_block(o: &Outcome) -> bool {
    matches!(o.decision, HookDecision::Block { .. })
}

fn reason(o: &Outcome) -> String {
    match &o.decision {
        HookDecision::Block { reason } => reason.clone(),
        HookDecision::Allow { .. } => panic!("expected block, got {:?}", o),
    }
}

fn context(o: &Outcome) -> Option<String> {
    match &o.decision {
        HookDecision::Allow { context } => context.clone(),
        HookDecision::Block { reason } => panic!("expected allow, got block: {reason}"),
    }
}

fn git_init(dir: &Path) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["init", "-q"])
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

fn tmp() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    (d, p)
}

// ───────────────────────── security ─────────────────────────

#[test]
fn secret_commands_table() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let blocked = [
        "env",
        "printenv",
        "printenv AWS_SECRET_ACCESS_KEY",
        "set",
        "ls && env",
        "ls; printenv",
        "true || env",
        "env | grep KEY",
        "echo $(env)",
        "echo `printenv`",
        "bash -c 'env'",
        "sh -c \"printenv\"",
        "export API_KEY=abc123",
        "aws configure list",
        "aws sts get-session-token",
        "gh auth token",
        "gh auth status",
        "kubectl config view",
        "cat ~/.ssh/id_rsa",
        "head -n1 server.pem",
        "base64 secrets/credentials",
        "cat ~/.aws/credentials",
        "echo $GITHUB_TOKEN",
        "echo ${DB_PASSWORD}",
    ];
    for cmd in blocked {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        );
        assert!(is_block(&o), "should block: {cmd}");
        assert_eq!(o.policy, Some("block-secret-commands"), "{cmd}");
    }
    let allowed = [
        "ls -la",
        "cargo test",
        "set -euo pipefail",
        "env RUST_LOG=debug cargo run",
        "export PATH=$HOME/bin:$PATH",
        "kubectl config view --minify",
        "cat src/identity.rs",
        "echo hello",
        "git status && git diff",
    ];
    for cmd in allowed {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        );
        assert!(!is_block(&o), "should allow: {cmd}: {o:?}");
    }
}

#[test]
fn sensitive_files_table() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".env\n").unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let cases: &[(&str, Value, bool)] = &[
        ("Read", json!({"file_path": "/home/u/.ssh/id_rsa"}), true),
        ("Read", json!({"file_path": "certs/server.pem"}), true),
        ("Edit", json!({"file_path": "tls.key"}), true),
        ("Write", json!({"file_path": "a/credentials"}), true),
        ("Read", json!({"file_path": "store.p12"}), true),
        (
            "Read",
            json!({"file_path": "/home/u/.ssh/authorized_keys"}),
            true,
        ),
        ("Glob", json!({"pattern": "**/*.pem"}), true),
        (
            "Grep",
            json!({"pattern": "BEGIN", "glob": "*.key", "path": "."}),
            true,
        ),
        ("Read", json!({"file_path": "server.pem.example"}), false),
        ("Read", json!({"file_path": ".env.example"}), false),
        ("Read", json!({"file_path": ".env"}), false), // git-ignored
        ("Read", json!({"file_path": ".env.local"}), true), // not ignored
        ("Read", json!({"file_path": "src/main.rs"}), false),
        ("Read", json!({"file_path": "src/identity.rs"}), false),
        (
            "Grep",
            json!({"pattern": "credentials", "path": "src"}),
            false,
        ),
    ];
    for (tool, input, block) in cases {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude(tool, input.clone(), &root),
            &id,
            &l,
            &i,
        );
        assert_eq!(is_block(&o), *block, "{tool} {input}: {o:?}");
        if *block {
            assert_eq!(o.policy, Some("block-sensitive-files"));
        }
    }
}

#[test]
fn sensitive_file_via_symlink_is_blocked() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join("secret/.ssh")).unwrap();
    std::fs::write(root.join("secret/.ssh/id_ed25519"), "KEY").unwrap();
    std::os::unix::fs::symlink(root.join("secret/.ssh/id_ed25519"), root.join("notes.md")).unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Read", json!({"file_path": "notes.md"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(is_block(&o));
    assert!(reason(&o).contains("id_ed25519"));
    // Pi read of the same symlink, with Pi's `@` prefix.
    let raw = json!({"event":"tool_call","tool":"read","input":{"path":"@notes.md"},"cwd":root})
        .to_string();
    assert!(is_block(&decide_raw(
        "pi",
        HookEvent::PreTool,
        &raw,
        &id,
        &l,
        &i
    )));
}

#[test]
fn commit_convention() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let bad = "git add -A && git commit -m \"feat: x\n\nContext: c\nWhat: w\n\nCo-authored-by: bot <b@x>\"";
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": bad}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("commit-convention"));
    let r = reason(&o);
    assert!(
        r.contains("Why:")
            && r.contains("Tradeoff:")
            && r.contains("Caveats:")
            && !r.contains("- What:")
    );

    let good = "git commit -m \"feat: x\" -m \"Context: c\nWhat: w\nWhy: y\nTradeoff: none\nCaveats: none\n\nCo-authored-by: bot <b@x>\"";
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": good}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    // Heredoc form Claude Code uses.
    let heredoc = "git commit -m \"$(cat <<'EOF'\nfix: y\n\nCo-authored-by: bot <b@x>\nEOF\n)\"";
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": heredoc}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("commit-convention"));
    // Human commit (no trailer) passes.
    let human = "git commit -m 'wip'";
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": human}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    // -F file
    std::fs::write(
        root.join("msg.txt"),
        "chore: z\n\nCo-authored-by: bot <b@x>\n",
    )
    .unwrap();
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": "git commit -F msg.txt"}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("commit-convention"));
}

#[test]
fn security_applies_even_when_ledger_fails() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    l.fail.set(true);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": "printenv"}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("block-secret-commands"));
    // Non-security: lease-guard fails open with a note.
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": "src/a.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(context(&o), None);
    assert!(
        o.notes
            .iter()
            .any(|n| n.contains("lease-guard") && n.contains("db is down")),
        "{:?}",
        o.notes
    );
}

#[test]
fn sanitize_output_warns() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let raw = json!({
        "cwd": root, "hook_event_name": "PostToolUse", "tool_name": "Bash",
        "tool_input": {"command": "cat config"},
        "tool_response": {"stdout": "DATABASE_URL=postgres://app:s3cr3t@db:5432/x\nAKIAIOSFODNN7EXAMPLE", "stderr": ""}
    })
    .to_string();
    let o = decide_raw("claude", HookEvent::PostTool, &raw, &id, &l, &i);
    let c = context(&o).unwrap();
    assert!(c.contains("SECRET LEAK DETECTED"));
    assert!(c.contains("postgres://app:<REDACTED>@") && c.contains("AWS_KEY<REDACTED>"));
    assert!(!c.contains("s3cr3t"));
}

// ───────────────────────── managed policies ─────────────────────────

#[test]
fn unmanaged_sessions_skip_workflow_policies() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, Some(Role::Lead), &root);
    for (tool, input) in [
        ("Edit", json!({"file_path": "src/a.rs"})),
        ("Bash", json!({"command": "git worktree add ../x"})),
    ] {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude(tool, input, &root),
            &id,
            &l,
            &i,
        );
        assert!(!is_block(&o));
    }
    assert!(l.calls.borrow().is_empty(), "{:?}", l.calls.borrow());
}

/// Raw candi control skips the team-space checks: blocked for every managed
/// agent (the lead too); `jonggrang pane …` and other commands pass.
#[test]
fn raw_candi_control_blocked_for_managed() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    for role in [Role::Worker, Role::Lead] {
        let id = ident(Some("w1"), Some(role), &root);
        let decide = |cmd: &str| {
            decide_raw(
                "claude",
                HookEvent::PreTool,
                &claude("Bash", json!({"command": cmd}), &root),
                &id,
                &l,
                &i,
            )
        };
        for cmd in [
            "jonggrang runtime pane run w2:p2 'rm -rf x'",
            "jonggrang runtime agent prompt worker-1 hi",
            "jonggrang runtime --session other tab close w2:t1",
            "CANDI_SESSION=x /usr/bin/jonggrang candi pane read w2:p1",
            "cd /tmp && candi workspace list",
            "jonggrang runtime api snapshot",
        ] {
            let o = decide(cmd);
            assert_eq!(o.policy, Some("candi-scope"), "{cmd}");
            assert!(reason(&o).contains("pane tools"), "{cmd}");
        }
        for cmd in [
            "jonggrang pane list",
            "jonggrang pane send worker-1 'cargo test'",
            "jonggrang status --json",
            "grep -rn 'candi pane' src",
            "cargo test -p candi -- pane",
        ] {
            assert_ne!(decide(cmd).policy, Some("candi-scope"), "{cmd}");
        }
    }
}

/// Clearing or overriding the identity variables before running jonggrang
/// would grant the human's (lead) rights: blocked for managed agents.
#[test]
fn identity_override_blocked_for_managed() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let decide = |cmd: &str| {
        decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        )
    };
    for cmd in [
        "env -u JG_AGENT jonggrang pane run x",
        "env --unset=JG_AGENT jonggrang pane run x",
        "/usr/bin/env -uJG_ROLE jonggrang pane send w1:p3 hi",
        "env -i PATH=/usr/bin jonggrang pane run x",
        "env - jonggrang pane run x",
        "JG_AGENT= jonggrang pane run x",
        "JG_AGENT=a1 jonggrang pane send worker-2 hi",
        "J\"G_AGENT\"= ./target/debug/jonggrang pane run x",
        "unset JG_AGENT; jonggrang pane run x",
        "unset JG_AGENT && jonggrang pane run x",
        "export JG_AGENT=; jonggrang pane run x",
        "export -n JG_AGENT; jonggrang pane run x",
        "JG_ROOT=/tmp/other jonggrang pane list",
        "CANDI_PANE_ID= JG_AGENT= jonggrang pane run x",
        "bash -c 'unset JG_AGENT; jonggrang pane run x'",
    ] {
        let o = decide(cmd);
        assert_eq!(o.policy, Some("identity-guard"), "{cmd}");
        assert!(reason(&o).contains("IDENTITY GUARD"), "{cmd}");
    }
    for cmd in [
        "jonggrang pane list",
        "env -u FOO jonggrang status",
        "RUST_LOG=debug jonggrang task list",
        "unset JG_AGENT; echo hi",
        "env -u JG_AGENT cargo test",
        "grep -rn JG_AGENT= crates",
    ] {
        assert_ne!(decide(cmd).policy, Some("identity-guard"), "{cmd}");
    }
}

/// `--agent <other>` on a jonggrang command poses as another agent:
/// blocked. The own id passes, and `task add` / `hook` take a kind there.
#[test]
fn agent_flag_naming_another_agent_blocked() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let decide = |cmd: &str| {
        decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        )
    };
    for cmd in [
        "jonggrang task cancel t1 --reason x --agent lead",
        "jonggrang task done --agent=w2",
        "./target/debug/jonggrang link send --agent lead --to w2 hi",
        "cd /x && jonggrang task next --agent w2",
    ] {
        let o = decide(cmd);
        assert_eq!(o.policy, Some("identity-guard"), "{cmd}");
        assert!(reason(&o).contains("--agent"), "{cmd}");
    }
    for cmd in [
        "jonggrang task next --agent w1",
        "jonggrang task add --title T --agent pi",
        "jonggrang hook pre_tool --agent claude",
        "jonggrang task list",
        "cargo run -- --agent lead",
    ] {
        assert_ne!(decide(cmd).policy, Some("identity-guard"), "{cmd}");
    }
}

#[test]
fn worktree_add_blocked_for_managed() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    for cmd in [
        "git worktree add ../wt -b x",
        "cd .. && git -C repo worktree add /tmp/x",
    ] {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        );
        assert_eq!(o.policy, Some("no-worktree"), "{cmd}");
        assert!(reason(&o).contains("leases, not worktrees"));
    }
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Bash", json!({"command": "git worktree list"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
}

#[test]
fn lead_may_only_edit_jonggrang_dir() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("lead"), Some(Role::Lead), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": root.join("src/a.rs")}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("agent-first"));
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Write", json!({"file_path": ".jonggrang/plan.yaml"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    // Pi edit
    let raw = json!({"event":"tool_call","tool":"edit","input":{"path":"README.md"},"cwd":root})
        .to_string();
    assert_eq!(
        decide_raw("pi", HookEvent::PreTool, &raw, &id, &l, &i).policy,
        Some("agent-first")
    );
    // Lead reads are fine, and no lease/record calls happen.
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Read", json!({"file_path": "src/a.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    assert_eq!(l.count("record_base"), 0);
}

/// Compaction is the harness's job: a spawn at high context use is not
/// blocked (the context-gate policy was removed), but usage is still estimated.
#[test]
fn high_context_does_not_block_spawn() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let t = root.join("t.jsonl");
    std::fs::write(
        &t,
        [
            json!({"type":"user","message":{"content":"hi"}}).to_string(),
            json!({"type":"assistant","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":170000,"cache_creation_input_tokens":5000}}}).to_string(),
            json!({"type":"user","message":{"content":"x"}}).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    assert!((claude_transcript_usage(&t).unwrap() - 0.87505).abs() < 1e-4);
    for tool in ["Task", "Agent"] {
        let raw = json!({"cwd": root, "transcript_path": t, "tool_name": tool, "tool_input": {"prompt": "do"}})
            .to_string();
        let o = decide_raw("claude", HookEvent::PreTool, &raw, &id, &l, &i);
        assert!(!is_block(&o), "{tool}: {:?}", o.policy);
        assert_ne!(o.policy, Some("context-gate"));
    }
}

#[test]
fn lease_guard_no_task_blocks() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Write",
            json!({"file_path": "src/a.rs", "content": "x"}),
            &root,
        ),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("lease-guard"));
    let r = reason(&o);
    assert!(
        r.contains("task_next") && r.contains("jonggrang task next"),
        "{r}"
    );
    // hook.blocked event emitted
    let ev = l.events.borrow();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].0, "hook.blocked");
    assert_eq!(ev[0].2.as_deref(), Some("w1"));
    assert_eq!(ev[0].3["policy"], "lease-guard");
}

#[test]
fn lease_guard_own_records_base_once_and_marks_running() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join("src/todos")).unwrap();
    std::fs::write(root.join("src/todos/a.rs"), "old").unwrap();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Claimed,
        &["src/todos/**"],
    ));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Edit",
            json!({"file_path": root.join("src/todos/a.rs")}),
            &root,
        ),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o), "{o:?}");
    assert_eq!(l.count("record_base"), 1);
    assert_eq!(l.count("extend_lease"), 0);
    assert_eq!(
        l.bases.borrow()[0],
        (
            "t1".to_string(),
            "src/todos/a.rs".to_string(),
            Some("old".to_string())
        )
    );
    assert_eq!(l.count("mark_running"), 1);
    // New file -> base None; already running -> no second mark_running.
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Write", json!({"file_path": "src/todos/new.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    assert_eq!(
        l.bases.borrow()[1],
        ("t1".into(), "src/todos/new.rs".into(), None)
    );
    assert_eq!(l.count("record_base"), 2);
    assert_eq!(l.count("mark_running"), 1);
}

#[test]
fn lease_guard_other_blocks_and_names_holder() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": "src/b/x.rs"}), &root),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(
        r.contains("src/b/x.rs") && r.contains("t2") && r.contains("w2") && r.contains("link_send"),
        "{r}"
    );
    assert_eq!(l.count("record_base"), 0);
    let ev = l.events.borrow();
    assert_eq!(ev[0].1.as_deref(), Some("t1"));
}

#[test]
fn lease_guard_free_extends_then_records() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    // Pi write with a relative path from a subdirectory cwd.
    std::fs::create_dir_all(root.join("src")).unwrap();
    let raw = json!({"event":"tool_call","tool":"write","input":{"path":"lib/util[1].rs","content":"x"},"cwd":root.join("src")}).to_string();
    let o = decide_raw("pi", HookEvent::PreTool, &raw, &id, &l, &i);
    assert!(!is_block(&o), "{o:?}");
    assert_eq!(l.count("extend_lease"), 1);
    assert_eq!(
        l.leases.borrow().last().unwrap().glob,
        "src/lib/util[[]1[]].rs"
    );
    assert_eq!(l.bases.borrow()[0].1, "src/lib/util[1].rs");
}

/// An edit carrying several paths (`HookInput::file_paths`, e.g. Codex's
/// `apply_patch`), as any harness would hand it to the policies.
fn multi_edit(paths: &[&str], root: &Path) -> HookInput {
    let mut inp = normalize(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": paths[0]}), root),
    )
    .unwrap();
    inp.file_paths = paths.iter().map(|p| p.to_string()).collect();
    inp
}

#[test]
fn multi_path_edit_with_a_foreign_path_is_denied_before_any_change() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    // Free first, foreign second: the free one must not be leased either.
    let inp = multi_edit(&["docs/free.md", "src/a/own.rs", "src/b/x.rs"], &root);
    let o = decide_with_notes(&inp, &id, &l, &FakeInbox::default());
    assert_eq!(o.policy, Some("lease-guard"));
    let r = reason(&o);
    assert!(
        r.contains("'src/b/x.rs'") && r.contains("t2") && r.contains("w2"),
        "{r}"
    );
    assert!(!r.contains("docs/free.md"), "{r}");
    assert!(r.contains("several files"), "{r}");
    assert_eq!(l.count("extend_lease"), 0);
    assert_eq!(l.count("record_base"), 0);
    let ev = l.events.borrow();
    assert_eq!(
        ev[0].3["paths"],
        json!(["docs/free.md", "src/a/own.rs", "src/b/x.rs"])
    );
}

#[test]
fn multi_path_edit_extends_free_paths_and_records_every_base() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Claimed,
        &["src/a/**"],
    ));
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let inp = multi_edit(&["src/a/own.rs", "docs/free.md", "docs/new.md"], &root);
    let o = decide_with_notes(&inp, &id, &l, &FakeInbox::default());
    assert!(!is_block(&o), "{o:?}");
    assert_eq!(l.count("extend_lease"), 2);
    let bases: Vec<String> = l.bases.borrow().iter().map(|b| b.1.clone()).collect();
    assert_eq!(bases, ["src/a/own.rs", "docs/free.md", "docs/new.md"]);
    assert_eq!(l.count("mark_running"), 1);
}

#[test]
fn multi_path_edit_memory_and_lead_guards_check_every_path() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    l.tasks
        .borrow_mut()
        .push(task("t1", Some("w1"), TaskStatus::Running, &["**"]));
    let i = FakeInbox::default();
    let w = ident(Some("w1"), Some(Role::Worker), &root);
    let inp = multi_edit(&["src/x.rs", ".jonggrang/memory/nodes/01X.md"], &root);
    let o = decide_with_notes(&inp, &w, &l, &i);
    assert_eq!(o.policy, Some("memory-guard"), "{o:?}");

    let lead = ident(Some("lead"), Some(Role::Lead), &root);
    let inp = multi_edit(&[".jonggrang/plan.yaml", "src/x.rs"], &root);
    let o = decide_with_notes(&inp, &lead, &l, &i);
    assert_eq!(o.policy, Some("agent-first"), "{o:?}");
    assert!(reason(&o).contains("src/x.rs"));
    let inp = multi_edit(&[".jonggrang/plan.yaml", ".jonggrang/notes.txt"], &root);
    assert!(!is_block(&decide_with_notes(&inp, &lead, &l, &i)));

    // A sensitive file among them is denied too.
    let inp = multi_edit(&["src/x.rs", "certs/server.key"], &root);
    let o = decide_with_notes(&inp, &w, &l, &i);
    assert_eq!(o.policy, Some("block-sensitive-files"), "{o:?}");
}

#[test]
fn lease_guard_free_conflict_blocks() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t1",
        Some("w1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    l.conflict_on_extend.set(true);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": "src/c.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("lease-guard"));
    let r = reason(&o);
    assert!(r.contains("overlaps t9"), "{r}");
    assert!(
        r.contains("call task_wait {on: \"t9\"}") && r.contains("{path: \"src/c.rs\"}"),
        "{r}"
    );
    assert_eq!(l.count("record_base"), 0);
    let o = decide_raw(
        "pi",
        HookEvent::PreTool,
        &json!({"event":"tool_call","tool":"write","cwd":root,"input":{"path":"src/c.rs","content":"x"}})
            .to_string(),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(r.contains("call jg_task_wait {on: \"t9\"}"), "{r}");
}

#[test]
fn edits_outside_root_skip_lease_guard() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Write", json!({"file_path": "/tmp/elsewhere/x.txt"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    assert_eq!(l.count("current_task"), 0);
}

// ───────────────────────── post_tool / prompt ─────────────────────────

#[test]
fn inbox_inject_batches_and_acks() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let big = "x".repeat(9000);
    let mut msgs: Vec<(&str, &str, &str)> = vec![
        ("w2", "w1", "hello"),
        ("lead", "w1", big.as_str()),
        ("w3", "w1", big.as_str()),
    ];
    msgs.push(("w2", "other", "not for you"));
    let i = FakeInbox::with(&msgs);
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let raw = json!({"cwd": root, "tool_name": "Read", "tool_input": {"file_path": "a"}, "tool_response": "ok"}).to_string();
    let o = decide_raw("claude", HookEvent::PostTool, &raw, &id, &l, &i);
    let c = context(&o).unwrap();
    assert!(c.starts_with("[Link: 2 message(s) received]"), "{c}");
    assert!(c.contains("From \"w2\":\nhello"));
    assert_eq!(*i.acked.borrow(), vec![1, 2]);
    assert_eq!(
        l.heartbeats.borrow().last().unwrap().1.as_deref(),
        Some("working")
    );
    // Next call delivers the rest; prompt_submit does the same.
    let raw = json!({"cwd": root, "prompt": "go"}).to_string();
    let c = context(&decide_raw(
        "claude",
        HookEvent::PromptSubmit,
        &raw,
        &id,
        &l,
        &i,
    ))
    .unwrap();
    assert!(c.starts_with("[Link: 1 message(s) received]"));
    assert!(context(&decide_raw(
        "claude",
        HookEvent::PromptSubmit,
        &raw,
        &id,
        &l,
        &i
    ))
    .is_none());
}

#[test]
fn heartbeat_reports_pi_context() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("p1"), Some(Role::Worker), &root);
    let raw = json!({"event":"tool_result","tool":"bash","input":{"command":"ls"},"output":"a\nb","cwd":root,"context_used":0.42}).to_string();
    decide_raw("pi", HookEvent::PostTool, &raw, &id, &l, &i);
    let hb = l.heartbeats.borrow();
    assert_eq!(hb[0], ("p1".into(), Some("working".into()), Some(0.42)));
}

// ───────────────────────── stop ─────────────────────────

#[test]
fn stop_blocks_with_unread_and_acks() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::with(&[("w2", "w1", "need src/b changed")]);
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    // Even with stop_hook_active, unread messages block (acking prevents loops).
    let raw = json!({"cwd": root, "stop_hook_active": true}).to_string();
    let o = decide_raw("claude", HookEvent::Stop, &raw, &id, &l, &i);
    let r = reason(&o);
    assert!(r.contains("[Link: 1 message(s) received]") && r.contains("need src/b changed"));
    assert_eq!(*i.acked.borrow(), vec![1]);
    let o = decide_raw("claude", HookEvent::Stop, &raw, &id, &l, &i);
    assert!(!is_block(&o));
    assert_eq!(
        l.heartbeats.borrow().last().unwrap().1.as_deref(),
        Some("idle")
    );
}

#[test]
fn stop_blocks_unfinished_task_unless_stop_hook_active() {
    let (_d, root) = tmp();
    let l =
        FakeLedger::new(&root).with_task(task("t3", Some("w1"), TaskStatus::Running, &["src/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        &json!({"cwd": root}).to_string(),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(
        r.contains("task t3") && r.contains("task_done") && r.contains("task_block"),
        "{r}"
    );
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        &json!({"cwd": root, "stop_hook_active": true}).to_string(),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    // Pi payload carries stop_hook_active too.
    let o = decide_raw(
        "pi",
        HookEvent::Stop,
        &json!({"event":"agent_before_settle","cwd": root, "stop_hook_active": false}).to_string(),
        &id,
        &l,
        &i,
    );
    assert!(is_block(&o));
}

#[test]
fn stop_blocks_stray_markdown() {
    let (_d, root) = tmp();
    git_init(&root);
    for f in [
        "NOTES.md",
        "docs/guide.md",
        ".jonggrang/report.md",
        "README.md",
        "sub/AGENTS.md",
        "plans/p.md",
        "other/o.md",
    ] {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Done, &["plans/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["other/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        &json!({"cwd": root}).to_string(),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(r.contains("NOTES.md") && r.contains("plans/p.md"), "{r}");
    for ok in [
        "docs/guide.md",
        "report.md",
        "README.md",
        "AGENTS.md",
        "other/o.md",
    ] {
        assert!(!r.contains(ok), "{ok} should be allowed: {r}");
    }
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        &json!({"cwd": root, "stop_hook_active": true}).to_string(),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
}

#[test]
fn stop_unmanaged_allows() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        "{}",
        &ident(None, None, &root),
        &l,
        &i,
    );
    assert_eq!(o.decision, HookDecision::Allow { context: None });
}

// ───────────────────────── session_start ─────────────────────────

#[test]
fn session_start_registers_and_orients() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("p1"), None, &root);
    let o = decide_raw(
        "pi",
        HookEvent::SessionStart,
        &json!({"event":"session_start","cwd":root}).to_string(),
        &id,
        &l,
        &i,
    );
    let c = context(&o).unwrap();
    assert!(
        c.contains("\"p1\"")
            && c.contains("role worker")
            && c.contains("task_next")
            && c.contains("leases"),
        "{c}"
    );
    let a = &l.agents.borrow()[0];
    assert_eq!(
        (a.name.as_str(), a.role, a.kind.as_str()),
        ("p1", Role::Worker, "pi")
    );
    assert_eq!(l.heartbeats.borrow()[0].1.as_deref(), Some("idle"));
    // Second start: no re-registration; shows the current task.
    l.tasks
        .borrow_mut()
        .push(task("t7", Some("p1"), TaskStatus::Claimed, &["a/**"]));
    let o = decide_raw(
        "pi",
        HookEvent::SessionStart,
        &json!({"cwd":root}).to_string(),
        &id,
        &l,
        &i,
    );
    let c = context(&o).unwrap();
    assert!(c.contains("Current task: t7"), "{c}");
    // The claimed task's paths bring their project memory along.
    assert!(c.contains("Project memory for these paths (fake)"), "{c}");
    assert!(c.contains("learnings"), "{c}");
    assert_eq!(l.count("register_agent"), 1);
}

// ───────────────────────── memory-guard ─────────────────────────

#[test]
fn memory_dir_is_not_editable_directly() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    l.tasks
        .borrow_mut()
        .push(task("t1", Some("w1"), TaskStatus::Running, &["**"]));
    let i = FakeInbox::default();
    for (role, agent) in [(Role::Worker, "w1"), (Role::Lead, "lead")] {
        let id = ident(Some(agent), Some(role), &root);
        for (tool, path) in [
            ("Write", root.join(".jonggrang/memory/nodes/01X.md")),
            ("Edit", root.join(".jonggrang/memory/nodes/01X.md")),
            ("Write", root.join("src/../.jonggrang/memory/x.md")),
        ] {
            let o = decide_raw(
                "claude",
                HookEvent::PreTool,
                &claude(tool, json!({"file_path": path}), &root),
                &id,
                &l,
                &i,
            );
            assert_eq!(o.policy, Some("memory-guard"), "{role:?} {tool} {path:?}");
            assert!(reason(&o).contains("mem_add"));
        }
    }
    // Reading memory is fine; the lead still edits other .jonggrang/ files.
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Read",
            json!({"file_path": root.join(".jonggrang/memory/nodes/01X.md")}),
            &root,
        ),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
    let lead = ident(Some("lead"), Some(Role::Lead), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Write",
            json!({"file_path": root.join(".jonggrang/plan.yaml")}),
            &root,
        ),
        &lead,
        &l,
        &i,
    );
    assert!(!is_block(&o), "{o:?}");
}

/// Bash must not change project memory. Reads stay allowed. An unmanaged
/// session is not subject to the guard (security policies only).
#[test]
fn bash_cannot_write_project_memory() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join(".jonggrang/memory/nodes")).unwrap();
    std::fs::write(root.join(".jonggrang/memory/nodes/01X.md"), "old\n").unwrap();
    let l = FakeLedger::new(&root).with_task(task("t1", Some("w1"), TaskStatus::Running, &["**"]));
    let i = FakeInbox::default();
    let blocked = [
        "echo hi > .jonggrang/memory/nodes/01X.md",
        "echo hi >>.jonggrang/memory/nodes/new.md",
        "echo hi >| .jonggrang/memory/nodes/01X.md",
        "echo hi | tee .jonggrang/memory/nodes/01X.md",
        "tee -a .jonggrang/memory/nodes/01X.md",
        "cp /tmp/x.md .jonggrang/memory/nodes/01X.md",
        "cp -t .jonggrang/memory/nodes /tmp/x.md",
        "mv /tmp/x.md .jonggrang/memory/nodes/01X.md",
        "mv .jonggrang/memory/nodes/01X.md /tmp/x.md",
        "sed -i 's/old/new/' .jonggrang/memory/nodes/01X.md",
        "sed -i.bak s/old/new/ .jonggrang/memory/nodes/01X.md",
        "rm .jonggrang/memory/nodes/01X.md",
        "rm -rf -- .jonggrang/memory",
        "mkdir -p .jonggrang/memory/extra",
        "dd of=.jonggrang/memory/nodes/01X.md",
        "python3 -c 'open(\".jonggrang/memory/nodes/01X.md\",\"w\").write(\"z\")' >/dev/null",
    ];
    // The python one-liner is not a redirect onto memory (the path sits inside
    // the script). The trailing redirect is to /dev/null, so pre_tool allows
    // it; post_tool must still catch the write. Drop it from the pre list.
    let blocked = &blocked[..blocked.len() - 1];
    for role in [Role::Worker, Role::Lead] {
        let agent = if role == Role::Lead { "lead" } else { "w1" };
        let id = ident(Some(agent), Some(role), &root);
        for cmd in blocked {
            let o = decide_raw(
                "claude",
                HookEvent::PreTool,
                &claude("Bash", json!({"command": cmd}), &root),
                &id,
                &l,
                &i,
            );
            assert_eq!(o.policy, Some("bash-guard"), "{role:?} {cmd}: {o:?}");
            let r = reason(&o);
            assert!(
                r.contains("mem_add") && r.contains(".jonggrang/memory"),
                "{cmd}: {r}"
            );
        }
    }
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let allowed = [
        "cat .jonggrang/memory/nodes/01X.md",
        "grep -n mem_add .jonggrang/memory/nodes/01X.md",
        "sed -n '1p' .jonggrang/memory/nodes/01X.md",
        "cp .jonggrang/memory/nodes/01X.md /tmp/01X.md",
        "echo .jonggrang/memory/nodes/01X.md",
        "ls .jonggrang/memory",
        "cat < .jonggrang/memory/nodes/01X.md",
    ];
    for cmd in allowed {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        );
        assert!(!is_block(&o), "read should pass: {cmd}: {o:?}");
    }
    // Unmanaged: security policies only.
    let human = ident(None, None, &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Bash",
            json!({"command": "echo hi > .jonggrang/memory/nodes/01X.md"}),
            &root,
        ),
        &human,
        &l,
        &i,
    );
    assert!(!is_block(&o), "{o:?}");
}

/// A write the pre parser cannot see (path buried in a script) is still a
/// memory change after the command, including when git ignores `.jonggrang/`.
#[test]
fn bash_memory_write_caught_after_the_command() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join(".jonggrang/memory/nodes")).unwrap();
    std::fs::write(root.join(".jonggrang/memory/nodes/01X.md"), "old\n").unwrap();
    git_commit_all(&root);
    let l =
        FakeLedger::new(&root).with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let cmd = "python3 -c 'open(\".jonggrang/memory/nodes/01X.md\",\"w\").write(\"z\")'";
    let o = bash_pair(&root, &id, &l, &i, cmd, || {
        std::fs::write(root.join(".jonggrang/memory/nodes/01X.md"), "z\n").unwrap();
    });
    assert_eq!(o.policy, Some("bash-guard"), "{o:?}");
    let r = reason(&o);
    assert!(
        r.contains(".jonggrang/memory/nodes/01X.md") && r.contains("mem_add"),
        "{r}"
    );
    assert!(
        !l.bases.borrow().iter().any(|b| b.1.contains("memory")),
        "memory must not be captured: {:?}",
        l.bases.borrow()
    );
    // Deleting an untracked memory file never shows up in git status. The
    // path is inside the script, so pre_tool cannot see it; post_tool must.
    std::fs::write(root.join(".jonggrang/memory/nodes/new.md"), "n\n").unwrap();
    let cmd = "python3 -c 'import os; os.remove(\".jonggrang/memory/nodes/new.md\")'";
    let o = bash_pair(&root, &id, &l, &i, cmd, || {
        std::fs::remove_file(root.join(".jonggrang/memory/nodes/new.md")).unwrap();
    });
    assert_eq!(o.policy, Some("bash-guard"), "{o:?}");
    assert!(reason(&o).contains("new.md"), "{}", reason(&o));
}

/// Another agent's `task_done` writes memory nodes through jonggrang while a
/// read-only command runs (e.g. the lead's `sleep 90; … jonggrang task list`):
/// not the command's change. A node jonggrang did not announce, or a write-
/// shaped command, is still blamed.
#[test]
fn bash_not_blamed_for_concurrent_memory_writes() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join(".jonggrang/memory/nodes")).unwrap();
    std::fs::write(root.join(".jonggrang/memory/nodes/01OLD.md"), "old\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("lead"), Some(Role::Lead), &root);
    let cmd = "sleep 90; head -5 README.md; jonggrang task list";
    let o = bash_pair(&root, &id, &l, &i, cmd, || {
        // jonggrang's memory writer: new node files, then `memory.added`.
        for n in ["01NEWA", "01NEWB"] {
            std::fs::write(
                root.join(format!(".jonggrang/memory/nodes/{n}.md")),
                "---\nid: x\n---\n",
            )
            .unwrap();
        }
        l.emit(
            "memory.added",
            Some("t9"),
            Some("w2"),
            json!({"ids": ["01NEWA", "01NEWB"]}),
        )
        .unwrap();
    });
    assert!(!is_block(&o), "{o:?}");

    // A node nobody announced is the command's.
    let o = bash_pair(&root, &id, &l, &i, cmd, || {
        std::fs::write(root.join(".jonggrang/memory/nodes/01FORGED.md"), "f\n").unwrap();
    });
    assert_eq!(o.policy, Some("bash-guard"), "{o:?}");
    let r = reason(&o);
    assert!(r.contains("01FORGED.md") && !r.contains("01NEWA"), "{r}");

    // Rewriting an announced node is not jonggrang's doing (it never rewrites).
    let o = bash_pair(&root, &id, &l, &i, cmd, || {
        std::fs::write(root.join(".jonggrang/memory/nodes/01NEWA.md"), "changed!\n").unwrap();
    });
    assert_eq!(o.policy, Some("bash-guard"), "{o:?}");
    assert!(reason(&o).contains("01NEWA.md"), "{}", reason(&o));

    // A write-shaped command aimed at memory is still blocked up front.
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Bash",
            json!({"command": "echo x > .jonggrang/memory/nodes/a.md"}),
            &root,
        ),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("bash-guard"), "{o:?}");
    assert!(reason(&o).contains("MEMORY GUARD"), "{}", reason(&o));
}

// ───────────────────────── render ─────────────────────────

#[test]
fn render_claude_shapes() {
    let block = HookDecision::Block {
        reason: "no".into(),
    };
    let ctx = HookDecision::Allow {
        context: Some("hi".into()),
    };
    let allow = HookDecision::Allow { context: None };
    let parse = |o: HookOutput| -> Value {
        assert_eq!(o.exit_code, 0);
        serde_json::from_str(&o.stdout).unwrap()
    };
    assert_eq!(
        parse(render("claude", HookEvent::PreTool, &block)),
        json!({"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"no"}})
    );
    assert_eq!(
        parse(render("claude", HookEvent::Stop, &block)),
        json!({"decision":"block","reason":"no"})
    );
    assert_eq!(
        parse(render("claude", HookEvent::PostTool, &block)),
        json!({"decision":"block","reason":"no"})
    );
    for (ev, name) in [
        (HookEvent::PostTool, "PostToolUse"),
        (HookEvent::PromptSubmit, "UserPromptSubmit"),
        (HookEvent::SessionStart, "SessionStart"),
    ] {
        assert_eq!(
            parse(render("claude", ev, &ctx)),
            json!({"hookSpecificOutput":{"hookEventName":name,"additionalContext":"hi"}})
        );
    }
    for ev in [
        HookEvent::PreTool,
        HookEvent::PostTool,
        HookEvent::Stop,
        HookEvent::SessionStart,
    ] {
        let o = render("claude", ev, &allow);
        assert_eq!((o.stdout.as_str(), o.exit_code), ("", 0));
    }
}

#[test]
fn render_pi_shapes() {
    let o = render(
        "pi",
        HookEvent::PreTool,
        &HookDecision::Block {
            reason: "no".into(),
        },
    );
    assert_eq!(
        serde_json::from_str::<Value>(&o.stdout).unwrap(),
        json!({"decision":"block","reason":"no"})
    );
    let o = render(
        "pi",
        HookEvent::PostTool,
        &HookDecision::Allow {
            context: Some("c".into()),
        },
    );
    assert_eq!(
        serde_json::from_str::<Value>(&o.stdout).unwrap(),
        json!({"decision":"allow","context":"c"})
    );
    assert_eq!(o.exit_code, 0);
}

// ───────────────────────── end to end ─────────────────────────

#[test]
fn run_end_to_end_claude_pre_tool_use() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root).with_task(task(
        "t2",
        Some("worker-2"),
        TaskStatus::Running,
        &["src/b/**"],
    ));
    let i = FakeInbox::default();
    let id = ident(Some("worker-1"), Some(Role::Worker), &root);
    l.tasks.borrow_mut().push(task(
        "t1",
        Some("worker-1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    // Verbatim shape of a Claude Code PreToolUse payload.
    let raw = format!(
        r#"{{
  "session_id": "abc123",
  "transcript_path": "/home/u/.claude/projects/x/abc123.jsonl",
  "cwd": "{root}",
  "permission_mode": "default",
  "hook_event_name": "PreToolUse",
  "tool_name": "Edit",
  "tool_input": {{
    "file_path": "{root}/src/b/lib.rs",
    "old_string": "a",
    "new_string": "b"
  }},
  "tool_use_id": "toolu_01"
}}"#,
        root = root.display()
    );
    let out = run("claude", HookEvent::PreTool, &raw, &id, &l, &i);
    assert_eq!(out.exit_code, 0);
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    let r = v["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(r.contains("t2") && r.contains("worker-2"));
    assert_eq!(out.stderr, "");

    // Allowed edit in own lease: empty stdout.
    let raw2 = raw.replace("src/b/lib.rs", "src/a/lib.rs");
    let out = run("claude", HookEvent::PreTool, &raw2, &id, &l, &i);
    assert_eq!(out.stdout, "");
    assert_eq!(l.count("record_base"), 1);

    // Garbage payload fails open.
    let out = run("claude", HookEvent::PreTool, "not json", &id, &l, &i);
    assert_eq!(out.stdout, "");
    assert!(out.stderr.contains("hook payload"));
}

// ───────────────────────── install ─────────────────────────

#[test]
fn install_claude_is_idempotent_and_preserves_keys() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    std::fs::write(
        root.join(".claude/settings.json"),
        json!({
            "model": "opus",
            "permissions": {"allow": ["Bash(ls:*)"]},
            "enabledMcpjsonServers": ["other"],
            "hooks": {
                "PreToolUse": [
                    {"matcher": "Bash", "hooks": [{"type": "command", "command": "my-linter"}]},
                    {"matcher": "*", "hooks": [{"type": "command", "command": "\"/old/jonggrang\" hook pre_tool --agent claude"}]}
                ],
                "Notification": [{"hooks": [{"type": "command", "command": "notify-send hi"}]}]
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join(".mcp.json"),
        json!({"mcpServers": {"db": {"command": "db-mcp"}}}).to_string(),
    )
    .unwrap();
    let bin = Path::new("/usr/local/bin/jonggrang");
    let paths = install("claude", &root, bin).unwrap();
    assert_eq!(
        paths,
        vec![root.join(".claude/settings.json"), root.join(".mcp.json")]
    );
    let first = std::fs::read_to_string(root.join(".claude/settings.json")).unwrap();
    install("claude", &root, bin).unwrap();
    let second = std::fs::read_to_string(root.join(".claude/settings.json")).unwrap();
    assert_eq!(first, second, "install must be idempotent");

    let s: Value = serde_json::from_str(&second).unwrap();
    assert_eq!(s["model"], "opus");
    assert_eq!(s["permissions"]["allow"][0], "Bash(ls:*)");
    assert_eq!(s["enabledMcpjsonServers"], json!(["other", "jonggrang"]));
    assert_eq!(
        s["hooks"]["Notification"][0]["hooks"][0]["command"],
        "notify-send hi"
    );
    let pre = s["hooks"]["PreToolUse"].as_array().unwrap();
    assert_eq!(pre.len(), 2, "{pre:?}");
    assert_eq!(pre[0]["hooks"][0]["command"], "my-linter");
    assert_eq!(pre[1]["matcher"], "*");
    assert_eq!(
        pre[1]["hooks"][0]["command"],
        "\"/usr/local/bin/jonggrang\" hook pre_tool --agent claude"
    );
    for (ev, name) in [
        ("PostToolUse", "post_tool"),
        ("PostToolUseFailure", "post_tool"),
        ("UserPromptSubmit", "prompt_submit"),
        ("Stop", "stop"),
        ("SessionStart", "session_start"),
    ] {
        let a = s["hooks"][ev].as_array().unwrap();
        assert_eq!(a.len(), 1, "{ev}");
        assert_eq!(
            a[0]["hooks"][0]["command"],
            format!("\"/usr/local/bin/jonggrang\" hook {name} --agent claude")
        );
    }
    assert_eq!(s["hooks"]["PostToolUse"][0]["matcher"], "*");

    let m: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(m["mcpServers"]["db"]["command"], "db-mcp");
    assert_eq!(
        m["mcpServers"]["jonggrang"],
        json!({"command": "/usr/local/bin/jonggrang", "args": ["mcp"]})
    );
}

#[test]
fn install_pi_writes_extension() {
    let (_d, root) = tmp();
    let bin = Path::new("/opt/jg \"x\"/jonggrang");
    let paths = install("pi", &root, bin).unwrap();
    assert_eq!(paths, vec![root.join(".pi/extensions/jonggrang.ts")]);
    let ts = std::fs::read_to_string(&paths[0]).unwrap();
    assert!(!ts.contains("__JONGGRANG_BIN__"));
    assert!(ts.contains(r#"const BIN: string = "/opt/jg \"x\"/jonggrang";"#));
    for needle in [
        "\"tool_call\"",
        "\"tool_result\"",
        "\"session_start\"",
        "\"agent_before_settle\"",
        "\"before_agent_start\"",
        "\"task_next\"",
        "\"task_current\"",
        "\"task_done\"",
        "\"task_block\"",
        "\"task_wait\"",
        "\"task\", \"wait\"",
        "\"link_send\"",
        "\"link_inbox\"",
        "\"link_list\"",
        "[\"task\", \"next\", \"--json\"]",
        "[\"link\", \"inbox\", \"--json\"]",
    ] {
        assert!(ts.contains(needle), "missing {needle}");
    }
    assert!(install("nosuch", &root, bin).is_err());
}

// ───────────────────────── identity ─────────────────────────

#[test]
fn identity_from_lookup_reads_vars() {
    let (_d, root) = tmp();
    let env = |k: &str| match k {
        "JG_AGENT" => Some("worker-1".to_string()),
        "JG_ROLE" => Some("reviewer".to_string()),
        "JG_ROOT" => Some("/proj".to_string()),
        _ => None,
    };
    let id = identity_from_lookup(env, None);
    assert_eq!(
        id,
        Identity {
            agent: Some("worker-1".into()),
            role: Some(Role::Reviewer),
            root: "/proj".into()
        }
    );

    git_init(&root);
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    let id = identity_from_lookup(|_| None, Some(&root.join("a/b")));
    assert_eq!(
        id,
        Identity {
            agent: None,
            role: None,
            root: root.clone()
        }
    );

    let (_d2, plain) = tmp();
    let id = identity_from_lookup(|k| (k == "JG_AGENT").then(|| "".to_string()), Some(&plain));
    assert_eq!(id.agent, None);
    assert_eq!(id.root, plain);
}

// ───────────────────────── validator regressions ─────────────────────────

fn git_commit_all(root: &Path) {
    for args in [
        &["config", "user.name", "t"][..],
        &["config", "user.email", "t@t"],
        &["add", "-A"],
        &["commit", "-q", "-m", "init"],
    ] {
        let ok = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }
}

/// D2: a symlink file inside the own lease pointing into another lease.
#[test]
fn d2_symlink_file_into_other_lease_blocked() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join("src/a")).unwrap();
    std::fs::create_dir_all(root.join("src/b")).unwrap();
    std::fs::write(root.join("src/b/y.rs"), "y").unwrap();
    std::os::unix::fs::symlink("../b/y.rs", root.join("src/a/link.rs")).unwrap();
    // dangling link chain into b as well
    std::os::unix::fs::symlink("link2.rs", root.join("src/a/link1.rs")).unwrap();
    std::os::unix::fs::symlink("../b/new.rs", root.join("src/a/link2.rs")).unwrap();
    let l = FakeLedger::new(&root)
        .with_task(task("ta", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("tb", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    for p in ["src/a/link.rs", "src/a/link1.rs"] {
        let o = decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Edit", json!({"file_path": p}), &root),
            &id,
            &l,
            &i,
        );
        let r = reason(&o);
        assert!(
            r.contains("src/b/") && r.contains("tb") && r.contains("symlink"),
            "{r}"
        );
    }
    assert_eq!(l.count("record_base"), 0);
    // A symlink to an own file captures the real target.
    std::fs::write(root.join("src/a/real.rs"), "r").unwrap();
    std::os::unix::fs::symlink("real.rs", root.join("src/a/alias.rs")).unwrap();
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": "src/a/alias.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o), "{o:?}");
    assert_eq!(l.bases.borrow()[0].1, "src/a/real.rs");
}

/// D2: the lead may not escape .jonggrang/ through a symlink.
#[test]
fn d2_lead_symlink_out_of_jonggrang_blocked() {
    let (_d, root) = tmp();
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/x.rs"), "x").unwrap();
    std::os::unix::fs::symlink("../src/x.rs", root.join(".jonggrang/evil.rs")).unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("lead"), Some(Role::Lead), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": ".jonggrang/evil.rs"}), &root),
        &id,
        &l,
        &i,
    );
    assert_eq!(o.policy, Some("agent-first"));
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Write",
            json!({"file_path": ".jonggrang/notes.yaml"}),
            &root,
        ),
        &id,
        &l,
        &i,
    );
    assert!(!is_block(&o));
}

/// D11: the context window follows the model.
#[test]
fn d11_context_window_by_model() {
    assert_eq!(
        claude_window(Some("claude-opus-4-1"), 170_000.0, None),
        200_000.0
    );
    assert_eq!(
        claude_window(Some("claude-sonnet-4-5[1m]"), 170_000.0, None),
        1_000_000.0
    );
    assert_eq!(
        claude_window(Some("claude-x"), 250_000.0, None),
        1_000_000.0
    );
    assert_eq!(claude_window(None, 10.0, Some("500000")), 500_000.0);
    assert_eq!(claude_window(None, 10.0, Some("junk")), 200_000.0);
    let (_d, root) = tmp();
    let t = root.join("t.jsonl");
    std::fs::write(
        &t,
        json!({"type":"assistant","message":{"model":"claude-opus-4-1[1m]","usage":{"input_tokens":170000}}}).to_string(),
    )
    .unwrap();
    // 17% of a 1M window, not 85% of 200k (unless JG_CONTEXT_WINDOW is set).
    if std::env::var("JG_CONTEXT_WINDOW").is_err() {
        assert!((claude_transcript_usage(&t).unwrap() - 0.17).abs() < 1e-4);
    }
}

/// D12: managed pre_tool heartbeats.
#[test]
fn d12_heartbeat_on_pre_tool() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("p1"), Some(Role::Worker), &root);
    let raw = json!({"event":"tool_call","tool":"read","input":{"path":"a.txt"},"cwd":root,"context_used":0.3}).to_string();
    decide_raw("pi", HookEvent::PreTool, &raw, &id, &l, &i);
    let hb = l.heartbeats.borrow();
    assert_eq!(hb[0], ("p1".into(), Some("working".into()), Some(0.3)));
}

/// GAP: reading .env (not git-ignored) through Bash is blocked like Read.
#[test]
fn bash_reads_of_sensitive_files_blocked() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".env"), "SECRET=1").unwrap();
    std::fs::write(root.join(".env.example"), "SECRET=").unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let bash = |cmd: &str| {
        decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            &id,
            &l,
            &i,
        )
    };
    for cmd in [
        "cat .env",
        "less .env",
        "head -n 3 ./.env",
        "grep SECRET .env",
        "source .env",
        ". .env",
        "base64 .env",
        "while read l; do echo $l; done < .env",
        "cd src && cat ../.env",
        "sudo cat .env",
        "cat key.pem",
    ] {
        let o = bash(cmd);
        assert_eq!(o.policy, Some("block-secret-commands"), "{cmd}: {o:?}");
    }
    for cmd in [
        "cat .env.example",
        "cat README.md",
        "echo .env",
        "git add .gitignore",
        "grep -r foo src",
    ] {
        assert!(!is_block(&bash(cmd)), "{cmd}");
    }
    // git-ignored .env follows the Read-tool rule: allowed.
    std::fs::write(root.join(".gitignore"), ".env\n").unwrap();
    assert!(!is_block(&bash("cat .env")));
}

/// Managed agents never read env files, git-ignored or not (the secret
/// would enter the LLM context); templates stay readable. Unmanaged
/// sessions keep the v1 rule (git-ignored `.env` is readable).
#[test]
fn managed_agents_never_read_env_files() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".env\n.env.*\n!.env.example\n").unwrap();
    for f in [".env", ".env.local", ".env.production"] {
        std::fs::write(root.join(f), "API_KEY=sekret").unwrap();
    }
    for f in [".env.example", ".env.sample", ".env.template"] {
        std::fs::write(root.join(f), "API_KEY=").unwrap();
    }
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/.env"), "API_KEY=sekret").unwrap();
    std::os::unix::fs::symlink(root.join(".env"), root.join("notes.txt")).unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let managed = ident(Some("worker-1"), Some(Role::Worker), &root);
    let human = ident(None, None, &root);
    let run = |id: &Identity, tool: &str, input: Value| {
        decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude(tool, input, &root),
            id,
            &l,
            &i,
        )
    };
    let denied_reads: &[(&str, Value)] = &[
        ("Read", json!({"file_path": ".env"})),
        ("Read", json!({"file_path": ".env.local"})),
        ("Read", json!({"file_path": "app/.env"})),
        ("Read", json!({"file_path": root.join(".env.production")})),
        ("Read", json!({"file_path": "notes.txt"})), // symlink to .env
        ("Grep", json!({"pattern": "KEY", "path": ".env"})),
        (
            "Grep",
            json!({"pattern": "KEY", "path": ".", "glob": ".env*"}),
        ),
    ];
    for (tool, input) in denied_reads {
        let o = run(&managed, tool, input.clone());
        assert_eq!(
            o.policy,
            Some("block-sensitive-files"),
            "{tool} {input}: {o:?}"
        );
        assert!(reason(&o).contains("even when git-ignored"), "{o:?}");
    }
    for cmd in [
        "cat .env",
        "less .env.local",
        "head -1 app/.env",
        "tail .env",
        "grep KEY .env",
        "source .env",
        ". ./.env",
        "xargs < .env",
        "export $(cat .env | xargs)",
        "cat .env*",
        "cat notes.txt",
    ] {
        let o = run(&managed, "Bash", json!({"command": cmd}));
        assert_eq!(o.policy, Some("block-secret-commands"), "{cmd}: {o:?}");
    }
    // Templates are fine for everyone.
    for f in [".env.example", ".env.sample", ".env.template"] {
        assert!(
            !is_block(&run(&managed, "Read", json!({"file_path": f}))),
            "{f}"
        );
        let cmd = format!("cat {f}");
        assert!(
            !is_block(&run(&managed, "Bash", json!({"command": cmd}))),
            "{f}"
        );
    }
    assert!(!is_block(&run(
        &managed,
        "Bash",
        json!({"command": "echo .env"})
    )));
    assert!(!is_block(&run(
        &managed,
        "Read",
        json!({"file_path": "src/env.rs"})
    )));
    // Unmanaged: v1 rule, git-ignored .env is readable.
    assert!(!is_block(&run(
        &human,
        "Read",
        json!({"file_path": ".env"})
    )));
    assert!(!is_block(&run(
        &human,
        "Bash",
        json!({"command": "cat .env"})
    )));
}

/// Environment dumps in quoted, escaped, path, wrapped, procfs, builtin and
/// interpreter forms are blocked for everyone; `.env` reads through inline
/// interpreter code or `git show rev:.env` for managed agents. Words are
/// normalised (quotes, backslashes, program basename) before matching.
#[test]
fn env_dump_forms_table() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(root.join(".env"), "API_KEY=sekret").unwrap();
    std::fs::write(root.join(".env.example"), "API_KEY=").unwrap();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let managed = ident(Some("worker-1"), Some(Role::Worker), &root);
    let human = ident(None, None, &root);
    let run = |id: &Identity, cmd: &str| {
        decide_raw(
            "claude",
            HookEvent::PreTool,
            &claude("Bash", json!({"command": cmd}), &root),
            id,
            &l,
            &i,
        )
    };
    // (command, blocked for unmanaged sessions too)
    let blocked: &[(&str, bool)] = &[
        ("/usr/bin/env", true),
        ("command env", true),
        ("\\env", true),
        ("e\"\"nv", true),
        ("'printenv'", true),
        ("/usr/bin/printenv HOME", true),
        ("\\set", true),
        ("sudo -u root env", true),
        ("env -u FOO", true),
        ("env FOO=1", true),
        ("env FOO=1 printenv", true),
        ("env > /tmp/out.txt", true),
        ("nice -n 5 env", true),
        ("cat /proc/self/environ", true),
        ("tr '\\0' '\\n' < /proc/self/environ", true),
        ("strings /proc/1234/environ", true),
        ("cat /proc/*/environ", true),
        ("python3 -c 'print(os.environ)'", true),
        ("python3 -c 'import os; print(dict(os.environ))'", true),
        ("python3 -c 'import os;print(os.environ.copy())'", true),
        ("python3 -c 'import os;print(os.environb)'", true),
        ("node -e 'console.log(process.env)'", true),
        ("perl -e 'print %ENV'", true),
        ("ruby -e 'p ENV'", true),
        ("awk 'BEGIN{for (k in ENVIRON) print k, ENVIRON[k]}'", true),
        ("declare -x", true),
        ("declare -p", true),
        ("declare", true),
        ("compgen -v", true),
        ("compgen -e", true),
        ("compgen -A export", true),
        ("python3 -c 'open(\".env\").read()'", false),
        ("python3 - <<EOF\nprint(open('./.env').read())\nEOF", false),
        (
            "node -e \"console.log(require('fs').readFileSync('.env', 'utf8'))\"",
            false,
        ),
        ("git show HEAD:.env", false),
        ("git show HEAD~1:app/.env", false),
        ("git log -p -- .env", false),
    ];
    for (cmd, everyone) in blocked {
        let o = run(&managed, cmd);
        assert_eq!(
            o.policy,
            Some("block-secret-commands"),
            "managed {cmd}: {o:?}"
        );
        let o = run(&human, cmd);
        assert_eq!(is_block(&o), *everyone, "unmanaged {cmd}: {o:?}");
    }
    for cmd in [
        "env -u X cargo test",
        "env FOO=1 cargo build",
        "env -u FOO -u BAR FOO=1 ls",
        "echo $HOME",
        "cat .env.example",
        "python3 script.py",
        "node app.js",
        "node --env-file=.env app.js",
        "python3 -c 'import os; print(os.environ[\"HOME\"])'",
        "python3 -c 'import os; print(os.environ.get(\"HOME\"))'",
        "node -e 'console.log(process.env.HOME)'",
        "perl -e 'print $ENV{HOME}'",
        "ruby -e 'p ENV[\"HOME\"]'",
        "awk '{print ENVIRON[\"HOME\"]}' README.md",
        "python3 -c 'open(\".env.example\").read()'",
        "command -v env",
        "which printenv",
        "declare -p HOME",
        "declare -i n=1",
        "compgen -c git",
        "set -euo pipefail",
        "ls /proc/self/fd",
        "git show HEAD:README.md",
        "git diff .env.example",
        "grep -rn environ src",
    ] {
        let o = run(&managed, cmd);
        assert!(!is_block(&o), "should allow: {cmd}: {o:?}");
    }
}

fn bash_pair(
    root: &Path,
    id: &Identity,
    l: &FakeLedger,
    i: &FakeInbox,
    cmd: &str,
    run: impl FnOnce(),
) -> Outcome {
    let mk = |ev: &str| {
        json!({"cwd": root, "hook_event_name": ev, "tool_name": "Bash", "tool_use_id": "tu1",
               "tool_input": {"command": cmd}, "tool_response": "ok"})
        .to_string()
    };
    let o = decide_raw("claude", HookEvent::PreTool, &mk("PreToolUse"), id, l, i);
    assert!(!is_block(&o), "pre: {o:?}");
    run();
    decide_raw("claude", HookEvent::PostTool, &mk("PostToolUse"), id, l, i)
}

/// GAP: Bash writes into another task's lease are caught after the fact.
#[test]
fn bash_write_into_other_lease_blocks_post_tool() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join("src/a")).unwrap();
    std::fs::create_dir_all(root.join("src/b")).unwrap();
    std::fs::write(root.join("src/b/y.rs"), "b\n").unwrap();
    std::fs::write(root.join("src/a/x.rs"), "a\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root)
        .with_task(task("ta", Some("w1"), TaskStatus::Claimed, &["src/a/**"]))
        .with_task(task("tb", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(&root, &id, &l, &i, "sed -i s/b/B/ src/b/y.rs", || {
        std::fs::write(root.join("src/b/y.rs"), "B\n").unwrap()
    });
    assert_eq!(o.policy, Some("bash-guard"));
    let r = reason(&o);
    assert!(
        r.contains("src/b/y.rs") && r.contains("tb") && r.contains("w2"),
        "{r}"
    );
    assert!(l
        .events
        .borrow()
        .iter()
        .any(|e| e.0 == "lease.violation" && e.3["path"] == "src/b/y.rs"));
    // A change the command did not name (the holder editing concurrently) is
    // not blamed on w1.
    let o = bash_pair(&root, &id, &l, &i, "cargo test", || {
        std::fs::write(root.join("src/b/y.rs"), "BB\n").unwrap()
    });
    assert!(!is_block(&o), "{o:?}");
    assert!(l.events.borrow().iter().any(|e| e.0 == "lease.suspect"));
}

/// GAP: Bash writes to own / free paths are captured (base from HEAD) and
/// free paths join the lease.
#[test]
fn bash_write_own_and_free_paths_captured() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join("src/a")).unwrap();
    std::fs::write(root.join("src/a/x.rs"), "a\n").unwrap();
    std::fs::write(root.join("README.md"), "r\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root).with_task(task(
        "ta",
        Some("w1"),
        TaskStatus::Claimed,
        &["src/a/**"],
    ));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    // Own-lease changes are captured whether or not the command names them;
    // a free file the command does not name (README.md) and build output
    // (__pycache__) are side effects and stay out of the task.
    let o = bash_pair(&root, &id, &l, &i, "./gen.sh", || {
        std::fs::write(root.join("src/a/x.rs"), "A\n").unwrap();
        std::fs::write(root.join("src/a/new.rs"), "n\n").unwrap();
        std::fs::write(root.join("README.md"), "R\n").unwrap();
        std::fs::create_dir_all(root.join("src/a/__pycache__")).unwrap();
        std::fs::write(root.join("src/a/__pycache__/x.pyc"), "b").unwrap();
    });
    assert!(!is_block(&o), "{o:?}");
    let mut bases = l.bases.borrow().clone();
    bases.sort();
    assert_eq!(
        bases,
        vec![
            ("ta".into(), "src/a/new.rs".into(), None),
            ("ta".into(), "src/a/x.rs".into(), Some("a\n".into())),
        ]
    );
    assert!(!l.leases.borrow().iter().any(|x| x.glob == "README.md"));
    assert_eq!(l.count("mark_running"), 1);
    // Named in the command: the free file joins the task's lease.
    let o = bash_pair(&root, &id, &l, &i, "sed -i s/R/RR/ README.md", || {
        std::fs::write(root.join("README.md"), "RR\n").unwrap();
    });
    assert!(!is_block(&o), "{o:?}");
    assert!(l.leases.borrow().iter().any(|x| x.glob == "README.md"));
    assert!(l
        .bases
        .borrow()
        .iter()
        .any(|b| b.1 == "README.md" && b.2.as_deref() == Some("r\n")));
    // The snapshot file was consumed; a post without pre does nothing.
    let n = l.count("record_base");
    let raw = json!({"cwd": root, "tool_name": "Bash", "tool_use_id": "tu1",
                     "tool_input": {"command": "x"}, "tool_response": "ok"})
    .to_string();
    std::fs::write(root.join("src/a/x.rs"), "AA\n").unwrap();
    decide_raw("claude", HookEvent::PostTool, &raw, &id, &l, &i);
    assert_eq!(l.count("record_base"), n);
}

/// A Bash command that fails (non-zero exit) after writing a file reaches the
/// hook as `PostToolUseFailure` with `error` instead of `tool_response`: its
/// own-lease writes are still captured and the snapshot is consumed. (Real
/// case: a python script edited state.rs, then hit an assert on a later file;
/// the change was never recorded and task_done left it out of the commit.)
#[test]
fn failed_bash_command_writes_still_captured() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join("src/a")).unwrap();
    std::fs::write(root.join("src/a/x.rs"), "a\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root).with_task(task(
        "ta",
        Some("w1"),
        TaskStatus::Running,
        &["src/a/**"],
    ));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let cmd = "cd src && python3 /tmp/edit.py a/x.rs && cargo build";
    let pre = json!({"cwd": root, "hook_event_name": "PreToolUse", "tool_name": "Bash",
                     "tool_use_id": "tu9", "tool_input": {"command": cmd}})
    .to_string();
    assert!(!is_block(&decide_raw(
        "claude",
        HookEvent::PreTool,
        &pre,
        &id,
        &l,
        &i
    )));
    std::fs::write(root.join("src/a/x.rs"), "A\n").unwrap();
    let post = json!({"cwd": root, "hook_event_name": "PostToolUseFailure", "tool_name": "Bash",
                      "tool_use_id": "tu9", "tool_input": {"command": cmd},
                      "error": "Exit code 1\nAssertionError"})
    .to_string();
    let o = decide_raw("claude", HookEvent::PostTool, &post, &id, &l, &i);
    assert!(!is_block(&o), "{o:?}");
    assert_eq!(
        l.bases.borrow().clone(),
        vec![("ta".into(), "src/a/x.rs".into(), Some("a\n".into()))]
    );
    // Snapshot files only: `touched/` holds the touch log.
    let left = std::fs::read_dir(root.join(".jonggrang/bash"))
        .map(|d| d.flatten().filter(|e| e.path().is_file()).count())
        .unwrap_or(0);
    assert_eq!(left, 0, "the pre snapshot is consumed");
}

/// The answer to a `PostToolUseFailure` names that event, not `PostToolUse`,
/// and the failure's `error` text is scanned like a tool response.
#[test]
fn post_tool_failure_output_names_its_event() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(None, None, &root);
    let raw = json!({"cwd": root, "hook_event_name": "PostToolUseFailure", "tool_name": "Bash",
                     "tool_use_id": "tu1", "tool_input": {"command": "cat k"},
                     "error": "Exit code 1\nAKIAIOSFODNN7EXAMPLE"})
    .to_string();
    let out = run("claude", HookEvent::PostTool, &raw, &id, &l, &i);
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(
        v["hookSpecificOutput"]["hookEventName"],
        "PostToolUseFailure"
    );
    assert!(v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .contains("SECRET LEAK DETECTED"));
    // An ordinary PostToolUse keeps its name.
    let raw = raw.replace("PostToolUseFailure", "PostToolUse");
    let out = run("claude", HookEvent::PostTool, &raw, &id, &l, &i);
    let v: Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
}

// ───────────────────────── task_wait ─────────────────────────

/// A blocked edit into another task's lease tells the agent it may wait for
/// that task instead (Pi: the `jg_`-prefixed tool name).
#[test]
fn lease_guard_block_suggests_task_wait() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root)
        .with_task(task("t1", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("t2", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude("Edit", json!({"file_path": "src/b/x.rs"}), &root),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(
        r.contains("If you need t2's work first, call task_wait {on: \"t2\"}")
            && r.contains("{path: \"src/b/x.rs\"}")
            && r.contains("you'll be woken when it's done"),
        "{r}"
    );
    assert!(
        r.contains("call lease_request {path: \"src/b/x.rs\", reason: \"…\"}"),
        "{r}"
    );
    let o = decide_raw(
        "pi",
        HookEvent::PreTool,
        &json!({"event":"tool_call","tool":"edit","cwd":root,"input":{"path":"src/b/x.rs"}})
            .to_string(),
        &id,
        &l,
        &i,
    );
    let r = reason(&o);
    assert!(r.contains("call jg_task_wait {on: \"t2\"}"), "{r}");
    // Pi has jg_lease_request (through `jonggrang mcp`): suggested by that name.
    assert!(
        r.contains("call jg_lease_request {path: \"src/b/x.rs\", reason: \"…\"}"),
        "{r}"
    );

    // The hint follows the harness spec, not the kind's name: every MCP
    // harness (not only Claude) gets bare names and lease_request.
    for (kind, raw) in [
        (
            "codex",
            json!({"cwd": root, "tool_name": "apply_patch", "tool_input": {"command":
                "*** Begin Patch\n*** Update File: src/b/x.rs\n@@\n-a\n+b\n*** End Patch"}}),
        ),
        (
            "opencode",
            json!({"cwd": root, "tool": "edit", "input": {"path": "src/b/x.rs"}}),
        ),
    ] {
        assert!(harness::tools_of(kind).via_mcp(), "{kind}");
        let o = decide_raw(kind, HookEvent::PreTool, &raw.to_string(), &id, &l, &i);
        let r = reason(&o);
        assert!(r.contains("call task_wait {on: \"t2\"}"), "{kind}: {r}");
        assert!(
            r.contains("call lease_request {path: \"src/b/x.rs\""),
            "{kind}: {r}"
        );
    }
}

/// Hint naming derives from [`harness::Tools`]: an extension-style harness
/// gets its own prefix (lease_request included, as Pi registers it); an
/// unknown kind gets the MCP default.
#[test]
fn hint_names_follow_the_tools_kind() {
    let ext = harness::Tools::Extension { prefix: "xx_" };
    assert_eq!(ext.hint_name("task_wait"), "xx_task_wait");
    assert!(ext.has_lease_request());
    assert_eq!(
        harness::tools_of("pi").hint_name("lease_request"),
        "jg_lease_request"
    );
    let mcp = harness::Tools::Mcp { prefix: "srv_" };
    assert_eq!(mcp.hint_name("task_wait"), "task_wait");
    assert!(mcp.has_lease_request());
    assert_eq!(
        harness::tools_of("pi").hint_name("task_wait"),
        "jg_task_wait"
    );
    assert!(harness::tools_of("nosuch").has_lease_request());
}

/// The Bash guard's violation message carries the same hint.
#[test]
fn bash_violation_suggests_task_wait() {
    let (_d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join("src/b")).unwrap();
    std::fs::write(root.join("src/b/y.rs"), "b\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root)
        .with_task(task("ta", Some("w1"), TaskStatus::Claimed, &["src/a/**"]))
        .with_task(task("tb", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(&root, &id, &l, &i, "sed -i s/b/B/ src/b/y.rs", || {
        std::fs::write(root.join("src/b/y.rs"), "B\n").unwrap()
    });
    let r = reason(&o);
    assert!(r.contains("call task_wait {on: \"tb\"}"), "{r}");
}

/// A waiting task does not hold its agent in the stop gate: it stops and is
/// woken by the board. Unread messages still block.
#[test]
fn stop_gate_allows_a_waiting_task() {
    let (_d, root) = tmp();
    let l =
        FakeLedger::new(&root).with_task(task("t3", Some("w1"), TaskStatus::Waiting, &["src/**"]));
    let i = FakeInbox::default();
    let id = ident(Some("w1"), Some(Role::Worker), &root);
    for kind in ["claude", "pi"] {
        let o = decide_raw(
            kind,
            HookEvent::Stop,
            &json!({"cwd": root}).to_string(),
            &id,
            &l,
            &i,
        );
        assert!(!is_block(&o), "{kind}: {o:?}");
    }
    assert_eq!(
        l.heartbeats.borrow().last().unwrap().1.as_deref(),
        Some("idle")
    );
    i.send("lead", "w1", "hi").unwrap();
    let o = decide_raw(
        "claude",
        HookEvent::Stop,
        &json!({"cwd": root}).to_string(),
        &id,
        &l,
        &i,
    );
    assert!(reason(&o).contains("unread messages"));
}

/// session_start records the pane from candi's `CANDI_PANE_ID` (never an
/// inherited herdr `HERDR_PANE_ID`).
#[test]
fn session_start_reads_candi_pane_id() {
    let (_d, root) = tmp();
    let l = FakeLedger::new(&root);
    let i = FakeInbox::default();
    let id = ident(Some("w9"), Some(Role::Worker), &root);
    std::env::set_var("CANDI_PANE_ID", "w1:p7");
    std::env::set_var("HERDR_PANE_ID", "herdr-pane");
    let o = decide_raw(
        "claude",
        HookEvent::SessionStart,
        &json!({"cwd": root}).to_string(),
        &id,
        &l,
        &i,
    );
    std::env::remove_var("CANDI_PANE_ID");
    std::env::remove_var("HERDR_PANE_ID");
    let c = context(&o).unwrap();
    assert!(c.contains("task_wait"), "{c}");
    let a = &l.agents.borrow()[0];
    assert_eq!(a.pane_id.as_deref(), Some("w1:p7"));
}

/// Two tasks: w1 holds src/a, w2 holds src/b (y.rs and z.rs committed).
fn two_task_repo() -> (tempfile::TempDir, std::path::PathBuf, FakeLedger) {
    let (d, root) = tmp();
    git_init(&root);
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    std::fs::create_dir_all(root.join("src/a")).unwrap();
    std::fs::create_dir_all(root.join("src/b")).unwrap();
    std::fs::write(root.join("src/a/x.py"), "a\n").unwrap();
    std::fs::write(root.join("src/b/y.py"), "b\n").unwrap();
    git_commit_all(&root);
    let l = FakeLedger::new(&root)
        .with_task(task("ta", Some("w1"), TaskStatus::Running, &["src/a/**"]))
        .with_task(task("tb", Some("w2"), TaskStatus::Running, &["src/b/**"]));
    (d, root, l)
}

/// The holder (w2) edits its own file through the Edit tool while w1's
/// command runs: what Claude Code does for an Edit (pre hook, then write).
fn holder_edits(root: &Path, l: &FakeLedger, i: &FakeInbox, path: &str, body: &str) {
    let w2 = ident(Some("w2"), Some(Role::Worker), root);
    let o = decide_raw(
        "claude",
        HookEvent::PreTool,
        &claude(
            "Edit",
            json!({"file_path": root.join(path), "old_string": "b", "new_string": body}),
            root,
        ),
        &w2,
        l,
        i,
    );
    assert!(!is_block(&o), "{o:?}");
    std::fs::write(root.join(path), body).unwrap();
}

fn bash_blame(l: &FakeLedger, path: &str) -> Vec<(String, Value)> {
    l.events
        .borrow()
        .iter()
        .filter(|e| e.0.starts_with("lease.") && e.3["path"] == path)
        .map(|e| (e.0.clone(), e.3.clone()))
        .collect()
}

/// A long ssh names the holder's file (it runs it remotely); the holder edits
/// that file meanwhile. Not a violation, and not even a suspect: the holder
/// recorded the edit.
#[test]
fn concurrent_holder_edit_during_ssh_is_not_blamed() {
    let (_d, root, l) = two_task_repo();
    let i = FakeInbox::default();
    let w1 = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(
        &root,
        &w1,
        &l,
        &i,
        "ssh l4 'cd /srv && python y.py'",
        || holder_edits(&root, &l, &i, "src/b/y.py", "B\n"),
    );
    assert!(!is_block(&o), "{o:?}");
    assert!(bash_blame(&l, "src/b/y.py").is_empty(), "{:?}", l.events);
    assert!(!l.bases.borrow().iter().any(|b| b.0 == "ta"));
}

/// scp of the holder's file to a remote destination while it changes (no
/// recorded edit, e.g. a holder's own script): a quiet suspect, "concurrent
/// change", never a violation.
#[test]
fn scp_to_remote_with_a_concurrent_change_is_only_suspect() {
    let (_d, root, l) = two_task_repo();
    let i = FakeInbox::default();
    let w1 = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(&root, &w1, &l, &i, "scp src/b/y.py l4:/srv/x/", || {
        std::fs::write(root.join("src/b/y.py"), "B\n").unwrap()
    });
    assert!(!is_block(&o), "{o:?}");
    let ev = bash_blame(&l, "src/b/y.py");
    assert_eq!(ev.len(), 1, "{ev:?}");
    assert_eq!(ev[0].0, "lease.suspect");
    assert_eq!(ev[0].1["reason"], "concurrent change");
}

/// `sed -i` on the other task's file is a violation, even when its holder
/// also touched the file during the command.
#[test]
fn sed_in_place_on_other_task_file_still_blocks() {
    let (_d, root, l) = two_task_repo();
    let i = FakeInbox::default();
    let w1 = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(&root, &w1, &l, &i, "sed -i s/b/B/ src/b/y.py", || {
        std::fs::write(root.join("src/b/y.py"), "B\n").unwrap()
    });
    assert!(reason(&o).contains("LEASE VIOLATION"));
    let o = bash_pair(&root, &w1, &l, &i, "sed -i s/B/C/ src/b/y.py", || {
        holder_edits(&root, &l, &i, "src/b/y.py", "BB\n");
        std::fs::write(root.join("src/b/y.py"), "C\n").unwrap()
    });
    assert!(reason(&o).contains("src/b/y.py"));
    assert_eq!(
        bash_blame(&l, "src/b/y.py")
            .iter()
            .filter(|e| e.0 == "lease.violation")
            .count(),
        2
    );
}

/// An unknown script that names the holder's file: the holder's recorded
/// concurrent edit is the holder's, not a violation. Without that record the
/// same command is blocked.
#[test]
fn unknown_script_with_concurrent_holder_edit_is_attributed_to_holder() {
    let (_d, root, l) = two_task_repo();
    let i = FakeInbox::default();
    let w1 = ident(Some("w1"), Some(Role::Worker), &root);
    let o = bash_pair(
        &root,
        &w1,
        &l,
        &i,
        "python tools/check.py src/b/y.py",
        || holder_edits(&root, &l, &i, "src/b/y.py", "B\n"),
    );
    assert!(!is_block(&o), "{o:?}");
    assert!(bash_blame(&l, "src/b/y.py").is_empty());
    // A touch from before the command does not excuse a later change.
    std::thread::sleep(std::time::Duration::from_millis(
        (jg_hook_slack_ms() + 200) as u64,
    ));
    let o = bash_pair(
        &root,
        &w1,
        &l,
        &i,
        "python tools/check.py src/b/y.py",
        || std::fs::write(root.join("src/b/y.py"), "BB\n").unwrap(),
    );
    assert!(reason(&o).contains("LEASE VIOLATION"), "{o:?}");
}

fn jg_hook_slack_ms() -> i64 {
    jg_hook::TOUCH_SLACK_MS
}
