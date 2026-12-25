//! `jonggrang e2e review`: the e2e review lane end to end against a temp
//! project (no candi; the runner's JSON is supplied with `--results`).
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn run(root: &Path, agent: Option<&str>, args: &[&str], stdin: Option<&str>) -> Output {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env("NO_COLOR", "1")
        .env("XDG_CONFIG_HOME", root.join(".jonggrang/xdg"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_KIND")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(a) = agent {
        c.env("JG_AGENT", a);
    }
    let mut child = c.spawn().unwrap();
    {
        use std::io::Write;
        let mut si = child.stdin.take().unwrap();
        if let Some(s) = stdin {
            si.write_all(s.as_bytes()).unwrap();
        }
    }
    child.wait_with_output().unwrap()
}

fn ok(root: &Path, agent: Option<&str>, args: &[&str]) -> String {
    let o = run(root, agent, args, None);
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn task_status(root: &Path, id: &str) -> Value {
    let v: Value = serde_json::from_str(&ok(root, None, &["task", "list", "--json"])).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
        .clone()
}

/// Worker `w` claims t1, edits src/lib.rs (through the lease hook) and
/// finishes it: it awaits the e2e lane.
fn finish(root: &Path, body: &str) {
    ok(root, Some("w"), &["task", "next", "--json"]);
    let file = root.join("src/lib.rs");
    let payload = json!({
        "session_id": "s1", "transcript_path": "/nonexistent", "cwd": root,
        "hook_event_name": "PreToolUse", "tool_name": "Write",
        "tool_input": {"file_path": file, "content": body},
    });
    let o = run(
        root,
        Some("w"),
        &["hook", "pre_tool", "--agent", "claude"],
        Some(&payload.to_string()),
    );
    assert!(!String::from_utf8_lossy(&o.stdout).contains("deny"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, body).unwrap();
    let v: Value = serde_json::from_str(&ok(root, Some("w"), &["task", "done", "--json"])).unwrap();
    assert_eq!(v["task"]["status"], "approval", "{v}");
}

const SCENARIO: &str =
    "name: {NAME}\ndescription: d\ncovers:\n  - \"{GLOB}\"\nsteps:\n  - run: \"true\"\n";

#[test]
fn e2e_review_maps_paths_to_scenarios_and_runner_json_to_the_lane() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "init"]);
    ok(root, None, &["up", "--no-start"]);
    for (f, n, g) in [
        ("01-core.yaml", "core", "src/**"),
        ("02-docs.yaml", "docs", "docs/**"),
    ] {
        let p = root.join("e2e").join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, SCENARIO.replace("{GLOB}", g).replace("{NAME}", n)).unwrap();
    }
    ok(
        root,
        None,
        &["agent", "register", "--name", "w", "--role", "worker"],
    );
    ok(
        root,
        None,
        &["agent", "register", "--name", "rev", "--role", "reviewer"],
    );
    ok(
        root,
        None,
        &["agent", "register", "--name", "coder", "--role", "reviewer"],
    );
    {
        let l = jg_core::SqliteLedger::open(root).unwrap();
        let rev = jg_proto::Ledger::get_agent(&l, "rev").unwrap().id;
        l.set_agent_model(
            &rev,
            &jg_core::AgentModel {
                focus: Some("e2e".into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    ok(
        root,
        None,
        &[
            "task",
            "add",
            "--title",
            "Core change",
            "--id",
            "t1",
            "--paths",
            "src/**",
            "--reviews",
            "e2e",
        ],
    );
    finish(root, "pub fn a() {}\n");

    // The plan: src/lib.rs is covered by `core` only.
    let plan: Value = serde_json::from_str(&ok(
        root,
        None,
        &["e2e", "review", "t1", "--plan", "--json"],
    ))
    .unwrap();
    assert_eq!(plan["touched"], json!(["src/lib.rs"]));
    assert_eq!(plan["scenarios"], json!(["core"]));

    // A FAIL rejects: the task goes back to its worker, who is told why.
    let fail = root.join("fail.json");
    std::fs::write(
        &fail,
        json!({"scenarios": [{"name": "core", "status": "FAIL", "secs": 4.2,
            "reason": "step 1 failed", "detail": {"error": "boom"}, "notes": []}]})
        .to_string(),
    )
    .unwrap();
    // Only an e2e reviewer acts.
    let o = run(
        root,
        Some("coder"),
        &["e2e", "review", "t1", "--results", fail.to_str().unwrap()],
        None,
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stdout)
        .contains("No ledger change: coder reviews lane code, not e2e"));
    assert_eq!(task_status(root, "t1")["status"], "approval");

    let o = run(
        root,
        Some("rev"),
        &["e2e", "review", "t1", "--results", fail.to_str().unwrap()],
        None,
    );
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(
        out.contains("e2e lane of t1 rejected") && out.contains("boom"),
        "{out}"
    );
    let t = task_status(root, "t1");
    assert_eq!(t["status"], "queued");
    assert!(
        t["note"]
            .as_str()
            .unwrap()
            .contains("(e2e): e2e: 1 of 1 scenario(s) failed: core (4.2s)"),
        "{t}"
    );
    let inbox = ok(root, Some("w"), &["link", "inbox"]);
    assert!(inbox.contains("The e2e review rejected task t1"), "{inbox}");

    // Fixed and finished again: a PASS (with a known failure) approves.
    finish(root, "pub fn a() -> u8 { 1 }\n");
    let pass = root.join("pass.json");
    std::fs::write(
        &pass,
        json!({"scenarios": [
            {"name": "core", "status": "PASS", "secs": 3.0, "reason": null, "detail": null, "notes": []},
            {"name": "docs", "status": "XFAIL", "secs": 1.0, "reason": "known", "detail": null, "notes": []}]})
        .to_string(),
    )
    .unwrap();
    let v: Value = serde_json::from_str(&ok(
        root,
        Some("rev"),
        &[
            "e2e",
            "review",
            "t1",
            "--results",
            pass.to_str().unwrap(),
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(v["approve"], json!(true), "{v}");
    assert_eq!(v["applied"], json!(true), "{v}");
    assert_eq!(
        v["text"],
        "e2e: passed core (3.0s); known failures (not blocking) docs (1.0s: known)"
    );
    assert_eq!(task_status(root, "t1")["status"], "done");
}
