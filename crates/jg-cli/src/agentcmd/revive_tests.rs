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

#[test]
fn resume_uses_the_agents_own_session_never_continue() {
    let base = vec!["--model".to_string(), "x".into(), "--continue".into()];
    let v = resume_args("lead", "claude", &base, Some(T)).unwrap();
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
    assert!(e.to_string().contains("no Claude session"), "{e}");
    let e = resume_args("worker-2", "pi", &[], Some(T)).unwrap_err();
    assert!(e.to_string().contains("claude agents only"), "{e}");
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
