//! Settings "Team": harnesses and the team config, loaded and saved through
//! `jonggrang.exec` on the server (never run by the client).

use super::*;
use crate::api::schema::{JonggrangExecOutcome, Method, ResponseResult};

fn state() -> ClientShellState {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    // The server said /repo is a jonggrang project.
    let id = state.active_endpoint_id.clone();
    state
        .jonggrang_servers
        .entry(id)
        .or_default()
        .roots
        .insert("/repo".into(), Some("/repo".into()));
    state
}

/// Every endpoint request in `outcome` other than project lookups: the
/// client asks the server for everything.
fn execs(outcome: &ClientShellInput) -> Vec<(String, String, Vec<String>)> {
    outcome
        .actions
        .iter()
        .filter_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExec(params) => {
                    Some((request.id.clone(), params.root.clone(), params.args.clone()))
                }
                Method::JonggrangRoot(_) | Method::IntegrationList(_) => None,
                other => panic!("unexpected request {other:?}"),
            },
            _ => None,
        })
        .collect()
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Answer a started exec with `stdout`: started, then polled to the end.
fn finish(state: &mut ClientShellState, request_id: &str, job: &str, stdout: &str, ok: bool) {
    state.handle_endpoint_result(
        "boot-1",
        request_id,
        Ok(ResponseResult::JonggrangExecStarted { job: job.into() }),
    );
    let mut outcome = ClientShellInput::default();
    state.tick_jonggrang(
        std::time::Instant::now() + std::time::Duration::from_secs(1),
        &mut outcome,
    );
    let poll = outcome
        .actions
        .iter()
        .find_map(|action| match action {
            ClientShellAction::Endpoint { request, .. } => match &request.method {
                Method::JonggrangExecResult(p) if p.job == job => Some(request.id.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("a poll");
    state.handle_endpoint_result(
        "boot-1",
        &poll,
        Ok(ResponseResult::JonggrangExecResult {
            job: job.into(),
            progress: None,
            outcome: Some(JonggrangExecOutcome {
                success: ok,
                exit_code: Some(if ok { 0 } else { 1 }),
                stdout: if ok { stdout.into() } else { String::new() },
                stderr: if ok { String::new() } else { stdout.into() },
            }),
        }),
    );
}

const HARNESSES: &str = r#"[
 {"kind":"claude","available":true,"installed":true,"path":"/bin/claude","version":"2.1","integration":"launch flags"},
 {"kind":"pi","available":true,"installed":true,"path":"/bin/pi","version":"1.8","integration":"launch flags"},
 {"kind":"codex","available":true,"installed":false,"path":null,"version":null,"integration":"launch flags"},
 {"kind":"gemini","available":false,"installed":true,"path":"/bin/gemini","version":"0.9","integration":"none"}
]"#;

const PROJECT: &str = r#"{"scope":"project","path":"/repo/jonggrang.yaml","exists":true,
 "answers":{"lead":"claude:opus@max","workers":["pi@high"],"reviewer":null,
 "profiles":{},"max_agents":6,"layout":"main-top","board":"right","files":true,"git":true,"reuse_gone":true}}"#;

const GLOBAL: &str = r#"{"scope":"global","path":"/home/u/.config/jonggrang/jonggrang.yaml","exists":false,
 "answers":{"lead":"claude","workers":[],"reviewer":null,
 "profiles":{},"max_agents":6,"layout":"main-top","board":"right","files":true,"git":true,"reuse_gone":true}}"#;

fn team(state: &ClientShellState) -> &super::super::settings::team::TeamSettings {
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::Settings(settings)) => &settings.team,
        _ => panic!("settings overlay"),
    }
}

fn select_row(state: &mut ClientShellState, row: super::super::settings::team::Row) {
    let index = team(state)
        .rows()
        .iter()
        .position(|r| *r == row)
        .unwrap_or_else(|| panic!("{row:?} not in {:?}", team(state).rows()));
    state.select_settings_choice(index);
}

#[test]
fn team_section_loads_edits_and_saves_through_the_server() {
    use super::super::settings::team::{Field, Row, Who};
    assert!(ClientSettingsSection::ALL.contains(&ClientSettingsSection::Team));
    let mut state = state();
    state.open_settings_overlay();
    let mut outcome = ClientShellInput::default();
    state.select_settings_section(ClientSettingsSection::Team, &mut outcome);
    let sent = execs(&outcome);
    assert_eq!(
        sent.iter()
            .map(|(_, root, a)| (root.as_str(), a.clone()))
            .collect::<Vec<_>>(),
        [
            ("/repo", args(&["--json", "harness", "list"])),
            ("/repo", args(&["--json", "team", "show"])),
        ],
        "project scope, on the server"
    );
    finish(&mut state, &sent[0].0, "jg-1", HARNESSES, true);
    finish(&mut state, &sent[1].0, "jg-2", PROJECT, true);
    let t = team(&state);
    assert_eq!(t.harnesses.len(), 4);
    assert_eq!(t.harness_choices(), ["claude", "pi"]);
    assert_eq!(t.form.as_ref().unwrap().lead.spec(), "claude:opus@max");
    assert!(!t.global);

    // The frame shows the harnesses (gemini dimmed with a hint) and rows.
    let frame = state.compose(110, 46).expect("frame");
    let text = frame_text(&frame);
    assert!(text.contains("not supported by jonggrang yet"), "{text}");
    assert!(text.contains("lead harness"), "{text}");

    // lead effort: max → (default), via '-'; worker harness → claude.
    select_row(&mut state, Row::Agent(Who::Lead, Field::Effort));
    state.handle_input_bytes(b"-");
    select_row(&mut state, Row::Agent(Who::Worker(0), Field::Harness));
    state.handle_input_bytes(b"\r");
    assert_eq!(
        team(&state).form.as_ref().unwrap().workers[0].spec(),
        "claude@high"
    );
    // Model: type into the inline editor.
    select_row(&mut state, Row::Agent(Who::Lead, Field::Model));
    state.handle_input_bytes(b"\r");
    state.handle_input_bytes(b"\x7f\x7f\x7f\x7fsonnet\r");
    assert_eq!(
        team(&state).form.as_ref().unwrap().lead.spec(),
        "claude:sonnet@xhigh"
    );

    // Save: team set with the whole form, on the server.
    select_row(&mut state, Row::Save);
    let save = state.handle_input_bytes(b"\r");
    let sent = execs(&save);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0].2,
        args(&[
            "--json",
            "team",
            "set",
            "--lead",
            "claude:sonnet@xhigh",
            "--worker",
            "claude@high",
            "--reviewer",
            "none",
            "--max-agents",
            "6",
            "--placement",
            "tab",
            "--layout",
            "main-top",
            "--board",
            "right",
            "--files",
            "--git",
        ])
    );
    assert!(
        crate::api::schema::jonggrang_exec_allowed(&sent[0].2),
        "the server accepts it"
    );
    let saved = PROJECT.replace("claude:opus@max", "claude:sonnet@xhigh");
    finish(&mut state, &sent[0].0, "jg-3", &saved, true);
    let notice = state.visible_endpoint_notice.as_ref().expect("toast");
    assert_eq!(
        (notice.title.as_str(), notice.body.as_str()),
        ("Team config saved", "applies on next up")
    );
    assert!(!team(&state).dirty());

    // A CLI refusal is a toast.
    select_row(&mut state, Row::MaxAgents);
    state.handle_input_bytes(b"-");
    select_row(&mut state, Row::Save);
    let sent = execs(&state.handle_input_bytes(b"\r"));
    finish(
        &mut state,
        &sent[0].0,
        "jg-4",
        "Error: max_agents: 5 is less than the 6 agent(s)\n",
        false,
    );
    let notice = state.visible_endpoint_notice.as_ref().expect("toast");
    assert_eq!(notice.title, "Team config not saved");
    assert!(notice.body.contains("max_agents"), "{}", notice.body);

    // Scope switch: the global file, loaded fresh.
    select_row(&mut state, Row::Scope);
    let sent = execs(&state.handle_input_bytes(b"\r"));
    assert_eq!(sent[0].2, args(&["--json", "team", "show", "--global"]));
    finish(&mut state, &sent[0].0, "jg-5", GLOBAL, true);
    let t = team(&state);
    assert!(t.global && t.form.as_ref().unwrap().workers.is_empty());
    assert_eq!(
        t.path.as_deref(),
        Some("/home/u/.config/jonggrang/jonggrang.yaml")
    );

    // Add worker now: agent add with the chosen SPEC, in the project.
    select_row(&mut state, Row::AddWorker);
    let sent = execs(&state.handle_input_bytes(b"\r"));
    assert_eq!(
        sent.iter()
            .map(|(_, r, a)| (r.as_str(), a.clone()))
            .collect::<Vec<_>>(),
        [(
            "/repo",
            args(&["agent", "add", "--role", "worker", "--spec", "claude"])
        )]
    );
    assert!(crate::api::schema::jonggrang_exec_allowed(&sent[0].2));
}

#[test]
fn without_a_project_the_team_section_is_global() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.open_settings_overlay();
    let mut outcome = ClientShellInput::default();
    state.select_settings_section(ClientSettingsSection::Team, &mut outcome);
    let sent = execs(&outcome);
    // Run in the space's directory, global scope.
    assert_eq!(
        sent.iter()
            .map(|(_, r, a)| (r.as_str(), a.clone()))
            .collect::<Vec<_>>(),
        [
            ("/repo", args(&["--json", "harness", "list"])),
            ("/repo", args(&["--json", "team", "show", "--global"])),
        ]
    );
    assert!(team(&state).global);
    assert!(!team(&state)
        .rows()
        .contains(&super::super::settings::team::Row::AddWorker));
}

fn frame_text(frame: &crate::client::frame_output::ComposedFrame) -> String {
    frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect()
}
