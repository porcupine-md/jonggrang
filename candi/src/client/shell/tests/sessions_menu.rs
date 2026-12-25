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
        teams: Vec::new(),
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

/// The item index of session `name`, unfolding the stopped sessions if needed.
fn item_of(state: &mut ClientShellState, name: &str) -> usize {
    let find = |state: &ClientShellState| {
        let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
            panic!("menu");
        };
        let ClientContextMenuTarget::Sessions { view } = &menu.target else {
            panic!("session list");
        };
        menu.items().iter().position(|item| {
            matches!(item.action, ClientContextMenuAction::SessionRow(index)
                if view.rows[index].name == name)
        })
    };
    if let Some(index) = find(state) {
        return index;
    }
    state.handle_input_bytes(b"\t");
    find(state).unwrap_or_else(|| panic!("{name} not listed"))
}

fn highlight(state: &mut ClientShellState, name: &str) {
    let index = item_of(state, name);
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
    assert_centered(menu_frame(&mut state, 80, 24), 80, 24);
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

/// The dialog rendered alone on a `width`×`height` screen: its frame and its lines.
fn rendered(state: &ClientShellState, width: u16, height: u16) -> (Drawn, Vec<String>) {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu");
    };
    let render =
        render::render_context_menu(&mut buffer, menu, &state.config.palette).expect("rendered");
    let lines = (render.area.y..render.area.bottom())
        .map(|y| {
            (render.area.x..render.area.right())
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect()
        })
        .collect();
    (
        Drawn {
            area: render.area,
            menu_rows: render.menu_rows,
        },
        lines,
    )
}

/// What [`rendered`] drew: the frame and the hit rows.
struct Drawn {
    area: Rect,
    menu_rows: Vec<(Rect, usize)>,
}

fn project(root: &str, agents: u32, done: u32, total: u32) -> SessionProjectInfo {
    SessionProjectInfo {
        root: root.into(),
        agents_live: Some(agents),
        tasks_done: Some(done),
        tasks_total: Some(total),
    }
}

/// Two teams in the shared `default` session: the team column names both,
/// like `jonggrang attach`'s picker, then the summed counts.
#[test]
fn team_column_names_every_team_in_a_shared_session() {
    let mut shared = entry("default", true, false);
    shared.teams = vec!["docs-site".into(), "demo-app".into()];
    shared.projects = vec![
        project("/w/docs-site", 2, 0, 0),
        project("/w/demo-app", 2, 0, 0),
    ];
    assert_eq!(
        crate::client::shell::sessions::team_cell(&shared),
        "docs-site, demo-app 4 ag 0/0"
    );
    use crate::client::shell::sessions::{session_row_label, SessionColumns, SessionsView};
    let columns = SessionColumns::of(&SessionsView {
        rows: vec![shared.clone()],
        ..SessionsView::default()
    });
    let row = session_row_label(&shared, columns);
    assert!(
        row.trim_end().ends_with("docs-site, demo-app 4 ag 0/0"),
        "{row:?}"
    );

    // Teams but no project status yet: the names alone.
    let mut names_only = shared.clone();
    names_only.projects.clear();
    assert_eq!(
        crate::client::shell::sessions::team_cell(&names_only),
        "docs-site, demo-app"
    );

    // Many teams: the names end in "…" and the counts stay readable.
    let mut many = shared.clone();
    many.teams = (1..=8).map(|i| format!("project-{i}")).collect();
    let cell = crate::client::shell::sessions::team_cell(&many);
    assert!(cell.starts_with("project-1, project-2"), "{cell:?}");
    assert!(cell.contains('…'), "{cell:?}");
    assert!(cell.ends_with(" 4 ag 0/0"), "{cell:?}");

    // A stopped session: blank.
    let mut stopped = shared;
    stopped.running = false;
    assert_eq!(crate::client::shell::sessions::team_cell(&stopped), "");
}

#[test]
fn rows_render_as_aligned_columns_with_the_team() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    let rows = labels(&state);
    // Running first, the current one on top; stopped ones folded.
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[0].starts_with(" ● team ◂ here"), "{rows:?}");
    assert!(rows[0].trim_end().ends_with("3 ag 4/9"), "{rows:?}");
    assert!(rows[1].starts_with(" ● spare"), "{rows:?}");
    assert!(rows[1].trim_end().ends_with('—'), "{rows:?}");
    assert_eq!(rows[2].trim(), "○ 2 stopped…  (tab: show)");
    // The highlight starts on the current session.
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            highlighted: 0,
            ..
        }))
    ));

    let (render, lines) = rendered(&state, 120, 30);
    assert_eq!(render.menu_rows.len(), rows.len());
    assert!(lines[0].contains(" Sessions "), "{lines:?}");
    let header = &lines[1];
    let team_row = &lines[2];
    let spare_row = &lines[3];
    // Every column lines up under its header.
    for column in ["spaces", "panes"] {
        let end = header.find(column).expect(column) + column.len();
        let cell = |line: &str| line.chars().nth(header[..end].chars().count() - 1);
        assert_eq!(
            cell(team_row),
            Some(if column == "spaces" { '2' } else { '5' })
        );
        assert_eq!(
            cell(spare_row),
            Some(if column == "spaces" { '2' } else { '5' })
        );
    }
    let team_at = header.find("team").expect("team column");
    assert_eq!(
        team_row.chars().nth(header[..team_at].chars().count()),
        Some('3'),
        "{team_row}"
    );
    // The header is not a hit target: the first row is the team session.
    assert_eq!(render.menu_rows[0].0.y, render.area.y + 2);
    assert!(lines
        .iter()
        .any(|line| line.contains("/work/proj · 3 agents · 4/9 tasks")));
    assert!(lines.iter().any(|line| line.contains("r refresh")));
}

#[test]
fn stopped_sessions_fold_and_tab_unfolds_them() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    state.handle_input_bytes(b"\t");
    let rows = labels(&state);
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(rows[2].trim(), "○ 2 stopped ▾  (tab: hide)");
    assert!(rows[3].starts_with(" ○ default"), "{rows:?}");
    assert!(rows[4].starts_with(" ○ old"), "{rows:?}");

    // Remembered when the list opens again.
    state.handle_input_bytes(b"\x1b");
    open_loaded(&mut state);
    assert_eq!(labels(&state).len(), 5);

    // Enter on the fold row hides them again; the highlight stays on it.
    highlight(&mut state, "old");
    state.handle_input_bytes(b"\t");
    assert_eq!(labels(&state).len(), 3);
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu");
    };
    assert_eq!(menu.highlighted, 2);
    state.handle_input_bytes(b"\r");
    assert_eq!(labels(&state).len(), 5);

    // No stopped sessions: no fold row.
    let mut state = state_with(snapshot());
    let mut outcome = ClientShellInput::default();
    state.open_sessions_overlay(&mut outcome);
    let sent = requests(&outcome);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected");
    };
    let id = id.clone();
    let running = fake_sessions()
        .into_iter()
        .filter(|row| row.running)
        .collect();
    finish_job(&mut state, &id, listed(running));
    assert!(labels(&state)
        .iter()
        .all(|label| !label.contains("stopped")));
}

#[test]
fn the_detail_line_follows_the_highlight() {
    let mut state = state_with(snapshot());
    open_loaded(&mut state);
    let detail = |state: &ClientShellState| {
        let (_, lines) = rendered(state, 120, 30);
        lines[lines.len() - 3].clone()
    };
    assert!(detail(&state).contains("/work/proj · 3 agents · 4/9 tasks"));
    state.handle_input_bytes(b"j");
    assert!(
        detail(&state).contains("no jonggrang project"),
        "{}",
        detail(&state)
    );
    highlight(&mut state, "old");
    assert!(
        detail(&state).contains("old · stopped"),
        "{}",
        detail(&state)
    );

    let home = std::path::Path::new("/home/me");
    assert_eq!(
        super::super::sessions::shorten_home("/home/me/KOKO/x", home),
        "~/KOKO/x"
    );
    assert_eq!(
        super::super::sessions::shorten_home("/home/meow", home),
        "/home/meow"
    );
    let cut = super::super::sessions::truncate_middle("/very/long/path/to/project", 12);
    assert_eq!(cut, "/very/…oject");
}

#[test]
fn a_short_terminal_scrolls_the_rows_and_keeps_the_highlight_visible() {
    let mut state = state_with(snapshot());
    let mut outcome = ClientShellInput::default();
    state.open_sessions_overlay(&mut outcome);
    let sent = requests(&outcome);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected");
    };
    let id = id.clone();
    let many = (0..12)
        .map(|n| entry(&format!("s{n:02}"), true, n == 0))
        .collect();
    finish_job(&mut state, &id, listed(many));
    let (render, lines) = rendered(&state, 80, 12);
    assert_eq!(render.area.height, 12);
    assert_eq!(render.menu_rows.len(), 6, "{lines:?}");
    assert!(lines.last().is_some_and(|line| line.starts_with('└')));
    for _ in 0..9 {
        state.handle_input_bytes(b"j");
    }
    let (render, lines) = rendered(&state, 80, 12);
    assert_eq!(render.menu_rows.last().map(|(_, index)| *index), Some(9));
    assert_eq!(render.menu_rows.first().map(|(_, index)| *index), Some(4));
    // Header, detail and hint stay in place.
    assert!(lines[1].contains("session"), "{lines:?}");
    assert!(lines[lines.len() - 3].contains("no jonggrang project"));
    assert!(lines[lines.len() - 2].contains("esc"));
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
    let old = item_of(&mut state, "old");
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(old, &mut outcome);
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
    assert!(labels(&state)
        .iter()
        .any(|label| label.trim() == "○ 3 stopped…  (tab: show)"));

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
    let (_, lines) = rendered(&state, 120, 30);
    assert!(
        lines.iter().any(|line| line.contains("refreshing…")),
        "{lines:?}"
    );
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

/// The menu's frame as composed for a `width`×`height` terminal.
fn menu_frame(state: &mut ClientShellState, width: u16, height: u16) -> Rect {
    state.compose(width, height).unwrap();
    rendered(state, width, height).0.area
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
        assert_centered(menu_frame(&mut state, width, height), width, height);

        // A click on a centered row hits that row.
        let spare_item = item_of(&mut state, "spare");
        let spare = state
            .hits
            .context_menu_rows
            .iter()
            .find(|(_, index)| *index == spare_item)
            .expect("spare row")
            .0;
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
        assert_centered(menu_frame(&mut state, width, height), width, height);
    }
}

#[test]
fn the_list_recenters_on_resize_and_when_rows_arrive() {
    let mut state = state_with(snapshot());
    let mut outcome = ClientShellInput::default();
    state.open_sessions_overlay(&mut outcome);
    assert_centered(menu_frame(&mut state, 80, 24), 80, 24);
    let sent = requests(&outcome);
    let [(id, Method::SessionList(_))] = sent.as_slice() else {
        panic!("session.list expected");
    };
    let id = id.clone();
    finish_job(&mut state, &id, listed(fake_sessions()));
    assert_centered(menu_frame(&mut state, 80, 24), 80, 24);
    assert_centered(menu_frame(&mut state, 120, 40), 120, 40);
    // A terminal narrower than the list: clamped to the screen.
    let frame = menu_frame(&mut state, 30, 8);
    assert!(frame.right() <= 30 && frame.bottom() <= 8, "{frame:?}");
}
