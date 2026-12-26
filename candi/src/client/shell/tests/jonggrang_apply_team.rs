//! Space right-click menu "Apply team config…": the plan of
//! `jonggrang team apply --dry-run` in a centered confirmation with
//! apply / apply now (only when busy agents would wait) / cancel.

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

/// Click "Apply team config…" and let the server answer the plan with `stdout`.
fn preview(state: &mut ClientShellState, stdout: &str) {
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu");
    };
    let index = menu
        .items()
        .iter()
        .position(|i| i.label == "Apply team config…")
        .expect("item");
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    let sent = execs(&outcome);
    assert_eq!(
        sent.iter().map(|s| s.1.clone()).collect::<Vec<_>>(),
        [strings(&["--json", "team", "apply", "--dry-run"])]
    );
    assert!(
        state.overlay.is_none(),
        "nothing to confirm before the plan"
    );
    state.handle_endpoint_result(
        "boot-1",
        &sent[0].0,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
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
            job: "jg-1".into(),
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

const BUSY: &str = r#"{"changes": true, "restart": [], "add": [{"name": "reviewer"}],
  "stop": [], "later": [{"name": "worker-1"}], "keep": [], "moves": [],
  "lines": ["Add: reviewer (pi)", "Later (busy): worker-1 claude → claude:opus@high"]}"#;
const IDLE: &str = r#"{"changes": true, "restart": [{"name": "worker-1"}], "add": [],
  "stop": [], "later": [], "keep": [], "moves": [],
  "lines": ["Restart: worker-1 claude → claude:opus@high"]}"#;

/// The drawn text, the popup and the apply-now hit target.
fn render_text(state: &ClientShellState) -> (String, Rect, Rect) {
    let mut buffer = Buffer::empty(Rect::new(0, 0, 100, 30));
    let drawn = render::render_client_overlay(
        &mut buffer,
        state.overlay.as_ref().unwrap(),
        state.snapshot.as_deref().unwrap(),
        &state.endpoints,
        &state.active_endpoint_id,
        &state.config.keybinds,
        state.config.tab_badges,
        &state.config.palette,
    )
    .expect("rendered");
    let text: Vec<String> = (drawn.area.y..drawn.area.bottom())
        .map(|y| {
            (drawn.area.x..drawn.area.right())
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect()
        })
        .collect();
    (text.join("\n"), drawn.area, drawn.clear)
}

#[test]
fn space_menu_offers_apply_team_config_after_reset_layout() {
    let mut state = state();
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu");
    };
    let labels: Vec<String> = menu.items().iter().map(|i| i.label.to_string()).collect();
    let at = labels.iter().position(|l| l == "Reset layout…").unwrap();
    assert_eq!(labels[at + 1], "Apply team config…");
}

#[test]
fn apply_team_with_busy_agents_offers_apply_now_with_a_warning() {
    let mut state = state();
    preview(&mut state, BUSY);
    let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
        panic!("confirmation expected: {:?}", state.overlay);
    };
    assert_eq!(confirm.title, "Apply team config?");
    assert!(confirm
        .detail
        .starts_with("Add: reviewer (pi)\nLater (busy): worker-1 claude → claude:opus@high"));
    assert!(confirm
        .detail
        .contains("busy agents lose their current context"));
    let (text, area, now) = render_text(&state);
    for want in [
        "Apply team config?",
        "Add: reviewer (pi)",
        "↵ apply",
        "n apply now",
        "esc cancel",
    ] {
        assert!(text.contains(want), "{want:?} missing in\n{text}");
    }
    assert_eq!(area.x + area.width / 2, 50, "centered");
    assert!(now.width > 0, "apply-now hit target");

    // ↵: `team apply` (busy agents when idle).
    let run = state.handle_input_bytes(b"\r");
    assert_eq!(
        execs(&run).into_iter().map(|e| e.1).collect::<Vec<_>>(),
        [strings(&["team", "apply"])]
    );

    // n: `team apply --now`.
    preview(&mut state, BUSY);
    let run = state.handle_input_bytes(b"n");
    assert_eq!(
        execs(&run).into_iter().map(|e| e.1).collect::<Vec<_>>(),
        [strings(&["team", "apply", "--now"])]
    );
    assert!(state.overlay.is_none());

    // esc: nothing runs.
    preview(&mut state, BUSY);
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(execs(&cancel).is_empty());
    assert!(state.overlay.is_none());
}

#[test]
fn apply_team_without_busy_agents_has_no_apply_now() {
    let mut state = state();
    preview(&mut state, IDLE);
    let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
        panic!("confirmation expected");
    };
    assert_eq!(
        confirm.detail,
        "Restart: worker-1 claude → claude:opus@high"
    );
    let (text, _, now) = render_text(&state);
    assert!(!text.contains("apply now"), "{text}");
    assert_eq!(now, Rect::default());
    // n does nothing here.
    let n = state.handle_input_bytes(b"n");
    assert!(execs(&n).is_empty());
    assert!(state.overlay.is_some());
}

#[test]
fn apply_team_with_nothing_to_change_only_says_so() {
    let mut state = state();
    preview(
        &mut state,
        r#"{"changes": false, "later": [], "lines": ["Nothing to change: the team matches jonggrang.yaml"]}"#,
    );
    assert!(state.overlay.is_none());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "Apply team config");
    assert!(
        notice.body.starts_with("Nothing to change"),
        "{}",
        notice.body
    );
}
