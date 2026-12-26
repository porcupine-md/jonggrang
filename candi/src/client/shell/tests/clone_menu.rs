//! Space right-click menu: jonggrang branches ("New branch…", "Close branch…").

use super::*;

fn state_with(snap: ClientShellSnapshot) -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    state
}

/// `ws_1` is the repository at /repo (main); `ws_2` the clone `feat` beside
/// it, an older one on branch `clone/feat`.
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

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn space_menus_offer_clone_items_and_no_worktree_wording() {
    let mut state = state_with(clone_snapshot());
    let parent = labels(&mut state, "ws_1");
    assert!(parent.contains(&"New branch…".to_owned()), "{parent:?}");
    assert!(!parent.contains(&"Close branch…".to_owned()));
    let clone = labels(&mut state, "ws_2");
    assert!(clone.contains(&"Close branch…".to_owned()), "{clone:?}");
    assert!(!clone.contains(&"New branch…".to_owned()));

    // A plain git space without linked checkouts also offers "New branch…".
    let mut plain = state_with(snapshot());
    let items = labels(&mut plain, "ws_1");
    assert!(items.contains(&"New branch…".to_owned()), "{items:?}");

    for label in parent.iter().chain(&clone).chain(&items) {
        assert!(!label.to_lowercase().contains("worktree"), "{label}");
    }
}

#[test]
fn linked_checkout_outside_the_clones_folder_has_no_close_clone() {
    let mut snap = clone_snapshot();
    snap.workspaces[1].branch = Some("feature".into());
    snap.workspaces[1].new_workspace_cwd = "/elsewhere/feature".into();
    let mut state = state_with(snap);
    let items = labels(&mut state, "ws_2");
    assert_eq!(
        items,
        vec![
            "Rename".to_owned(),
            "Close".to_owned(),
            "Sessions…".to_owned()
        ]
    );
}

/// A clone on the user's own branch (`feat/login`, folder `feat-login`) is
/// recognised by its folder under `<repo>.clones/` and closed by its branch.
#[test]
fn a_clone_on_a_user_branch_is_closed_by_that_branch() {
    let mut snap = clone_snapshot();
    snap.workspaces[1].branch = Some("feat/login".into());
    snap.workspaces[1].new_workspace_cwd = "/repo.clones/feat-login".into();
    let mut state = state_with(snap);
    activate(&mut state, "ws_2", "Close branch…");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            close_clone: Some(ref target),
            ref title,
            ref detail,
            ..
        })) if target.name == "feat/login" && title == "Close branch feat/login?"
            && detail.contains("branch feat/login stays")
    ));
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        jobs(&confirm),
        vec![(
            "/repo.clones/feat-login".to_owned(),
            strings(&["branch", "close", "feat/login", "--no-push", "--yes"])
        )]
    );
}

#[test]
fn clone_target_detection() {
    use super::super::jonggrang::clone_target;
    let name = |branch: Option<&str>, cwd: &str, linked: bool| {
        clone_target(branch, cwd, linked).map(|target| target.name)
    };
    assert_eq!(
        name(Some("feat/x"), "/w/app.clones/feat-x", true).as_deref(),
        Some("feat/x")
    );
    // A folder inside the clone still finds it.
    assert_eq!(
        name(Some("feat/x"), "/w/app.clones/feat-x/src", true).as_deref(),
        Some("feat/x")
    );
    // Detached: the folder (slug).
    assert_eq!(
        name(None, "/w/app.clones/feat-x", true).as_deref(),
        Some("feat-x")
    );
    // Older clones: by their name, wherever they are.
    assert_eq!(
        name(Some("clone/old"), "/w/app.clones/old", true).as_deref(),
        Some("old")
    );
    assert_eq!(
        name(Some("clone/old"), "/x/old", true).as_deref(),
        Some("old")
    );
    // Not a linked checkout, not under `.clones/`, or the folder itself: none.
    assert_eq!(name(Some("feat/x"), "/w/app.clones/feat-x", false), None);
    assert_eq!(name(Some("feat/x"), "/w/app/feat-x", true), None);
    assert_eq!(name(Some("feat/x"), "/w/app.clones", true), None);
    assert_eq!(name(Some("feat/x"), "/w/.clones/feat-x", true), None);
    assert_eq!(name(Some("clone/"), "/x/y", true), None);
}

#[test]
fn new_clone_prompts_for_a_name_then_runs_jonggrang_clone() {
    let mut state = state_with(clone_snapshot());
    let opened = activate(&mut state, "ws_1", "New branch…");
    assert!(jobs(&opened).is_empty(), "the name comes first");
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::NewClone { ref root },
            title,
            ..
        })) if root == "/repo" && title == "Branch name (e.g. feat/login)"
    ));
    state.handle_input_bytes(b"feat/login-page");
    let run = state.handle_input_bytes(b"\r");
    assert!(state.overlay.is_none());
    assert_eq!(
        jobs(&run),
        vec![("/repo".to_owned(), strings(&["branch", "feat/login-page"]))]
    );
}

#[test]
fn new_clone_with_an_empty_name_lets_jonggrang_pick_one() {
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New branch…");
    let run = state.handle_input_bytes(b"\r");
    assert_eq!(jobs(&run), vec![("/repo".to_owned(), strings(&["branch"]))]);
}

#[test]
fn new_clone_escape_runs_nothing() {
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New branch…");
    let cancel = state.handle_input_bytes(b"\x1b");
    assert!(jobs(&cancel).is_empty());
    assert!(state.overlay.is_none());
}

#[test]
fn close_clone_confirms_then_runs_clone_close() {
    let mut state = state_with(clone_snapshot());
    let opened = activate(&mut state, "ws_2", "Close branch…");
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

    activate(&mut state, "ws_2", "Close branch…");
    let confirm = state.handle_input_bytes(b"\r");
    assert_eq!(
        jobs(&confirm),
        vec![(
            "/repo.clones/feat".to_owned(),
            strings(&["branch", "close", "feat", "--no-push", "--yes"])
        )]
    );
    assert!(
        !confirm.actions.iter().any(|action| matches!(
            action,
            ClientShellAction::Endpoint { request, .. }
                if !matches!(request.method, crate::api::schema::Method::JonggrangExec(_))
        )),
        "confirming closes the clone, not the space"
    );
}

/// The request ids and methods of the endpoint actions in `outcome`, without
/// the background `jonggrang.root` project lookups.
fn requests(outcome: &ClientShellInput) -> Vec<(String, crate::api::schema::Method)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. }
                if !matches!(request.method, crate::api::schema::Method::JonggrangRoot(_)) =>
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
    result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
) -> bool {
    state.handle_endpoint_result("boot-1", request_id, result).0
}

fn tick(state: &mut ClientShellState, after: std::time::Duration) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now() + after, &mut outcome);
    outcome
}

#[test]
fn clone_runs_on_the_server_through_exec_and_poll() {
    use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New branch…");
    let run = state.handle_input_bytes(b"feat-2\r");
    let sent = requests(&run);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let (start_id, Method::JonggrangExec(params)) = &sent[0] else {
        panic!("jonggrang.exec expected: {sent:?}");
    };
    assert_eq!(params.root, "/repo");
    assert_eq!(params.args, strings(&["branch", "feat-2"]));
    assert_eq!(
        state
            .visible_endpoint_notice
            .as_ref()
            .map(|notice| notice.body.as_str()),
        Some("Working…")
    );

    answer(
        &mut state,
        start_id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
    );
    assert!(
        requests(&tick(&mut state, std::time::Duration::ZERO)).is_empty(),
        "not due yet"
    );
    let poll = requests(&tick(&mut state, std::time::Duration::from_secs(1)));
    let [(poll_id, Method::JonggrangExecResult(target))] = poll.as_slice() else {
        panic!("one poll expected: {poll:?}");
    };
    assert_eq!(target.job, "jg-1");
    assert!(
        requests(&tick(&mut state, std::time::Duration::from_secs(2))).is_empty(),
        "one poll in flight at a time"
    );

    // Still running: poll again later.
    answer(
        &mut state,
        poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: None,
        }),
    );
    let again = requests(&tick(&mut state, std::time::Duration::from_secs(1)));
    let [(again_id, Method::JonggrangExecResult(_))] = again.as_slice() else {
        panic!("second poll expected: {again:?}");
    };
    assert!(answer(
        &mut state,
        again_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: false,
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "Error: branch clone/feat-2 already exists\n".into(),
            }),
        }),
    ));
    assert!(state.jonggrang_jobs.is_empty());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "New branch feat-2 failed");
    assert_eq!(notice.body, "branch clone/feat-2 already exists");
    assert_eq!(notice.key.kind, ClientEndpointNoticeKind::Rejected);
}

#[test]
fn old_server_without_exec_gets_a_clear_notice() {
    // A server that advertises its methods but not jonggrang.exec: nothing is sent.
    let mut state = state_with(clone_snapshot());
    state.set_endpoint_methods(Some(vec!["pane.focus".into()]));
    activate(&mut state, "ws_2", "Close branch…");
    let confirm = state.handle_input_bytes(b"\r");
    assert!(requests(&confirm).is_empty());
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert!(notice.body.contains("jonggrang.exec"), "{}", notice.body);
    assert!(notice.body.contains("Update"), "{}", notice.body);

    // A server that answers `unsupported_method`.
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_2", "Close branch…");
    let confirm = state.handle_input_bytes(b"\r");
    let sent = requests(&confirm);
    assert_eq!(sent.len(), 1);
    answer(
        &mut state,
        &sent[0].0,
        Err(ClientShellEndpointError {
            code: Some("unsupported_method".into()),
            message: "method \"jonggrang.exec\" is not available on this machine".into(),
        }),
    );
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "Close branch feat failed");
    assert!(notice.body.contains("too old"), "{}", notice.body);
    assert!(state.jonggrang_jobs.is_empty());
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

#[test]
fn new_clone_focuses_the_workspace_its_team_started_in() {
    use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};
    let mut state = state_with(clone_snapshot());
    activate(&mut state, "ws_1", "New branch…");
    let run = state.handle_input_bytes(b"feat-2\r");
    let sent = requests(&run);
    let [(start_id, Method::JonggrangExec(_))] = sent.as_slice() else {
        panic!("jonggrang.exec expected: {sent:?}");
    };
    answer(
        &mut state,
        start_id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
    );
    let poll = requests(&tick(&mut state, std::time::Duration::from_secs(1)));
    let [(poll_id, Method::JonggrangExecResult(_))] = poll.as_slice() else {
        panic!("one poll expected: {poll:?}");
    };
    let (repaint, actions) = state.handle_endpoint_result(
        "boot-1",
        poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout:
                    "✔ workspace w3 (repo:feat-2)\nbranch feat-2: workspace w3 in session repo\n"
                        .into(),
                stderr: String::new(),
            }),
        }),
    );
    assert!(repaint);
    let focus: Vec<String> = actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::WorkspaceFocus(target) => Some(target.workspace_id.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(focus, vec!["w3".to_owned()]);
    let notice = state.visible_endpoint_notice.as_ref().expect("notice");
    assert_eq!(notice.title, "New branch feat-2");
}

#[test]
fn clone_workspace_reads_the_last_clone_line() {
    use super::super::jonggrang::clone_workspace;
    assert_eq!(
        clone_workspace("x\nclone feat: workspace w7 in session repo\n").as_deref(),
        Some("w7")
    );
    // An older jonggrang printed `clone <name>: …`.
    assert_eq!(
        clone_workspace("x\nbranch feat: workspace w8 in session repo\n").as_deref(),
        Some("w8")
    );
    assert_eq!(clone_workspace("✔ workspace w3 (repo:feat)\n"), None);
    assert_eq!(clone_workspace(""), None);
}

#[test]
fn close_clone_without_a_workspace_line_focuses_nothing() {
    use super::super::jonggrang::clone_workspace;
    assert_eq!(
        clone_workspace("✔ closed feat: worktree removed, branch clone/feat kept\n"),
        None
    );
}

/// The confirm dialog drawn on a `cols`x`rows` screen: its rows, trimmed.
fn confirm_rows(state: &ClientShellState, cols: u16, rows: u16) -> Vec<String> {
    let mut buffer = Buffer::empty(Rect::new(0, 0, cols, rows));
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
    assert!(drawn.area.right() <= cols && drawn.area.bottom() <= rows);
    (drawn.area.y..drawn.area.bottom())
        .map(|y| {
            (drawn.area.x..drawn.area.right())
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect::<String>()
                .trim_matches(|ch: char| ch == ' ' || ch == '│')
                .to_owned()
        })
        .collect()
}

/// The "Close branch …?" detail is longer than the dialog: it wraps (the
/// dialog grows) instead of being cut at the edge, on a 144x38 screen and a
/// narrow 80x24 one.
#[test]
fn close_branch_confirm_wraps_its_detail() {
    let mut snap = clone_snapshot();
    snap.workspaces[1].branch = Some("feat/login-page".into());
    snap.workspaces[1].new_workspace_cwd = "/repo.clones/feat-login-page".into();
    let mut state = state_with(snap);
    activate(&mut state, "ws_2", "Close branch…");
    let Some(ClientShellOverlay::ConfirmClose(confirm)) = state.overlay.as_ref() else {
        panic!("confirm dialog");
    };
    let detail = confirm.detail.clone();
    assert!(
        detail.ends_with("branch feat/login-page stays."),
        "{detail}"
    );
    for (cols, rows) in [(144, 38), (80, 24)] {
        let drawn = confirm_rows(&state, cols, rows);
        assert!(
            drawn
                .iter()
                .any(|row| row == "Close branch feat/login-page?"),
            "{cols}x{rows}: {drawn:#?}"
        );
        // The detail rows come right after the title; joined, they are the
        // whole detail.
        let title = drawn
            .iter()
            .position(|row| row.starts_with("Close branch"))
            .unwrap();
        let body: Vec<&String> = drawn[title + 1..]
            .iter()
            .take_while(|row| !row.is_empty() && !row.contains("cancel"))
            .collect();
        assert!(body.len() > 1, "{cols}x{rows}: wrapped {body:?}");
        let joined = body
            .iter()
            .map(|row| row.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined, detail, "{cols}x{rows}: {drawn:#?}");
    }
}
