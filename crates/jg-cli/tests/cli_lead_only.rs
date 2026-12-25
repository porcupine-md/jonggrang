//! Lead-only CLI commands (THREAT-MODEL W2/I12): a worker or reviewer agent
//! is refused, the lead and a human at a plain terminal are allowed. The
//! caller is resolved like `jonggrang mcp` does: an agent ancestor process
//! wins over the command's own `JG_AGENT` / `--agent`.
#![cfg(target_os = "linux")]
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// `jonggrang args` in `root` with `JG_AGENT=agent` (None: unset).
fn run(root: &Path, agent: Option<&str>, args: &[&str]) -> Output {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID");
    if let Some(a) = agent {
        c.env("JG_AGENT", a);
    }
    c.output().unwrap()
}

fn ok(o: &Output) -> bool {
    o.status.success()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A project with w1 (worker), r1 (reviewer) and boss (lead) registered.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let o = run(d.path(), None, &["up", "--no-start"]);
    assert!(ok(&o), "up: {}", err(&o));
    for (name, role) in [("w1", "worker"), ("r1", "reviewer"), ("boss", "lead")] {
        let o = run(
            d.path(),
            None,
            &[
                "agent", "register", "--name", name, "--role", role, "--kind", "claude",
            ],
        );
        assert!(ok(&o), "register {name}: {}", err(&o));
    }
    d
}

fn add(root: &Path, agent: Option<&str>, id: &str) -> Output {
    run(
        root,
        agent,
        &[
            "task", "add", "--id", id, "--title", "T", "--accept", "true",
        ],
    )
}

#[test]
fn worker_and_reviewer_are_refused_lead_only_commands() {
    let d = project();
    let root = d.path();
    for agent in ["w1", "r1"] {
        let o = add(root, Some(agent), "x");
        assert!(!ok(&o), "{agent} added a task");
        assert!(err(&o).contains("task add refused"), "{}", err(&o));
    }
    let o = add(root, None, "t1");
    assert!(ok(&o), "{}", err(&o));
    for args in [
        &["task", "cancel", "t1", "--reason", "x"][..],
        &["task", "retry", "t1"],
        &["agent", "stop", "boss"],
        &["agent", "forget", "boss"],
        &["agent", "rename", "boss", "chief"],
        &["agent", "hide", "boss"],
    ] {
        let o = run(root, Some("w1"), args);
        assert!(!ok(&o), "w1 ran {args:?}");
        assert!(err(&o).contains("refused"), "{args:?}: {}", err(&o));
    }
}

#[test]
fn lead_and_human_may_run_them() {
    let d = project();
    let root = d.path();
    assert!(ok(&add(root, Some("boss"), "t1")));
    assert!(ok(&add(root, None, "t2")));
    let o = run(
        root,
        Some("boss"),
        &["task", "cancel", "t1", "--reason", "x"],
    );
    assert!(ok(&o), "{}", err(&o));
    let o = run(root, None, &["task", "cancel", "t2", "--reason", "x"]);
    assert!(ok(&o), "{}", err(&o));
}

/// Under a worker ancestor (its environment fixed at exec), the command's
/// own `JG_AGENT=boss` and `--agent boss` do not make it the lead.
#[test]
fn a_worker_ancestor_cannot_claim_the_lead() {
    let d = project();
    let root = d.path();
    assert!(ok(&add(root, None, "t1")));
    // The shell is the ancestor; `; true` keeps it from exec'ing jonggrang.
    let o = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "JG_AGENT=boss '{BIN}' task cancel t1 --reason x --agent boss; true"
        ))
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("JG_AGENT", "w1")
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("CANDI_PANE_ID")
        .output()
        .unwrap();
    let stderr = err(&o);
    assert!(stderr.contains("task cancel refused"), "{stderr}");
    assert!(stderr.contains("w1 is a worker"), "{stderr}");
    // The task is still there.
    let o = run(root, None, &["task", "get", "t1"]);
    assert!(String::from_utf8_lossy(&o.stdout).contains("queued"));
}
