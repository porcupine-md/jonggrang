//! Same-pane restart decisions, `--pane` kinds and `--resume` args.
use super::revive::*;
use serde_json::json;

#[test]
fn a_harness_that_quit_to_a_shell_restarts_in_the_same_pane() {
    let shell = state_of(Some(&[(10, "-bash".to_string())]));
    assert_eq!(shell, PaneState::Shell);
    assert_eq!(decide(&shell, false), Revive::SamePane);
    assert_eq!(decide(&shell, true), Revive::SamePane);
}

#[test]
fn a_running_harness_needs_force() {
    let run = state_of(Some(&[(10, "zsh".into()), (11, "claude".into())]));
    assert_eq!(run, PaneState::Running(vec![11]));
    assert_eq!(decide(&run, false), Revive::Refuse);
    assert_eq!(decide(&run, true), Revive::StopThenSamePane);
    // No process list: never taken for a quit harness.
    let unknown = state_of(Some(&[]));
    assert_eq!(decide(&unknown, false), Revive::Refuse);
}

#[test]
fn a_gone_pane_gets_a_new_one() {
    assert_eq!(state_of(None), PaneState::Gone);
    assert_eq!(decide(&PaneState::Gone, false), Revive::NewPane);
}

const T: &str = "/h/.claude/projects/-p/0b1e2f3a-4c5d-6e7f-8a9b-0c1d2e3f4a5b.jsonl";

fn rec(harness: &str, path: &str) -> jg_proto::AgentSession {
    jg_proto::AgentSession {
        harness: harness.into(),
        kind: "path".into(),
        value: path.into(),
        root: "/p".into(),
    }
}

#[test]
fn resume_uses_the_agents_own_session_never_continue() {
    let base = vec!["--model".to_string(), "x".into(), "--continue".into()];
    let v = resume_args("lead", "claude", &base, Some(&rec("claude", T))).unwrap();
    assert_eq!(
        v,
        [
            "--model",
            "x",
            "--resume",
            "0b1e2f3a-4c5d-6e7f-8a9b-0c1d2e3f4a5b"
        ]
    );
    assert!(!v.iter().any(|a| a == "--continue" || a == "-c"));
}

#[test]
fn resume_without_a_session_or_on_pi_fails_clearly() {
    let e = resume_args("worker-1", "claude", &[], None).unwrap_err();
    assert!(e.to_string().contains("no claude session"), "{e}");
    let e = resume_args("worker-2", "gemini", &[], Some(&rec("gemini", T))).unwrap_err();
    assert!(e.to_string().contains("agents only"), "{e}");
    // A claude record for a pi agent: never resumed as someone else's.
    let e = resume_args("worker-3", "pi", &[], Some(&rec("claude", T))).unwrap_err();
    assert!(e.to_string().contains("cannot be resumed"), "{e}");
}

#[test]
fn pane_kind_finds_agents_board_and_recorded_viewers() {
    let agents = vec![("w1:p1".to_string(), "lead".to_string())];
    assert_eq!(
        pane_kind("w1:p1", &agents, Some("w1:p2"), None),
        Some(PaneKind::Agent("lead".into()))
    );
    assert_eq!(
        pane_kind("w1:p2", &agents, Some("w1:p2"), None),
        Some(PaneKind::Board)
    );
    let v = json!({"kind": "viewer", "command": "exec jg files --here", "title": "files"});
    assert_eq!(
        pane_kind("w1:p3", &agents, Some("w1:p2"), Some(&v)),
        Some(PaneKind::Viewer {
            command: "exec jg files --here".into(),
            title: "files".into()
        })
    );
    assert_eq!(pane_kind("w1:p9", &agents, Some("w1:p2"), None), None);
}

#[test]
fn resumed_note_keeps_the_task() {
    assert!(resumed_note("worker-1", Some("t3")).contains("Task t3"));
    assert!(resumed_note("lead", None).contains("resumed"));
}

#[test]
fn a_viewer_without_a_launch_record_is_rebuilt_from_its_title() {
    let exe = std::path::Path::new("/bin/jonggrang");
    let root = std::path::Path::new("/repo");
    let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let v = viewer_fallback(&names(&["git"]), exe, root).expect("git viewer");
    assert_eq!(v["command"], "exec /bin/jonggrang --root /repo git --here");
    assert_eq!(v["title"], "git");
    // The label wins over a title the viewer set itself.
    let v = viewer_fallback(&names(&["changes", "something"]), exe, root).unwrap();
    assert_eq!(
        v["command"],
        "exec /bin/jonggrang --root /repo files --here --changes"
    );
    let v = viewer_fallback(&names(&["x", "issues"]), exe, root).unwrap();
    assert_eq!(v["title"], "issues");
    let v = viewer_fallback(&names(&["files"]), exe, root).unwrap();
    assert_eq!(
        v["command"],
        "exec /bin/jonggrang --root /repo files --here"
    );
    // It then restarts like a recorded viewer.
    assert!(matches!(
        pane_kind("w1:p5", &[], None, Some(&v)),
        Some(PaneKind::Viewer { .. })
    ));
    // A plain shell stays unknown.
    assert!(viewer_fallback(&names(&["zsh", "3"]), exe, root).is_none());
    assert!(viewer_fallback(&[], exe, root).is_none());
}

#[test]
fn an_untitled_viewer_is_known_by_its_tab_when_it_is_the_tabs_first_pane() {
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    // Layout order, as pane.list gives it: the git tab holds the viewer
    // (w1:p5) and a shell split off it later (w1:p7).
    let panes = vec![
        s("w1:p1", "w1:t1"),
        s("w1:p5", "w1:t3"),
        s("w1:p7", "w1:t3"),
        s("w1:p4", "w1:t2"),
    ];
    let tabs = vec![s("w1:t1", "team"), s("w1:t2", "files"), s("w1:t3", "git")];
    assert_eq!(
        tab_name_of_first_pane("w1:p5", &panes, &tabs).as_deref(),
        Some("git")
    );
    assert_eq!(
        tab_name_of_first_pane("w1:p4", &panes, &tabs).as_deref(),
        Some("files")
    );
    // The split shell is not the viewer.
    assert_eq!(tab_name_of_first_pane("w1:p7", &panes, &tabs), None);
    assert_eq!(tab_name_of_first_pane("w1:p9", &panes, &tabs), None);
    // The tab name then rebuilds the viewer; a team tab does not.
    let exe = std::path::Path::new("/bin/jonggrang");
    let root = std::path::Path::new("/repo");
    let v = viewer_fallback(&["git".to_string()], exe, root).unwrap();
    assert_eq!(v["command"], "exec /bin/jonggrang --root /repo git --here");
    let team = tab_name_of_first_pane("w1:p1", &panes, &tabs).unwrap();
    assert!(viewer_fallback(&[team], exe, root).is_none());
}

#[test]
fn a_viewer_is_reopened_not_lost() {
    // Gone (exec closed its pane, or the tab): a new tab, not an error.
    assert_eq!(
        viewer_restart(&decide(&PaneState::Gone, true)),
        ViewerRestart::NewTab
    );
    assert_eq!(
        viewer_restart(&decide(&PaneState::Gone, false)),
        ViewerRestart::NewTab
    );
    // Still running with --force: the new viewer opens beside it before the
    // old one stops, so its tab never closes.
    let run = PaneState::Running(vec![7]);
    assert_eq!(
        viewer_restart(&decide(&run, true)),
        ViewerRestart::BesideThenStop
    );
    assert_eq!(viewer_restart(&decide(&run, false)), ViewerRestart::Refuse);
    assert_eq!(
        viewer_restart(&decide(&PaneState::Shell, false)),
        ViewerRestart::Here
    );
}
