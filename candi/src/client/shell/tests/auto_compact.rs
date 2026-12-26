//! Compact mode on a small terminal: sidebar, `jonggrang compact on|off`,
//! debounce and the mobile layout.

use super::*;
use crate::api::schema::Method;
use std::time::{Duration, Instant};

/// A temp directory holding `.jonggrang/`, removed on drop.
struct Project(std::path::PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "candi-compact-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        Self(dir)
    }

    fn root(&self) -> String {
        self.0.display().to_string()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One focused pane whose cwd is `cwd`; the fake server has answered
/// `jonggrang.root` for it (nearest ancestor holding `.jonggrang/`).
fn state_in(cwd: &str) -> ClientShellState {
    build_state(cwd, |_| {})
}

/// `state_in`, with `setup` run on the fresh state before the snapshot.
fn build_state(cwd: &str, setup: impl FnOnce(&mut ClientShellState)) -> ClientShellState {
    let mut snap = snapshot();
    snap.panes = vec![ClientShellPane {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        label: None,
        title: None,
        cwd: Some(cwd.into()),
        foreground_cwd: Some(cwd.into()),
        focused: true,
        right_click_passthrough: false,
    }];
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    setup(&mut state);
    state.set_snapshot(Box::new(snap));
    state.set_pane_surface(surface());
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(Instant::now(), &mut outcome);
    for action in outcome.actions {
        if let ClientShellAction::Endpoint { request, .. } = action {
            if let Method::JonggrangRoot(params) = request.method {
                let roots = params
                    .cwds
                    .iter()
                    .map(|cwd| crate::api::schema::JonggrangRootEntry {
                        cwd: cwd.clone(),
                        root: std::path::Path::new(cwd)
                            .ancestors()
                            .find(|dir| dir.join(".jonggrang").is_dir())
                            .map(|dir| dir.display().to_string()),
                    })
                    .collect();
                state.handle_endpoint_result(
                    "boot-1",
                    &request.id,
                    Ok(crate::api::schema::ResponseResult::JonggrangRoot {
                        roots,
                        exe: Some("/srv/bin/jonggrang".into()),
                        exe_on_path: false,
                    }),
                );
            }
        }
    }
    state.sidebar_collapsed = false;
    state.sidebar_collapsed_manual = false;
    state
}

/// Resize to `cols`×`rows` and tick at `at`. Returns the `jonggrang.exec`
/// requests sent, as (root, args).
fn tick(
    state: &mut ClientShellState,
    cols: u16,
    rows: u16,
    at: Instant,
) -> (ClientShellInput, Vec<(String, Vec<String>)>) {
    state.last_composed_size = Some((cols, rows));
    let mut outcome = ClientShellInput::default();
    state.tick_auto_compact(at, &mut outcome);
    let execs = outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(params) => Some((params.root.clone(), params.args.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect();
    (outcome, execs)
}

fn args(action: &str) -> Vec<String> {
    vec!["compact".to_owned(), action.to_owned()]
}

#[test]
fn a_small_terminal_compacts_a_jonggrang_session_and_a_big_one_restores_it() {
    let project = Project::new();
    let mut state = state_in(&project.root());
    let t0 = Instant::now();

    // Big: nothing.
    let (_, execs) = tick(&mut state, 200, 50, t0);
    assert!(execs.is_empty());
    // Small, but not for a second yet.
    let (_, execs) = tick(&mut state, 120, 50, t0);
    assert!(execs.is_empty());
    assert!(!state.sidebar_collapsed);
    let (outcome, execs) = tick(&mut state, 120, 50, t0 + Duration::from_secs(1));
    assert_eq!(execs, vec![(project.root(), args("on"))]);
    assert!(state.sidebar_collapsed);
    assert!(outcome.resize);
    let notice = state.visible_endpoint_notice.as_ref().expect("toast");
    assert_eq!(
        format!("{}: {}", notice.title, notice.body),
        "Compact mode: workers hidden, board in tab 'board'"
    );
    // Still compact: no second `on`.
    let (_, execs) = tick(&mut state, 120, 50, t0 + Duration::from_secs(3));
    assert!(execs.is_empty());

    // Hysteresis: 145 columns is not big enough to leave.
    let (_, execs) = tick(&mut state, 145, 50, t0 + Duration::from_secs(4));
    let (_, more) = tick(&mut state, 145, 50, t0 + Duration::from_secs(6));
    assert!(execs.is_empty() && more.is_empty());
    assert!(state.auto_compact.active);

    let (_, execs) = tick(&mut state, 150, 40, t0 + Duration::from_secs(7));
    assert!(execs.is_empty(), "debounced");
    let (_, execs) = tick(&mut state, 150, 40, t0 + Duration::from_secs(8));
    assert_eq!(execs, vec![(project.root(), args("off"))]);
    assert!(!state.sidebar_collapsed);
    assert!(!state.auto_compact.active);
}

#[test]
fn a_plain_candi_session_only_collapses_the_sidebar() {
    let dir = std::env::temp_dir().display().to_string();
    let mut state = state_in(&dir);
    let t0 = Instant::now();
    tick(&mut state, 100, 30, t0);
    let (_, execs) = tick(&mut state, 100, 30, t0 + Duration::from_secs(1));
    assert!(execs.is_empty());
    assert!(state.sidebar_collapsed);
    assert!(state.visible_endpoint_notice.is_none());
    tick(&mut state, 200, 60, t0 + Duration::from_secs(2));
    let (_, execs) = tick(&mut state, 200, 60, t0 + Duration::from_secs(3));
    assert!(execs.is_empty());
    assert!(!state.sidebar_collapsed);
}

#[test]
fn a_sidebar_toggled_by_hand_is_left_alone() {
    let project = Project::new();
    let t0 = Instant::now();

    // Toggled before: compact mode does not collapse it.
    let mut state = state_in(&project.root());
    state.sidebar_collapsed_manual = true;
    tick(&mut state, 100, 30, t0);
    let (_, execs) = tick(&mut state, 100, 30, t0 + Duration::from_secs(1));
    assert_eq!(execs, vec![(project.root(), args("on"))]);
    assert!(!state.sidebar_collapsed);

    // Toggled during compact mode: leaving does not restore it.
    let mut state = state_in(&project.root());
    tick(&mut state, 100, 30, t0);
    tick(&mut state, 100, 30, t0 + Duration::from_secs(1));
    assert!(state.sidebar_collapsed);
    let mut outcome = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::ToggleSidebar),
        &mut outcome,
    );
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::ToggleSidebar),
        &mut outcome,
    );
    assert!(state.sidebar_collapsed);
    tick(&mut state, 200, 60, t0 + Duration::from_secs(2));
    let (_, execs) = tick(&mut state, 200, 60, t0 + Duration::from_secs(3));
    assert_eq!(execs, vec![(project.root(), args("off"))]);
    assert!(state.sidebar_collapsed, "the user's toggle wins");
}

#[test]
fn the_mobile_layout_takes_precedence_and_auto_compact_can_be_off() {
    let project = Project::new();
    let t0 = Instant::now();
    let mut state = state_in(&project.root());
    let mobile = state.config.mobile_width_threshold;
    tick(&mut state, mobile, 20, t0);
    let (_, execs) = tick(&mut state, mobile, 20, t0 + Duration::from_secs(2));
    assert!(execs.is_empty());
    assert!(!state.auto_compact.active);

    let mut state = state_in(&project.root());
    state.config.auto_compact = false;
    tick(&mut state, 100, 20, t0);
    let (_, execs) = tick(&mut state, 100, 20, t0 + Duration::from_secs(2));
    assert!(execs.is_empty());
    assert!(!state.sidebar_collapsed);
}

/// A second, online server ("remote-boot") whose panes are no jonggrang project.
fn remote_endpoint(state: &mut ClientShellState) -> ClientEndpointId {
    let profile = crate::client::endpoint::SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        label: "Build".into(),
        target: "dev@build.example".into(),
        session: "agents".into(),
        enabled: true,
    };
    let endpoint_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&endpoint_id, ClientEndpointStatus::Online);
    endpoint_id
}

/// The `jonggrang compact off` requests `outcome` sent, as (request id, root).
fn offs(outcome: &ClientShellInput) -> Vec<(String, String)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(params) if params.args == args("off") => {
                    Some((request.id.clone(), params.root.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn compact_is_undone_on_a_server_that_was_switched_away_and_retried_after_a_failure() {
    use crate::api::schema::{JonggrangExecOutcome, ResponseResult};
    let project = Project::new();
    let mut remote = None;
    let mut state = build_state(&project.root(), |state| {
        remote = Some(remote_endpoint(state));
    });
    let remote = remote.unwrap();
    let mut remote_snap = snapshot();
    remote_snap.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote, Box::new(remote_snap));
    let boot = state.snapshot.as_ref().unwrap().boot_id.clone();
    let t0 = Instant::now();
    let at = |secs| t0 + Duration::from_secs(secs);

    // Compact on the local server, then switch to the remote one.
    tick(&mut state, 100, 30, at(0));
    let (_, execs) = tick(&mut state, 100, 30, at(1));
    assert_eq!(execs, vec![(project.root(), args("on"))]);
    assert!(state.activate_endpoint_projection(&remote));

    // Leave compact while the remote is active: the local project waits.
    tick(&mut state, 200, 60, at(2));
    let (outcome, _) = tick(&mut state, 200, 60, at(3));
    assert!(!state.auto_compact.active);
    assert!(offs(&outcome).is_empty());
    assert_eq!(state.auto_compact.roots.len(), 1);

    // Back on the local server: `off` once, not again while it is in flight.
    assert!(state.activate_endpoint_projection(&ClientEndpointId::Local));
    let (outcome, _) = tick(&mut state, 200, 60, at(4));
    let sent = offs(&outcome);
    let [(request_id, root)] = sent.as_slice() else {
        panic!("one off expected: {sent:?}");
    };
    assert_eq!(root, &project.root());
    let (outcome, _) = tick(&mut state, 200, 60, at(5));
    assert!(offs(&outcome).is_empty(), "in flight");

    // It fails: kept, and not retried until the server is activated again.
    state.handle_endpoint_result(
        &boot,
        request_id,
        Err(ClientShellEndpointError {
            code: Some("internal".into()),
            message: "boom".into(),
        }),
    );
    assert_eq!(state.auto_compact.roots.len(), 1);
    let (outcome, _) = tick(&mut state, 200, 60, at(6));
    assert!(offs(&outcome).is_empty(), "no retry without an activation");
    assert!(state.activate_endpoint_projection(&remote));
    tick(&mut state, 200, 60, at(7));
    assert!(state.activate_endpoint_projection(&ClientEndpointId::Local));
    let (outcome, _) = tick(&mut state, 200, 60, at(8));
    let sent = offs(&outcome);
    let [(request_id, _)] = sent.as_slice() else {
        panic!("one retry expected: {sent:?}");
    };

    // It succeeds: the project is forgotten and nothing more is sent.
    state.handle_endpoint_result(
        &boot,
        request_id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
    );
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(Instant::now() + Duration::from_secs(1), &mut outcome);
    let poll_id = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExecResult(_) => Some(request.id.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("poll");
    state.handle_endpoint_result(
        &boot,
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }),
        }),
    );
    assert!(state.auto_compact.roots.is_empty());
    assert!(state.activate_endpoint_projection(&remote));
    tick(&mut state, 200, 60, at(9));
    assert!(state.activate_endpoint_projection(&ClientEndpointId::Local));
    let (outcome, _) = tick(&mut state, 200, 60, at(10));
    assert!(offs(&outcome).is_empty());
}

/// The `jonggrang.exec.result` polls `tick_jonggrang` sends at `at`.
fn polls(state: &mut ClientShellState, at: Instant) -> Vec<String> {
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(at, &mut outcome);
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExecResult(_) => Some(request.id.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn a_poll_answer_dropped_by_a_server_switch_is_polled_again() {
    use crate::api::schema::{JonggrangExecOutcome, ResponseResult};
    let project = Project::new();
    let mut remote = None;
    let mut state = build_state(&project.root(), |state| {
        remote = Some(remote_endpoint(state));
    });
    let remote = remote.unwrap();
    let mut remote_snap = snapshot();
    remote_snap.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote, Box::new(remote_snap));
    let boot = state.snapshot.as_ref().unwrap().boot_id.clone();
    let t0 = Instant::now();
    let at = |secs| t0 + Duration::from_secs(secs);

    // Compact on, then off, all on the local server: the off job starts.
    tick(&mut state, 100, 30, at(0));
    tick(&mut state, 100, 30, at(1));
    tick(&mut state, 200, 60, at(2));
    let (outcome, _) = tick(&mut state, 200, 60, at(3));
    let sent = offs(&outcome);
    let [(request_id, _)] = sent.as_slice() else {
        panic!("one off expected: {sent:?}");
    };
    state.handle_endpoint_result(
        &boot,
        request_id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-1".into() }),
    );
    let first = polls(&mut state, Instant::now() + Duration::from_secs(1));
    let [poll_id] = first.as_slice() else {
        panic!("one poll expected: {first:?}");
    };

    // Switch away before the answer: it is dropped.
    assert!(state.activate_endpoint_projection(&remote));
    let done = || {
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-1".into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: true,
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            }),
        })
    };
    state.handle_endpoint_result(&boot, poll_id, done());
    assert_eq!(state.auto_compact.roots.len(), 1);
    assert!(polls(&mut state, Instant::now() + Duration::from_secs(2)).is_empty());

    // Back on the local server: polled again (no second off), and forgotten.
    assert!(state.activate_endpoint_projection(&ClientEndpointId::Local));
    let (outcome, _) = tick(&mut state, 200, 60, at(4));
    assert!(offs(&outcome).is_empty(), "the job is still in flight");
    let again = polls(&mut state, Instant::now() + Duration::from_secs(3));
    let [poll_id] = again.as_slice() else {
        panic!("one poll expected: {again:?}");
    };
    state.handle_endpoint_result(&boot, poll_id, done());
    assert!(state.auto_compact.roots.is_empty());
    assert!(state.jonggrang_jobs.is_empty());
}
