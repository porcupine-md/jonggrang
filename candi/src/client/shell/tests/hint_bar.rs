use super::*;

fn agent(pane_id: &str, status: AgentStatus, seq: u64) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some(format!("agent-{pane_id}")),
        display_agent: None,
        agent: Some("claude".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: seq,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
    }
}

fn agents_snapshot() -> ClientShellSnapshot {
    let mut snapshot = snapshot();
    snapshot.agents = vec![
        agent("pane_1", AgentStatus::Working, 1),
        agent("pane_2", AgentStatus::Idle, 2),
        agent("pane_3", AgentStatus::Blocked, 3),
    ];
    snapshot.agents[1].title = Some("worker-1 · claude · t1 Todo store".into());
    snapshot
}

#[test]
fn hint_bar_reserves_the_last_row_with_mode_agents_and_version() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(agents_snapshot()));
    state.set_pane_surface(surface());

    let layout = state.layout(140, 30);
    assert_eq!(layout.hint_bar, Rect::new(0, 29, 140, 1));
    assert_eq!(layout.pane_surface.bottom(), 29);
    assert_eq!(layout.sidebar.bottom(), 29);

    let frame = state.compose(140, 30).expect("normal frame");
    let rows = frame_rows(&frame);
    let bar = &rows[29];
    assert!(
        bar.starts_with(" NORMAL  ctrl+b prefix  ctrl+b ? keys"),
        "{bar}"
    );
    assert!(
        bar.contains("3 agents · 1 working · 1 idle · 1 blocked"),
        "{bar}"
    );
    assert!(bar.contains("1 pane · tab 1/1"), "{bar}");
    assert!(
        bar.trim_end()
            .ends_with(&format!("candi {}", crate::build_info::version())),
        "{bar}"
    );

    assert!(state.handle_input_bytes(&[0x02]).requests.is_empty());
    let frame = state.compose(140, 30).expect("prefix frame");
    let bar = &frame_rows(&frame)[29];
    assert!(
        bar.starts_with(" PREFIX  v split→  - split↓  x close  z zoom"),
        "{bar}"
    );
    assert!(bar.contains("? keys"), "{bar}");
}

#[test]
fn hint_bar_shows_next_blocked_keybind_and_cycles() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    let mut snap = agents_snapshot();
    snap.agents.push(agent("pane_4", AgentStatus::Blocked, 4));
    state.set_snapshot(Box::new(snap.clone()));
    state.set_pane_surface(surface());

    state.handle_input_bytes(&[0x02]);
    let prefix = &frame_rows(&state.compose(220, 30).expect("prefix"))[29];
    assert!(
        prefix.contains("B blocked"),
        "prefix hint bar should offer B blocked: {prefix}"
    );
    // Leave prefix mode before the key sequence under test.
    state.handle_input_bytes(b"\x1b");

    let focus = |state: &mut ClientShellState| {
        state.handle_input_bytes(&[0x02]);
        let outcome = state.handle_input_bytes(b"B");
        outcome
            .actions
            .iter()
            .find_map(|action| match action {
                ClientShellAction::Endpoint { request, .. } => match &request.method {
                    crate::api::schema::Method::PaneFocus(target) => Some(target.pane_id.clone()),
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected pane focus, got {:?}", outcome.actions))
    };
    // Not on a blocked agent: jump to the first blocked pane in panel order.
    assert_eq!(focus(&mut state), "pane_3");
    snap.focused_pane_id = Some("pane_3".into());
    state.set_snapshot(Box::new(snap.clone()));
    assert_eq!(focus(&mut state), "pane_4");
    snap.focused_pane_id = Some("pane_4".into());
    state.set_snapshot(Box::new(snap));
    assert_eq!(focus(&mut state), "pane_3");
}

#[test]
fn hint_bar_never_wraps_and_can_be_disabled() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(agents_snapshot()));
    state.set_pane_surface(surface());
    let frame = state.compose(70, 20).expect("narrow frame");
    let rows = frame_rows(&frame);
    assert!(
        rows[19].starts_with(" NORMAL  ctrl+b prefix"),
        "{}",
        rows[19]
    );
    assert!(!rows[18].contains("NORMAL"));

    // Too narrow for the spelled-out agent summary: the compact form stands in.
    let frame = state.compose(72, 20).expect("compact frame");
    let rows = frame_rows(&frame);
    assert!(rows[19].contains("3 agents ◐1 ○1 ●1"), "{}", rows[19]);
    assert!(!rows[19].contains("working"), "{}", rows[19]);

    // Tiny terminals keep every row for panes.
    assert!(state.layout(80, 5).hint_bar.is_empty());

    let mut config = Config::default();
    config.ui.hint_bar = false;
    let state = ClientShellState::new(ClientShellConfig::from_config(&config));
    let layout = state.layout(140, 30);
    assert!(layout.hint_bar.is_empty());
    assert_eq!(layout.pane_surface.bottom(), 30);
}

#[test]
fn agent_dock_lists_blocked_first_with_two_line_rows() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(agents_snapshot()));
    state.set_pane_surface(surface());
    let snapshot = agents_snapshot();
    assert_eq!(
        render::ordered_agent_pane_ids(&snapshot, crate::config::AgentPanelSortConfig::Spaces),
        ["pane_3", "pane_1", "pane_2"]
    );

    let frame = state.compose(140, 40).expect("frame");
    let rows = frame_rows(&frame);
    let sidebar = rows
        .iter()
        .map(|row| row.chars().take(26).collect::<String>())
        .collect::<Vec<_>>();
    let blocked = sidebar
        .iter()
        .position(|row| row.contains("● agent-pane_3"))
        .unwrap_or_else(|| panic!("blocked agent row: {sidebar:#?}"));
    assert!(
        sidebar[blocked + 1].contains("client-shell"),
        "{sidebar:#?}"
    );
    let working = sidebar
        .iter()
        .position(|row| row.contains("◐ agent-pane_1"))
        .expect("working agent row");
    assert!(working > blocked);
    let idle = sidebar
        .iter()
        .position(|row| row.contains("○ agent-pane_2"))
        .expect("idle agent row");
    assert!(
        sidebar[idle + 1].contains("worker-1 · claude"),
        "{sidebar:#?}"
    );
}
