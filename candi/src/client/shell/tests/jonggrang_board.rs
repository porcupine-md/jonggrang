//! jonggrang integration: "show board" (prefix+a and the pane menu) and the
//! agent items of the pane context menu.

use super::*;
use crate::api::schema::Method;

/// A temp directory holding `.jonggrang/`, removed on drop.
struct Project(std::path::PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "candi-jg-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        Self(dir)
    }

    fn root(&self) -> String {
        self.0.display().to_string()
    }

    fn sub(&self) -> String {
        self.0.join("src").display().to_string()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pane(pane_id: &str, tab_id: &str, cwd: &str) -> ClientShellPane {
    ClientShellPane {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: tab_id.into(),
        label: None,
        title: None,
        cwd: Some(cwd.into()),
        foreground_cwd: Some(cwd.into()),
        focused: false,
        right_click_passthrough: false,
    }
}

fn agent(pane_id: &str, name: &str) -> crate::protocol::ClientShellAgent {
    crate::protocol::ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some(name.into()),
        display_agent: None,
        agent: Some("claude".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
    }
}

/// The focused pane_1 runs agent worker-1 with its cwd in `cwd`.
fn project_snapshot(cwd: &str) -> ClientShellSnapshot {
    let mut snap = snapshot();
    let mut focused = pane("pane_1", "tab_1", cwd);
    focused.focused = true;
    snap.panes = vec![focused];
    snap.agents = vec![agent("pane_1", "worker-1")];
    snap
}

fn state_with(snap: ClientShellSnapshot) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    serve_roots(&mut state);
    state
}

/// A fake server's `jonggrang.root` answer for `cwds`: the nearest ancestor
/// holding `.jonggrang/`, and a binary that is not on its PATH.
fn server_answer(cwds: &[String]) -> crate::api::schema::ResponseResult {
    crate::api::schema::ResponseResult::JonggrangRoot {
        roots: cwds
            .iter()
            .map(|cwd| crate::api::schema::JonggrangRootEntry {
                cwd: cwd.clone(),
                root: std::path::Path::new(cwd)
                    .ancestors()
                    .find(|dir| dir.join(".jonggrang").is_dir())
                    .map(|dir| dir.display().to_string()),
            })
            .collect(),
        exe: Some("/srv/bin/jonggrang".into()),
        exe_on_path: false,
    }
}

/// Fake server: answer every `jonggrang.root` request the next tick sends.
/// Returns the directories asked about.
fn serve_roots(state: &mut ClientShellState) -> Vec<String> {
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    let mut asked = Vec::new();
    for action in outcome.actions {
        if let ClientShellAction::Endpoint { request, .. } = action {
            if let Method::JonggrangRoot(params) = request.method {
                state.handle_endpoint_result(
                    "boot-1",
                    &request.id,
                    Ok(server_answer(&params.cwds)),
                );
                asked.extend(params.cwds);
            }
        }
    }
    asked
}

/// Roots of every pane directory of `snap`, as the server answers them.
fn roots_of(snap: &ClientShellSnapshot) -> super::super::jonggrang::Roots {
    let cwds: Vec<String> = snap
        .panes
        .iter()
        .flat_map(super::super::jonggrang::pane_dirs)
        .map(str::to_owned)
        .collect();
    let crate::api::schema::ResponseResult::JonggrangRoot { roots, .. } = server_answer(&cwds)
    else {
        panic!("roots");
    };
    roots
        .into_iter()
        .map(|entry| (entry.cwd, entry.root))
        .collect()
}

fn endpoint_methods(outcome: &ClientShellInput) -> Vec<Method> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => Some(request.method.clone()),
            _ => None,
        })
        .collect()
}

fn run_jonggrang(outcome: &ClientShellInput) -> Vec<(String, Vec<String>)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                crate::api::schema::Method::JonggrangExec(params) => {
                    Some((params.root.clone(), params.args.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn press_show_board(state: &mut ClientShellState) -> ClientShellInput {
    state.handle_input_bytes(&[0x02]);
    state.handle_input_bytes(b"a")
}

#[test]
fn resolve_board_focuses_an_existing_board_or_creates_one() {
    use super::super::jonggrang::{resolve_board, BoardResolution};
    let project = Project::new("resolve");
    let mut snap = project_snapshot(&project.sub());

    // No board yet: split the given pane, in the project root.
    assert_eq!(
        resolve_board(&snap, "pane_1", &roots_of(&snap)),
        BoardResolution::Create {
            workspace_id: "ws_1".into(),
            target_pane_id: "pane_1".into(),
            root: project.root(),
        }
    );

    // A pane titled "board" by jonggrang, in another tab: focus it.
    let mut titled = pane("pane_9", "tab_2", &project.root());
    titled.title = Some("board".into());
    snap.panes.push(titled);
    assert_eq!(
        resolve_board(&snap, "pane_1", &roots_of(&snap)),
        BoardResolution::Focus {
            pane_id: "pane_9".into()
        }
    );

    // A pane labeled "board" works too; one in the same workspace wins.
    let mut other_ws = pane("pane_7", "tab_3", "/elsewhere");
    other_ws.workspace_id = "ws_2".into();
    other_ws.label = Some("board".into());
    snap.panes.insert(0, other_ws);
    assert_eq!(
        resolve_board(&snap, "pane_1", &roots_of(&snap)),
        BoardResolution::Focus {
            pane_id: "pane_9".into()
        }
    );

    // Outside a project there is nothing to show.
    let outside = project_snapshot("/");
    assert_eq!(
        resolve_board(&outside, "pane_1", &roots_of(&outside)),
        BoardResolution::NotProject
    );
    assert_eq!(
        resolve_board(&snap, "missing", &roots_of(&snap)),
        BoardResolution::NotProject
    );
}

#[test]
fn show_board_key_splits_right_then_labels_and_starts_the_board() {
    let project = Project::new("create");
    let mut state = state_with(project_snapshot(&project.sub()));

    let outcome = press_show_board(&mut state);
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("expected one split request, got {:?}", outcome.actions);
    };
    let Method::PaneSplit(params) = &request.method else {
        panic!("expected pane.split, got {:?}", request.method);
    };
    assert_eq!(params.target_pane_id.as_deref(), Some("pane_1"));
    assert_eq!(params.direction, crate::api::schema::SplitDirection::Right);
    assert_eq!(params.ratio, Some(0.64));
    assert_eq!(params.cwd.as_deref(), Some(project.root().as_str()));
    assert!(params.focus);

    let new_pane: crate::api::schema::PaneInfo = serde_json::from_value(serde_json::json!({
        "pane_id": "pane_5",
        "terminal_id": "term_5",
        "workspace_id": "ws_1",
        "tab_id": "tab_1",
        "focused": true,
        "agent_status": "idle",
        "revision": 1,
    }))
    .unwrap();
    let (_, actions) = state.handle_endpoint_result(
        "boot-1",
        &request.id,
        Ok(crate::api::schema::ResponseResult::PaneInfo { pane: new_pane }),
    );
    let methods = actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => Some(request.method.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        methods.iter().any(|method| matches!(
            method,
            Method::PaneRename(params)
                if params.pane_id == "pane_5" && params.label.as_deref() == Some("board")
        )),
        "{methods:?}"
    );
    assert!(
        methods.iter().any(|method| matches!(
            method,
            Method::PaneSendInput(params)
                if params.pane_id == "pane_5"
                    && params.text == "/srv/bin/jonggrang board"
                    && params.keys == ["Enter"]
        )),
        "{methods:?}"
    );
}

#[test]
fn show_board_key_focuses_an_existing_board() {
    let project = Project::new("focus");
    let mut snap = project_snapshot(&project.sub());
    let mut board = pane("pane_3", "tab_2", &project.root());
    board.label = Some("board".into());
    snap.panes.push(board);
    let mut state = state_with(snap);

    let outcome = press_show_board(&mut state);
    assert_eq!(
        endpoint_methods(&outcome),
        vec![Method::PaneFocus(crate::api::schema::PaneTarget {
            pane_id: "pane_3".into()
        })]
    );
}

#[test]
fn show_board_key_outside_a_project_shows_a_notice() {
    let mut state = state_with(project_snapshot("/"));
    let outcome = press_show_board(&mut state);
    assert!(
        endpoint_methods(&outcome).is_empty(),
        "{:?}",
        outcome.actions
    );
    let notice = state
        .visible_endpoint_notice
        .as_ref()
        .expect("notice for a pane outside a jonggrang project");
    assert!(notice.body.contains(".jonggrang"), "{}", notice.body);
}

fn menu_labels(state: &mut ClientShellState, pane_id: &str) -> Vec<String> {
    state.open_pane_context_menu(pane_id.into(), 5, 5);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
        _ => panic!("pane context menu"),
    }
}

fn activate(state: &mut ClientShellState, pane_id: &str, label: &str) -> ClientShellInput {
    let labels = menu_labels(state, pane_id);
    let index = labels
        .iter()
        .position(|candidate| candidate == label)
        .unwrap_or_else(|| panic!("{label} not in {labels:?}"));
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    outcome
}

const JONGGRANG_ITEMS: [&str; 5] = [
    "Show board",
    "Rename agent…",
    "Stop agent",
    "Add worker (claude)",
    "Add worker (pi)",
];

#[test]
fn pane_menu_hides_jonggrang_items_outside_a_project() {
    let mut state = state_with(project_snapshot("/"));
    let labels = menu_labels(&mut state, "pane_1");
    assert!(
        labels.iter().any(|label| label == "Split right"),
        "{labels:?}"
    );
    for item in JONGGRANG_ITEMS {
        assert!(
            !labels.iter().any(|label| label == item),
            "{item} shown outside a project"
        );
    }
}

#[test]
fn pane_menu_shows_jonggrang_items_in_a_project() {
    let project = Project::new("menu");
    let mut snap = project_snapshot(&project.sub());
    snap.panes.push(pane("pane_2", "tab_1", &project.root()));
    let mut state = state_with(snap);

    let labels = menu_labels(&mut state, "pane_1");
    for item in JONGGRANG_ITEMS {
        assert!(
            labels.iter().any(|label| label == item),
            "{item} missing: {labels:?}"
        );
    }
    // A plain shell pane in the project: no agent items.
    let labels = menu_labels(&mut state, "pane_2");
    assert!(
        labels.iter().any(|label| label == "Show board"),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "Add worker (pi)"),
        "{labels:?}"
    );
    assert!(
        !labels.iter().any(|label| label == "Rename agent…"),
        "{labels:?}"
    );
    assert!(
        !labels.iter().any(|label| label == "Stop agent"),
        "{labels:?}"
    );
}

#[test]
fn pane_menu_show_board_resolves_like_the_key() {
    let project = Project::new("menu-board");
    let mut state = state_with(project_snapshot(&project.sub()));
    let outcome = activate(&mut state, "pane_1", "Show board");
    assert!(matches!(
        &endpoint_methods(&outcome)[..],
        [Method::PaneSplit(params)] if params.target_pane_id.as_deref() == Some("pane_1")
    ));
}

#[test]
fn pane_menu_add_worker_runs_jonggrang_agent_add() {
    let project = Project::new("add");
    let mut state = state_with(project_snapshot(&project.sub()));
    let outcome = activate(&mut state, "pane_1", "Add worker (pi)");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            project.root(),
            ["agent", "add", "--role", "worker", "--harness", "pi"]
                .map(str::to_owned)
                .to_vec()
        )]
    );
    let outcome = activate(&mut state, "pane_1", "Add worker (claude)");
    assert_eq!(run_jonggrang(&outcome)[0].1.last().unwrap(), "claude");
}

#[test]
fn pane_menu_stop_agent_confirms_first() {
    let project = Project::new("stop");
    let mut state = state_with(project_snapshot(&project.sub()));

    let outcome = activate(&mut state, "pane_1", "Stop agent");
    assert!(
        run_jonggrang(&outcome).is_empty(),
        "stop must confirm first"
    );
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            stop_agent: Some(_),
            ref title,
            ..
        })) if title.contains("worker-1")
    ));
    // Esc cancels without running anything.
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(run_jonggrang(&cancel).is_empty());
    assert!(state.overlay.is_none());

    activate(&mut state, "pane_1", "Stop agent");
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        run_jonggrang(&confirm),
        vec![(
            project.root(),
            vec!["agent".to_owned(), "stop".into(), "worker-1".into()]
        )]
    );
    assert!(
        !endpoint_methods(&confirm)
            .iter()
            .any(|method| matches!(method, Method::PaneClose(_))),
        "no pane close request"
    );
}

#[test]
fn pane_menu_rename_agent_runs_jonggrang_agent_rename() {
    let project = Project::new("rename");
    let mut state = state_with(project_snapshot(&project.sub()));

    activate(&mut state, "pane_1", "Rename agent…");
    let Some(ClientShellOverlay::Rename(rename)) = state.overlay.as_mut() else {
        panic!("rename overlay");
    };
    assert_eq!(rename.input.as_str(), "worker-1");
    rename.input = TextEditor::new("scout", false);
    let save = state.handle_input_bytes(b"\r");
    assert_eq!(
        run_jonggrang(&save),
        vec![(
            project.root(),
            vec![
                "agent".to_owned(),
                "rename".into(),
                "worker-1".into(),
                "scout".into()
            ]
        )]
    );

    // Unchanged name: nothing runs.
    activate(&mut state, "pane_1", "Rename agent…");
    let save = state.handle_input_bytes(b"\r");
    assert!(run_jonggrang(&save).is_empty());
}

/// Adds a `hidden` tab holding agent `name` on pane `pane_id` in the project.
fn hide_in_snapshot(snap: &mut ClientShellSnapshot, project: &Project, pane_id: &str, name: &str) {
    if !snap.tabs.iter().any(|tab| tab.tab_id == "tab_hidden") {
        snap.tabs.push(ClientShellTab {
            tab_id: "tab_hidden".into(),
            workspace_id: "ws_1".into(),
            number: 2,
            label: "hidden".into(),
            custom_label: true,
            zoomed: false,
            focused: false,
            agent_status: AgentStatus::Idle,
        });
    }
    snap.panes
        .push(pane(pane_id, "tab_hidden", &project.root()));
    let mut hidden = agent(pane_id, name);
    hidden.tab_id = "tab_hidden".into();
    snap.agents.push(hidden);
}

fn prefix_key(state: &mut ClientShellState, key: &[u8]) -> ClientShellInput {
    state.handle_input_bytes(&[0x02]);
    state.handle_input_bytes(key)
}

#[test]
fn hidden_agents_are_listed_per_project() {
    use super::super::jonggrang::hidden_agents;
    let project = Project::new("hidden-list");
    let other = Project::new("hidden-other");
    let mut snap = project_snapshot(&project.sub());
    hide_in_snapshot(&mut snap, &project, "pane_8", "worker-2");
    hide_in_snapshot(&mut snap, &other, "pane_9", "elsewhere");
    assert_eq!(
        hidden_agents(
            &snap,
            &project.root(),
            &Default::default(),
            &roots_of(&snap)
        ),
        vec!["worker-2"]
    );
    assert_eq!(
        hidden_agents(&snap, &other.root(), &Default::default(), &roots_of(&snap)),
        vec!["elsewhere"]
    );
}

#[test]
fn pane_menu_offers_hide_on_agent_panes_and_hidden_agents_when_any() {
    let project = Project::new("hide-menu");
    let mut snap = project_snapshot(&project.sub());
    snap.panes.push(pane("pane_2", "tab_1", &project.root()));
    let mut state = state_with(snap.clone());

    let labels = menu_labels(&mut state, "pane_1");
    assert!(
        labels.iter().any(|label| label == "Hide agent pane"),
        "{labels:?}"
    );
    assert!(
        !labels.iter().any(|label| label == "Hidden agents ▸"),
        "{labels:?}"
    );
    let labels = menu_labels(&mut state, "pane_2");
    assert!(
        !labels.iter().any(|label| label == "Hide agent pane"),
        "{labels:?}"
    );

    hide_in_snapshot(&mut snap, &project, "pane_8", "worker-2");
    let mut state = state_with(snap);
    for pane_id in ["pane_1", "pane_2"] {
        let labels = menu_labels(&mut state, pane_id);
        assert!(
            labels.iter().any(|label| label == "Hidden agents ▸"),
            "{labels:?}"
        );
    }
    // The hidden pane itself cannot be hidden again.
    let labels = menu_labels(&mut state, "pane_8");
    assert!(
        !labels.iter().any(|label| label == "Hide agent pane"),
        "{labels:?}"
    );

    // Outside a project: no jonggrang items at all.
    let mut outside = state_with(project_snapshot("/"));
    let labels = menu_labels(&mut outside, "pane_1");
    assert!(!labels.iter().any(|label| label == "Hide agent pane"));
    assert!(!labels.iter().any(|label| label == "Hidden agents ▸"));
}

#[test]
fn pane_menu_hide_runs_jonggrang_agent_hide() {
    let project = Project::new("hide-run");
    let mut state = state_with(project_snapshot(&project.sub()));
    let outcome = activate(&mut state, "pane_1", "Hide agent pane");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            project.root(),
            vec!["agent".to_owned(), "hide".into(), "worker-1".into()]
        )]
    );
}

#[test]
fn hidden_agents_picker_shows_one_or_all() {
    let project = Project::new("hidden-pick");
    let mut snap = project_snapshot(&project.sub());
    hide_in_snapshot(&mut snap, &project, "pane_8", "worker-2");
    hide_in_snapshot(&mut snap, &project, "pane_9", "worker-3");
    let mut state = state_with(snap);

    activate(&mut state, "pane_1", "Hidden agents ▸");
    let labels = match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .map(|item| item.label.to_string())
            .collect::<Vec<_>>(),
        _ => panic!("hidden agents picker"),
    };
    assert_eq!(labels, ["Show worker-2", "Show worker-3", "Show all"]);

    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(1, &mut outcome);
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            project.root(),
            vec!["agent".to_owned(), "show".into(), "worker-3".into()]
        )]
    );

    // prefix+I opens the same picker from the keyboard.
    let opened = prefix_key(&mut state, b"I");
    assert!(run_jonggrang(&opened).is_empty());
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(2, &mut outcome);
    assert_eq!(
        run_jonggrang(&outcome)[0].1,
        vec!["agent".to_owned(), "show".into(), "--all".into()]
    );
}

#[test]
fn hide_key_hides_the_focused_agent_or_explains_why_not() {
    let project = Project::new("hide-key");
    let mut state = state_with(project_snapshot(&project.sub()));
    let outcome = prefix_key(&mut state, b"i");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            project.root(),
            vec!["agent".to_owned(), "hide".into(), "worker-1".into()]
        )]
    );

    // A plain shell pane: a notice, nothing runs.
    let mut snap = project_snapshot(&project.sub());
    snap.agents.clear();
    let mut state = state_with(snap);
    let outcome = prefix_key(&mut state, b"i");
    assert!(run_jonggrang(&outcome).is_empty());
    assert!(state.visible_endpoint_notice.is_some());

    // No hidden agents: prefix+I explains instead of opening an empty picker.
    let outcome = prefix_key(&mut state, b"I");
    assert!(run_jonggrang(&outcome).is_empty());
    assert!(!matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(_))
    ));
}

#[test]
fn menu_key_opens_the_focused_pane_menu_at_the_pane() {
    let project = Project::new("menu-key");
    let mut state = state_with(project_snapshot(&project.sub()));
    state.compose(106, 20).expect("frame");
    let pane = state
        .hits
        .panes
        .iter()
        .find(|hit| hit.pane_id == "pane_1")
        .expect("pane hit")
        .inner_rect;

    let outcome = prefix_key(&mut state, b"m");
    assert!(outcome.repaint);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Pane { pane_id, .. },
            x,
            y,
            ..
        })) => {
            assert_eq!(pane_id, "pane_1");
            assert_eq!((*x, *y), (pane.x + 1, pane.y + 1));
        }
        other => panic!("expected the pane menu, got {other:?}"),
    }
    // Keyboard navigation reaches the jonggrang items too.
    let labels = menu_labels(&mut state, "pane_1");
    let hide = labels
        .iter()
        .position(|label| label == "Hide agent pane")
        .unwrap();
    for _ in 0..hide {
        state.handle_input_bytes(b"\x1b[B");
    }
    let outcome = state.handle_input_bytes(b"\r");
    assert_eq!(run_jonggrang(&outcome)[0].1[1], "hide");

    // shift+F10 (xterm `CSI 21;2~`) opens it without the prefix.
    state.overlay = None;
    state.handle_input_bytes(b"\x1b[21;2~");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(_))
    ));
}

#[test]
fn pane_menu_reads_the_hidden_agent_ledger_from_the_server() {
    use crate::api::schema::{JonggrangExecOutcome, ResponseResult};
    let project = Project::new("ledger");
    let mut state = state_with(project_snapshot(&project.sub()));
    let labels = menu_labels(&mut state, "pane_1");
    assert!(!labels.iter().any(|label| label == "Hidden agents ▸"));

    // The next tick asks the server for the ledger; nothing runs on this machine.
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    let start = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(params) => Some((request.id.clone(), params.clone())),
                _ => None,
            },
            _ => None,
        })
        .expect("ledger query");
    assert_eq!(start.1.root, project.root());
    assert_eq!(start.1.args, vec!["--json", "agent", "list"]);
    state.handle_endpoint_result(
        "boot-1",
        &start.0,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-7".into() }),
    );
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut outcome,
    );
    let poll_id = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => {
                matches!(request.method, Method::JonggrangExecResult(_)).then(|| request.id.clone())
            }
            _ => None,
        })
        .expect("poll");
    let (repaint, _) = state.handle_endpoint_result(
        "boot-1",
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-7".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout: r#"[{"name":"worker-9","hidden":true,"pane_id":null},{"name":"worker-1","hidden":false}]"#.into(),
                stderr: String::new(),
            }),
        }),
    );
    assert!(repaint, "the open menu gains the hidden agent");
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu stays open");
    };
    let labels: Vec<String> = menu
        .items()
        .iter()
        .map(|item| item.label.to_string())
        .collect();
    assert!(
        labels.iter().any(|label| label == "Hidden agents ▸"),
        "{labels:?}"
    );
    // A ledger failure is silent.
    assert!(state.visible_endpoint_notice.is_none());
}

/// A pane whose directory exists only on the (remote) server.
fn remote_snapshot() -> ClientShellSnapshot {
    project_snapshot("/srv/remote-only/proj/src")
}

fn root_request(outcome: &ClientShellInput) -> Option<(String, Vec<String>)> {
    outcome.actions.iter().find_map(|action| match action {
        ClientShellAction::Endpoint { request, .. } => match &request.method {
            Method::JonggrangRoot(params) => Some((request.id.clone(), params.cwds.clone())),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn pane_menu_follows_the_server_answer_not_the_local_filesystem() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(remote_snapshot()));
    state.set_pane_surface(surface());

    // Before the server answers: no jonggrang items, and a lookup is sent.
    let labels = menu_labels(&mut state, "pane_1");
    assert!(
        !labels.iter().any(|label| label == "Show board"),
        "{labels:?}"
    );
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    let (id, cwds) = root_request(&outcome).expect("jonggrang.root request");
    assert_eq!(cwds, vec!["/srv/remote-only/proj/src"]);

    // A second tick while it is pending asks nothing new.
    let mut again = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut again);
    assert!(root_request(&again).is_none());

    let (repaint, _) = state.handle_endpoint_result(
        "boot-1",
        &id,
        Ok(crate::api::schema::ResponseResult::JonggrangRoot {
            roots: vec![crate::api::schema::JonggrangRootEntry {
                cwd: "/srv/remote-only/proj/src".into(),
                root: Some("/srv/remote-only/proj".into()),
            }],
            exe: Some("/srv/bin/jonggrang".into()),
            exe_on_path: true,
        }),
    );
    assert!(repaint, "the open menu gains the jonggrang items");
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.as_ref() else {
        panic!("menu stays open");
    };
    let labels: Vec<String> = menu
        .items()
        .iter()
        .map(|item| item.label.to_string())
        .collect();
    assert!(
        labels.iter().any(|label| label == "Show board"),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label == "Hide agent pane"),
        "{labels:?}"
    );

    // Commands run in the server's project root.
    let outcome = activate(&mut state, "pane_1", "Hide agent pane");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            "/srv/remote-only/proj".to_owned(),
            vec!["agent".to_owned(), "hide".into(), "worker-1".into()]
        )]
    );
    // The board starts with `jonggrang` from the server's PATH.
    assert_eq!(
        super::super::jonggrang::board_command(
            state.jonggrang_servers.get(&state.active_endpoint_id)
        ),
        "jonggrang board"
    );
}

#[test]
fn old_server_without_root_lookup_keeps_menus_hidden_quietly() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(remote_snapshot()));
    state.set_pane_surface(surface());
    state.set_endpoint_methods(Some(vec!["pane.focus".into()]));
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    assert!(root_request(&outcome).is_none());
    let labels = menu_labels(&mut state, "pane_1");
    assert!(
        !labels.iter().any(|label| label == "Show board"),
        "{labels:?}"
    );
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    assert!(outcome.actions.is_empty(), "{:?}", outcome.actions.len());
    assert!(state.visible_endpoint_notice.is_none());

    // A server that answers `unsupported_method`: asked once, then never again.
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(remote_snapshot()));
    state.set_pane_surface(surface());
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    let (id, _) = root_request(&outcome).expect("asked once");
    state.handle_endpoint_result(
        "boot-1",
        &id,
        Err(ClientShellEndpointError {
            code: Some("unsupported_method".into()),
            message: "method \"jonggrang.root\" is not available on this machine".into(),
        }),
    );
    menu_labels(&mut state, "pane_1");
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut outcome);
    assert!(root_request(&outcome).is_none());
    assert!(state.visible_endpoint_notice.is_none());
}

fn send_to_lead_overlay(state: &ClientShellState) -> (&str, String, String) {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title,
            target: ClientRenameTarget::SendToLead { pane_id, text, .. },
            ..
        })) => (*title, pane_id.clone(), text.clone()),
        _ => panic!("send to lead comment box"),
    }
}

#[test]
fn pane_menu_sends_the_copied_selection_to_the_lead() {
    let project = Project::new("quote");
    let mut state = state_with(project_snapshot(&project.sub()));
    // Nothing selected or copied: no item.
    assert!(!menu_labels(&mut state, "pane_1").contains(&"Send to lead…".to_string()));
    state.overlay = None;

    state.last_copy = Some(("pane_1".into(), "error: boom\n".into()));
    let labels = menu_labels(&mut state, "pane_1");
    assert_eq!(labels[0], "Send to lead…", "{labels:?}");
    state.overlay = None;
    activate(&mut state, "pane_1", "Send to lead…");
    let (title, pane, text) = send_to_lead_overlay(&state);
    assert_eq!(
        (title, pane.as_str(), text.as_str()),
        ("send to lead: comment", "pane_1", "error: boom\n")
    );
    if let Some(ClientShellOverlay::Rename(rename)) = state.overlay.as_mut() {
        rename.input = TextEditor::new("why?", false);
    }
    let sent = state.handle_input_bytes(b"\r");
    assert_eq!(
        run_jonggrang(&sent),
        vec![(
            project.root(),
            vec![
                "link".to_owned(),
                "quote".into(),
                "--pane".into(),
                "pane_1".into(),
                "--text=error: boom\n".into(),
                "--comment=why?".into(),
            ]
        )]
    );
    // Another pane's copy does not offer the item here.
    state.last_copy = Some(("pane_9".into(), "x".into()));
    assert!(!menu_labels(&mut state, "pane_1").contains(&"Send to lead…".to_string()));
}

#[test]
fn a_live_selection_is_read_before_the_comment_box() {
    use crate::api::schema::{PaneSelectionReadParams, ResponseResult};
    let project = Project::new("quote-live");
    let mut state = state_with(project_snapshot(&project.sub()));
    let mut sel = crate::selection::Selection::absolute_range("pane_1".to_string(), (3, 0), (4, 5));
    sel.finish();
    state.selection = Some(sel);
    let outcome = activate(&mut state, "pane_1", "Send to lead…");
    let id = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::PaneSelectionRead(PaneSelectionReadParams { pane_id, .. }) => {
                    assert_eq!(pane_id, "pane_1");
                    Some(request.id.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .expect("selection read");
    state.handle_endpoint_result(
        "boot-1",
        &id,
        Ok(ResponseResult::PaneSelection {
            pane_id: "pane_1".into(),
            text: "line one\nline two".into(),
        }),
    );
    let (_, pane, text) = send_to_lead_overlay(&state);
    assert_eq!(
        (pane.as_str(), text.as_str()),
        ("pane_1", "line one\nline two")
    );
    // Esc cancels: nothing runs.
    let out = state.handle_input_bytes(b"\x1b");
    assert!(run_jonggrang(&out).is_empty());
}

#[test]
fn the_send_to_lead_key_uses_the_last_copy() {
    let project = Project::new("quote-key");
    let mut state = state_with(project_snapshot(&project.sub()));
    let out = prefix_key(&mut state, b"y");
    assert!(run_jonggrang(&out).is_empty());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert!(notice.body.contains("Select text"), "{}", notice.body);

    state.last_copy = Some(("pane_1".into(), "copied".into()));
    prefix_key(&mut state, b"y");
    let (_, pane, text) = send_to_lead_overlay(&state);
    assert_eq!((pane.as_str(), text.as_str()), ("pane_1", "copied"));
    // An empty comment is fine: no --comment.
    let sent = state.handle_input_bytes(b"\r");
    assert_eq!(run_jonggrang(&sent)[0].1.len(), 5);
}

/// The project snapshot plus a board pane on `tab_id` (`tab_hidden`: hidden).
fn board_snapshot(project: &Project, tab_id: &str) -> ClientShellSnapshot {
    let mut snap = project_snapshot(&project.sub());
    if tab_id == "tab_hidden" {
        snap.tabs.push(ClientShellTab {
            tab_id: "tab_hidden".into(),
            workspace_id: "ws_1".into(),
            number: 2,
            label: "hidden".into(),
            custom_label: true,
            zoomed: false,
            focused: false,
            agent_status: AgentStatus::Idle,
        });
    }
    let mut board = pane("pane_3", tab_id, &project.root());
    board.label = Some("board".into());
    snap.panes.push(board);
    snap
}

fn board(verb: &str) -> Vec<String> {
    vec!["board".to_owned(), verb.into()]
}

fn space_menu_labels(state: &mut ClientShellState) -> Vec<String> {
    state.open_workspace_context_menu("ws_1".into(), 1, 1);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
        _ => panic!("space context menu"),
    }
}

#[test]
fn toggle_board_key_runs_board_toggle_or_makes_a_board() {
    let project = Project::new("toggle");
    for tab in ["tab_1", "tab_hidden"] {
        let mut state = state_with(board_snapshot(&project, tab));
        let outcome = prefix_key(&mut state, b"A");
        assert_eq!(
            run_jonggrang(&outcome),
            vec![(project.root(), board("toggle"))],
            "board on {tab}"
        );
    }
    // No board pane yet: like show_board, split one off.
    let mut state = state_with(project_snapshot(&project.sub()));
    let outcome = prefix_key(&mut state, b"A");
    assert!(run_jonggrang(&outcome).is_empty());
    assert!(
        endpoint_methods(&outcome)
            .iter()
            .any(|method| matches!(method, Method::PaneSplit(_))),
        "{:?}",
        outcome.actions
    );
    // Outside a project: a notice, nothing runs.
    let mut state = state_with(project_snapshot("/"));
    let outcome = prefix_key(&mut state, b"A");
    assert!(run_jonggrang(&outcome).is_empty());
    assert!(state.visible_endpoint_notice.is_some());
}

#[test]
fn show_board_key_brings_a_hidden_board_back() {
    let project = Project::new("unhide");
    let mut state = state_with(board_snapshot(&project, "tab_hidden"));
    let outcome = press_show_board(&mut state);
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(project.root(), board("show"))]
    );
    assert!(!endpoint_methods(&outcome)
        .iter()
        .any(|method| matches!(method, Method::PaneFocus(_))));
}

#[test]
fn pane_and_space_menus_hide_or_show_the_board() {
    let project = Project::new("board-menu");
    let mut state = state_with(board_snapshot(&project, "tab_1"));
    let labels = menu_labels(&mut state, "pane_1");
    assert!(labels.iter().any(|l| l == "Show board"), "{labels:?}");
    let outcome = activate(&mut state, "pane_1", "Hide board");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(project.root(), board("hide"))]
    );
    let labels = space_menu_labels(&mut state);
    assert!(labels.iter().any(|l| l == "Hide board"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "Show board"), "{labels:?}");

    let mut state = state_with(board_snapshot(&project, "tab_hidden"));
    let labels = menu_labels(&mut state, "pane_1");
    assert!(!labels.iter().any(|l| l == "Hide board"), "{labels:?}");
    let outcome = activate(&mut state, "pane_1", "Show board");
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(project.root(), board("show"))]
    );
    let labels = space_menu_labels(&mut state);
    let index = labels
        .iter()
        .position(|l| l == "Show board")
        .expect("space Show board");
    assert!(!labels.iter().any(|l| l == "Hide board"), "{labels:?}");
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(project.root(), board("show"))]
    );

    // No board in the space: neither item in the space menu.
    let mut state = state_with(project_snapshot(&project.sub()));
    let labels = space_menu_labels(&mut state);
    assert!(!labels.iter().any(|l| l.ends_with(" board")), "{labels:?}");
}

// ───────────── Restart pane ─────────────

fn ledger_row(name: &str, pane_id: &str, kind: &str) -> super::super::jonggrang::LedgerAgent {
    super::super::jonggrang::LedgerAgent {
        name: name.into(),
        pane_id: Some(pane_id.into()),
        kind: Some(kind.into()),
        ..Default::default()
    }
}

const RESTART: &str = "Restart pane";
const RESUME: &str = "Restart pane (resume chat)";

fn has(labels: &[String], label: &str) -> bool {
    labels.iter().any(|candidate| candidate == label)
}

/// pane_1 agent worker-1 (claude), pane_2 a plain shell, pane_3 the board,
/// pane_4 the lead whose harness quit (only the ledger places it), pane_5 a
/// `git` viewer, pane_6 a pi worker, pane_7 a gone agent's old pane.
fn restart_state(project: &Project) -> ClientShellState {
    restart_state_with(project, |_| {})
}

/// `restart_state` with `extra` applied to the snapshot first.
fn restart_state_with(
    project: &Project,
    extra: impl FnOnce(&mut ClientShellSnapshot),
) -> ClientShellState {
    let mut snap = board_snapshot(project, "tab_1");
    snap.panes.push(pane("pane_2", "tab_1", &project.root()));
    snap.panes.push(pane("pane_4", "tab_1", &project.root()));
    let mut viewer = pane("pane_5", "tab_1", &project.root());
    viewer.title = Some("git".into());
    snap.panes.push(viewer);
    snap.panes.push(pane("pane_6", "tab_1", &project.root()));
    snap.panes.push(pane("pane_7", "tab_1", &project.root()));
    let mut pi = agent("pane_6", "worker-2");
    pi.agent = Some("pi".into());
    snap.agents.push(pi);
    extra(&mut snap);
    let mut state = state_with(snap);
    let mut gone = ledger_row("worker-3", "pane_7", "claude");
    gone.gone = true;
    state.jonggrang_ledgers.insert(
        project.root(),
        vec![
            ledger_row("worker-1", "pane_1", "claude"),
            ledger_row("lead", "pane_4", "claude"),
            ledger_row("worker-2", "pane_6", "pi"),
            gone,
        ],
    );
    state
}

#[test]
fn restart_pane_items_show_on_jonggrang_panes_only() {
    let project = Project::new("restart-items");
    let mut state = restart_state(&project);

    // An agent pane, and the lead after its harness quit to a shell.
    for pane_id in ["pane_1", "pane_4"] {
        let labels = menu_labels(&mut state, pane_id);
        assert!(has(&labels, RESTART), "{pane_id}: {labels:?}");
        assert!(has(&labels, RESUME), "{pane_id}: {labels:?}");
    }
    // A pi agent: no resume.
    let labels = menu_labels(&mut state, "pane_6");
    assert!(has(&labels, RESTART), "{labels:?}");
    assert!(!has(&labels, RESUME), "{labels:?}");
    // The board and a viewer: restart only.
    for pane_id in ["pane_3", "pane_5"] {
        let labels = menu_labels(&mut state, pane_id);
        assert!(has(&labels, RESTART), "{pane_id}: {labels:?}");
        assert!(!has(&labels, RESUME), "{pane_id}: {labels:?}");
    }
    // A plain shell, and a gone agent's stale pane id: neither.
    for pane_id in ["pane_2", "pane_7"] {
        let labels = menu_labels(&mut state, pane_id);
        assert!(has(&labels, "Show board"), "{pane_id}: {labels:?}");
        assert!(!has(&labels, RESTART), "{pane_id}: {labels:?}");
        assert!(!has(&labels, RESUME), "{pane_id}: {labels:?}");
    }
}

/// A tab of `ws_1` labelled `label`.
fn named_tab(tab_id: &str, number: usize, label: &str) -> ClientShellTab {
    ClientShellTab {
        tab_id: tab_id.into(),
        workspace_id: "ws_1".into(),
        number,
        label: label.into(),
        custom_label: true,
        zoomed: false,
        focused: false,
        agent_status: AgentStatus::Idle,
    }
}

#[test]
fn restart_pane_shows_on_untitled_viewers_by_their_tab_name() {
    // A team started before viewer launches were recorded: candi reports
    // its viewer panes with no title; only the tab says what they are.
    let project = Project::new("restart-viewer-tabs");
    let root = project.root();
    let mut state = restart_state_with(&project, |snap| {
        snap.tabs.push(named_tab("tab_git", 2, "git"));
        snap.tabs.push(named_tab("tab_notes", 3, "notes"));
        // Layout order: the git viewer, then a shell split off it.
        snap.panes.push(pane("pane_8", "tab_git", &root));
        snap.panes.push(pane("pane_9", "tab_git", &root));
        snap.panes.push(pane("pane_10", "tab_notes", &root));
    });

    let labels = menu_labels(&mut state, "pane_8");
    assert!(has(&labels, RESTART), "{labels:?}");
    assert!(!has(&labels, RESUME), "{labels:?}");
    // The split shell and the first pane of a tab of another name: none.
    for pane_id in ["pane_9", "pane_10"] {
        let labels = menu_labels(&mut state, pane_id);
        assert!(!has(&labels, RESTART), "{pane_id}: {labels:?}");
    }
}

#[test]
fn restart_pane_asks_for_the_plan_with_the_right_args() {
    let project = Project::new("restart-args");
    let mut state = restart_state(&project);
    let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();

    let outcome = activate(&mut state, "pane_4", RESTART);
    assert_eq!(
        run_jonggrang(&outcome),
        vec![(
            project.root(),
            args(&[
                "--json",
                "agent",
                "restart",
                "--pane",
                "pane_4",
                "--force",
                "--dry-run"
            ])
        )]
    );
    let outcome = activate(&mut state, "pane_1", RESUME);
    assert_eq!(
        run_jonggrang(&outcome)[0].1,
        args(&[
            "--json",
            "agent",
            "restart",
            "--pane",
            "pane_1",
            "--resume",
            "--force",
            "--dry-run"
        ])
    );
    let outcome = activate(&mut state, "pane_3", RESTART);
    assert_eq!(
        run_jonggrang(&outcome)[0].1,
        args(&[
            "--json",
            "agent",
            "restart",
            "--pane",
            "pane_3",
            "--force",
            "--dry-run"
        ])
    );
    // Every command the menu runs passes the server allowlist.
    for (preview, run) in [("pane_4", false), ("pane_1", true)].map(|(pane_id, resume)| {
        let confirm = super::super::jonggrang::JonggrangConfirm::restart_pane(
            project.root(),
            pane_id.into(),
            resume,
        );
        (confirm.preview_args(), confirm.args)
    }) {
        assert!(
            crate::api::schema::jonggrang_exec_allowed(&preview),
            "{preview:?}"
        );
        assert!(crate::api::schema::jonggrang_exec_allowed(&run), "{run:?}");
    }
}

/// Answer the preview job the menu started (in `outcome`) with `stdout`.
/// Returns the actions the answer produced.
fn answer_preview(
    state: &mut ClientShellState,
    outcome: &ClientShellInput,
    stdout: &str,
) -> ClientShellInput {
    use crate::api::schema::{JonggrangExecOutcome, ResponseResult};
    let id = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => {
                matches!(request.method, Method::JonggrangExec(_)).then(|| request.id.clone())
            }
            _ => None,
        })
        .expect("preview request");
    state.handle_endpoint_result(
        "boot-1",
        &id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-r".into() }),
    );
    let mut tick = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut tick,
    );
    let poll_id = tick
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExecResult(params) if params.job == "jg-r" => {
                    Some(request.id.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .expect("poll");
    let (_, actions) = state.handle_endpoint_result(
        "boot-1",
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-r".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            }),
        }),
    );
    ClientShellInput {
        actions,
        ..Default::default()
    }
}

#[test]
fn restart_pane_runs_at_once_when_the_program_quit() {
    let project = Project::new("restart-now");
    let mut state = restart_state(&project);
    let outcome = activate(&mut state, "pane_4", RESTART);
    let answer = answer_preview(
        &mut state,
        &outcome,
        r#"{"dry_run":true,"changes":true,"confirm":false,"what":"agent lead",
            "lines":["Restart agent lead in its pane (it quit to a shell)"]}"#,
    );
    assert!(
        !matches!(state.overlay, Some(ClientShellOverlay::ConfirmClose(_))),
        "no confirmation"
    );
    assert_eq!(
        run_jonggrang(&answer),
        vec![(
            project.root(),
            ["agent", "restart", "--pane", "pane_4", "--force"]
                .map(str::to_owned)
                .to_vec()
        )]
    );
}

#[test]
fn restart_pane_confirms_while_the_program_runs() {
    let project = Project::new("restart-confirm");
    let mut state = restart_state(&project);
    let outcome = activate(&mut state, "pane_1", RESUME);
    let answer = answer_preview(
        &mut state,
        &outcome,
        r#"{"dry_run":true,"changes":true,"confirm":true,"what":"agent worker-1",
            "lines":["Restart agent worker-1: it still runs and loses its current state (an agent keeps its task and leases)"]}"#,
    );
    assert!(run_jonggrang(&answer).is_empty(), "asks first");
    match &state.overlay {
        Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            title,
            detail,
            jonggrang_confirm: Some(_),
            ..
        })) => {
            assert_eq!(title, "Restart pane (resume chat)?");
            assert!(detail.contains("loses its current state"), "{detail}");
            assert!(detail.contains("task and leases"), "{detail}");
        }
        other => panic!("confirmation expected: {other:?}"),
    }
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        run_jonggrang(&confirm),
        vec![(
            project.root(),
            ["agent", "restart", "--pane", "pane_1", "--resume", "--force"]
                .map(str::to_owned)
                .to_vec()
        )]
    );
}
