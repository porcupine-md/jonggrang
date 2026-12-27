//! "New tab" inside a jonggrang project: a centered choice of what the tab
//! runs (Shell first, Enter; Files, Git, Board; Changes / Issues when the
//! project has them), Esc cancels; outside a project a plain shell at once.

use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};

fn state(in_project: bool) -> ClientShellState {
    let mut config = Config::default();
    config.ui.prompt_new_tab_name = false;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let id = state.active_endpoint_id.clone();
    state
        .jonggrang_servers
        .entry(id)
        .or_default()
        .roots
        .insert("/repo".into(), in_project.then(|| "/repo".to_owned()));
    state
}

fn press_new_tab(state: &mut ClientShellState) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewTab),
        &mut outcome,
    );
    outcome
}

fn labels(state: &ClientShellState) -> Vec<String> {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => {
            assert!(menu.centered());
            menu.items().iter().map(|i| i.label.to_string()).collect()
        }
        other => panic!("chooser expected: {other:?}"),
    }
}

fn execs(outcome: &ClientShellInput) -> Vec<(String, Vec<String>)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(p) => {
                    assert_eq!(p.root, "/repo");
                    Some((request.id.clone(), p.args.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn tab_creates(outcome: &ClientShellInput) -> usize {
    outcome
        .actions
        .iter()
        .filter(|action| {
            matches!(action, ClientShellAction::Endpoint { request, .. }
                if matches!(request.method, Method::TabCreate(_)))
        })
        .count()
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

fn answer(state: &mut ClientShellState, id: &str, job: &str, stdout: &str) {
    state.handle_endpoint_result(
        "boot-1",
        id,
        Ok(ResponseResult::JonggrangExecStarted { job: job.into() }),
    );
    let mut poll = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut poll,
    );
    let poll_id = poll
        .actions
        .iter()
        .find_map(|a| match a {
            ClientShellAction::Endpoint { request, .. }
                if matches!(request.method, Method::JonggrangExecResult(_)) =>
            {
                Some(request.id.clone())
            }
            _ => None,
        })
        .expect("poll");
    state.handle_endpoint_result(
        "boot-1",
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: job.into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            }),
        }),
    );
}

#[test]
fn outside_a_project_new_tab_is_a_plain_shell_without_a_prompt() {
    let mut state = state(false);
    let outcome = press_new_tab(&mut state);
    assert!(state.overlay.is_none());
    assert_eq!(tab_creates(&outcome), 1);
    assert!(execs(&outcome).is_empty());
}

#[test]
fn in_a_project_new_tab_shows_the_choice_and_asks_for_the_kinds() {
    let mut state = state(true);
    let outcome = press_new_tab(&mut state);
    assert_eq!(tab_creates(&outcome), 0);
    assert_eq!(labels(&state), ["Shell", "Files", "Git", "Board"]);
    let sent = execs(&outcome);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, strings(&["--json", "tab", "kinds"]));
    // The project has changes and issues tabs: the open chooser grows.
    answer(
        &mut state,
        &sent[0].0,
        "jg-1",
        r#"{"kinds": ["shell", "files", "git", "board", "changes", "issues", "bogus"]}"#,
    );
    assert_eq!(
        labels(&state),
        ["Shell", "Files", "Git", "Board", "Changes", "Issues"]
    );
    // Next time they are there at once.
    state.overlay = None;
    press_new_tab(&mut state);
    assert_eq!(labels(&state).len(), 6);
}

#[test]
fn enter_picks_shell_and_esc_cancels() {
    let mut state = state(true);
    press_new_tab(&mut state);
    let run = state.handle_input_bytes(b"\r");
    assert!(state.overlay.is_none());
    assert_eq!(tab_creates(&run), 1, "Shell: a plain new tab");
    assert!(execs(&run).is_empty());

    let mut state = self::state(true);
    press_new_tab(&mut state);
    let run = state.handle_input_bytes(b"\x1b");
    assert!(state.overlay.is_none());
    assert_eq!(tab_creates(&run), 0);
    assert!(execs(&run).is_empty());
}

#[test]
fn each_item_runs_tab_new_with_its_kind_in_the_workspace() {
    for (index, kind) in [
        (1, "files"),
        (2, "git"),
        (3, "board"),
        (4, "changes"),
        (5, "issues"),
    ] {
        let mut state = state(true);
        state.jonggrang_tab_kinds.insert(
            "/repo".into(),
            strings(&["shell", "files", "git", "board", "changes", "issues"]),
        );
        press_new_tab(&mut state);
        let mut outcome = ClientShellInput::default();
        state.activate_context_menu_item(index, &mut outcome);
        assert_eq!(tab_creates(&outcome), 0);
        assert_eq!(
            execs(&outcome).into_iter().map(|e| e.1).collect::<Vec<_>>(),
            [strings(&[
                "--json",
                "tab",
                "new",
                kind,
                "--workspace",
                "ws_1"
            ])]
        );
        assert!(
            crate::api::schema::jonggrang_exec_allowed(&strings(&[
                "--json",
                "tab",
                "new",
                kind,
                "--workspace",
                "ws_1"
            ])),
            "{kind} is allowlisted"
        );
    }
}

#[test]
fn the_tab_bar_menu_new_tab_shows_the_choice_too() {
    let mut state = state(true);
    state.open_tab_context_menu("tab_1".into(), 1, 1);
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(0, &mut outcome);
    assert_eq!(labels(&state)[0], "Shell");
    assert_eq!(tab_creates(&outcome), 0);
}

#[test]
fn shell_with_the_name_prompt_on_opens_the_prompt() {
    let mut config = Config::default();
    config.ui.prompt_new_tab_name = true;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let id = state.active_endpoint_id.clone();
    state
        .jonggrang_servers
        .entry(id)
        .or_default()
        .roots
        .insert("/repo".into(), Some("/repo".into()));
    press_new_tab(&mut state);
    state.handle_input_bytes(b"\r");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewTab { .. },
            ..
        }))
    ));
}

#[test]
fn parse_tab_kinds_keeps_known_kinds_shell_first() {
    use super::super::jonggrang::parse_tab_kinds;
    assert_eq!(
        parse_tab_kinds(r#"{"kinds": ["files", "git", "rm"]}"#),
        Some(strings(&["shell", "files", "git"]))
    );
    assert_eq!(parse_tab_kinds("not json"), None);
    assert_eq!(parse_tab_kinds(r#"{"x": 1}"#), None);
}
