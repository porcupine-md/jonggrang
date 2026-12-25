//! `jonggrang link quote`: text selected in a pane reaches the lead with its
//! source (agent, role, task), and agents may quote only their own pane.
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git");
    assert!(o.status.success(), "git {args:?}");
}

fn cmd(root: &Path, agent: Option<&str>, args: &[&str]) -> Command {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env("XDG_CONFIG_HOME", root.join(".jonggrang/xdg"))
        .env("NO_COLOR", "1")
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_KIND")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(a) = agent {
        c.env("JG_AGENT", a);
    }
    c
}

fn run(root: &Path, agent: Option<&str>, args: &[&str]) -> Output {
    let o = cmd(root, agent, args).output().expect("spawn jonggrang");
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

/// The lead `boss` in pane p1, worker-1 in pane p2 holding t1.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(
        root,
        &["commit", "-q", "--allow-empty", "-m", "chore: init"],
    );
    let plan = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/todo-demo/plan.yaml");
    run(root, None, &["up", "--no-start"]);
    run(root, None, &["task", "import", plan.to_str().unwrap()]);
    for (name, role, pane) in [("boss", "lead", "p1"), ("worker-1", "worker", "p2")] {
        run(
            root,
            None,
            &[
                "agent", "register", "--name", name, "--role", role, "--kind", "claude", "--pane",
                pane,
            ],
        );
    }
    run(root, Some("worker-1"), &["task", "next", "--json"]);
    dir
}

fn inbox(root: &Path, who: &str) -> Value {
    let o = run(root, None, &["link", "inbox", "--agent", who, "--json"]);
    serde_json::from_slice(&o.stdout).expect("inbox JSON")
}

#[test]
fn a_quote_reaches_the_lead_with_its_source() {
    let dir = project();
    let root = dir.path();
    let mut c = cmd(
        root,
        None,
        &[
            "link",
            "quote",
            "--pane",
            "p2",
            "--lines",
            "4-5",
            "--comment",
            "why does it fail?",
        ],
    );
    c.stdin(Stdio::piped());
    let mut child = c.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"error[E0425]: not found\n")
        .unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("sent to lead (boss)"), "{out}");
    let v = inbox(root, "boss");
    let batch = v["batch"].as_str().expect("a message for the lead");
    assert!(
        batch.contains("[quote] from worker-1 (worker, task t1: Todo store)"),
        "{batch}"
    );
    assert!(batch.contains("claude · pane p2 · lines 4-5"), "{batch}");
    assert!(
        batch.contains("```\nerror[E0425]: not found\n```"),
        "{batch}"
    );
    assert!(batch.contains("why does it fail?"), "{batch}");
}

#[test]
fn a_plain_pane_and_text_from_the_flag() {
    let dir = project();
    let root = dir.path();
    run(
        root,
        None,
        &["link", "quote", "--pane", "p7", "--text", "$ make\nok"],
    );
    let batch = inbox(root, "boss")["batch"].as_str().unwrap().to_string();
    assert!(batch.contains("[quote] from pane p7"), "{batch}");
    assert!(batch.contains("$ make\nok"), "{batch}");
}

#[test]
fn agents_quote_only_their_own_pane() {
    let dir = project();
    let root = dir.path();
    let o = cmd(
        root,
        Some("worker-1"),
        &["link", "quote", "--pane", "p1", "--text", "x"],
    )
    .output()
    .unwrap();
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("own pane"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    run(
        root,
        Some("worker-1"),
        &["link", "quote", "--pane", "p2", "--text", "my output"],
    );
    assert!(inbox(root, "boss")["batch"]
        .as_str()
        .unwrap()
        .contains("my output"));
    // An empty selection is refused.
    let o = cmd(
        root,
        None,
        &["link", "quote", "--pane", "p2", "--text", "  "],
    )
    .output()
    .unwrap();
    assert!(!o.status.success());
}
