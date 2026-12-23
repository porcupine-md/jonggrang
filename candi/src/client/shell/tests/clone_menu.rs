//! Space right-click menu: jonggrang clones ("New clone…", "Close clone…").

use super::*;

fn state_with(snap: ClientShellSnapshot) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    state
}

/// `ws_1` is the repository at /repo (main); `ws_2` the clone `feat` beside it.
fn clone_snapshot() -> ClientShellSnapshot {
    let mut snap = snapshot();
    snap.workspaces[0].worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: false,
    });
    let mut clone = snap.workspaces[0].clone();
    clone.workspace_id = "ws_2".into();
    clone.new_workspace_cwd = "/repo.clones/feat".into();
    clone.number = 2;
    clone.label = "feat".into();
    clone.branch = Some("clone/feat".into());
    clone.focused = false;
    clone.worktree = Some(ClientShellWorktree {
        key: "repo".into(),
        label: "repo".into(),
        is_linked_worktree: true,
    });
    snap.workspaces.push(clone);
    snap
}

fn labels(state: &mut ClientShellState, workspace_id: &str) -> Vec<String> {
    state.open_workspace_context_menu(workspace_id.into(), 1, 1);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
        _ => panic!("workspace context menu"),
    }
}

fn activate(state: &mut ClientShellState, workspace_id: &str, label: &str) -> ClientShellInput {
    let all = labels(state, workspace_id);
    let index = all
        .iter()
        .position(|candidate| candidate == label)
        .unwrap_or_else(|| panic!("{label} not in {all:?}"));
    let mut outcome = ClientShellInput::default();
    state.activate_context_menu_item(index, &mut outcome);
    outcome
}

fn jobs(outcome: &ClientShellInput) -> Vec<(String, Vec<String>)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::RunJonggrangJob { cwd, args, .. } => {
                Some((cwd.clone(), args.clone()))
            }
            _ => None,
        })
        .collect()
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn space_menus_offer_clone_items_and_no_worktree_wording() {
    let mut state = state_with(clone_snapshot());
    let parent = labels(&mut state, "ws_1");
    assert!(parent.contains(&"New clone…".to_owned()), "{parent:?}");
    assert!(!parent.contains(&"Close clone…".to_owned()));
    let clone = labels(&mut state, "ws_2");
    assert!(clone.contains(&"Close clone…".to_owned()), "{clone:?}");
    assert!(!clone.contains(&"New clone…".to_owned()));

    // A plain git space without linked checkouts also offers "New clone…".
    let mut plain = state_with(snapshot());
    let items = labels(&mut plain, "ws_1");
    assert!(items.contains(&"New clone…".to_owned()), "{items:?}");

    for label in parent.iter().chain(&clone).chain(&items) {
        assert!(!label.to_lowercase().contains("worktree"), "{label}");
    }
}

#[test]
fn linked_checkout_off_a_clone_branch_has_no_close_clone() {
    let mut snap = clone_snapshot();
    snap.workspaces[1].branch = Some("feature".into());
    let mut state = state_with(snap);
    let items = labels(&mut state, "ws_2");
    assert_eq!(items, vec!["Rename".to_owned(), "Close".to_owned()]);
}

#[test]
fn new_clone_prompts_for_a_name_then_runs_jonggrang_clone() {
    let mut state = state_with(clone_snapshot());
    let opened = activate(&mut state, "ws_1", "New clone…");
    assert!(jobs(&opened).is_empty(), "the name comes first");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewClone { ref root },
            title,
            ..
        })) if root == "/repo" && !title.contains("worktree")
    ));
    state.handle_input_bytes(b"feat-2");
    let run = state.handle_input_bytes(b"\r");
    assert!(state.overlay.is_none());
    assert_eq!(
        jobs(&run),
        vec![(
            "/repo".to_owned(),
            strings(&["--root", "/repo", "clone", "feat-2"])
        )]
    );
}

#[test]
fn new_clone_with_an_empty_name_lets_jonggrang_pick_one() {
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New clone…");
    let run = state.handle_input_bytes(b"\r");
    assert_eq!(
        jobs(&run),
        vec![("/repo".to_owned(), strings(&["--root", "/repo", "clone"]))]
    );
}

#[test]
fn new_clone_escape_runs_nothing() {
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New clone…");
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(jobs(&cancel).is_empty());
    assert!(state.overlay.is_none());
}

#[test]
fn close_clone_confirms_then_runs_clone_close() {
    let mut state = state_with(clone_snapshot());
    let opened = activate(&mut state, "ws_2", "Close clone…");
    assert!(jobs(&opened).is_empty(), "close must confirm first");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            close_clone: Some(ref target),
            ref title,
            ref detail,
            ..
        })) if target.name == "feat" && title.contains("feat")
            && !title.contains("worktree") && !detail.contains("worktree")
    ));
    // Esc cancels without running anything or closing the space.
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(jobs(&cancel).is_empty());
    assert!(cancel.actions.is_empty());
    assert!(state.overlay.is_none());

    activate(&mut state, "ws_2", "Close clone…");
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        jobs(&confirm),
        vec![(
            "/repo.clones/feat".to_owned(),
            strings(&[
                "--root",
                "/repo.clones/feat",
                "clone",
                "close",
                "feat",
                "--no-push",
                "--yes"
            ])
        )]
    );
    assert!(
        !confirm
            .actions
            .iter()
            .any(|action| matches!(action, ClientShellAction::Endpoint { .. })),
        "confirming closes the clone, not the space"
    );
}

#[test]
fn finished_jobs_become_notices() {
    let mut state = state_with(snapshot());
    let (tx, rx) = std::sync::mpsc::channel();
    state
        .jonggrang_jobs
        .push(super::super::jonggrang::JonggrangJob {
            title: "New clone feat".into(),
            result: rx,
        });
    assert!(!state.tick_endpoint_error(std::time::Instant::now()));
    tx.send(Err("branch clone/feat already exists".into()))
        .unwrap();
    assert!(state.tick_endpoint_error(std::time::Instant::now()));
    assert!(state.jonggrang_jobs.is_empty());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "New clone feat failed");
    assert_eq!(notice.body, "branch clone/feat already exists");
    assert_eq!(notice.key.kind, ClientEndpointNoticeKind::Rejected);
}

#[test]
fn job_summary_keeps_the_error_text() {
    use super::super::jonggrang::job_summary;
    assert_eq!(
        job_summary(false, "", "✔ fetched\nError: no clone named \"x\"\n"),
        Err("✔ fetched\nno clone named \"x\"".to_owned())
    );
    assert_eq!(
        job_summary(true, "line 1\n✔ closed clone feat\n\n", ""),
        Ok("line 1\n✔ closed clone feat".to_owned())
    );
    assert_eq!(job_summary(true, "", ""), Ok("Done.".to_owned()));
}
