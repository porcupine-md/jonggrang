//! Space right-click menu "Reset layout…": the plan of
//! `jonggrang layout reset --dry-run` in a centered confirmation, then the
//! reset itself, both through `jonggrang.exec` on the server.

use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};

/// `ws_1` (panes in /repo); with `project`, the server said /repo is a
/// jonggrang project.
fn state(project: bool) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    if project {
        let id = state.active_endpoint_id.clone();
        state
            .jonggrang_servers
            .entry(id)
            .or_default()
            .roots
            .insert("/repo".into(), Some("/repo".into()));
    }
    state
}

fn labels(state: &mut ClientShellState) -> Vec<String> {
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => {
            menu.items().iter().map(|i| i.label.to_string()).collect()
        }
        _ => panic!("workspace context menu"),
    }
}

/// `jonggrang.exec` requests in `outcome`: (request id, root, args).
fn execs(outcome: &ClientShellInput) -> Vec<(String, String, Vec<String>)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(p) => {
                    Some((request.id.clone(), p.root.clone(), p.args.clone()))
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

/// Click "Reset layout…" and let the server answer the preview with `stdout`.
fn preview(state: &mut ClientShellState, stdout: &str) {
    let all = labels(state);
    let index = all.iter().position(|l| l == "Reset layout…").expect("item");
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    let sent = execs(&outcome);
    assert_eq!(
        sent.iter()
            .map(|s| (s.1.clone(), s.2.clone()))
            .collect::<Vec<_>>(),
        vec![(
            "/repo".to_owned(),
            strings(&["--json", "layout", "reset", "--dry-run"])
        )]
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

const PLAN: &str = r#"{"dry_run": true, "changes": true, "plan": {},
  "lines": ["Compact: off", "Reopen: files, git", "Move: worker-1 team → worker-1",
            "Keep: shell w1:p9 in notes"], "errors": []}"#;

#[test]
fn space_menu_offers_reset_layout_only_for_a_jonggrang_team() {
    assert!(!labels(&mut state(false)).contains(&"Reset layout…".to_owned()));
    let all = labels(&mut state(true));
    let at = all.iter().position(|l| l == "Reset layout…").expect("item");
    assert_eq!(
        all.get(at + 1..at + 5),
        Some(
            &[
                "Apply team config…".to_owned(),
                "Restart agents…".to_owned(),
                "Move to session…".to_owned(),
                "Sessions…".to_owned()
            ][..]
        )
    );
}

#[test]
fn reset_layout_confirms_the_plan_then_runs_the_reset() {
    let mut state = state(true);
    preview(&mut state, PLAN);
    let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
        panic!("confirmation expected: {:?}", state.overlay);
    };
    assert_eq!(confirm.title, "Reset layout?");
    assert_eq!(
        confirm.detail.lines().collect::<Vec<_>>(),
        [
            "Compact: off",
            "Reopen: files, git",
            "Move: worker-1 team → worker-1",
            "Keep: shell w1:p9 in notes"
        ]
    );
    // Drawn centered, every line and the [reset] button.
    let mut buffer = Buffer::empty(Rect::new(0, 0, 100, 30));
    let snapshot = state.snapshot.as_deref().unwrap();
    let drawn = render::render_client_overlay(
        &mut buffer,
        state.overlay.as_ref().unwrap(),
        snapshot,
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
    let all = text.join("\n");
    for want in [
        "Reset layout?",
        "Reopen: files, git",
        "Keep: shell w1:p9 in notes",
        "↵ reset",
        "esc cancel",
    ] {
        assert!(all.contains(want), "{want:?} missing in\n{all}");
    }
    assert_eq!(drawn.area.x + drawn.area.width / 2, 50, "centered");

    // Esc cancels: nothing runs.
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(execs(&cancel).is_empty());
    assert!(state.overlay.is_none());

    preview(&mut state, PLAN);
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        execs(&confirm)
            .into_iter()
            .map(|e| (e.1, e.2))
            .collect::<Vec<_>>(),
        vec![("/repo".to_owned(), strings(&["layout", "reset"]))]
    );
}

#[test]
fn reset_layout_with_nothing_to_change_only_says_so() {
    let mut state = state(true);
    preview(
        &mut state,
        r#"{"changes": false, "lines": ["Nothing to change: the workspace matches jonggrang.yaml"]}"#,
    );
    assert!(state.overlay.is_none());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "Reset layout");
    assert!(
        notice.body.starts_with("Nothing to change"),
        "{}",
        notice.body
    );
}

#[test]
fn reset_layout_preview_parses_the_plan() {
    use super::super::jonggrang::parse_preview;
    assert_eq!(
        parse_preview(PLAN).map(|(c, l)| (c, l.len())),
        Some((true, 4))
    );
    assert_eq!(parse_preview("not json"), None);
}
