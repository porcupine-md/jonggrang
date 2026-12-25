//! Review a task's diff: select lines in the viewer, comment, and the
//! message lands in the lead's inbox through `link send lead` (the same
//! link-bus path the viewer's sink uses).
use jg_view::diffview::DiffView;
use jg_view::review::ReviewSink;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::Value;
use std::path::{Path, PathBuf};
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

/// A project whose lead is called `boss`, with t1 claimed by worker-1 and a
/// file under its lease changed.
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
    for (name, role) in [("boss", "lead"), ("worker-1", "worker")] {
        run(
            root,
            None,
            &[
                "agent", "register", "--name", name, "--role", role, "--kind", "claude",
            ],
        );
    }
    run(root, Some("worker-1"), &["task", "next", "--json"]);
    std::fs::create_dir_all(root.join("todo")).unwrap();
    std::fs::write(
        root.join("todo/store.py"),
        "class Store:\n    pass\n    def add(self):\n        return 1\n",
    )
    .unwrap();
    dir
}

/// Sends like the board does, through the CLI's link bus as the human.
fn sink(root: PathBuf) -> ReviewSink {
    ReviewSink::new(move |body| {
        let o = cmd(&root, None, &["link", "send", "lead", body])
            .output()
            .map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok("sent to lead".into())
        } else {
            Err(String::from_utf8_lossy(&o.stderr).into_owned())
        }
    })
}

fn key(dv: &mut DiffView, code: KeyCode, mods: KeyModifiers) {
    dv.on_key(KeyEvent::new_with_kind(code, mods, KeyEventKind::Press));
}

fn inbox(root: &Path, who: &str) -> Value {
    let o = run(root, None, &["link", "inbox", "--agent", who, "--json"]);
    serde_json::from_slice(&o.stdout).expect("inbox JSON")
}

#[test]
fn selected_lines_reach_the_leads_inbox() {
    let dir = project();
    let root = dir.path();
    let o = run(root, None, &["diff", "t1"]);
    let mut dv = DiffView::parse(&String::from_utf8(o.stdout).unwrap());
    dv.enable_review(Some("t1".into()), sink(root.to_path_buf()));
    dv.prepare(100, 30);
    // v, extend two lines, comment, send.
    key(&mut dv, KeyCode::Char('v'), KeyModifiers::NONE);
    key(&mut dv, KeyCode::Char('j'), KeyModifiers::NONE);
    key(&mut dv, KeyCode::Char('c'), KeyModifiers::NONE);
    for c in "rename pass".chars() {
        key(&mut dv, KeyCode::Char(c), KeyModifiers::NONE);
    }
    key(&mut dv, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(dv.flash.as_deref(), Some("sent to lead"));

    let v = inbox(root, "boss");
    let batch = v["batch"].as_str().expect("a message for the lead");
    assert!(
        batch.contains("[quote] from the diff of task t1: todo/store.py:1-2"),
        "{batch}"
    );
    assert!(
        batch.contains("```diff\n+class Store:\n+    pass\n```"),
        "{batch}"
    );
    assert!(batch.contains("rename pass"), "{batch}");
    assert!(batch.contains("human"), "{batch}");
    // Nobody else got it.
    assert!(inbox(root, "worker-1")["batch"].is_null());
}
