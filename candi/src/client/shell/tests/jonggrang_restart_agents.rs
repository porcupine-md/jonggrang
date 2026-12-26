//! Space right-click menu "Restart agents…": `agent restart --all --dry-run`
//! counts the working agents, a centered choice (idle only / all / cancel)
//! follows, then the chosen mode's plan is confirmed before it runs. The
//! lead is never restarted from the menu.

use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};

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

fn menu_labels(state: &ClientShellState) -> Vec<String> {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => {
            menu.items().iter().map(|i| i.label.to_string()).collect()
        }
        other => panic!("menu expected: {other:?}"),
    }
}

/// `jonggrang.exec` requests in `outcome`: (request id, args).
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

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// Let the server run request `id` as `job` and answer `stdout`.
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

/// Click "Restart agents…"; the count answers `stdout`.
fn open_choice(state: &mut ClientShellState, stdout: &str) {
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    let index = menu_labels(state)
        .iter()
        .position(|l| l == "Restart agents…")
        .expect("item");
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    let sent = execs(&outcome);
    assert_eq!(
        sent.iter().map(|s| s.1.clone()).collect::<Vec<_>>(),
        [strings(&[
            "--json",
            "agent",
            "restart",
            "--all",
            "--dry-run"
        ])]
    );
    assert!(state.overlay.is_none(), "nothing before the count");
    answer(state, &sent[0].0, "jg-1", stdout);
}

const COUNT: &str = r#"{"dry_run": true, "changes": true, "working": 2, "restart": [],
  "skip": [], "lines": ["Restart: worker-3"], "restarted": [], "errors": []}"#;

#[test]
fn restart_agents_offers_idle_all_with_the_working_count_and_cancel() {
    let mut state = state();
    open_choice(&mut state, COUNT);
    assert_eq!(
        menu_labels(&state),
        [
            "Idle agents only (safe)",
            "All agents — 2 are working and lose their current context",
            "Cancel",
        ]
    );
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        unreachable!()
    };
    assert!(menu.centered());
    // Cancel: nothing runs.
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(2, &mut outcome);
    assert!(execs(&outcome).is_empty());
    assert!(state.overlay.is_none());
}

#[test]
fn restart_agents_choice_previews_then_confirms_the_chosen_mode() {
    for (index, mode, title) in [
        (0, "--idle", "Restart idle agents?"),
        (1, "--all", "Restart all agents?"),
    ] {
        let mut state = state();
        open_choice(&mut state, COUNT);
        let mut outcome = ClientShellInput::default();
        state.activate_context_menu_item(index, &mut outcome);
        let sent = execs(&outcome);
        assert_eq!(
            sent.iter().map(|s| s.1.clone()).collect::<Vec<_>>(),
            [strings(&["--json", "agent", "restart", mode, "--dry-run"])]
        );
        answer(
            &mut state,
            &sent[0].0,
            "jg-2",
            r#"{"changes": true, "lines": ["Restart: worker-3", "Keep: lead: the lead (--include-lead)"]}"#,
        );
        let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
            panic!("confirmation expected: {:?}", state.overlay);
        };
        assert_eq!(confirm.title, title);
        assert!(confirm.detail.contains("Restart: worker-3"));
        let run = state.handle_input_bytes(b"\r");
        assert_eq!(
            execs(&run).into_iter().map(|e| e.1).collect::<Vec<_>>(),
            [strings(&["agent", "restart", mode])],
            "never --include-lead"
        );
    }
}

#[test]
fn restart_agents_with_nobody_to_restart_only_says_so() {
    let mut state = state();
    open_choice(
        &mut state,
        r#"{"changes": false, "working": 0, "lines": ["Nothing to restart", "Keep: lead: the lead (--include-lead)"]}"#,
    );
    assert!(state.overlay.is_none());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "Restart agents");
    assert_eq!(notice.body, "Nothing to restart");
}

#[test]
fn restart_all_label_counts_the_working_agents() {
    use super::super::context_menu::restart_all_label;
    assert_eq!(restart_all_label(0), "All agents (none is working)");
    assert_eq!(
        restart_all_label(1),
        "All agents — 1 is working and loses its current context"
    );
    assert_eq!(
        restart_all_label(3),
        "All agents — 3 are working and lose their current context"
    );
}
