use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};
use crate::input::TerminalKey;
use crossterm::event::KeyModifiers;

/// A fresh directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("candi-picker-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(path: &str, running: bool, session: Option<&str>) -> RecentProject {
    RecentProject {
        path: path.into(),
        name: Path::new(path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        running,
        session: session.map(str::to_owned),
        workspace: None,
    }
}

fn key(code: KeyCode) -> TerminalKey {
    TerminalKey::new(code, KeyModifiers::empty())
}

fn typed(text: &str) -> Vec<TerminalKey> {
    text.chars().map(|ch| key(KeyCode::Char(ch))).collect()
}

#[test]
fn filter_matches_every_word_in_name_or_path_ignoring_case() {
    let projects = [
        project("/home/u/code/jonggrang", true, None),
        project("/home/u/code/todo-demo", false, None),
        project("/srv/Shop", false, None),
    ];
    assert_eq!(filter_recent(&projects, ""), [0, 1, 2]);
    assert_eq!(filter_recent(&projects, "code"), [0, 1]);
    assert_eq!(filter_recent(&projects, "CODE todo"), [1]);
    assert_eq!(filter_recent(&projects, "shop"), [2]);
    assert!(filter_recent(&projects, "nothing").is_empty());
}

#[test]
fn list_rows_are_filtered_recent_then_the_fixed_rows() {
    let mut picker = ProjectPickerOverlay::new(
        PathBuf::from("/home/u"),
        RecentState::Loaded(vec![
            project("/a/one", false, None),
            project("/a/two", false, None),
        ]),
    );
    let fixed = FixedRow::ALL.map(PickerRow::Fixed);
    assert_eq!(picker.rows().len(), 5);
    for k in typed("two") {
        picker.handle_key(&k);
    }
    assert_eq!(picker.rows()[0], PickerRow::Recent(1));
    assert_eq!(picker.rows()[1..], fixed);
    assert_eq!(
        picker.handle_key(&key(KeyCode::Enter)),
        KeyResult::Done(PickerAction::OpenProject {
            path: PathBuf::from("/a/two")
        })
    );
}

#[test]
fn parse_projects_reads_the_jonggrang_shape() {
    let stdout = r#"{"projects":[
        {"path":"/r/a","name":"a","last_used":1,"last_session":"default","status":"running","running":true,"session":"default","workspace":"w1"},
        {"path":"/r/b","name":"b","last_used":0,"last_session":null,"status":"stopped","running":false,"session":null,"workspace":null},
        {"name":"no path"}
    ]}"#;
    let rows = parse_projects(stdout).expect("rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].status().as_deref(),
        Some("running in session default")
    );
    assert_eq!(rows[1].status(), None);
    assert_eq!(
        project("/x", true, None).status().as_deref(),
        Some("running")
    );
    assert_eq!(parse_projects(r#"{"projects":[]}"#), Some(vec![]));
    assert_eq!(parse_projects("error: unrecognized subcommand"), None);
    assert_eq!(parse_projects("[]"), None);
}

#[test]
fn browse_completes_directories_only() {
    let tmp = TempDir::new("browse");
    for dir in ["alpha", "alpine", "beta", ".hidden"] {
        std::fs::create_dir(tmp.0.join(dir)).unwrap();
    }
    std::fs::write(tmp.0.join("alpaca.txt"), "x").unwrap();
    let base = format!("{}/", tmp.0.display());
    let home = Path::new("/nonexistent-home");

    let all = dir_matches(&base, home);
    assert_eq!(
        all,
        [
            format!("{base}alpha/"),
            format!("{base}alpine/"),
            format!("{base}beta/")
        ]
    );
    let al = dir_matches(&format!("{base}al"), home);
    assert_eq!(al.len(), 2, "files never match: {al:?}");
    assert_eq!(
        complete_dir(&format!("{base}al"), &al),
        format!("{base}alp")
    );
    let b = dir_matches(&format!("{base}b"), home);
    assert_eq!(
        complete_dir(&format!("{base}b"), &b),
        format!("{base}beta/")
    );
    assert_eq!(
        dir_matches(&format!("{base}."), home),
        [format!("{base}.hidden/")]
    );
    assert_eq!(complete_dir("/zz", &[]), "/zz");
    assert!(dir_matches("relative/", home).is_empty());

    // `~` is the home directory and stays written as `~`.
    let tilde = dir_matches("~/al", &tmp.0);
    assert_eq!(tilde, ["~/alpha/", "~/alpine/"]);

    assert_eq!(
        resolve_dir(&format!("{base}beta/"), home),
        Ok(tmp.0.join("beta"))
    );
    assert_eq!(resolve_dir("~/beta", &tmp.0), Ok(tmp.0.join("beta")));
    assert!(resolve_dir(&format!("{base}alpaca.txt"), home).is_err());
    assert!(resolve_dir("  ", home).is_err());
}

#[test]
fn browse_view_keys_complete_choose_and_open() {
    let tmp = TempDir::new("browse-keys");
    for dir in ["one", "two"] {
        std::fs::create_dir(tmp.0.join(dir)).unwrap();
    }
    let mut picker = ProjectPickerOverlay::new(tmp.0.clone(), RecentState::Unavailable);
    // No Recent: Browse folder… is the first row.
    assert_eq!(picker.handle_key(&key(KeyCode::Enter)), KeyResult::Repaint);
    let PickerView::Browse { input, matches, .. } = &picker.view else {
        panic!("browse view");
    };
    assert_eq!(input.as_str(), format!("{}/", tmp.0.display()));
    assert_eq!(matches.len(), 2);
    for k in typed("t") {
        picker.handle_key(&k);
    }
    picker.handle_key(&key(KeyCode::Tab));
    let PickerView::Browse { input, .. } = &picker.view else {
        panic!("browse view");
    };
    assert_eq!(input.as_str(), format!("{}/two/", tmp.0.display()));
    assert_eq!(
        picker.handle_key(&key(KeyCode::Enter)),
        KeyResult::Done(PickerAction::OpenProject {
            path: tmp.0.join("two")
        })
    );

    // ↑↓ picks among the matches; esc goes back to the list.
    let mut picker = ProjectPickerOverlay::new(tmp.0.clone(), RecentState::Unavailable);
    picker.handle_key(&key(KeyCode::Enter));
    picker.handle_key(&key(KeyCode::Down));
    assert_eq!(
        picker.handle_key(&key(KeyCode::Enter)),
        KeyResult::Done(PickerAction::OpenProject {
            path: tmp.0.join("one")
        })
    );
    let mut picker = ProjectPickerOverlay::new(tmp.0.clone(), RecentState::Unavailable);
    picker.handle_key(&key(KeyCode::Enter));
    for k in typed("nope") {
        picker.handle_key(&k);
    }
    assert_eq!(picker.handle_key(&key(KeyCode::Enter)), KeyResult::Repaint);
    assert!(picker.error.is_some());
    picker.handle_key(&key(KeyCode::Esc));
    assert!(matches!(picker.view, PickerView::List));
    assert_eq!(picker.handle_key(&key(KeyCode::Esc)), KeyResult::Cancel);
}

#[test]
fn new_project_names_are_validated_before_anything_is_created() {
    let tmp = TempDir::new("new");
    std::fs::create_dir(tmp.0.join("taken")).unwrap();
    let parent = tmp.0.display().to_string();
    let home = tmp.0.as_path();
    assert_eq!(
        new_project_path("shop", &parent, home),
        Ok(tmp.0.join("shop"))
    );
    assert_eq!(
        new_project_path(" shop ", "~", home),
        Ok(tmp.0.join("shop"))
    );
    for bad in ["", "  ", ".", "..", "a/b", "-x", "taken"] {
        assert!(new_project_path(bad, &parent, home).is_err(), "{bad:?}");
    }
    assert!(new_project_path("shop", "relative", home).is_err());
    assert!(new_project_path("shop", "/nonexistent-parent-dir", home).is_err());
    assert!(new_project_path("shop", "", home).is_err());
    assert!(!tmp.0.join("shop").exists(), "validation creates nothing");

    let path = tmp.0.join("shop");
    create_project(&path).unwrap();
    assert!(path.is_dir());
    if std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_ok()
    {
        assert!(path.join(".git").exists(), "git init ran");
    }
    assert!(
        create_project(&path).is_err(),
        "an existing folder is refused"
    );
}

#[test]
fn new_project_defaults_to_the_parent_of_the_most_recent_project() {
    let tmp = TempDir::new("parent");
    std::fs::create_dir(tmp.0.join("p")).unwrap();
    let home = Path::new("/home/u");
    let recent = [project(&tmp.0.join("p").display().to_string(), false, None)];
    assert_eq!(default_parent(&recent, home), tmp.0);
    assert_eq!(default_parent(&[], home), home);
    let gone = [project("/nonexistent-x/y", false, None)];
    assert_eq!(default_parent(&gone, home), home);

    // Through the keys: type a name, ↵ creates it under the default parent.
    let mut picker = ProjectPickerOverlay::new(
        PathBuf::from("/home/u"),
        RecentState::Loaded(recent.to_vec()),
    );
    picker.selected = 2; // Recent, Browse folder…, New project…
    assert_eq!(picker.handle_key(&key(KeyCode::Enter)), KeyResult::Repaint);
    let PickerView::New { parent, .. } = &picker.view else {
        panic!("new view");
    };
    assert_eq!(parent.as_str(), tmp.0.display().to_string());
    assert_eq!(picker.handle_key(&key(KeyCode::Enter)), KeyResult::Repaint);
    assert!(picker.error.is_some(), "an empty name is refused");
    for k in typed("fresh") {
        picker.handle_key(&k);
    }
    assert_eq!(
        picker.handle_key(&key(KeyCode::Enter)),
        KeyResult::Done(PickerAction::NewProject {
            path: tmp.0.join("fresh")
        })
    );
    assert!(tmp.0.join("fresh").is_dir());
}

// ── The picker inside the shell ──────────────────────────────────────────

fn shell(picker: bool, prompt_name: bool) -> ClientShellState {
    let mut config = crate::config::Config::default();
    config.ui.new_workspace_picker = picker;
    config.ui.prompt_new_workspace_name = prompt_name;
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&config));
    state.set_snapshot(Box::new(crate::client::shell::tests::snapshot()));
    state
}

fn new_workspace(state: &mut ClientShellState) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewWorkspace),
        &mut outcome,
    );
    outcome
}

fn methods(outcome: &ClientShellInput) -> Vec<(String, &Method)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => {
                Some((request.id.clone(), &request.method))
            }
            _ => None,
        })
        .collect()
}

fn press(state: &mut ClientShellState, code: KeyCode) -> ClientShellInput {
    let mut outcome = ClientShellInput::default();
    state.route_overlay_key(&key(code), &mut outcome);
    outcome
}

fn picker(state: &ClientShellState) -> &ProjectPickerOverlay {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ProjectPicker(picker)) => picker,
        _ => panic!("the picker is open"),
    }
}

/// Answer the Recent query: the exec start, then the poll with `outcome`.
fn answer_projects(
    state: &mut ClientShellState,
    request_id: &str,
    outcome: Option<JonggrangExecOutcome>,
) {
    let Some(outcome) = outcome else {
        state.handle_endpoint_result(
            "boot-1",
            request_id,
            Err(ClientShellEndpointError {
                code: Some("jonggrang_unavailable".into()),
                message: "jonggrang is not installed".into(),
            }),
        );
        return;
    };
    state.handle_endpoint_result(
        "boot-1",
        request_id,
        Ok(ResponseResult::JonggrangExecStarted { job: "jg-9".into() }),
    );
    let mut poll = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut poll,
    );
    let (poll_id, _) = methods(&poll)
        .into_iter()
        .find(|(_, m)| matches!(m, Method::JonggrangExecResult(_)))
        .expect("poll");
    state.handle_endpoint_result(
        "boot-1",
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: "jg-9".into(),
            progress: None,
            outcome: Some(outcome),
        }),
    );
}

#[test]
fn new_workspace_opens_the_picker_and_asks_for_recent_projects() {
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let sent = methods(&outcome);
    let [(id, Method::JonggrangExec(params))] = sent.as_slice() else {
        panic!("only the Recent query is sent: {sent:?}");
    };
    assert_eq!(params.args, projects_args());
    assert_eq!(params.root, "/");
    assert_eq!(picker(&state).recent, RecentState::Loading);
    let id = id.clone();
    answer_projects(
        &mut state,
        &id,
        Some(JonggrangExecOutcome {
            success: true,
            exit_code: Some(0),
            stdout: r#"{"projects":[{"path":"/tmp","name":"tmp","running":false,"session":null}]}"#
                .into(),
            stderr: String::new(),
        }),
    );
    assert_eq!(
        picker(&state).recent,
        RecentState::Loaded(vec![project("/tmp", false, None)])
    );
    // A stopped project: its placeholder space and `jonggrang up`.
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    let [(_, Method::WorkspaceCreate(params)), (_, Method::JonggrangExec(up))] = sent.as_slice()
    else {
        panic!("placeholder and up: {sent:?}");
    };
    assert_eq!(params.cwd.as_deref(), Some("/tmp"));
    assert_eq!(up.root, "/tmp");
}

#[test]
fn esc_cancels_and_creates_nothing() {
    let mut state = shell(true, false);
    new_workspace(&mut state);
    let outcome = press(&mut state, KeyCode::Esc);
    assert!(state.overlay.is_none());
    assert!(methods(&outcome).is_empty());
}

#[test]
fn without_jonggrang_the_picker_still_offers_browse_new_and_empty_shell() {
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(&mut state, &id, None);
    assert_eq!(picker(&state).recent, RecentState::Unavailable);
    assert!(
        state.visible_endpoint_notice.is_none(),
        "no jonggrang is not an error"
    );
    assert_eq!(
        picker(&state).rows(),
        FixedRow::ALL.map(PickerRow::Fixed).to_vec()
    );

    // A failing command (an old jonggrang without `projects`) is the same.
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(
        &mut state,
        &id,
        Some(JonggrangExecOutcome {
            success: false,
            exit_code: Some(2),
            stdout: String::new(),
            stderr: "error: unrecognized subcommand 'projects'".into(),
        }),
    );
    assert_eq!(picker(&state).recent, RecentState::Unavailable);
    assert!(state.visible_endpoint_notice.is_none());

    // Empty shell: today's new workspace.
    press(&mut state, KeyCode::Up);
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    let [(_, Method::WorkspaceCreate(params))] = sent.as_slice() else {
        panic!("empty shell creates the workspace: {sent:?}");
    };
    assert_eq!(params.cwd, None);
    assert_eq!(params.source_workspace_id.as_deref(), Some("ws_1"));
}

#[test]
fn empty_shell_keeps_the_name_prompt() {
    let mut state = shell(true, true);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(&mut state, &id, None);
    press(&mut state, KeyCode::Up);
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(methods(&outcome).is_empty());
    assert!(matches!(state.overlay, Some(ClientShellOverlay::Rename(_))));
}

#[test]
fn picker_off_is_the_old_new_workspace() {
    let mut state = shell(false, false);
    let outcome = new_workspace(&mut state);
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    let [(_, Method::WorkspaceCreate(params))] = sent.as_slice() else {
        panic!("a workspace at once: {sent:?}");
    };
    assert_eq!(params.cwd, None);

    let mut state = shell(false, true);
    let outcome = new_workspace(&mut state);
    assert!(methods(&outcome).is_empty());
    assert!(matches!(state.overlay, Some(ClientShellOverlay::Rename(_))));
}

#[test]
fn the_picker_draws_its_rows() {
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(
        &mut state,
        &id,
        Some(JonggrangExecOutcome {
            success: true,
            exit_code: Some(0),
            stdout:
                r#"{"projects":[{"path":"/srv/shop","name":"shop","running":true,"session":"s1"}]}"#
                    .into(),
            stderr: String::new(),
        }),
    );
    let mut buffer = Buffer::empty(Rect::new(0, 0, 100, 30));
    let overlay = state.overlay.as_ref().unwrap();
    let snapshot = crate::client::shell::tests::snapshot();
    let drawn = crate::client::shell::render::render_client_overlay(
        &mut buffer,
        overlay,
        &snapshot,
        &state.endpoints,
        &state.active_endpoint_id,
        &state.config.keybinds,
        false,
        &state.config.palette,
    )
    .expect("drawn");
    let text: String = (drawn.area.y..drawn.area.bottom())
        .map(|y| {
            (drawn.area.x..drawn.area.right())
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect::<String>()
                + "\n"
        })
        .collect();
    for needle in [
        "Open project",
        "Recent",
        "/srv/shop",
        "running in session s1",
        "Browse folder…",
        "New project…",
        "Empty shell",
    ] {
        assert!(text.contains(needle), "{needle:?} in\n{text}");
    }
    assert!(drawn.cursor.is_some(), "the filter has the cursor");
}

// ── Picking a project starts its team (`up.rs`) ──────────────────────────

fn current() -> String {
    crate::client::session_switch::current_session_name()
}

/// The shell with the picker open and Recent answered with `projects`.
fn picker_with(projects: serde_json::Value) -> ClientShellState {
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(
        &mut state,
        &id,
        Some(JonggrangExecOutcome {
            success: true,
            exit_code: Some(0),
            stdout: serde_json::json!({ "projects": projects }).to_string(),
            stderr: String::new(),
        }),
    );
    state
}

/// `workspace.create`'s answer: the new space `workspace_id`.
fn workspace_created(workspace_id: &str) -> ResponseResult {
    serde_json::from_value(serde_json::json!({
        "type": "workspace_created",
        "workspace": {
            "workspace_id": workspace_id, "number": 1, "label": "p", "focused": true,
            "pane_count": 1, "tab_count": 1, "active_tab_id": "t_9", "agent_status": "idle"
        },
        "tab": {
            "tab_id": "t_9", "workspace_id": workspace_id, "number": 1, "label": "1",
            "focused": true, "pane_count": 1, "agent_status": "idle"
        },
        "root_pane": {
            "pane_id": "p_9", "terminal_id": "term_9", "workspace_id": workspace_id,
            "tab_id": "t_9", "focused": true, "agent_status": "idle", "revision": 0
        }
    }))
    .expect("workspace_created")
}

/// Start the job `exec_id` as `job` and poll it once: `Ok(outcome)` ends
/// it, `Err(progress)` reports it still running.
fn answer_job(
    state: &mut ClientShellState,
    exec_id: Option<&str>,
    job: &str,
    result: Result<JonggrangExecOutcome, &str>,
) -> ClientShellInput {
    if let Some(exec_id) = exec_id {
        state.handle_endpoint_result(
            "boot-1",
            exec_id,
            Ok(ResponseResult::JonggrangExecStarted { job: job.into() }),
        );
    }
    let mut poll = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(5),
        &mut poll,
    );
    let (poll_id, _) = methods(&poll)
        .into_iter()
        .find(|(_, m)| matches!(m, Method::JonggrangExecResult(p) if p.job == job))
        .expect("poll");
    let (outcome, progress) = match result {
        Ok(outcome) => (Some(outcome), None),
        Err(progress) => (None, Some(progress.to_owned())),
    };
    let (repaint, actions) = state.handle_endpoint_result(
        "boot-1",
        &poll_id,
        Ok(ResponseResult::JonggrangExecResult {
            job: job.into(),
            outcome,
            progress,
        }),
    );
    ClientShellInput {
        repaint,
        actions,
        ..ClientShellInput::default()
    }
}

fn up_outcome(success: bool, stdout: &str, stderr: &str) -> JonggrangExecOutcome {
    JonggrangExecOutcome {
        success,
        exit_code: Some(if success { 0 } else { 1 }),
        stdout: stdout.into(),
        stderr: stderr.into(),
    }
}

fn loading_text(state: &ClientShellState) -> String {
    let up = state.focused_project_up().expect("a loading screen");
    let area = Rect::new(0, 0, 90, 30);
    let mut buffer = Buffer::empty(area);
    up::render_project_up(&mut buffer, area, up, 0, &state.config.palette);
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol().to_owned())
                .collect::<String>()
                + "\n"
        })
        .collect()
}

/// Pick the only Recent project (stopped) and answer the placeholder as
/// `ws_1` (the snapshot's focused space). Returns the up exec request id.
fn start_stopped(state: &mut ClientShellState) -> String {
    let outcome = press(state, KeyCode::Enter);
    let sent = methods(&outcome);
    let [(create_id, Method::WorkspaceCreate(create)), (exec_id, Method::JonggrangExec(exec))] =
        sent.as_slice()
    else {
        panic!("placeholder and up: {sent:?}");
    };
    assert_eq!(create.cwd.as_deref(), Some("/srv/shop"));
    assert_eq!(create.label.as_deref(), Some("shop"));
    assert!(create.focus);
    assert_eq!(exec.root, "/srv/shop");
    assert_eq!(
        exec.args,
        ["up", "--session", current().as_str(), "--no-interactive"]
    );
    assert!(crate::api::schema::jonggrang_exec_allowed(&exec.args));
    let (create_id, exec_id) = (create_id.clone(), exec_id.clone());
    state.handle_endpoint_result("boot-1", &create_id, Ok(workspace_created("ws_1")));
    exec_id
}

fn stopped_shop() -> ClientShellState {
    picker_with(serde_json::json!([
        {"path": "/srv/shop", "name": "shop", "running": false, "session": null, "workspace": null}
    ]))
}

fn sent_workspace_ops(outcome: &ClientShellInput) -> (Vec<String>, Vec<String>) {
    let mut focus = Vec::new();
    let mut close = Vec::new();
    for (_, method) in methods(outcome) {
        match method {
            Method::WorkspaceFocus(target) => focus.push(target.workspace_id.clone()),
            Method::WorkspaceClose(params) => close.push(params.workspace_id.clone()),
            _ => {}
        }
    }
    (focus, close)
}

#[test]
fn up_workspace_reads_the_last_line_of_up() {
    let stdout =
        "· starting lead\n\n✔ workspace w7 (jonggrang:shop)\n  attach:  jonggrang attach\n";
    assert_eq!(up::up_workspace(stdout).as_deref(), Some("w7"));
    assert_eq!(up::up_workspace("team already running in session s"), None);
}

#[test]
fn a_project_running_in_this_session_is_only_focused() {
    let mut state = picker_with(serde_json::json!([
        {"path": "/srv/shop", "name": "shop", "running": true, "session": current(), "workspace": "w5"}
    ]));
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    let [(_, Method::WorkspaceFocus(target))] = sent.as_slice() else {
        panic!("only a focus, no up: {sent:?}");
    };
    assert_eq!(target.workspace_id, "w5");
    assert!(state.project_ups.is_empty());
}

#[test]
fn a_project_running_in_another_session_asks_then_switches() {
    let other = format!("{}-other", current());
    let projects = serde_json::json!([
        {"path": "/srv/shop", "name": "shop", "running": true, "session": other, "workspace": "w5"}
    ]);
    // esc cancels: back to the list, nothing sent.
    let mut state = picker_with(projects.clone());
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(methods(&outcome).is_empty());
    assert!(matches!(
        picker(&state).view,
        PickerView::ConfirmSwitch { ref session, .. } if *session == other
    ));
    // The centered confirmation.
    let mut buffer = Buffer::empty(Rect::new(0, 0, 100, 30));
    let snapshot = crate::client::shell::tests::snapshot();
    let drawn = crate::client::shell::render::render_client_overlay(
        &mut buffer,
        state.overlay.as_ref().unwrap(),
        &snapshot,
        &state.endpoints,
        &state.active_endpoint_id,
        &state.config.keybinds,
        false,
        &state.config.palette,
    )
    .expect("drawn");
    let text: String = (drawn.area.y..drawn.area.bottom())
        .flat_map(|y| (drawn.area.x..drawn.area.right()).map(move |x| (x, y)))
        .map(|(x, y)| buffer[(x, y)].symbol().to_owned())
        .collect();
    assert!(
        text.contains(&format!(
            "shop is already running in session {other}. Open it?"
        )),
        "{text}"
    );
    let outcome = press(&mut state, KeyCode::Esc);
    assert!(methods(&outcome).is_empty());
    assert_eq!(outcome.session_switch, None);
    assert!(matches!(picker(&state).view, PickerView::List));

    // ↵: `up --session <other>` focuses the space there (never in this
    // session), then the client switches.
    let mut state = picker_with(projects);
    press(&mut state, KeyCode::Enter);
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(state.overlay.is_none());
    assert!(state.project_ups.is_empty(), "no placeholder, no team here");
    let sent = methods(&outcome);
    let [(exec_id, Method::JonggrangExec(exec))] = sent.as_slice() else {
        panic!("only up for the other session: {sent:?}");
    };
    assert_eq!(
        exec.args,
        ["up", "--session", other.as_str(), "--no-interactive"]
    );
    assert_eq!(outcome.session_switch, None, "after up focused the space");
    let exec_id = exec_id.clone();
    answer_job(
        &mut state,
        Some(&exec_id),
        "jg-s",
        Ok(up_outcome(true, "team already running in session x", "")),
    );
    let mut tick = ClientShellInput::default();
    state.tick_jonggrang(std::time::Instant::now(), &mut tick);
    assert_eq!(tick.session_switch.as_deref(), Some(other.as_str()));
}

#[test]
fn a_stopped_project_gets_a_loading_space_then_the_team_space() {
    let mut state = stopped_shop();
    let exec_id = start_stopped(&mut state);
    let text = loading_text(&state);
    assert!(text.contains("Initializing shop… (jonggrang up)"), "{text}");

    // Progress while up runs.
    let outcome = answer_job(
        &mut state,
        Some(&exec_id),
        "jg-u",
        Err("· starting lead claude"),
    );
    assert!(outcome.repaint);
    assert!(loading_text(&state).contains("· starting lead claude"));
    // Keys do not reach the placeholder's shell meanwhile.
    let typed = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('x')))]);
    assert!(typed.requests.is_empty(), "swallowed");

    // Success: focus the team's space, close the placeholder.
    let outcome = answer_job(
        &mut state,
        None,
        "jg-u",
        Ok(up_outcome(true, "\n✔ workspace w9 (jonggrang:shop)\n", "")),
    );
    assert_eq!(
        sent_workspace_ops(&outcome),
        (vec!["w9".to_owned()], vec!["ws_1".to_owned()])
    );
    assert!(state.project_ups.is_empty());
    assert!(state.focused_project_up().is_none());
    let typed = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('x')))]);
    assert!(!typed.requests.is_empty(), "keys reach the shell again");
}

#[test]
fn a_finished_up_falls_back_to_the_space_labelled_after_the_project() {
    let mut state = stopped_shop();
    let mut snapshot = crate::client::shell::tests::snapshot();
    let mut team = snapshot.workspaces[0].clone();
    team.workspace_id = "w_team".into();
    team.label = "jonggrang:shop".into();
    team.focused = false;
    snapshot.workspaces.push(team);
    state.set_snapshot(Box::new(snapshot));
    let exec_id = start_stopped(&mut state);
    let outcome = answer_job(
        &mut state,
        Some(&exec_id),
        "jg-u",
        Ok(up_outcome(
            true,
            "team already running in session default",
            "",
        )),
    );
    assert_eq!(
        sent_workspace_ops(&outcome),
        (vec!["w_team".to_owned()], vec!["ws_1".to_owned()])
    );
}

#[test]
fn a_failed_up_offers_retry_shell_and_close() {
    let mut state = stopped_shop();
    let exec_id = start_stopped(&mut state);
    answer_job(
        &mut state,
        Some(&exec_id),
        "jg-u",
        Ok(up_outcome(
            false,
            "· setting up\n",
            "Error: claude is not installed\n",
        )),
    );
    let text = loading_text(&state);
    assert!(text.contains("Could not start shop"), "{text}");
    assert!(text.contains("claude is not installed"), "{text}");
    assert!(text.contains("· setting up"), "{text}");
    assert!(text.contains("r retry"), "{text}");

    // r: up again, the loading screen spins again.
    let outcome = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('r')))]);
    let sent = methods(&outcome);
    let [(retry_id, Method::JonggrangExec(exec))] = sent.as_slice() else {
        panic!("up again: {sent:?}");
    };
    assert_eq!(exec.args[0], "up");
    assert!(loading_text(&state).contains("Initializing shop"));
    let retry_id = retry_id.clone();
    answer_job(
        &mut state,
        Some(&retry_id),
        "jg-r",
        Ok(up_outcome(false, "", "Error: still broken\n")),
    );
    assert!(loading_text(&state).contains("still broken"));

    // s: drop the screen, keep the placeholder's shell.
    let outcome = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('s')))]);
    assert!(methods(&outcome).is_empty());
    assert!(state.focused_project_up().is_none());

    // esc: close the placeholder.
    let mut state = stopped_shop();
    let exec_id = start_stopped(&mut state);
    answer_job(
        &mut state,
        Some(&exec_id),
        "jg-u",
        Ok(up_outcome(false, "", "Error: nope\n")),
    );
    let outcome = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Esc))]);
    assert_eq!(
        sent_workspace_ops(&outcome),
        (vec![], vec!["ws_1".to_owned()])
    );
    assert!(state.project_ups.is_empty());
}

#[test]
fn browse_and_new_open_a_folder_through_up() {
    let tmp = TempDir::new("up-browse");
    let mut state = shell(true, false);
    state.run_picker_action(
        PickerAction::NewProject {
            path: tmp.0.clone(),
        },
        &mut ClientShellInput::default(),
    );
    let up = &state.project_ups[0];
    assert_eq!(up.dir, tmp.0.display().to_string());
    assert_eq!(up.status, up::ProjectUpStatus::Running);
}

#[test]
fn a_remote_client_has_no_browse_or_new_project() {
    let mut state = shell(true, false);
    state.remote_client = true;
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(&mut state, &id, None);
    assert_eq!(
        picker(&state).rows(),
        vec![PickerRow::Fixed(FixedRow::EmptyShell)]
    );
    let mut picker = ProjectPickerOverlay::new(PathBuf::from("/h"), RecentState::Unavailable);
    picker.local_files = false;
    assert_eq!(picker.rows(), vec![PickerRow::Fixed(FixedRow::EmptyShell)]);
}

// ── Long paths and session names fit the row ─────────────────────────────

#[test]
fn truncate_path_keeps_the_start_and_the_last_components() {
    let path = "~/src/clients/acme/monorepo/services/deep/project";
    assert_eq!(truncate_path(path, 80), path);
    let cut = truncate_path(path, 24);
    assert!(
        unicode_width::UnicodeWidthStr::width(cut.as_str()) <= 24,
        "{cut}"
    );
    assert!(cut.starts_with("~/"), "{cut}");
    assert!(cut.ends_with("/deep/project"), "{cut}");
    assert!(cut.contains('…'), "{cut}");
    assert_eq!(truncate_path(path, 20), "~/src/…/deep/project");
    // An absolute path keeps its first name; wide characters count double.
    let wide = "/srv/日本語/ずっと深い/フォルダ/プロジェクト";
    let cut = truncate_path(wide, 24);
    assert!(
        unicode_width::UnicodeWidthStr::width(cut.as_str()) <= 24,
        "{cut}"
    );
    assert!(cut.starts_with("/srv/…/"), "{cut}");
    assert!(cut.ends_with("プロジェクト"), "{cut}");
    // Not even first and last fit: cut in the middle, still within max.
    let cut = truncate_path("~/a/very-long-last-component-name", 10);
    assert!(
        unicode_width::UnicodeWidthStr::width(cut.as_str()) <= 10,
        "{cut}"
    );
}

#[test]
fn status_shortens_but_never_disappears() {
    let p = project("/srv/shop", true, Some("feature-branch-review-session"));
    let full = "running in session feature-branch-review-session";
    assert_eq!(p.status_fitted(80).as_deref(), Some(full));
    let short = p.status_fitted(20).unwrap();
    assert!(short.starts_with("running: "), "{short}");
    assert!(unicode_width::UnicodeWidthStr::width(short.as_str()) <= 20);
    assert_eq!(p.status_fitted(8).as_deref(), Some("running"));
    assert_eq!(p.status_fitted(0).as_deref(), Some("running"));
    let stopped = project("/srv/shop", false, None);
    assert_eq!(stopped.status_fitted(80), None);
}

/// The picker of `state` drawn in a `width`×30 terminal, as text rows.
fn drawn_rows(state: &ClientShellState, width: u16) -> Vec<String> {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 30));
    let overlay = state.overlay.as_ref().unwrap();
    let snapshot = crate::client::shell::tests::snapshot();
    let drawn = crate::client::shell::render::render_client_overlay(
        &mut buffer,
        overlay,
        &snapshot,
        &state.endpoints,
        &state.active_endpoint_id,
        &state.config.keybinds,
        false,
        &state.config.palette,
    )
    .expect("drawn");
    (drawn.area.y..drawn.area.bottom())
        .map(|y| {
            let mut row = String::new();
            let mut x = drawn.area.x;
            while x < drawn.area.right() {
                let symbol = buffer[(x, y)].symbol();
                row.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            row
        })
        .collect()
}

#[test]
fn a_long_path_is_cut_and_the_status_stays_whole() {
    let long = "/home/someone/src/clients/acme/monorepo/services/deep/project";
    let session = "feature-branch-review-session";
    let state = picker_with(serde_json::json!([
        { "path": long, "name": "project", "running": true, "session": session },
    ]));
    // 80 columns: the whole status, right-aligned, and the path's ends.
    let rows = drawn_rows(&state, 80);
    let row = rows
        .iter()
        .find(|row| row.contains("running"))
        .unwrap_or_else(|| panic!("a running row in\n{}", rows.join("\n")));
    let status = format!("running in session {session}");
    assert!(
        row.trim_end_matches('│').trim_end().ends_with(&status),
        "whole status at the right edge: {row:?}"
    );
    assert!(row.contains("…/project"), "{row:?}");
    assert!(row.contains("/home/"), "{row:?}");

    // 50 columns: the status shortens but stays, and so does the path's end.
    let rows = drawn_rows(&state, 50);
    let row = rows
        .iter()
        .find(|row| row.contains("running"))
        .unwrap_or_else(|| panic!("a running row in\n{}", rows.join("\n")));
    let end = row.trim_end_matches('│').trim_end();
    assert!(end.contains("running: "), "shortened status: {row:?}");
    assert!(end.ends_with("session"), "the session's end shows: {row:?}");
    assert!(row.contains("project"), "{row:?}");
    assert!(row.contains('…'), "{row:?}");
}
