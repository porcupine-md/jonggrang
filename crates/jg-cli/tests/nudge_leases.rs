//! A dep-ready task whose paths overlap another task's lease is not
//! claimable: `task_next` skips it. `task list`, `task get` and `status`
//! must say so ("waits lease: <task>") instead of calling it ready, or idle
//! workers think there is work.
use serde_json::Value;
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

fn run(root: &Path, agent: Option<&str>, args: &[&str]) -> Output {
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
        .stdin(Stdio::null());
    if let Some(a) = agent {
        c.env("JG_AGENT", a).env("JG_ROLE", "worker");
    }
    c.output().expect("spawn jonggrang")
}

fn ok(root: &Path, agent: Option<&str>, args: &[&str]) -> String {
    let o = run(root, agent, args);
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn json(root: &Path, args: &[&str]) -> Value {
    let out = ok(root, None, args);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {out}"))
}

fn task<'a>(list: &'a Value, id: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("no task {id} in {list}"))
}

/// holder (claimed, leases `crates/x/tests/**`), blocked (dep-ready, wants
/// `crates/x/tests/cli.rs`), free (dep-ready, no overlap).
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "chore: init"]);
    ok(root, None, &["up", "--no-start"]);
    for (id, paths) in [
        ("holder", "crates/x/tests/**"),
        ("blocked", "crates/x/tests/cli.rs"),
        ("free", "docs/x.md"),
    ] {
        ok(
            root,
            None,
            &[
                "task", "add", "--id", id, "--title", id, "--paths", paths, "--accept", "true",
            ],
        );
    }
    for name in ["worker-1", "worker-2"] {
        ok(
            root,
            None,
            &[
                "agent", "register", "--name", name, "--role", "worker", "--kind", "claude",
            ],
        );
    }
    let t: Value = serde_json::from_str(&ok(
        root,
        Some("worker-1"),
        &["task", "next", "--json"],
    ))
    .unwrap();
    assert_eq!(t["id"], "holder");
    dir
}

#[test]
fn a_lease_blocked_task_is_not_shown_as_ready_and_names_the_holder() {
    let dir = project();
    let root = dir.path();

    let list = json(root, &["task", "list", "--json"]);
    assert_eq!(task(&list, "blocked")["ready"], false, "{list}");
    assert_eq!(task(&list, "blocked")["waits_lease"], "holder", "{list}");
    assert_eq!(task(&list, "free")["ready"], true, "{list}");
    assert!(task(&list, "free").get("waits_lease").is_none(), "{list}");

    let text = ok(root, None, &["task", "list"]);
    let line = text
        .lines()
        .find(|l| l.contains("blocked"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(line.contains("waits lease: holder"), "{line}");
    assert!(!line.contains("ready"), "{line}");

    let one = json(root, &["task", "get", "blocked", "--json"]);
    assert_eq!(one["ready"], false);
    assert_eq!(one["waits_lease"], "holder");

    let status = json(root, &["status", "--json"]);
    let tasks = &status["tasks"];
    assert_eq!(task(tasks, "blocked")["ready"], false, "{status}");
    assert_eq!(task(tasks, "blocked")["waits_lease"], "holder", "{status}");
    assert_eq!(task(tasks, "free")["ready"], true, "{status}");

    // What task_next does agrees: worker-2 gets the free task, never the
    // blocked one.
    let t: Value =
        serde_json::from_str(&ok(root, Some("worker-2"), &["task", "next", "--json"])).unwrap();
    assert_eq!(t["id"], "free");
}
