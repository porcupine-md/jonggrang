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
    assert_eq!(picker.rows().len(), 6);
    assert_eq!(
        FixedRow::ALL.map(FixedRow::label),
        [
            "Browse folder…",
            "New project…",
            "Clone from git…",
            "Empty shell"
        ]
    );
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
fn browse_helpers_split_reuse_and_build_args() {
    assert_eq!(split_typed("~/src/je"), Some(("~/src/", "je")));
    assert_eq!(split_typed("/"), Some(("/", "")));
    assert_eq!(split_typed("relative/x"), None);
    assert_eq!(split_typed("~user/x"), None);
    assert_eq!(split_typed("nothing"), None);
    assert_eq!(ls_args("~/", ""), ["--json", "projects", "ls", "~/"]);
    assert_eq!(
        ls_args("/srv/", ".c"),
        ["--json", "projects", "ls", "/srv/", "--prefix=.c"]
    );
    assert!(crate::api::schema::jonggrang_exec_allowed(&ls_args(
        "/srv/", ".c"
    )));

    let listing = Listing {
        dir_part: "~/".into(),
        prefix: String::new(),
        names: vec!["alpha".into(), "alpine".into(), "beta".into()],
        truncated: false,
    };
    assert_eq!(
        listing_matches(&listing, "~/al"),
        Some(vec!["~/alpha/".to_owned(), "~/alpine/".to_owned()])
    );
    assert_eq!(
        listing_matches(&listing, "~/"),
        Some(vec![
            "~/alpha/".to_owned(),
            "~/alpine/".to_owned(),
            "~/beta/".to_owned()
        ])
    );
    // Another folder, a hidden name, or a cut list asks again.
    assert_eq!(listing_matches(&listing, "~/alpha/"), None);
    assert_eq!(listing_matches(&listing, "~/."), None);
    let cut = Listing {
        truncated: true,
        ..listing.clone()
    };
    assert_eq!(listing_matches(&cut, "~/a"), None);
    assert!(listing_matches(&cut, "~/").is_some());
    let al = Listing {
        prefix: "al".into(),
        ..listing
    };
    assert_eq!(
        listing_matches(&al, "~/a"),
        None,
        "a shorter name asks again"
    );

    let matches = ["~/alpha/".to_owned(), "~/alpine/".to_owned()];
    assert_eq!(complete_dir("~/al", &matches), "~/alp");
    assert_eq!(complete_dir("~/b", &["~/beta/".to_owned()]), "~/beta/");
    assert_eq!(complete_dir("/zz", &[]), "/zz");

    assert_eq!(
        open_args("/srv/shop/").unwrap(),
        ["--json", "projects", "ls", "/srv/shop/"]
    );
    assert_eq!(open_args("code").unwrap()[3], "~/code");
    assert!(open_args("  ").is_err());

    assert_eq!(
        new_args(" shop ", Some("~")).unwrap(),
        ["--json", "projects", "new", "~", "shop"]
    );
    assert_eq!(
        new_args(" shop ", None).unwrap(),
        ["--json", "projects", "new", "shop"]
    );
    for bad in ["", "  ", ".", "..", "a/b", "-x", "a\nb"] {
        assert!(new_args(bad, Some("~")).is_err(), "{bad:?}");
        assert!(new_args(bad, None).is_err(), "{bad:?}");
    }
    assert!(new_args("~x", None).is_err());
    assert!(new_args("shop", Some("relative")).is_err());
    assert!(new_args("shop", Some("")).is_err());

    assert_eq!(projects_dir_args(), ["--json", "projects", "dir"]);
    assert_eq!(
        parse_projects_dir(r#"{"dir":"/h/ws","home":"/h","host":"box","exists":false}"#),
        Some(ProjectsDirAnswer {
            dir: "/h/ws".into(),
            home: Some("/h".into()),
            host: Some("box".into()),
        })
    );
    assert_eq!(parse_projects_dir(r#"{"dir":""}"#), None);
    assert_eq!(parse_projects_dir("error"), None);

    assert_eq!(
        parse_ls(
            r#"{"home":"/h","dir":"/h/x","entries":[{"name":"a","project":true,"git":false}],"truncated":true}"#
        ),
        Some(("/h".into(), "/h/x".into(), vec!["a".into()], true))
    );
    assert_eq!(parse_ls("error"), None);
    assert_eq!(
        parse_new(r#"{"path":"/h/shop","git":true}"#),
        Some(PathBuf::from("/h/shop"))
    );
    assert_eq!(parse_new(r#"{"path":""}"#), None);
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
fn without_jonggrang_the_picker_offers_only_the_empty_shell() {
    let mut state = shell(true, false);
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(&mut state, &id, None);
    assert_eq!(picker(&state).recent, RecentState::Unavailable);
    assert!(
        state.visible_endpoint_notice.is_none(),
        "no jonggrang is not an error"
    );
    // Browse and New project run jonggrang on the server: not here.
    assert_eq!(
        picker(&state).rows(),
        vec![PickerRow::Fixed(FixedRow::EmptyShell)]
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

fn exec_ok(stdout: serde_json::Value) -> JonggrangExecOutcome {
    up_outcome(true, &stdout.to_string(), "")
}

/// The one `jonggrang.exec` in `outcome`: (request id, args).
fn sent_exec(outcome: &ClientShellInput) -> (String, Vec<String>) {
    let sent = methods(outcome);
    let execs: Vec<_> = sent
        .iter()
        .filter_map(|(id, m)| match m {
            Method::JonggrangExec(p) => Some((id.clone(), p.args.clone(), p.root.clone())),
            _ => None,
        })
        .collect();
    let [(id, args, root)] = execs.as_slice() else {
        panic!("one exec: {sent:?}");
    };
    assert_eq!(root, "/");
    assert!(crate::api::schema::jonggrang_exec_allowed(args), "{args:?}");
    (id.clone(), args.clone())
}

fn type_into(state: &mut ClientShellState, text: &str) -> ClientShellInput {
    let mut all = ClientShellInput::default();
    for k in typed(text) {
        let mut outcome = ClientShellInput::default();
        state.route_overlay_key(&k, &mut outcome);
        all.actions.extend(outcome.actions);
    }
    all
}

fn browse_matches(state: &ClientShellState) -> Vec<String> {
    match &picker(state).view {
        PickerView::Browse { matches, .. } => matches.clone(),
        other => panic!("browse view: {other:?}"),
    }
}

#[test]
fn browse_lists_and_opens_folders_on_the_server() {
    let mut state = picker_with(serde_json::json!([]));
    // No Recent: Browse folder… is the first row; it asks for `~/`.
    let (id, args) = sent_exec(&press(&mut state, KeyCode::Enter));
    assert_eq!(args, ["--json", "projects", "ls", "~/"]);
    answer_job(
        &mut state,
        Some(&id),
        "ls-1",
        Ok(exec_ok(serde_json::json!({
            "home": "/home/srv", "dir": "/home/srv", "truncated": false,
            "entries": [{"name": "one"}, {"name": "two"}]
        }))),
    );
    assert_eq!(browse_matches(&state), ["~/one/", "~/two/"]);
    assert_eq!(picker(&state).home, PathBuf::from("/home/srv"));
    // A longer name reuses the answer: nothing is sent.
    assert!(methods(&type_into(&mut state, "t")).is_empty());
    assert_eq!(browse_matches(&state), ["~/two/"]);
    // Tab completes into the folder and lists it at once.
    let (id, args) = sent_exec(&press(&mut state, KeyCode::Tab));
    assert_eq!(args, ["--json", "projects", "ls", "~/two/"]);
    answer_job(&mut state, Some(&id), "ls-2", Err("unused"));
    answer_job(
        &mut state,
        None,
        "ls-2",
        Ok(up_outcome(false, "", "error: denied")),
    );
    assert!(browse_matches(&state).is_empty());
    assert!(
        picker(&state).error.is_none(),
        "completion errors stay quiet"
    );
    // ↵ checks the folder on the server, then opens the folder it names.
    let (id, args) = sent_exec(&press(&mut state, KeyCode::Enter));
    assert_eq!(args, ["--json", "projects", "ls", "~/two/"]);
    assert_eq!(picker(&state).busy, Some("Opening…"));
    let outcome = answer_job(
        &mut state,
        Some(&id),
        "ls-3",
        Ok(exec_ok(serde_json::json!({
            "home": "/home/srv", "dir": "/home/srv/two", "truncated": false, "entries": []
        }))),
    );
    assert!(state.overlay.is_none());
    let create = methods(&outcome).into_iter().find_map(|(_, m)| match m {
        Method::WorkspaceCreate(p) => p.cwd.clone(),
        _ => None,
    });
    assert_eq!(create.as_deref(), Some("/home/srv/two"));
}

#[test]
fn browse_typing_is_debounced_and_a_bad_folder_shows_the_error() {
    let mut state = picker_with(serde_json::json!([]));
    let (id, _) = sent_exec(&press(&mut state, KeyCode::Enter));
    answer_job(
        &mut state,
        Some(&id),
        "ls-1",
        Ok(exec_ok(serde_json::json!({
            "home": "/h", "dir": "/h", "truncated": true, "entries": [{"name": "a"}]
        }))),
    );
    // The list was cut: a longer name asks again, after the debounce.
    assert!(methods(&type_into(&mut state, "zz")).is_empty());
    let mut tick = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut tick,
    );
    let (_, args) = sent_exec(&tick);
    assert_eq!(args, ["--json", "projects", "ls", "~/", "--prefix=zz"]);
    // ↵ before that answer: the open check wins, the listing is dropped.
    let (id, _) = sent_exec(&press(&mut state, KeyCode::Enter));
    answer_job(
        &mut state,
        Some(&id),
        "ls-3",
        Ok(up_outcome(false, "", "error: /h/zz is not a folder")),
    );
    assert_eq!(
        picker(&state).error.as_deref(),
        Some("/h/zz is not a folder")
    );
    assert_eq!(picker(&state).busy, None);
    assert!(matches!(picker(&state).view, PickerView::Browse { .. }));
}

#[test]
fn new_project_is_created_on_the_server() {
    let mut state = picker_with(serde_json::json!([
        {"path": "/srv/apps/shop", "name": "shop", "running": false, "session": null}
    ]));
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down); // Recent, Browse folder…, New project…
    let (id, args) = sent_exec(&press(&mut state, KeyCode::Enter));
    assert_eq!(
        args,
        ["--json", "projects", "dir"],
        "asks the projects folder"
    );
    let parent_of = |state: &ClientShellState| match &picker(state).view {
        PickerView::New { parent, .. } => parent.as_str().to_owned(),
        other => panic!("new view: {other:?}"),
    };
    assert_eq!(parent_of(&state), "~/workspaces", "the guess");
    assert!(
        picker_text(&state).contains("creates ~/workspaces/<name> on this machine"),
        "{}",
        picker_text(&state)
    );
    answer_job(
        &mut state,
        Some(&id),
        "dir-1",
        Ok(exec_ok(
            serde_json::json!({"dir": "/srv/ws", "home": "/srv", "host": "box", "exists": false}),
        )),
    );
    assert_eq!(parent_of(&state), "~/ws", "the server's folder, ~ its home");
    assert!(methods(&press(&mut state, KeyCode::Enter)).is_empty());
    assert!(picker(&state).error.is_some(), "an empty name is refused");
    type_into(&mut state, "fresh");
    assert!(
        picker_text(&state).contains("creates ~/ws/fresh on this machine"),
        "{}",
        picker_text(&state)
    );
    // Untouched, the parent is left to the server (it creates the folder).
    let (_, args) = sent_exec(&press(&mut state, KeyCode::Enter));
    assert_eq!(args, ["--json", "projects", "new", "fresh"]);
    // A typed parent is sent as typed.
    press(&mut state, KeyCode::Esc);
    press(&mut state, KeyCode::Enter);
    type_into(&mut state, "fresh");
    press(&mut state, KeyCode::Tab);
    for _ in 0.."~/ws".len() {
        press(&mut state, KeyCode::Backspace);
    }
    type_into(&mut state, "/srv/apps");
    assert!(picker_text(&state).contains("creates /srv/apps/fresh on this machine"));
    let (id, args) = sent_exec(&press(&mut state, KeyCode::Enter));
    assert_eq!(args, ["--json", "projects", "new", "/srv/apps", "fresh"]);
    assert_eq!(picker(&state).busy, Some("Creating…"));
    answer_job(
        &mut state,
        Some(&id),
        "new-1",
        Ok(up_outcome(
            false,
            "",
            "error: /srv/apps/fresh already exists",
        )),
    );
    assert_eq!(
        picker(&state).error.as_deref(),
        Some("/srv/apps/fresh already exists")
    );
    let (id, _) = sent_exec(&press(&mut state, KeyCode::Enter));
    let outcome = answer_job(
        &mut state,
        Some(&id),
        "new-2",
        Ok(exec_ok(
            serde_json::json!({"path": "/srv/apps/fresh", "git": true}),
        )),
    );
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    assert!(
        sent.iter().any(|(_, m)| matches!(m, Method::WorkspaceCreate(p) if p.cwd.as_deref() == Some("/srv/apps/fresh"))),
        "{sent:?}"
    );
    assert_eq!(state.project_ups[0].dir, "/srv/apps/fresh");
}

#[test]
fn a_remote_client_has_browse_and_new_project_on_the_server() {
    let mut state = shell(true, false);
    state.remote_client = true;
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(
        &mut state,
        &id,
        Some(exec_ok(serde_json::json!({ "projects": [] }))),
    );
    assert_eq!(
        picker(&state).rows(),
        FixedRow::ALL.map(PickerRow::Fixed).to_vec()
    );
    assert_eq!(
        picker(&state).home,
        PathBuf::new(),
        "the client's home is not the server's"
    );
    let text = drawn_rows(&state, 100).join("\n");
    assert!(
        text.contains("No recent projects yet: Browse folder… or New project…"),
        "{text}"
    );
    let mut picker = ProjectPickerOverlay::new(PathBuf::from("/h"), RecentState::Unavailable);
    assert_eq!(picker.rows(), vec![PickerRow::Fixed(FixedRow::EmptyShell)]);
    picker.set_recent(RecentState::Loading);
    assert!(picker.can_browse());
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

// ── Clone from git… ──────────────────────────────────────────────────────

#[test]
fn clone_helpers_name_parse_and_build_allowed_args() {
    assert_eq!(repo_name("https://github.com/a/shop.git"), "shop");
    assert_eq!(repo_name("git@host:owner/my repo/"), "my-repo");
    assert_eq!(repo_name("owner/repo"), "repo");
    assert_eq!(repo_name("https://h/.git"), "repo");
    assert!(crate::api::schema::jonggrang_exec_allowed(&clone_args(
        "owner/repo"
    )));
    assert!(crate::api::schema::jonggrang_exec_allowed(
        &clone_plan_args("owner/repo")
    ));
    assert!(!crate::api::schema::jonggrang_exec_allowed(
        &clone_plan_args("ext::sh")
    ));
    let answer = parse_clone(
        r#"{"path":"/s/ws/shop","name":"shop","existing":true,"url":"u","clone_dir":"/s/ws","host":"box"}"#,
    )
    .unwrap();
    assert_eq!(answer.path, "/s/ws/shop");
    assert!(answer.existing);
    assert_eq!(answer.clone_dir.as_deref(), Some("/s/ws"));
    assert_eq!(answer.host.as_deref(), Some("box"));
    assert_eq!(parse_clone(r#"{"path":""}"#), None);
    assert_eq!(parse_clone("not json"), None);
}

/// The picker (no Recent) on "Clone from git…": Browse, New, Clone.
fn clone_view(remote: bool) -> ClientShellState {
    let mut state = shell(true, false);
    state.remote_client = remote;
    let outcome = new_workspace(&mut state);
    let (id, _) = methods(&outcome).remove(0);
    answer_projects(
        &mut state,
        &id,
        Some(exec_ok(serde_json::json!({ "projects": [] }))),
    );
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(methods(&outcome).is_empty(), "an empty URL asks nothing");
    assert!(matches!(picker(&state).view, PickerView::Clone { .. }));
    state
}

/// Type `url`, let the debounce pass and answer the dry run with `plan`.
fn plan_clone(state: &mut ClientShellState, url: &str, plan: serde_json::Value) {
    assert!(methods(&type_into(state, url)).is_empty(), "debounced");
    let mut tick = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut tick,
    );
    let (id, args) = sent_exec(&tick);
    assert_eq!(args, ["--json", "projects", "clone", url, "--dry-run"]);
    answer_job(state, Some(&id), "plan-1", Ok(exec_ok(plan)));
}

/// ↵ in the Clone view: the placeholder (answered as `ws_1`) and the clone
/// exec. Returns the exec request id.
fn start_clone(state: &mut ClientShellState, url: &str, name: &str) -> String {
    let outcome = press(state, KeyCode::Enter);
    assert!(state.overlay.is_none());
    let sent = methods(&outcome);
    let [(create_id, Method::WorkspaceCreate(create)), (exec_id, Method::JonggrangExec(exec))] =
        sent.as_slice()
    else {
        panic!("placeholder and clone: {sent:?}");
    };
    assert_eq!(create.label.as_deref(), Some(name));
    assert_eq!(create.cwd, None);
    assert_eq!(exec.root, "/");
    assert_eq!(exec.args, ["--json", "projects", "clone", url]);
    let (create_id, exec_id) = (create_id.clone(), exec_id.clone());
    state.handle_endpoint_result("boot-1", &create_id, Ok(workspace_created("ws_1")));
    exec_id
}

fn picker_text(state: &ClientShellState) -> String {
    drawn_rows(state, 100).join("\n")
}

#[test]
fn clone_shows_the_target_then_clones_with_progress_and_starts_the_team() {
    let mut state = clone_view(false);
    assert!(
        picker_text(&state).contains("clones into ~/workspaces/<name> on this machine"),
        "{}",
        picker_text(&state)
    );
    plan_clone(
        &mut state,
        "owner/shop",
        serde_json::json!({
            "path": "/srv/ws/shop-2", "name": "shop-2", "existing": false,
            "url": "https://github.com/owner/shop", "clone_dir": "/srv/ws", "host": "box"
        }),
    );
    assert!(
        picker_text(&state).contains("clones into /srv/ws/shop-2 on this machine"),
        "{}",
        picker_text(&state)
    );
    let exec_id = start_clone(&mut state, "owner/shop", "shop-2");
    assert!(loading_text(&state).contains("Cloning shop-2…"));

    // git's progress: a line redrawn with \r shows its last state.
    let outcome = answer_job(
        &mut state,
        Some(&exec_id),
        "jg-c",
        Err("Cloning into '/srv/ws/shop-2'...\nReceiving objects:  10% (1/10)\rReceiving objects: 100% (10/10), done.\n"),
    );
    assert!(outcome.repaint);
    let text = loading_text(&state);
    assert!(text.contains("Receiving objects: 100% (10/10)"), "{text}");
    assert!(!text.contains("10% (1/10)"), "{text}");

    // Cloned: up runs in the clone, the loading screen says so.
    let outcome = answer_job(
        &mut state,
        None,
        "jg-c",
        Ok(exec_ok(serde_json::json!({
            "path": "/srv/ws/shop-2", "name": "shop-2", "existing": false, "url": "u"
        }))),
    );
    let sent = methods(&outcome);
    let [(up_id, Method::JonggrangExec(up))] = sent.as_slice() else {
        panic!("up: {sent:?}");
    };
    assert_eq!(up.root, "/srv/ws/shop-2");
    assert_eq!(
        up.args,
        ["up", "--session", current().as_str(), "--no-interactive"]
    );
    let up_id = up_id.clone();
    assert!(loading_text(&state).contains("Initializing shop-2… (jonggrang up)"));
    let outcome = answer_job(
        &mut state,
        Some(&up_id),
        "jg-u",
        Ok(up_outcome(true, "✔ workspace w9 (jonggrang:shop-2)\n", "")),
    );
    assert_eq!(
        sent_workspace_ops(&outcome),
        (vec!["w9".to_owned()], vec!["ws_1".to_owned()])
    );
    assert!(state.project_ups.is_empty());
}

#[test]
fn an_existing_clone_is_opened_without_cloning() {
    let mut state = clone_view(false);
    plan_clone(
        &mut state,
        "owner/shop",
        serde_json::json!({
            "path": "/srv/ws/shop", "name": "shop", "existing": true, "url": "u",
            "clone_dir": "/srv/ws", "host": "box"
        }),
    );
    assert!(picker_text(&state).contains("already cloned in /srv/ws/shop"));
    let outcome = press(&mut state, KeyCode::Enter);
    let sent = methods(&outcome);
    let [(_, Method::WorkspaceCreate(create)), (_, Method::JonggrangExec(exec))] = sent.as_slice()
    else {
        panic!("placeholder and up: {sent:?}");
    };
    assert_eq!(create.cwd.as_deref(), Some("/srv/ws/shop"));
    assert_eq!(exec.args[0], "up");
    assert_eq!(exec.root, "/srv/ws/shop");

    // The clone itself may report existing too (no plan yet): up at once.
    let mut state = clone_view(false);
    type_into(&mut state, "owner/shop");
    let exec_id = start_clone(&mut state, "owner/shop", "shop");
    let outcome = answer_job(
        &mut state,
        Some(&exec_id),
        "jg-c",
        Ok(exec_ok(serde_json::json!({
            "path": "/srv/ws/shop", "name": "shop", "existing": true, "url": "u"
        }))),
    );
    let (_, args) = methods(&outcome)
        .into_iter()
        .find_map(|(id, m)| match m {
            Method::JonggrangExec(p) => Some((id, p.args.clone())),
            _ => None,
        })
        .expect("up");
    assert_eq!(args[0], "up");
}

#[test]
fn a_failed_clone_offers_retry_edit_and_close() {
    let mut state = clone_view(false);
    type_into(&mut state, "owner/secret");
    let exec_id = start_clone(&mut state, "owner/secret", "secret");
    answer_job(
        &mut state,
        Some(&exec_id),
        "jg-c",
        Ok(up_outcome(
            false,
            "",
            "Cloning into 'secret'...\nfatal: Authentication failed\nError: private repository: log in on this machine (gh auth login)\n",
        )),
    );
    let text = loading_text(&state);
    assert!(text.contains("Could not clone secret"), "{text}");
    assert!(text.contains("gh auth login"), "{text}");
    assert!(text.contains("r retry   e edit URL   esc close"), "{text}");

    // r: the clone again.
    let outcome = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('r')))]);
    let sent = methods(&outcome);
    let [(retry_id, Method::JonggrangExec(exec))] = sent.as_slice() else {
        panic!("clone again: {sent:?}");
    };
    assert_eq!(exec.args, ["--json", "projects", "clone", "owner/secret"]);
    assert!(loading_text(&state).contains("Cloning secret…"));
    let retry_id = retry_id.clone();
    answer_job(
        &mut state,
        Some(&retry_id),
        "jg-r",
        Ok(up_outcome(false, "", "Error: network unreachable\n")),
    );
    assert!(loading_text(&state).contains("network unreachable"));

    // e: the placeholder goes, the picker reopens on the URL.
    let outcome = state.handle_raw_events(vec![RawInputEvent::Key(key(KeyCode::Char('e')))]);
    assert_eq!(sent_workspace_ops(&outcome).1, vec!["ws_1".to_owned()]);
    assert!(state.project_ups.is_empty());
    let PickerView::Clone { input, .. } = &picker(&state).view else {
        panic!("clone view");
    };
    assert_eq!(input.as_str(), "owner/secret");
    let plans = methods(&outcome)
        .into_iter()
        .filter(|(_, m)| {
            matches!(m, Method::JonggrangExec(p) if p.args.last().map(String::as_str) == Some("--dry-run"))
        })
        .count();
    assert_eq!(plans, 1, "the plan is asked again");

    // esc: close the placeholder.
    let mut state = clone_view(false);
    type_into(&mut state, "owner/x");
    let exec_id = start_clone(&mut state, "owner/x", "x");
    answer_job(
        &mut state,
        Some(&exec_id),
        "jg-c",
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
fn clone_refuses_a_bad_url_and_names_the_remote_host() {
    let mut state = clone_view(true);
    assert!(picker_text(&state).contains("on the server"));
    type_into(&mut state, "ext::sh");
    let outcome = press(&mut state, KeyCode::Enter);
    assert!(methods(&outcome).is_empty());
    assert!(picker(&state)
        .error
        .as_deref()
        .is_some_and(|e| e.starts_with("not a git URL")));
    let mut state = clone_view(true);
    plan_clone(
        &mut state,
        "owner/shop",
        serde_json::json!({
            "path": "/srv/ws/shop", "name": "shop", "existing": false, "url": "u",
            "clone_dir": "/srv/ws", "host": "box"
        }),
    );
    assert!(
        picker_text(&state).contains("clones into /srv/ws/shop on box"),
        "{}",
        picker_text(&state)
    );
}
