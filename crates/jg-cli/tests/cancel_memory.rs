//! `task cancel` keeps the memory nodes the task wrote that git does not
//! track yet (pending memory): the replacement task, named by the reason or
//! `--replaced-by`, commits them, else the next task about their paths.
//! `memory drop` and `memory doctor --prune` remove them (lead or human).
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

/// A git project with workers w1 and w2, and tasks t1 (src/**) and t2
/// (docs/**).
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "user.email", "t@example.invalid"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "init"]);
    must(run(root, None, &["up", "--no-start"]), "up");
    for w in ["w1", "w2"] {
        must(
            run(
                root,
                None,
                &[
                    "agent", "register", "--name", w, "--role", "worker", "--kind", "claude",
                ],
            ),
            "register",
        );
    }
    for (t, paths) in [("t1", "src/**"), ("t2", "docs/**")] {
        add_task(root, t, paths);
    }
    d
}

fn add_task(root: &Path, id: &str, paths: &str) {
    must(
        run(
            root,
            None,
            &[
                "task", "add", "--id", id, "--title", "T", "--paths", paths, "--accept", "true",
            ],
        ),
        "task add",
    );
}

/// Is `id`'s node file committed?
fn committed(root: &Path, id: &str) -> bool {
    let o = Command::new("git")
        .args(["ls-files", "--error-unmatch", &format!("{NODES}/{id}.md")])
        .current_dir(root)
        .output()
        .unwrap();
    o.status.success()
}

/// `task cancel` as a human, with `--json`.
fn cancel(root: &Path, args: &[&str]) -> serde_json::Value {
    let mut a = vec!["--json", "task", "cancel"];
    a.extend_from_slice(args);
    let o = must(run(root, None, &a), "cancel");
    serde_json::from_slice(&o.stdout).unwrap()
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
fn cancel_keeps_nodes_for_the_replacement_the_reason_names() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let kept = add_node(root, "learned in t1");
    add_task(root, "t1-2", "lib/**");

    let v = cancel(root, &["t1", "--reason", "replaced by t1-2."]);
    assert_eq!(v["kept_memory"], serde_json::json!([kept]), "{v}");
    assert_eq!(v["replaced_by"], "t1-2", "{v}");
    assert!(node(root, &kept).exists(), "the node stays");

    // t2 (docs/**) shares no paths: its commit leaves the node alone.
    must(run(root, Some("w2"), &["task", "next"]), "claim t2");
    must(run(root, Some("w2"), &["task", "done"]), "t2 done");
    assert!(!committed(root, &kept));
    // The replacement commits it, though its paths differ.
    must(run(root, Some("w2"), &["task", "next"]), "claim t1-2");
    must(run(root, Some("w2"), &["task", "done"]), "t1-2 done");
    assert!(committed(root, &kept), "committed with t1-2");
}

#[test]
fn replaced_by_may_name_a_task_added_after_the_cancel() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let kept = add_node(root, "learned in t1");
    let o = must(
        run(
            root,
            None,
            &[
                "task",
                "cancel",
                "t1",
                "--reason",
                "redo",
                "--replaced-by",
                "t3",
            ],
        ),
        "cancel",
    );
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(
        text.contains(&format!(
            "kept its uncommitted memory node(s) {kept}: committed with t3"
        )),
        "{text}"
    );
    // Refused: itself, or a task that will never commit.
    let o = run(
        root,
        None,
        &[
            "task",
            "cancel",
            "t2",
            "--reason",
            "x",
            "--replaced-by",
            "t2",
        ],
    );
    assert!(!o.status.success());
    let o = run(
        root,
        None,
        &[
            "task",
            "cancel",
            "t2",
            "--reason",
            "x",
            "--replaced-by",
            "t1",
        ],
    );
    assert!(!o.status.success(), "t1 is cancelled");

    add_task(root, "t3", "lib/**");
    must(run(root, Some("w2"), &["task", "next"]), "claim t2");
    must(run(root, Some("w2"), &["task", "done"]), "t2 done");
    must(run(root, Some("w2"), &["task", "next"]), "claim t3");
    must(run(root, Some("w2"), &["task", "done"]), "t3 done");
    assert!(committed(root, &kept), "committed with t3");
}

#[test]
fn pending_memory_goes_to_the_next_task_about_its_paths_or_is_dropped() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let a = add_node(root, "about src, from t1's paths");
    let o = must(
        run(
            root,
            None,
            &["task", "cancel", "t1", "--reason", "not needed"],
        ),
        "cancel",
    );
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(
        text.contains(&format!(
            "kept its uncommitted memory node(s) {a} as pending memory"
        )),
        "{text}"
    );
    // memory doctor lists it.
    let o = must(run(root, None, &["--json", "memory", "doctor"]), "doctor");
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["pending"][0]["id"], a.as_str(), "{v}");
    assert_eq!(v["pending"][0]["task"], "t1", "{v}");

    // A later task on src/** commits it.
    add_task(root, "t4", "src/api/**");
    must(run(root, Some("w2"), &["task", "next"]), "claim t2");
    must(run(root, Some("w2"), &["task", "done"]), "t2 done");
    assert!(!committed(root, &a), "docs/** is not about src");
    must(run(root, Some("w2"), &["task", "next"]), "claim t4");
    must(run(root, Some("w2"), &["task", "done"]), "t4 done");
    assert!(committed(root, &a));

    // Drop: lead or human only, pending nodes only.
    add_task(root, "t5", "x/**");
    must(run(root, Some("w2"), &["task", "next"]), "claim t5");
    let b = add_node_as(root, "w2", "to drop");
    let o = run(root, None, &["memory", "drop", &b]);
    assert!(!o.status.success(), "t5 is live: not pending");
    must(
        run(root, None, &["task", "cancel", "t5", "--reason", "x"]),
        "cancel t5",
    );
    let o = run(root, Some("w1"), &["memory", "drop", &b]);
    assert!(!o.status.success(), "a worker may not drop");
    assert!(node(root, &b).exists());
    let o = run(root, None, &["memory", "drop", &a]);
    assert!(!o.status.success(), "committed: not pending");
    must(run(root, None, &["memory", "drop", &b]), "drop");
    assert!(!node(root, &b).exists());
}

#[test]
fn memory_doctor_prune_removes_pending_memory_and_is_for_the_lead() {
    let d = project();
    let root = d.path();
    must(run(root, Some("w1"), &["task", "next"]), "claim t1");
    let orphan = add_node(root, "left behind");
    must(run(root, Some("w2"), &["task", "next"]), "claim t2");
    let live = add_node_as(root, "w2", "live task");
    must(
        run(root, None, &["task", "cancel", "t1", "--reason", "x"]),
        "cancel",
    );
    assert!(node(root, &orphan).exists());

    let o = run(root, Some("w2"), &["memory", "doctor", "--prune"]);
    assert!(!o.status.success(), "a worker may not prune");
    let o = must(
        run(root, None, &["--json", "memory", "doctor", "--prune"]),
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
