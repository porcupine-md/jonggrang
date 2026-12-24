use super::*;

fn agent(pane: &str, tab: &str, status: AgentStatus) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane.into(),
        workspace_id: "ws_1".into(),
        tab_id: tab.into(),
        name: Some(pane.into()),
        display_agent: None,
        agent: None,
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
    }
}

fn tab(number: usize, label: &str) -> ClientShellTab {
    ClientShellTab {
        tab_id: format!("tab_{number}"),
        workspace_id: "ws_1".into(),
        number,
        label: label.into(),
        custom_label: true,
        zoomed: false,
        focused: number == 1,
        agent_status: AgentStatus::Unknown,
    }
}

/// Tabs: 1 "lead" (idle agent), 2 "worker-1" (working + blocked agents),
/// 3 "worker-2" (working agent), 4 "shell" (no agent).
fn team_snapshot() -> ClientShellSnapshot {
    let mut snapshot = snapshot();
    snapshot.tabs = vec![
        tab(1, "lead"),
        tab(2, "worker-1"),
        tab(3, "worker-2"),
        tab(4, "shell"),
    ];
    snapshot.agents = vec![
        agent("pane_1", "tab_1", AgentStatus::Idle),
        agent("pane_2", "tab_2", AgentStatus::Working),
        agent("pane_3", "tab_2", AgentStatus::Blocked),
        agent("pane_4", "tab_3", AgentStatus::Working),
    ];
    snapshot
}

fn tab_texts(config: ClientShellConfig, width: u16) -> Vec<(String, String)> {
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(team_snapshot()));
    state.set_pane_surface(surface());
    let frame = state.compose(width, 20).expect("tab bar");
    let texts = state
        .hits
        .tabs
        .iter()
        .map(|(rect, id)| {
            let text = (rect.x..rect.right())
                .map(|x| {
                    frame.cells[(rect.y * frame.width + x) as usize]
                        .symbol
                        .as_str()
                })
                .collect::<String>();
            (id.clone(), text)
        })
        .collect();
    texts
}

fn text_of<'a>(texts: &'a [(String, String)], id: &str) -> &'a str {
    &texts
        .iter()
        .find(|(tab, _)| tab == id)
        .unwrap_or_else(|| panic!("{id} not drawn: {texts:?}"))
        .1
}

#[test]
fn each_agent_tab_shows_the_badge_of_its_most_urgent_agent() {
    let texts = tab_texts(ClientShellConfig::from_config(&Config::default()), 160);
    assert!(text_of(&texts, "tab_1").contains("○ lead"), "{texts:?}");
    // Working + blocked: the blocked (needs attention) one wins.
    assert!(text_of(&texts, "tab_2").contains("! worker-1"), "{texts:?}");
    assert!(text_of(&texts, "tab_3").contains("● worker-2"), "{texts:?}");
    let shell = text_of(&texts, "tab_4");
    assert!(shell.contains("shell"), "{texts:?}");
    assert!(!shell.contains(['●', '!', '○', '✓']), "{texts:?}");
}

#[test]
fn attention_badge_uses_the_attention_colour() {
    let config = ClientShellConfig::from_config(&Config::default());
    let red = config.palette.red;
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(team_snapshot()));
    state.set_pane_surface(surface());
    let frame = state.compose(160, 20).expect("tab bar");
    let (rect, _) = state
        .hits
        .tabs
        .iter()
        .find(|(_, id)| id == "tab_2")
        .cloned()
        .expect("tab_2");
    let cell = (rect.x..rect.right())
        .map(|x| &frame.cells[(rect.y * frame.width + x) as usize])
        .find(|cell| cell.symbol == "!")
        .expect("badge cell");
    assert_eq!(cell.fg, crate::protocol::color_to_u32(red));
}

#[test]
fn tab_badges_off_shows_plain_labels() {
    let mut config = Config::default();
    config.ui.tab_badges = false;
    let texts = tab_texts(ClientShellConfig::from_config(&config), 160);
    for (_, text) in &texts {
        assert!(!text.contains(['●', '!', '○', '✓']), "{texts:?}");
    }
    assert!(text_of(&texts, "tab_2").contains("worker-1"));
}

#[test]
fn narrow_tab_bar_keeps_the_badge_and_cuts_the_name() {
    let mut snapshot = team_snapshot();
    snapshot.tabs[1].label = format!("a-very-long-worker-name{}", "-x".repeat(60));
    snapshot.tabs[1].focused = true;
    snapshot.tabs[0].focused = false;
    snapshot.focused_tab_id = Some("tab_2".into());
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());
    let frame = state.compose(80, 20).expect("narrow tab bar");
    let (rect, _) = state
        .hits
        .tabs
        .iter()
        .find(|(_, id)| id == "tab_2")
        .cloned()
        .expect("focused tab is drawn");
    let text = (rect.x..rect.right())
        .map(|x| {
            frame.cells[(rect.y * frame.width + x) as usize]
                .symbol
                .as_str()
        })
        .collect::<String>();
    let row = (0..frame.width)
        .map(|x| {
            frame.cells[(rect.y * frame.width + x) as usize]
                .symbol
                .as_str()
        })
        .collect::<String>();
    assert!(text.contains("! a-very"), "{text:?} in {row:?}");
    assert!(text.contains('…'), "{text:?}");
}
