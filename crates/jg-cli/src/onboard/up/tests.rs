use super::*;
use crate::onboard::checks::fake::Fake;
use ratatui::backend::TestBackend;
use ratatui::Terminal;

const PROJECT_TEAM: &str = "\
# this project's team
max_agents: 4
tabs:
  - name: team
    layout: main-top
    board: right
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
  - name: worker-1
    role: worker
    harness: pi
    tab: team
";

const PATH: &str = "/work/demo/jonggrang.yaml";

fn report() -> checks::Report {
    checks::report(&Fake::with(&["claude", "pi", "codex"]), None)
}

fn sessions() -> Vec<SessionInfo> {
    let mut v = vec![
        SessionInfo {
            name: "old".into(),
            running: false,
            spaces: 0,
            panes: 0,
            teams: vec![],
        },
        SessionInfo {
            name: "work".into(),
            running: true,
            spaces: 2,
            panes: 5,
            teams: vec!["api".into(), "web".into()],
        },
        SessionInfo {
            name: "demo".into(),
            running: true,
            spaces: 1,
            panes: 1,
            teams: vec![],
        },
        SessionInfo {
            name: "default".into(),
            running: true,
            spaces: 2,
            panes: 9,
            teams: vec!["shop".into(), "blog".into()],
        },
    ];
    sort_sessions(&mut v);
    v
}

fn loaded(src: Option<&str>) -> wizard::Loaded {
    match src {
        Some(s) => wizard::Loaded {
            src: s.into(),
            team: Team::parse(s).unwrap(),
            exists: true,
            broken: None,
        },
        None => {
            let t = Target::Project(PATH.into()).template();
            wizard::Loaded {
                team: Team::parse(&t).unwrap(),
                src: t,
                exists: false,
                broken: None,
            }
        }
    }
}

fn preview() -> Vec<String> {
    vec![
        "create .jonggrang/ (board, leases, link bus; git-ignored)".into(),
        "harness hooks + MCP come at launch: nothing written into the project".into(),
    ]
}

fn wiz(
    src: Option<&str>,
    global: Option<&Team>,
    flags: &WizardArgs,
    s: Option<Vec<SessionInfo>>,
) -> UpWizard {
    UpWizard::new(
        "demo".into(),
        PATH.into(),
        loaded(src),
        src.is_some(),
        global,
        report(),
        flags,
        s,
        "demo".into(),
        preview(),
        false,
    )
    .unwrap()
}

fn press(w: &mut UpWizard, keys: &str) -> Option<UpAction> {
    let mut last = None;
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            '\x08' => KeyCode::Backspace,
            '\t' => KeyCode::Tab,
            '^' => KeyCode::Up,
            'v' => KeyCode::Down,
            c => KeyCode::Char(c),
        };
        last = key(w, KeyEvent::new(code, KeyModifiers::NONE));
    }
    last
}

fn render(w: &UpWizard, cols: u16, rows: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    t.draw(|f| draw(f, w)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..rows {
        let mut line = String::new();
        for x in 0..cols {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn snapshot(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
    );
}

#[test]
fn up_wizard_only_on_a_terminal_without_project_config() {
    let a = UpArgs::default();
    assert!(wants_wizard(true, &a, false, false), "first run");
    assert!(
        !wants_wizard(true, &a, true, false),
        "project config: start as today"
    );
    assert!(
        !wants_wizard(true, &a, false, true),
        "Default chosen before"
    );
    assert!(
        !wants_wizard(false, &a, false, false),
        "no terminal never prompts"
    );
    let setup = UpArgs {
        setup: true,
        ..UpArgs::default()
    };
    assert!(
        wants_wizard(true, &setup, true, false),
        "--setup with a file"
    );
    assert!(wants_wizard(true, &setup, false, true));
    assert!(!wants_wizard(false, &setup, true, false));
    for a in [
        UpArgs {
            default: true,
            ..UpArgs::default()
        },
        UpArgs {
            no_interactive: true,
            ..UpArgs::default()
        },
        UpArgs {
            dry_run: true,
            ..UpArgs::default()
        },
    ] {
        assert!(!wants_wizard(true, &a, false, false), "{a:?}");
    }
}

#[test]
fn up_team_flags_map_onto_the_wizard() {
    let a = UpArgs {
        lead: Some("claude:opus@max".into()),
        workers: Some(vec!["pi".into(), "codex@high".into()]),
        reviewer: Some("none".into()),
        max_agents: Some(8),
        placement: Some("role".into()),
        ..UpArgs::default()
    };
    let run = team_flags(&a, false);
    assert!(run.lead.is_none() && run.worker.is_empty(), "per-run only");
    assert_eq!(run.reviewer.as_deref(), Some("none"));
    assert_eq!(
        (run.max_agents, run.placement.as_deref()),
        (Some(8), Some("role"))
    );
    let file = team_flags(&a, true);
    assert_eq!(file.lead.as_deref(), Some("claude:opus@max"));
    assert_eq!(file.worker, ["pi", "codex@high"]);
    let none = team_flags(
        &UpArgs {
            lead: Some("none".into()),
            workers: Some(vec![]),
            ..UpArgs::default()
        },
        true,
    );
    assert!(none.lead.is_none());
    assert_eq!(none.workers, Some(0));
    assert!(!team_flags(&UpArgs::default(), true).changes_team());
}

#[test]
fn up_default_writes_no_team_file() {
    let mut w = wiz(None, None, &WizardArgs::default(), None);
    assert_eq!(
        w.steps(),
        [UpStep::Team, UpStep::Summary],
        "no session step"
    );
    assert_eq!(w.choice, TeamChoice::Keep);
    assert!(w.keep_label().contains("the lead alone"));
    press(&mut w, "n");
    assert_eq!(w.step, UpStep::Summary);
    let o = w.outcome().unwrap();
    assert!(o.plan.is_none() && o.default_team && o.session.is_none());
    let s = w.summary_lines().join("\n");
    assert!(s.contains("create .jonggrang/"));
    assert!(s.contains("no jonggrang.yaml is written"));
    assert_eq!(press(&mut w, "w"), Some(UpAction::Write));
    // With a global team, Default is that team.
    let g = Team::parse(PROJECT_TEAM).unwrap();
    let w = wiz(None, Some(&g), &WizardArgs::default(), None);
    assert!(
        w.keep_label()
            .contains("your global team (lead claude · 1 worker (pi) · max_agents 4)"),
        "{}",
        w.keep_label()
    );
}

#[test]
fn up_customize_writes_the_project_file() {
    let mut w = wiz(None, None, &WizardArgs::default(), None);
    press(&mut w, "v ");
    assert_eq!(w.choice, TeamChoice::Customize);
    assert_eq!(w.rows(), 3 + team_fields().len());
    // Workers row: + twice.
    press(&mut w, "vvvv++");
    assert_eq!(w.team.cur.workers, 2);
    let o = w.outcome().unwrap();
    let p = o.plan.expect("a new jonggrang.yaml");
    assert!(!o.default_team);
    assert_eq!(
        p.team
            .agents
            .iter()
            .filter(|a| a.role() == Role::Worker)
            .count(),
        2
    );
    assert!(p.old.is_none(), "a new file");
    // Quit row: quit.
    let mut w = wiz(None, None, &WizardArgs::default(), None);
    assert_eq!(press(&mut w, "vv "), Some(UpAction::Quit));
    assert_eq!(
        press(&mut wiz(None, None, &WizardArgs::default(), None), "q"),
        Some(UpAction::Quit)
    );
}

#[test]
fn up_setup_prefills_from_the_project_file_and_skip_keeps_it() {
    let mut w = wiz(Some(PROJECT_TEAM), None, &WizardArgs::default(), None);
    assert!(w.keep_label().starts_with("Keep this project's"));
    assert_eq!(w.team.cur.lead.spec(), "claude");
    assert_eq!(w.team.cur.workers, 1);
    // Customize, change the reviewer, then skip: back to keep, values reset.
    press(&mut w, "v vvvvv ");
    assert!(w.team.cur.reviewer.is_some());
    assert!(w.step_changed(UpStep::Team));
    press(&mut w, "s");
    assert_eq!(w.step, UpStep::Summary);
    assert_eq!(w.choice, TeamChoice::Keep);
    assert_eq!(w.team.cur, w.team.orig);
    let o = w.outcome().unwrap();
    assert!(o.plan.is_none() && !o.default_team);
    assert!(w
        .summary_lines()
        .join("\n")
        .contains("jonggrang.yaml: unchanged"));
    // Customize: the edit keeps the file's comment.
    press(&mut w, "b");
    press(&mut w, "v vvvv+");
    let p = w.outcome().unwrap().plan.unwrap();
    assert!(
        p.edit.src.starts_with("# this project's team\n"),
        "{}",
        p.edit.src
    );
    assert!(w.summary_lines().iter().any(|l| l == "+- name: worker-2"));
}

#[test]
fn up_flags_prefill_customize() {
    let flags = WizardArgs {
        worker: vec!["codex".into()],
        workers: Some(3),
        ..WizardArgs::default()
    };
    let w = wiz(None, None, &flags, None);
    assert_eq!(w.choice, TeamChoice::Customize);
    assert_eq!(
        (w.team.cur.workers, w.team.cur.worker.spec()),
        (3, "codex".to_string())
    );
}

#[test]
fn up_session_step_lists_sessions_and_takes_a_name() {
    let mut w = wiz(None, None, &WizardArgs::default(), Some(sessions()));
    assert_eq!(w.steps(), [UpStep::Team, UpStep::Session, UpStep::Summary]);
    // `default` is the first row, not in the list below New.
    let names: Vec<_> = w.others().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["demo", "work", "old"], "running first");
    press(&mut w, "n");
    assert_eq!(w.step, UpStep::Session);
    assert_eq!(w.rows(), 2 + 3);
    // ↵ on a running session picks it and moves on.
    press(&mut w, "vvv\n");
    assert_eq!(w.step, UpStep::Summary);
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("work"));
    assert!(w
        .summary_lines()
        .iter()
        .any(|l| l.contains("work (running)")));
    // A stopped one is started.
    press(&mut w, "b");
    press(&mut w, "vvvv\n");
    assert!(w
        .summary_lines()
        .iter()
        .any(|l| l.contains("old (stopped)")));
    // The name field (row 2): a taken name is refused, a bad one too, a
    // new one taken.
    press(&mut w, "b");
    press(&mut w, "v\n\x08\x08\x08\x08work\n");
    assert!(w.flash.as_deref().unwrap().contains("exists"));
    assert!(w.editing_session.is_some());
    press(&mut w, "\x08\x08\x08\x08a b\n");
    assert!(w.flash.as_deref().unwrap().contains("session name"));
    press(&mut w, "\x08\x08\x08fresh\n");
    assert_eq!(w.step, UpStep::Summary);
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("fresh"));
    // The per-project name (even when it exists) is a new session too.
    press(&mut w, "bv\n");
    for _ in 0..5 {
        press(&mut w, "\x08");
    }
    press(&mut w, "demo\n");
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("demo"));
    // `default` typed by name is the first row.
    press(&mut w, "bv\n");
    for _ in 0..4 {
        press(&mut w, "\x08");
    }
    press(&mut w, "default\n");
    assert_eq!(w.session, SessionChoice::Shared);
    // Skip = the shared default session.
    press(&mut w, "b");
    press(&mut w, "vvv\n");
    press(&mut w, "bs");
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("default"));
}

#[test]
fn up_session_default_first_and_preselected_new_second() {
    let mut w = wiz(None, None, &WizardArgs::default(), Some(sessions()));
    assert_eq!(w.session, SessionChoice::Shared, "preselected");
    assert!(!w.step_changed(UpStep::Session));
    press(&mut w, "n");
    let shown = render(&w, 100, 24);
    let row = |t: &str| shown.lines().position(|l| l.contains(t)).unwrap();
    assert!(row("● Default session: default") < row("New session: [ demo ]"));
    assert!(row("New session:") < row("demo  running"));
    assert!(shown.contains("team: shop, blog"), "{shown}");
    assert!(shown.contains("all teams together, one space per project"));
    assert!(shown.contains("the shared default session, a new one"));
    // ↵ on the first row: the shared session, on to the Summary.
    press(&mut w, "\n");
    assert_eq!(w.step, UpStep::Summary);
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("default"));
    assert!(w
        .summary_lines()
        .iter()
        .any(|l| l.starts_with("session: default (shared)")));
    // ↵ on the second row edits the per-project name.
    press(&mut w, "bv\n");
    assert_eq!(w.editing_session.as_deref(), Some("demo"));
    press(&mut w, "\n");
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("demo"));
    assert!(w.step_changed(UpStep::Session));
    // Skip goes back to the shared session.
    press(&mut w, "bs");
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("default"));
    // `default` not there yet: it is created.
    let mut w = wiz(None, None, &WizardArgs::default(), Some(vec![]));
    press(&mut w, "n");
    let shown = render(&w, 100, 24);
    assert!(shown.contains("not there yet: it is created"), "{shown}");
    assert!(shown.contains("No other candi sessions."));
    // `[session] per_project = true`: the new per-project session is
    // preselected, and skip keeps it.
    let mut w = wiz(None, None, &WizardArgs::default(), Some(sessions())).with_per_project(true);
    assert_eq!(w.session, SessionChoice::New("demo".into()));
    press(&mut w, "ns");
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("demo"));
}

#[test]
fn up_no_start_sets_up_and_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let a = UpArgs {
        no_start: true,
        no_interactive: true,
        lead: Some("claude".into()),
        workers: Some(vec!["pi".into()]),
        max_agents: Some(5),
        ..UpArgs::default()
    };
    assert_eq!(up(root, a, true).unwrap(), 0);
    assert!(crate::project::is_initialised(root));
    let t = Team::parse(&std::fs::read_to_string(team::path(root)).unwrap()).unwrap();
    assert_eq!(t.max_agents, 5);
    assert_eq!(
        t.agents.iter().filter(|a| a.role() == Role::Worker).count(),
        1
    );
    assert!(!crate::link::runtime_file(root).exists(), "no team started");
    let gi = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gi.contains("/.jonggrang/*"));
}

#[test]
fn up_no_start_lead_none_writes_no_lead() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let a = UpArgs {
        no_start: true,
        no_interactive: true,
        lead: Some("none".into()),
        workers: Some(vec!["claude:sonnet@low".into()]),
        max_agents: Some(2),
        ..UpArgs::default()
    };
    assert_eq!(up(root, a, true).unwrap(), 0);
    let t = Team::parse(&std::fs::read_to_string(team::path(root)).unwrap()).unwrap();
    assert!(
        t.agents.iter().all(|a| a.role() != Role::Lead),
        "--lead none: no lead in the file: {:?}",
        t.agents
    );
    let workers: Vec<_> = t
        .agents
        .iter()
        .filter(|a| a.role() == Role::Worker)
        .collect();
    assert_eq!(workers.len(), 1);
    assert_eq!(workers[0].harness, "claude");
    assert_eq!(workers[0].model.as_deref(), Some("sonnet"));
    assert_eq!(t.max_agents, 2);

    // Only --lead none, on a project that already has a file: the lead goes.
    let a = UpArgs {
        no_start: true,
        no_interactive: true,
        lead: Some("claude".into()),
        workers: Some(vec!["pi".into()]),
        ..UpArgs::default()
    };
    let d2 = tempfile::tempdir().unwrap();
    assert_eq!(up(d2.path(), a, true).unwrap(), 0);
    let a = UpArgs {
        no_start: true,
        no_interactive: true,
        lead: Some("none".into()),
        ..UpArgs::default()
    };
    assert_eq!(up(d2.path(), a, true).unwrap(), 0);
    let t = Team::parse(&std::fs::read_to_string(team::path(d2.path())).unwrap()).unwrap();
    assert!(t.agents.iter().all(|a| a.role() != Role::Lead));
    assert_eq!(
        t.agents.iter().filter(|a| a.role() == Role::Worker).count(),
        1,
        "the workers stay"
    );
}

#[test]
fn up_wizard_snapshots() {
    let g = Team::parse(PROJECT_TEAM).unwrap();
    let mut w = wiz(None, Some(&g), &WizardArgs::default(), Some(sessions()));
    for (cols, rows) in [(80, 24), (120, 40)] {
        snapshot(&format!("up_team_{cols}"), &render(&w, cols, rows));
    }
    press(&mut w, "v ");
    press(&mut w, "vvv");
    for (cols, rows) in [(80, 24), (120, 40)] {
        let out = render(&w, cols, rows);
        assert!(out.lines().all(|l| l.chars().count() <= cols as usize));
        snapshot(&format!("up_team_customize_{cols}"), &out);
    }
    press(&mut w, "+n");
    for (cols, rows) in [(80, 24), (120, 40)] {
        snapshot(&format!("up_session_{cols}"), &render(&w, cols, rows));
    }
    press(&mut w, "vvv\n");
    for (cols, rows) in [(80, 24), (120, 40)] {
        snapshot(&format!("up_summary_{cols}"), &render(&w, cols, rows));
    }
}

#[test]
fn up_no_start_takes_a_worker_count_and_the_viewer_tabs() {
    let a = UpArgs {
        workers: Some(vec!["0".into()]),
        no_files: true,
        no_git: true,
        no_start: true,
        ..UpArgs::default()
    };
    let file = team_flags(&a, true);
    assert_eq!(file.workers, Some(0));
    assert!(file.worker.is_empty());
    assert!(file.no_files && file.no_git, "written with --no-start");
    let run = team_flags(&a, false);
    assert!(
        !run.no_files && !run.no_git,
        "a run only leaves the tabs out"
    );
}

#[test]
fn up_customize_raises_max_agents_to_fit() {
    // The project file says max_agents 4; Customize asks for 9 workers.
    let mut w = wiz(Some(PROJECT_TEAM), None, &WizardArgs::default(), None);
    press(&mut w, "v vvvv");
    assert_eq!(w.choice, TeamChoice::Customize);
    press(&mut w, "++++++++++++");
    assert_eq!(w.team.cur.workers, 9);
    press(&mut w, "n");
    assert_eq!(w.step, UpStep::Summary);
    let lines = w.summary_lines().join("\n");
    assert!(!lines.contains("error:"), "{lines}");
    assert!(
        lines.contains("max_agents 4 → 10 (fits the 10 agents chosen)"),
        "{lines}"
    );
    let p = w.outcome().unwrap().plan.unwrap();
    assert_eq!((p.team.max_agents, p.team.agents.len()), (10, 10));
}

#[test]
fn up_back_next_buttons_take_tab_enter_and_clicks() {
    let mut w = wiz(None, None, &WizardArgs::default(), Some(sessions()));
    // Team is the first step: no Back.
    assert!(nav_of(&w).left.is_none());
    press(&mut w, "\t");
    assert_eq!(w.focus, Some(Button::Next));
    press(&mut w, "\n");
    assert_eq!(w.step, UpStep::Session);
    press(&mut w, "\t");
    assert_eq!(w.focus, None);
    press(&mut w, "\t");
    assert_eq!(w.focus, Some(Button::Back));
    press(&mut w, "\n");
    assert_eq!(w.step, UpStep::Team);
    assert_eq!(w.focus, Some(Button::Next));
    // Clicks on the buttons row (row 22 of 24).
    let area = Rect::new(0, 0, 80, 24);
    assert_eq!(click(&mut w, area, 75, 22), None);
    assert_eq!(w.step, UpStep::Session);
    assert_eq!(click(&mut w, area, 75, 22), None);
    assert_eq!(w.step, UpStep::Summary);
    assert_eq!(nav_of(&w).next, "Apply + start");
    let shown = render(&w, 80, 24);
    assert!(shown.contains("[ Apply + start ]"), "{shown}");
    assert_eq!(click(&mut w, area, 75, 22), Some(UpAction::Write));
    assert_eq!(click(&mut w, area, 4, 22), None);
    assert_eq!(w.step, UpStep::Session);
}

#[test]
fn up_customize_enter_on_lead_opens_the_harness_picker() {
    let mut w = wiz(None, None, &WizardArgs::default(), None);
    // Customize, then down to its Lead row; ↵ lists the harnesses.
    press(&mut w, "v vv\n");
    let p = w.team.picker.clone().expect("the harness list");
    assert_eq!(p.field, crate::onboard::model::Field::Lead);
    assert!(render(&w, 80, 24).contains("Lead: harness"));
    assert!(render(&w, 80, 24).contains("esc cancel"));
    // Esc closes the list only; q there does not quit the wizard.
    assert_eq!(press(&mut w, "\x1b"), None);
    assert!(w.team.picker.is_none());
    // Pick pi, then its default.
    press(&mut w, "\n");
    let i = w
        .team
        .picker
        .as_ref()
        .unwrap()
        .items
        .iter()
        .position(|p| p.label().0 == "pi")
        .unwrap();
    w.team.picker.as_mut().unwrap().sel = i;
    press(&mut w, "\n\n");
    assert!(w.team.picker.is_none());
    assert_eq!(w.team.cur.lead.spec(), "pi");
}

/// When `up` shows the Session picker instead of the full wizard: only when
/// nothing decides the session and the project has none it can use.
#[test]
fn up_session_picker_only_when_no_session_is_known() {
    use crate::runtime::known_session;
    let s = |x: &str| Some(x.to_string());
    // `usable`: "alive" runs, "saved" is stopped with its state on disk.
    let usable = |n: &str| n == "alive" || n == "saved";
    let known = |rec| known_session(rec, usable).is_some();
    let a = UpArgs::default();
    // A recorded session that runs, or is stopped with its state saved: no
    // question, up opens it directly.
    assert!(!wants_session_picker(
        true,
        &a,
        false,
        known(Some(s("alive")))
    ));
    assert!(!wants_session_picker(
        true,
        &a,
        false,
        known(Some(s("saved")))
    ));
    // The recorded session was deleted, or nothing is recorded: ask.
    assert!(wants_session_picker(
        true,
        &a,
        false,
        known(Some(s("gone")))
    ));
    assert!(wants_session_picker(true, &a, false, known(None)));
    // A jonggrang.yaml skips the wizard, but the picker still asks.
    assert!(!wants_wizard(true, &a, true, false));
    assert!(wants_session_picker(true, &a, false, false));
    // $CANDI_SESSION (inside a candi pane) or a branch decides it.
    assert!(!wants_session_picker(true, &a, true, false));
    // No terminal, and the flags that decide or start nothing.
    assert!(!wants_session_picker(false, &a, false, false));
    for a in [
        UpArgs {
            session: Some("x".into()),
            ..UpArgs::default()
        },
        UpArgs {
            default: true,
            ..UpArgs::default()
        },
        UpArgs {
            no_interactive: true,
            ..UpArgs::default()
        },
        UpArgs {
            dry_run: true,
            ..UpArgs::default()
        },
        UpArgs {
            no_start: true,
            ..UpArgs::default()
        },
    ] {
        assert!(!wants_session_picker(true, &a, false, false), "{a:?}");
    }
}

fn picker(per_project: bool) -> UpWizard {
    wiz(
        Some(PROJECT_TEAM),
        None,
        &WizardArgs::default(),
        Some(sessions()),
    )
    .with_per_project(per_project)
    .session_only()
}

#[test]
fn up_session_picker_enter_starts_there_and_q_quits() {
    let mut w = picker(false);
    assert_eq!(w.steps(), vec![UpStep::Session]);
    assert_eq!(w.session, SessionChoice::Shared, "default preselected");
    // ↵ on Default session: start there; the team is left as it is.
    assert_eq!(press(&mut w, "\n"), Some(UpAction::Write));
    let o = w.outcome().unwrap();
    assert_eq!(o.session.as_deref(), Some("default"));
    assert!(o.plan.is_none() && !o.default_team);
    // Space chooses an existing session without starting; ↵ starts.
    let mut w = picker(false);
    assert_eq!(press(&mut w, "vv "), None);
    assert_eq!(w.session, SessionChoice::Existing("demo".into()));
    assert_eq!(press(&mut w, "v\n"), Some(UpAction::Write));
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("work"));
    // n / b / s do not leave the only step.
    let mut w = picker(false);
    assert_eq!(press(&mut w, "nbs"), None);
    assert_eq!(w.step, UpStep::Session);
    // A new name: ↵ opens the field, ↵ again starts there.
    assert_eq!(press(&mut w, "v\n\x08\x08\x08\x08fresh"), None);
    assert_eq!(press(&mut w, "\n"), Some(UpAction::Write));
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("fresh"));
    // A taken name keeps the field open with the reason.
    let mut w = picker(false);
    assert_eq!(press(&mut w, "v\n\x08\x08\x08\x08work\n"), None);
    assert!(w.flash.as_deref().unwrap_or("").contains("exists"));
    // Apply (tab ↵) and w start with the choice; q and esc quit.
    let mut w = picker(false);
    assert_eq!(press(&mut w, "\t\n"), Some(UpAction::Write));
    let mut w = picker(false);
    assert_eq!(press(&mut w, "w"), Some(UpAction::Write));
    assert_eq!(press(&mut picker(false), "q"), Some(UpAction::Quit));
    assert_eq!(press(&mut picker(false), "\x1b"), Some(UpAction::Quit));
}

#[test]
fn up_session_picker_per_project_preselects_new() {
    let mut w = picker(true);
    assert_eq!(w.session, SessionChoice::New("demo".into()));
    assert_eq!(press(&mut w, "w"), Some(UpAction::Write));
    assert_eq!(w.outcome().unwrap().session.as_deref(), Some("demo"));
}

#[test]
fn up_session_picker_snapshots() {
    let w = picker(false);
    for (cols, rows) in [(80, 24), (120, 40)] {
        let out = render(&w, cols, rows);
        assert!(out.lines().all(|l| l.chars().count() <= cols as usize));
        snapshot(&format!("up_session_picker_{cols}"), &out);
    }
}
