//! `jonggrang diff <task>`: on a terminal it opens the diff viewer; piped or
//! with `--json` it prints plain text, which scripts and agents rely on.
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
        .env("XDG_CONFIG_HOME", root.join(".jonggrang/xdg"))
        .env_remove("NO_COLOR")
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_KIND")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(a) = agent {
        c.env("JG_AGENT", a).env("JG_ROLE", "worker");
    }
    let o = c.output().expect("spawn jonggrang");
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    o
}

/// A project with t1 claimed by worker-1 and a file under its lease changed.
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
    run(
        root,
        None,
        &[
            "agent", "register", "--name", "worker-1", "--role", "worker", "--kind", "claude",
        ],
    );
    run(root, Some("worker-1"), &["task", "next", "--json"]);
    std::fs::create_dir_all(root.join("todo")).unwrap();
    std::fs::write(root.join("todo/store.py"), "class Store:\n    pass\n").unwrap();
    dir
}

#[test]
fn piped_diff_stays_plain_text() {
    let dir = project();
    let o = run(dir.path(), None, &["diff", "t1"]);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.contains("untouched under lease: todo/store.py"),
        "{out}"
    );
    assert!(out.contains("+++ b/todo/store.py"), "{out}");
    assert!(out.contains("+class Store:"), "{out}");
    // No viewer: no escape sequences (alternate screen, colors) in a pipe.
    assert!(!out.contains('\u{1b}'), "{out:?}");
}

#[test]
fn json_diff_keeps_its_fields() {
    let dir = project();
    let o = run(dir.path(), None, &["diff", "t1", "--json"]);
    let v: Value = serde_json::from_slice(&o.stdout).expect("JSON");
    assert_eq!(v["task"], "t1");
    assert_eq!(v["source"], "worktree");
    assert_eq!(v["untouched"][0], "todo/store.py");
    assert!(v["diff"].as_str().unwrap().contains("+class Store:"));
}

#[test]
fn the_viewer_parses_the_task_diff() {
    let dir = project();
    let o = run(dir.path(), None, &["diff", "t1"]);
    let doc = jg_view::diffview::DiffDoc::parse(&String::from_utf8(o.stdout).unwrap());
    assert_eq!(doc.files.len(), 1);
    let f = &doc.files[0];
    assert_eq!(f.path, "todo/store.py");
    assert_eq!(f.badges, ["new", "untouched"]);
    assert_eq!((f.added, f.removed), (2, 0));
}
