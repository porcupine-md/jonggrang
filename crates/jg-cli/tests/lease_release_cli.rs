//! `jonggrang lease release`: the lead or a human frees leases no agent will
//! give up (a done, cancelled or missing task's), a running task's only with
//! --force (its agent is told), --dry-run changes nothing, and doctor prints
//! the command for a stuck lease.
#![cfg(target_os = "linux")]
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// `jonggrang args` in `root` with `JG_AGENT=agent` (None: a human).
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

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn must(o: Output, what: &str) -> Output {
    assert!(o.status.success(), "{what}: {}{}", out(&o), err(&o));
    o
}

/// A project with worker w1 and lead boss, and task `t1` leasing `src/**`
/// claimed by w1.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    must(run(root, None, &["up", "--no-start"]), "up");
    for (name, role) in [("w1", "worker"), ("boss", "lead")] {
        must(
            run(
                root,
                None,
                &[
                    "agent", "register", "--name", name, "--role", role, "--kind", "claude",
                ],
            ),
            "register",
        );
    }
    must(
        run(
            root,
            None,
            &[
                "task", "add", "--id", "t1", "--title", "T", "--paths", "src/**", "--accept",
                "true",
            ],
        ),
        "task add",
    );
    must(run(root, Some("w1"), &["task", "next"]), "task next");
    d
}

/// The leases as `(task, glob)`, from `lease list --json`.
fn leases(root: &Path) -> Vec<(String, String)> {
    let o = must(run(root, None, &["--json", "lease", "list"]), "lease list");
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["task_id"].as_str().unwrap().to_string(),
                l["glob"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// Leave stuck leases behind, as a bug would: t1 marked done while it still
/// leases `src/**`, and `docs/**` held by a task the ledger does not have.
fn strand(root: &Path) {
    let db = rusqlite::Connection::open(root.join(".jonggrang/state.db")).unwrap();
    db.execute("UPDATE tasks SET status = 'done' WHERE id = 't1'", [])
        .unwrap();
    db.execute(
        "INSERT INTO leases (task_id, glob, holder, acquired_at) VALUES ('ghost', 'docs/**', 'w1', 0)",
        [],
    )
    .unwrap();
}

#[test]
fn a_worker_is_refused() {
    let d = project();
    let o = run(d.path(), Some("w1"), &["lease", "release", "--task", "t1"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("lease release refused"), "{}", err(&o));
    assert_eq!(leases(d.path()).len(), 1);
}

#[test]
fn a_running_task_needs_force_and_its_agent_is_told() {
    let d = project();
    let root = d.path();
    let o = run(root, None, &["lease", "release", "--task", "t1"]);
    assert!(!o.status.success());
    assert!(
        err(&o).contains("t1 (claimed) still running"),
        "{}",
        err(&o)
    );
    assert!(err(&o).contains("--force"), "{}", err(&o));

    let o = must(
        run(
            root,
            Some("boss"),
            &["lease", "release", "--task", "t1", "--force", "--dry-run"],
        ),
        "dry run",
    );
    assert!(out(&o).contains("would free 1 lease"), "{}", out(&o));
    assert_eq!(leases(root).len(), 1, "dry run changed nothing");

    let o = must(
        run(
            root,
            Some("boss"),
            &["lease", "release", "--task", "t1", "--force"],
        ),
        "force",
    );
    assert!(out(&o).contains("freed 1 lease"), "{}", out(&o));
    assert!(out(&o).contains("told: w1"), "{}", out(&o));
    assert!(leases(root).is_empty());
    let inbox = must(run(root, Some("w1"), &["link", "inbox"]), "inbox");
    assert!(
        out(&inbox).contains("no longer leases `src/**`"),
        "{}",
        out(&inbox)
    );
}

#[test]
fn stuck_leases_of_done_and_missing_tasks_are_freed_without_force() {
    let d = project();
    let root = d.path();
    strand(root);

    // A glob inside a lease glob names the whole glob to give.
    let o = run(root, None, &["lease", "release", "src/a.rs"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("part of lease `src/**`"), "{}", err(&o));
    let o = run(root, None, &["lease", "release", "nothing/**"]);
    assert!(err(&o).contains("no lease matches"), "{}", err(&o));
    let o = run(root, None, &["lease", "release"]);
    assert!(!o.status.success(), "needs a glob or --task");

    must(run(root, None, &["lease", "release", "src/**"]), "by glob");
    assert_eq!(leases(root), [("ghost".to_string(), "docs/**".to_string())]);

    let o = must(
        run(
            root,
            None,
            &["--json", "lease", "release", "--task", "ghost"],
        ),
        "missing task",
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["freed"][0]["glob"], "docs/**", "{v}");
    assert_eq!(v["dry_run"], false);
    assert!(leases(root).is_empty());
}

#[test]
fn doctor_prints_the_release_command_for_a_stuck_lease() {
    let d = project();
    let root = d.path();
    strand(root);
    let o = run(root, None, &["--json", "doctor"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let fixes: Vec<&str> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == "stuck lease")
        .filter_map(|c| c["fix"].as_str())
        .collect();
    assert!(
        fixes.contains(&"jonggrang lease release --task t1"),
        "{fixes:?}"
    );
    assert!(
        fixes.contains(&"jonggrang lease release --task ghost"),
        "{fixes:?}"
    );
}
