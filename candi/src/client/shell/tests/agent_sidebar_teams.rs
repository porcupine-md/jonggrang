//! The agents sidebar with two teams in one session (the shared `default`
//! session): each space's agents sit under a header with its team name.

use super::*;

fn agent(pane: &str, workspace: &str, name: &str, seq: u64) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane.into(),
        workspace_id: workspace.into(),
        tab_id: format!("tab_{workspace}"),
        name: Some(name.into()),
        display_agent: None,
        agent: Some("claude".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: seq,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
    }
}

fn space(id: &str, label: &str, number: usize) -> ClientShellWorkspace {
    let mut workspace = snapshot().workspaces[0].clone();
    workspace.workspace_id = id.into();
    workspace.active_tab_id = format!("tab_{id}");
    workspace.label = label.into();
    workspace.number = number;
    workspace.focused = number == 1;
    workspace
}

/// Two jonggrang teams, each with `lead` and `worker-1`. The agents come
/// interleaved, as a priority sort can leave them.
fn two_teams() -> ClientShellSnapshot {
    let mut snap = snapshot();
    snap.workspaces = vec![
        space("ws_a", "jonggrang:docs-site", 1),
        space("ws_b", "jonggrang:demo-app", 2),
    ];
    snap.tabs = ["ws_a", "ws_b"]
        .iter()
        .map(|ws| {
            let mut tab = snap.tabs[0].clone();
            tab.tab_id = format!("tab_{ws}");
            tab.workspace_id = (*ws).into();
            tab
        })
        .collect();
    snap.panes = ["a1", "b1", "a2", "b2"]
        .iter()
        .map(|pane| {
            let mut p = snap.panes[0].clone();
            p.pane_id = (*pane).into();
            p.workspace_id = format!("ws_{}", &pane[..1]);
            p.tab_id = format!("tab_{}", p.workspace_id);
            p.focused = false;
            p
        })
        .collect();
    snap.focused_workspace_id = Some("ws_a".into());
    snap.focused_tab_id = Some("tab_ws_a".into());
    snap.focused_pane_id = Some("a1".into());
    snap.agents = vec![
        agent("a1", "ws_a", "lead", 4),
        agent("b1", "ws_b", "lead", 3),
        agent("a2", "ws_a", "worker-1", 2),
        agent("b2", "ws_b", "worker-1", 1),
    ];
    snap
}

fn state_with(snap: ClientShellSnapshot) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    state
}

/// The agent panel's lines (from its body down), trimmed.
fn panel_lines(state: &mut ClientShellState) -> Vec<String> {
    let frame = state.compose(120, 40).expect("frame");
    let rows = frame_rows(&frame);
    let body = state.hits.agent_body;
    (body.y..body.bottom())
        .map(|y| {
            rows[y as usize]
                .chars()
                .skip(body.x as usize)
                .take(body.width as usize)
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

fn hit_order(state: &ClientShellState) -> Vec<&str> {
    state
        .hits
        .agents
        .iter()
        .map(|(_, pane)| pane.as_str())
        .collect()
}

fn position(lines: &[String], needle: &str) -> usize {
    lines
        .iter()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not in {lines:#?}"))
}

#[test]
fn two_teams_are_grouped_under_their_names() {
    let mut state = state_with(two_teams());
    let lines = panel_lines(&mut state);
    let docs = position(&lines, "─ docs-site ─");
    let demo = position(&lines, "─ demo-app ─");
    assert!(docs < demo, "{lines:#?}");
    // Each team's agents sit under its own header.
    let agent_lines: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains("lead") || line.contains("worker-1"))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(agent_lines.len(), 4, "{lines:#?}");
    assert!(
        agent_lines[..2].iter().all(|&i| docs < i && i < demo),
        "{lines:#?}"
    );
    assert!(agent_lines[2..].iter().all(|&i| i > demo), "{lines:#?}");
    // Clicks and the agent order follow the groups: headers are not targets.
    assert_eq!(hit_order(&state), vec!["a1", "a2", "b1", "b2"]);
}

#[test]
fn agent_order_for_keys_matches_the_grouped_panel() {
    let snap = two_teams();
    for sort in [
        crate::config::AgentPanelSortConfig::Priority,
        crate::config::AgentPanelSortConfig::Spaces,
    ] {
        assert_eq!(
            super::super::agent_sidebar::ordered_agent_pane_ids(&snap, sort),
            vec!["a1", "a2", "b1", "b2"],
            "{sort:?}"
        );
    }
}

#[test]
fn one_team_has_no_header() {
    let mut snap = two_teams();
    snap.agents.retain(|agent| agent.workspace_id == "ws_a");
    let mut state = state_with(snap);
    let lines = panel_lines(&mut state);
    assert!(!lines.iter().any(|line| line.contains('─')), "{lines:#?}");
    assert!(lines[0].contains("lead"), "{lines:#?}");
    assert_eq!(hit_order(&state), vec!["a1", "a2"]);
}

#[test]
fn a_plain_space_shows_its_label() {
    assert_eq!(
        super::super::agent_sidebar::space_header("jonggrang:docs-site"),
        "docs-site"
    );
    assert_eq!(
        super::super::agent_sidebar::space_header("scratch"),
        "scratch"
    );
    assert_eq!(
        super::super::agent_sidebar::space_header("jonggrang:"),
        "jonggrang:"
    );
}
