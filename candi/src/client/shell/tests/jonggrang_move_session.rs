//! Space right-click menu "Move to session…": the other sessions and "New
//! session…", then the plan of `jonggrang session move S --dry-run` in the
//! centered confirmation; ↵ moves the team and switches this client to S.

use super::*;
use crate::api::schema::{
    JonggrangExecOutcome, Method, ResponseResult, SessionEntryInfo, SessionJobOutcome,
};

fn state() -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let id = state.active_endpoint_id.clone();
    state
        .jonggrang_servers
        .entry(id)
        .or_default()
        .roots
        .insert("/repo".into(), Some("/repo".into()));
    state
}

fn entry(name: &str, running: bool, current: bool) -> SessionEntryInfo {
    SessionEntryInfo {
        name: name.into(),
        default: name == "default",
        running,
        current,
        workspaces: None,
        panes: None,
        projects: Vec::new(),
        teams: Vec::new(),
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// Endpoint requests in `outcome` (no `jonggrang.root`).
fn requests(outcome: &ClientShellInput) -> Vec<(String, Method)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. }
                if !matches!(request.method, Method::JonggrangRoot(_)) =>
            {
                Some((request.id.clone(), request.method.clone()))
            }
            _ => None,
        })
        .collect()
}

/// `jonggrang.exec` requests in `outcome`: (request id, root, args).
fn execs(outcome: &ClientShellInput) -> Vec<(String, String, Vec<String>)> {
    requests(outcome)
        .into_iter()
        .filter_map(|(id, method)| match method {
            Method::JonggrangExec(p) => Some((id, p.root, p.args)),
            _ => None,
        })
        .collect()
}

fn tick(state: &mut ClientShellState) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(5),
        &mut outcome,
    );
    outcome
}

/// Start the exec `id` as a job, poll it, and end it with `stdout`.
fn finish_exec(state: &mut ClientShellState, id: &str, success: bool, stdout: &str) {
    state.handle_endpoint_result(
        "boot-1",
        id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
    );
    let poll = requests(&tick(state));
    let [(poll_id, Method::JonggrangExecResult(_))] = poll.as_slice() else {
        panic!("one poll expected: {poll:?}");
    };
    state.handle_endpoint_result(
        "boot-1",
        poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success,
                exit_code: Some(if success { 0 } else { 1 }),
                stdout: stdout.into(),
                stderr: if success {
                    String::new()
                } else {
                    "boom".into()
                },
            }),
        }),
    );
}

fn labels(state: &ClientShellState) -> Vec<String> {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
        other => panic!("context menu expected, got {other:?}"),
    }
}

fn activate(state: &mut ClientShellState, label: &str) -> ClientShellInput {
    let index = labels(state)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("{label:?} in {:?}", labels(state)));
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    outcome
}

/// Open "Move to session…" and answer its session list.
fn open_list(state: &mut ClientShellState) {
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    let opened = activate(state, "Move to session…");
    assert!(
        labels(state).contains(&"loading sessions…".to_owned()),
        "{:?}",
        labels(state)
    );
    let sent = requests(&opened);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected: {sent:?}");
    };
    state.handle_endpoint_result(
        "boot-1",
        id,
        Ok(ResponseResult::SessionJobStarted { job: "s-1".into() }),
    );
    let poll = requests(&tick(state));
    let [(poll_id, Method::SessionJobResult(_))] = poll.as_slice() else {
        panic!("session poll expected: {poll:?}");
    };
    state.handle_endpoint_result(
        "boot-1",
        poll_id,
        Ok(ResponseResult::SessionJobResult {
            job: "s-1".into(),
            outcome: Some(SessionJobOutcome {
                success: true,
                error: None,
                sessions: vec![
                    entry("default", false, false),
                    entry("here", true, true),
                    entry("spare", true, false),
                    entry("old", false, false),
                ],
                stopping_current: false,
            }),
        }),
    );
}

const PLAN: &str = r#"{"changes": true, "lines": [
  "close the team's space w1 in session here",
  "start the team in session spare (running)",
  "restart lead"], "from": "here", "to": "spare", "busy": 0}"#;

#[test]
fn space_menu_offers_move_to_session_after_restart_agents() {
    let mut state = state();
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    let labels = labels(&state);
    let restart = labels.iter().position(|l| l == "Restart agents…").unwrap();
    assert_eq!(labels[restart + 1], "Move to session…");
}

#[test]
fn the_list_shows_other_sessions_running_first() {
    let mut state = state();
    open_list(&mut state);
    assert_eq!(
        labels(&state),
        [
            "● spare",
            "○ default (stopped)",
            "○ old (stopped)",
            "New session…",
            "Cancel"
        ]
    );
}

#[test]
fn picking_a_session_confirms_the_plan_then_moves_and_switches() {
    let mut state = state();
    open_list(&mut state);
    let preview = activate(&mut state, "● spare");
    let sent = execs(&preview);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1, "/repo");
    assert_eq!(
        sent[0].2,
        strings(&["--json", "session", "move", "spare", "--dry-run"])
    );
    assert!(crate::api::schema::jonggrang_exec_allowed(&sent[0].2));
    finish_exec(&mut state, &sent[0].0, true, PLAN);
    let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
        panic!("confirmation expected: {:?}", state.overlay);
    };
    assert_eq!(confirm.title, "Move the team to session spare?");
    assert!(confirm.detail.contains("restart lead"));

    // ↵ moves the team.
    let run = state.handle_input_bytes(b"\r");
    let sent = execs(&run);
    assert_eq!(
        sent.iter().map(|s| s.2.clone()).collect::<Vec<_>>(),
        [strings(&["session", "move", "spare", "--yes"])]
    );
    assert!(crate::api::schema::jonggrang_exec_allowed(&sent[0].2));
    assert_eq!(state.pending_session_switch, None);
    finish_exec(&mut state, &sent[0].0, true, "✔ team moved");
    assert_eq!(state.pending_session_switch.as_deref(), Some("spare"));
}

#[test]
fn a_failed_move_does_not_switch() {
    let mut state = state();
    open_list(&mut state);
    let preview = activate(&mut state, "○ old (stopped)");
    let id = execs(&preview)[0].0.clone();
    finish_exec(&mut state, &id, true, PLAN);
    let run = state.handle_input_bytes(b"\r");
    let id = execs(&run)[0].0.clone();
    finish_exec(&mut state, &id, false, "");
    assert_eq!(state.pending_session_switch, None);
}

#[test]
fn new_session_asks_a_name_and_checks_it() {
    let mut state = state();
    open_list(&mut state);
    let none = activate(&mut state, "New session…");
    assert!(execs(&none).is_empty());
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::MoveToNewSession { .. },
            ..
        }))
    ));
    let typed = state.handle_input_bytes(b"fresh\r");
    assert_eq!(
        execs(&typed).into_iter().map(|e| e.2).collect::<Vec<_>>(),
        [strings(&[
            "--json",
            "session",
            "move",
            "fresh",
            "--dry-run"
        ])]
    );

    // A bad name never reaches the server.
    let mut state = super::jonggrang_move_session::state();
    open_list(&mut state);
    activate(&mut state, "New session…");
    let typed = state.handle_input_bytes(b"a/b\r");
    assert!(execs(&typed).is_empty());
}

#[test]
fn move_targets_skip_the_current_session() {
    let rows = [
        entry("b", false, false),
        entry("here", true, true),
        entry("a", false, false),
        entry("z", true, false),
    ];
    let names: Vec<String> = crate::client::shell::jonggrang::move_targets(&rows)
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["z", "a", "b"]);
}
