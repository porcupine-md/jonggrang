//! "Sessions…": the session list overlay (status, jump, stop, remove).

use super::*;
use crate::api::schema::{
    Method, ResponseResult, SessionEntryInfo, SessionJobOutcome, SessionProjectInfo,
};
use crossterm::event::{MouseButton, MouseEventKind};

fn state_with(snap: ClientShellSnapshot) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    state
}

fn entry(name: &str, running: bool, current: bool) -> SessionEntryInfo {
    SessionEntryInfo {
        name: name.into(),
        default: name == "default",
        running,
        current,
        workspaces: running.then_some(2),
        panes: running.then_some(5),
        projects: Vec::new(),
    }
}

/// A fake server's session list: `default` (stopped), `team` (current, a
/// jonggrang project), `spare` (running) and `old` (stopped).
fn fake_sessions() -> Vec<SessionEntryInfo> {
    let mut team = entry("team", true, true);
    team.projects.push(SessionProjectInfo {
        root: "/work/proj".into(),
        agents_live: Some(3),
        tasks_done: Some(4),
        tasks_total: Some(9),
    });
    vec![
        entry("default", false, false),
        team,
        entry("spare", true, false),
        entry("old", false, false),
    ]
}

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

fn answer(
    state: &mut ClientShellState,
    request_id: &str,
    result: Result<ResponseResult, ClientShellEndpointError>,
) {
    state.handle_endpoint_result("boot-1", request_id, result);
}

fn tick(state: &mut ClientShellState) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(5),
        &mut outcome,
    );
    outcome
}

/// Answer the request `id` started with a job, poll it, and hand back
/// `outcome` as its result.
fn finish_job(state: &mut ClientShellState, id: &str, outcome: SessionJobOutcome) {
    answer(
        state,
        id,
        Ok(ResponseResult::SessionJobStarted { job: "s-1".into() }),
    );
    let poll = requests(&tick(state));
    let [(poll_id, Method::SessionJobResult(params))] = poll.as_slice() else {
        panic!("one session.job.result poll expected: {poll:?}");
    };
    assert_eq!(params.job, "s-1");
    answer(
        state,
        poll_id,
        Ok(ResponseResult::SessionJobResult {
            job: "s-1".into(),
            outcome: Some(outcome),
        }),
    );
}

fn listed(sessions: Vec<SessionEntryInfo>) -> SessionJobOutcome {
    SessionJobOutcome {
        success: true,
        error: None,
        sessions,
        stopping_current: false,
    }
}

/// Open the overlay with its key and load the fake list.
fn open_loaded(state: &mut ClientShellState) {
    let mut outcome = ClientShellInput::default();
    state.open_sessions_overlay(&mut outcome);
    let sent = requests(&outcome);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected: {sent:?}");
    };
    finish_job(state, id, listed(fake_sessions()));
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

fn highlight(state: &mut ClientShellState, name: &str) {
    let index = labels(state)
        .iter()
        .position(|label| label.contains(&format!(" {name}")))
        .unwrap_or_else(|| panic!("{name} not listed"));
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_mut() else {
        panic!("menu");
    };
    menu.highlighted = index;
}

fn confirm_title(state: &ClientShellState) -> Option<String> {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ConfirmClose(confirm)) => Some(confirm.title.clone()),
        _ => None,
    }
}

fn notice(state: &ClientShellState) -> String {
    state
        .visible_endpoint_notice
        .as_ref()
        .map(|notice| notice.body.clone())
        .unwrap_or_default()
}

#[test]
fn every_space_menu_offers_sessions() {
    let mut state = state_with(snapshot());
    state.open_workspace_context_menu("ws_1".into(), 3, 2);
    let items = labels(&state);
    assert_eq!(
        items.last().map(String::as_str),
        Some("Sessions…"),
        "{items:?}"
    );
    let index = items.len() - 1;
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Sessions { .. },
            ..
        }))
    ));
    // Not at the click: centered like the list opened by its key.
    state.compose(80, 24).unwrap();
    assert_centered(menu_frame(&state), 80, 24);
    assert!(matches!(
        requests(&outcome).as_slice(),
        [(_, Method::SessionList(_))]
    ));
}

#[test]
fn the_launcher_menu_and_the_key_open_sessions() {
    let snap = snapshot();
    let items = super::super::global_menu::global_menu_items(&snap);
    assert!(items.iter().any(|(label, _)| *label == "sessions…"));
    let mut state = state_with(snap);
    let outcome = state.handle_input_bytes(b"\x02S");
    assert!(
        matches!(
            state.overlay,
            Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                target: ClientContextMenuTarget::Sessions { .. },
                ..
            }))
        ),
        "prefix+shift+s opens the session list"
    );
    assert!(matches!(
        requests(&outcome).as_slice(),
        [(_, Method::SessionList(_))]
    ));
}

#[test]
fn rows_render_status_counts_and_the_jonggrang_team() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    let rows = labels(&state);
    assert_eq!(rows[0].trim(), "○ default · stopped");
    assert_eq!(
        rows[1].trim(),
        "● team (current) · 2 spaces · 5 panes · /work/proj: 3 agents, 4/9 tasks"
    );
    assert!(rows[2].contains("● spare"));
    assert!(rows[3].contains("○ old · stopped"));
    assert!(rows.iter().any(|row| row.trim() == "Refresh"));
    assert!(rows.last().is_some_and(|row| row.contains("s stop")));
    // The highlight starts on the current session.
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            highlighted: 1,
            ..
        }))
    ));

    // The list renders inside the overlay frame.
    let mut buffer = Buffer::empty(Rect::new(0, 0, 120, 20));
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu");
    };
    let render =
        render::render_context_menu(&mut buffer, menu, &state.config.palette).expect("rendered");
    assert_eq!(render.menu_rows.len(), rows.len());
    let line: String = (0..120)
        .map(|x| buffer[(x, render.menu_rows[1].0.y)].symbol().to_owned())
        .collect();
    assert!(line.contains("team (current)"), "{line}");
}

#[test]
fn enter_jumps_to_the_highlighted_session() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    highlight(&mut state, "spare");
    let outcome = state.handle_input_bytes(b"\r");
    assert_eq!(outcome.session_switch.as_deref(), Some("spare"));
    assert!(state.overlay.is_none());
    assert!(
        requests(&outcome).is_empty(),
        "a jump sends no server request"
    );

    // The current session is not jumped to.
    open_loaded(&mut state);
    highlight(&mut state, "team");
    let outcome = state.handle_input_bytes(b"\r");
    assert_eq!(outcome.session_switch, None);
    assert!(notice(&state).contains("already in session team"));
}

#[test]
fn a_clicked_row_offers_its_actions() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(3, &mut outcome);
    assert_eq!(
        labels(&state)
            .iter()
            .map(|label| label.trim().to_owned())
            .collect::<Vec<_>>(),
        vec!["Jump to old", "Remove old…", "‹ Back"]
    );
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(0, &mut outcome);
    assert_eq!(outcome.session_switch.as_deref(), Some("old"));
}

#[test]
fn stop_confirms_once_and_asks_twice_for_the_current_session() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    highlight(&mut state, "spare");
    state.handle_input_bytes(b"s");
    assert_eq!(
        confirm_title(&state).as_deref(),
        Some("Stop session spare?")
    );
    let confirm = state.handle_input_bytes(b"\r");
    let sent = requests(&confirm);
    let stop = sent
        .iter()
        .find_map(|(id, method)| match method {
            Method::SessionStop(params) => Some((id.clone(), params.name.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("session.stop expected: {sent:?}"));
    assert_eq!(stop.1, "spare");
    let mut after = fake_sessions();
    after[2].running = false;
    finish_job(&mut state, &stop.0, listed(after));
    assert!(notice(&state).contains("Stopped session spare"));
    assert!(labels(&state)[2].contains("○ spare · stopped"));

    // The current session: two confirmations, then a clean detach.
    open_loaded(&mut state);
    highlight(&mut state, "team");
    state.handle_input_bytes(b"s");
    assert_eq!(
        confirm_title(&state).as_deref(),
        Some("Stop session team? You are in it.")
    );
    let first = state.handle_input_bytes(b"\r");
    assert!(
        !requests(&first)
            .iter()
            .any(|(_, method)| matches!(method, Method::SessionStop(_))),
        "the first yes only asks again"
    );
    assert_eq!(confirm_title(&state).as_deref(), Some("Really stop team?"));
    let second = state.handle_input_bytes(b"\r");
    let stop_id = requests(&second)
        .into_iter()
        .find_map(|(id, method)| matches!(method, Method::SessionStop(_)).then_some(id))
        .expect("session.stop after the second yes");
    finish_job(
        &mut state,
        &stop_id,
        SessionJobOutcome {
            stopping_current: true,
            ..listed(fake_sessions())
        },
    );
    assert!(state.overlay.is_none());
    assert!(tick(&mut state).detach, "the client detaches cleanly");
}

#[test]
fn esc_on_a_session_confirmation_goes_back_to_the_list() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    highlight(&mut state, "spare");
    state.handle_input_bytes(b"s");
    assert!(confirm_title(&state).is_some());
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(!requests(&cancel)
        .iter()
        .any(|(_, method)| matches!(method, Method::SessionStop(_))));
    assert!(labels(&state).iter().any(|label| label.contains("spare")));
}

#[test]
fn delete_confirms_and_refuses_running_and_default_sessions() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    highlight(&mut state, "spare");
    let refused = state.handle_input_bytes(b"d");
    assert!(confirm_title(&state).is_none());
    assert!(requests(&refused).is_empty());
    assert!(notice(&state).contains("spare is running; stop it before removing it"));

    open_loaded(&mut state);
    highlight(&mut state, "default");
    state.handle_input_bytes(b"d");
    assert!(confirm_title(&state).is_none());
    assert!(notice(&state).contains("default session cannot be removed"));

    open_loaded(&mut state);
    highlight(&mut state, "old");
    state.handle_input_bytes(b"d");
    assert_eq!(
        confirm_title(&state).as_deref(),
        Some("Remove session old?")
    );
    let confirm = state.handle_input_bytes(b"\r");
    let (id, name) = requests(&confirm)
        .into_iter()
        .find_map(|(id, method)| match method {
            Method::SessionDelete(params) => Some((id, params.name)),
            _ => None,
        })
        .expect("session.delete");
    assert_eq!(name, "old");
    // The server refused after all: its error shows as a notice.
    finish_job(
        &mut state,
        &id,
        SessionJobOutcome {
            success: false,
            error: Some("session old is running; stop it before deleting".into()),
            ..listed(fake_sessions())
        },
    );
    assert!(notice(&state).contains("stop it before deleting"));
}

#[test]
fn refresh_relists_and_errors_show_in_the_list() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    let refresh = state.handle_input_bytes(b"r");
    let sent = requests(&refresh);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected: {sent:?}");
    };
    assert!(labels(&state)
        .iter()
        .any(|label| label.trim() == "Refreshing…"));
    answer(
        &mut state,
        id,
        Err(ClientShellEndpointError {
            code: Some("session_busy".into()),
            message: "too many session requests are running".into(),
        }),
    );
    assert!(labels(&state)
        .iter()
        .any(|label| label.contains("⚠ too many session requests")));
    state.handle_input_bytes(b"\x1b");
    assert!(state.overlay.is_none());
}

#[test]
fn queued_session_upgrade_notice_shows_once_on_the_first_snapshot() {
    crate::client::startup_notice::set("Session upgraded", "v0.9.4 → v0.9.5, panes kept");
    let state = state_with(snapshot());
    assert_eq!(notice(&state), "v0.9.4 → v0.9.5, panes kept");
    assert_eq!(
        state
            .visible_endpoint_notice
            .as_ref()
            .map(|notice| notice.title.as_str()),
        Some("Session upgraded")
    );
    assert!(crate::client::startup_notice::take().is_none());
}

/// The rendered menu's frame, from its row hit boxes.
fn menu_frame(state: &ClientShellState) -> Rect {
    let rows = &state.hits.context_menu_rows;
    let (first, last) = (rows.first().expect("rows").0, rows.last().expect("rows").0);
    Rect::new(
        first.x - 1,
        first.y - 1,
        first.width + 2,
        last.bottom() - first.y + 2,
    )
}

fn assert_centered(frame: Rect, width: u16, height: u16) {
    let (left, right) = (frame.x, width - frame.right());
    let (top, bottom) = (frame.y, height - frame.bottom());
    assert!(
        left.abs_diff(right) <= 1,
        "{frame:?} not centered in {width}"
    );
    assert!(
        top.abs_diff(bottom) <= 1,
        "{frame:?} not centered in {height}"
    );
}

#[test]
fn the_list_and_its_row_actions_open_centered() {
    for (width, height) in [(80, 24), (200, 50)] {
        let mut state = state_with(snapshot());
        open_loaded(&mut state);
        state.compose(width, height).unwrap();
        assert_centered(menu_frame(&state), width, height);

        // A click on a centered row hits that row.
        let spare = state.hits.context_menu_rows[2].0;
        state.handle_raw_events(vec![crate::raw_input::RawInputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: spare.x + 2,
            row: spare.y,
            modifiers: KeyModifiers::empty(),
        })]);
        assert_eq!(
            labels(&state)
                .iter()
                .map(|label| label.trim().to_owned())
                .collect::<Vec<_>>(),
            vec!["Jump to spare", "Stop spare…", "‹ Back"]
        );
        state.compose(width, height).unwrap();
        assert_centered(menu_frame(&state), width, height);
    }
}

#[test]
fn the_list_recenters_on_resize_and_when_rows_arrive() {
    let mut state = state_with(snapshot());
    let mut outcome = ClientShellInput::default();
    state.open_sessions_overlay(&mut outcome);
    state.compose(80, 24).unwrap();
    assert_centered(menu_frame(&state), 80, 24);
    let sent = requests(&outcome);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected");
    };
    let id = id.clone();
    finish_job(&mut state, &id, listed(fake_sessions()));
    state.compose(80, 24).unwrap();
    assert_centered(menu_frame(&state), 80, 24);
    state.compose(120, 40).unwrap();
    assert_centered(menu_frame(&state), 120, 40);
    // A terminal narrower than the list: clamped to the screen.
    state.compose(30, 8).unwrap();
    let frame = menu_frame(&state);
    assert!(frame.right() <= 30 && frame.bottom() <= 8, "{frame:?}");
}
