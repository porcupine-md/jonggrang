//! A cancelled task never commits, so `task cancel` removes the memory nodes
//! it wrote that git does not track yet, and lists them. Committed nodes stay.
//! `memory doctor --prune` removes such orphans of tasks cancelled before.
#![cfg(target_os = "linux")]
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");
const NODES: &str = ".jonggrang/memory/nodes";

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

fn must(o: Output, what: &str) -> Output {
    assert!(
        o.status.success(),
        "{what}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

fn git(root: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A git project with worker w1, and tasks t1 (src/**) and t2 (docs/**).
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@example.invalid"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "init"]);
    must(run(root, None, &["up", "--no-start"]), "up");
    must(
        run(
            root,
            None,
            &[
                "agent", "register", "--name", "w1", "--role", "worker", "--kind", "claude",
            ],
        ),
        "register",
    );
    for (t, paths) in [("t1", "src/**"), ("t2", "docs/**")] {
        must(
            run(
                root,
                None,
                &[
                    "task", "add", "--id", t, "--title", "T", "--paths", paths, "--accept", "true",
                ],
            ),
            "task add",
        );
    }
    d
}

/// w1 adds a node to its current task; returns the node id.
fn add_node(root: &Path, title: &str) -> String {
    add_node_as(root, "w1", title)
}

fn add_node_as(root: &Path, agent: &str, title: &str) -> String {
    let o = must(
        run(
            root,
            Some(agent),
            &[
                "--json", "memory", "add", "--kind", "fact", "--title", title, "--body", "b",
            ],
        ),
        "memory add",
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let n = if v.is_array() { &v[0] } else { &v };
    n["id"].as_str().unwrap().to_string()
}

fn node(root: &Path, id: &str) -> std::path::PathBuf {
    root.join(NODES).join(format!("{id}.md"))
}

#[test]
fn cancel_removes_the_tasks_uncommitted_nodes_and_keeps_committed_ones() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let kept = add_node(root, "committed earlier");
    let rel = format!("{NODES}/{kept}.md");
    git(root, &["add", "-f", &rel]);
    git(root, &["commit", "-q", "-m", "node"]);
    let dropped = add_node(root, "never committed");
    assert!(node(root, &dropped).exists());

    let o = must(
        run(
            root,
            None,
            &[
                "--json",
                "task",
                "cancel",
                "t1",
                "--reason",
                "replaced by t2",
            ],
        ),
        "cancel",
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["dropped_memory"], serde_json::json!([dropped]), "{v}");
    assert!(!node(root, &dropped).exists());
    assert!(node(root, &kept).exists(), "a committed node stays");

    // The text output lists them too.
    let o = must(run(root, Some("w1"), &["task", "next"]), "claim t2");
    drop(o);
    let other = add_node(root, "t2 learning");
    let o = must(
        run(root, None, &["task", "cancel", "t2", "--reason", "x"]),
        "cancel t2",
    );
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(
        text.contains(&format!("removed its uncommitted memory node(s): {other}")),
        "{text}"
    );
}

#[test]
fn memory_doctor_prune_removes_orphans_of_tasks_cancelled_before() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let orphan = add_node(root, "left behind");
    // A node of a task that is not cancelled stays.
    must(
        run(
            root,
            None,
            &[
                "agent", "register", "--name", "w2", "--role", "worker", "--kind", "claude",
            ],
        ),
        "register w2",
    );
    must(run(root, Some("w2"), &["task", "next"]), "claim t2");
    let live = add_node_as(root, "w2", "live task");
    // t1 cancelled the old way, which left its node file behind.
    let db = rusqlite::Connection::open(root.join(".jonggrang/state.db")).unwrap();
    db.execute("UPDATE tasks SET status = 'cancelled' WHERE id = 't1'", [])
        .unwrap();
    drop(db);

    assert!(node(root, &orphan).exists());
    let o = must(
        run(root, Some("w2"), &["--json", "memory", "doctor", "--prune"]),
        "prune",
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["pruned"], serde_json::json!([orphan]), "{v}");
    assert!(!node(root, &orphan).exists());
    assert!(node(root, &live).exists());

    let o = must(
        run(root, None, &["memory", "doctor", "--prune"]),
        "prune again",
    );
    assert!(String::from_utf8_lossy(&o.stdout).contains("no uncommitted nodes of cancelled tasks"));
}
