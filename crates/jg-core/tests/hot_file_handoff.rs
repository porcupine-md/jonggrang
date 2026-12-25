//! A shared hot file handed between two tasks before either is done:
//! `lease_release {commit: true}` commits the first task's change to the
//! file (a partial commit), frees it, and both tasks still finish with
//! commits that hold only their own change.
use jg_core::{SqliteLedger, PARTIAL_TRAILER};
use jg_proto::*;
use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@invalid"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn nt(id: &str, paths: &[&str]) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: format!("{id} title"),
        goal: String::new(),
        role: Role::Worker,
        paths: paths.iter().map(|s| s.to_string()).collect(),
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("true".into()),
        preview: None,
        reviews: None,
    }
}

fn agent(l: &SqliteLedger, name: &str) {
    l.register_agent(AgentInfo {
        id: name.into(),
        name: name.into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
}

const MAIN: &str = "mod a;\nmod z;\n\nfn main() {}\n";

/// A repo with src/main.rs, src/a.rs, src/b.rs; tasks ta (w1: src/a.rs,
/// src/main.rs) and tb (w2: src/b.rs), both claimed.
fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    git(root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.rs"), MAIN).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    std::fs::write(root.join("src/b.rs"), "").unwrap();
    std::fs::write(root.join(".gitignore"), ".jonggrang/\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
    let l = SqliteLedger::open(root).unwrap();
    agent(&l, "w1");
    agent(&l, "w2");
    l.add_task(nt("ta", &["src/a.rs", "src/main.rs"])).unwrap();
    l.add_task(nt("tb", &["src/b.rs"])).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "ta");
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "tb");
    (d, l)
}

/// Edit `path` as a task would: record its base on first touch, then write.
fn edit(l: &SqliteLedger, root: &Path, task: &str, path: &str, from: &str, to: &str) {
    let now = std::fs::read_to_string(root.join(path)).unwrap();
    l.record_base(task, path, Some(now.clone())).unwrap();
    assert!(now.contains(from), "{path} lacks {from:?}");
    std::fs::write(root.join(path), now.replacen(from, to, 1)).unwrap();
}

/// The files and the diff of one commit.
fn show(root: &Path, rev: &str) -> (Vec<String>, String) {
    let files = git(root, &["show", "--name-only", "--format=", rev]);
    let diff = git(root, &["show", "--format=", rev]);
    (files.lines().map(String::from).collect(), diff)
}

#[test]
fn two_tasks_share_main_rs_and_both_commit_only_their_own_hunk() {
    let (d, l) = setup();
    let root = d.path();
    // ta adds its module line and works on.
    edit(
        &l,
        root,
        "ta",
        "src/main.rs",
        "mod a;\n",
        "mod a;\nmod a2;\n",
    );
    edit(&l, root, "ta", "src/a.rs", "", "pub fn a() {}\n");
    // tb needs main.rs too: it is leased by ta.
    assert!(l.extend_lease("tb", "src/main.rs").is_err());
    // A plain release is refused: ta touched it.
    let e = l.release_lease("w1", "src/main.rs").unwrap_err();
    assert!(e.to_string().contains("already touched"), "{e}");
    // The hand-off: ta's main.rs change becomes a partial commit.
    let h = l.release_lease_commit("w1", "src/main.rs").unwrap();
    assert_eq!(h.paths, vec!["src/main.rs"]);
    assert_eq!(h.released.globs, vec!["src/main.rs"]);
    assert!(h.commit.is_some());
    let msg = git(root, &["log", "-1", "--format=%B"]);
    assert!(msg.starts_with("ta (partial): ta title"), "{msg}");
    assert!(
        msg.contains(PARTIAL_TRAILER) && msg.contains("Jonggrang-Task: ta"),
        "{msg}"
    );
    let (files, diff) = show(root, "HEAD");
    assert_eq!(files, vec!["src/main.rs"], "only main.rs, not ta's a.rs");
    assert!(diff.contains("+mod a2;"));
    // ta's other work is still uncommitted and still its own.
    assert!(git(root, &["status", "--porcelain"]).contains("src/a.rs"));
    let touched: Vec<String> = l
        .touched("ta")
        .unwrap()
        .into_iter()
        .map(|t| t.path)
        .collect();
    assert_eq!(touched, vec!["src/a.rs"]);
    // tb takes main.rs and adds its line.
    l.extend_lease("tb", "src/main.rs").unwrap();
    edit(
        &l,
        root,
        "tb",
        "src/main.rs",
        "mod z;\n",
        "mod b;\nmod z;\n",
    );
    edit(&l, root, "tb", "src/b.rs", "", "pub fn b() {}\n");
    // ta finishes first: its commit holds a.rs only.
    let (t, gate) = l.finish("ta", "w1").unwrap();
    assert!(gate.passed);
    assert_eq!(t.status, TaskStatus::Done);
    let (files, _) = show(root, "HEAD");
    assert_eq!(files, vec!["src/a.rs"]);
    assert!(
        git(root, &["status", "--porcelain"]).contains("src/main.rs"),
        "tb's hunk is left alone"
    );
    // tb finishes: main.rs with tb's line only, on top of ta's.
    let (t, gate) = l.finish("tb", "w2").unwrap();
    assert!(gate.passed);
    assert_eq!(t.status, TaskStatus::Done);
    let (files, diff) = show(root, "HEAD");
    assert_eq!(files, vec!["src/b.rs", "src/main.rs"]);
    assert!(diff.contains("+mod b;"), "{diff}");
    assert!(
        !diff.contains("+mod a2;"),
        "ta's hunk is not in tb's commit: {diff}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
        "mod a;\nmod a2;\nmod b;\nmod z;\n\nfn main() {}\n"
    );
    assert_eq!(git(root, &["status", "--porcelain"]), "");
    let events: Vec<Event> = l.events_since(0).unwrap();
    let partial: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind == "task.commit_partial")
        .collect();
    assert_eq!(partial.len(), 1);
    assert_eq!(partial[0].task_id.as_deref(), Some("ta"));
}

#[test]
fn a_file_dirty_before_the_task_touched_it_is_not_handed_off() {
    let (d, l) = setup();
    let root = d.path();
    // Someone's change was there before ta's first edit.
    std::fs::write(root.join("src/main.rs"), format!("// wip\n{MAIN}")).unwrap();
    edit(
        &l,
        root,
        "ta",
        "src/main.rs",
        "mod a;\n",
        "mod a;\nmod a2;\n",
    );
    let head = git(root, &["rev-parse", "HEAD"]);
    let e = l.release_lease_commit("w1", "src/main.rs").unwrap_err();
    assert!(e.to_string().contains("not yours"), "{e}");
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head, "nothing committed");
    assert_eq!(l.touched("ta").unwrap().len(), 1, "still touched");
    assert!(l.extend_lease("tb", "src/main.rs").is_err(), "still leased");
}

#[test]
fn handing_off_an_untouched_glob_is_a_plain_release() {
    let (d, l) = setup();
    let head = git(d.path(), &["rev-parse", "HEAD"]);
    let h = l.release_lease_commit("w1", "src/main.rs").unwrap();
    assert!(h.commit.is_none() && h.paths.is_empty());
    assert_eq!(h.released.globs, vec!["src/main.rs"]);
    assert_eq!(git(d.path(), &["rev-parse", "HEAD"]), head);
    // A glob the task does not lease is refused like lease_release.
    assert!(l.release_lease_commit("w1", "src/b.rs").is_err());
}

#[test]
fn a_touched_file_back_at_head_is_released_without_a_commit() {
    let (d, l) = setup();
    let root = d.path();
    edit(
        &l,
        root,
        "ta",
        "src/main.rs",
        "mod a;\n",
        "mod a;\nmod a2;\n",
    );
    std::fs::write(root.join("src/main.rs"), MAIN).unwrap();
    let head = git(root, &["rev-parse", "HEAD"]);
    let h = l.release_lease_commit("w1", "src/main.rs").unwrap();
    assert!(h.commit.is_none());
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    l.extend_lease("tb", "src/main.rs").unwrap();
}
