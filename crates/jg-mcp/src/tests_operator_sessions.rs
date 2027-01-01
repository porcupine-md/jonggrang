//! Operator MCP: `--allow-session` scope (session_list, session_move,
//! projects_list, project resolution) and its config resolution.
use crate::operator::*;
use crate::ToolOut;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

fn cfg(sessions: &[&str]) -> OperatorConfig {
    OperatorConfig {
        mode: Mode::Full,
        session: "team".into(),
        projects: vec![],
        sessions: sessions.iter().map(|s| s.to_string()).collect(),
        candi_call: false,
        log_file: None,
        device: None,
        webhook: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn project(d: &Path, name: &str) -> PathBuf {
    let root = d.join(name);
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    root
}

/// A fake CLI: `projects --json` lists (path, running, session,
/// last_session); `runtime session list --json` lists three sessions.
struct FakeCli {
    projects: Vec<Value>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl FakeCli {
    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        let a: Vec<&str> = argv.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["projects", "--json"] => Ok(json!({ "projects": self.projects }).to_string()),
            ["runtime", "session", "list", "--json"] => Ok(json!({"sessions": [
                {"name": "default", "running": true, "default": true, "socket": "/x"},
                {"name": "team", "running": true, "default": false},
                {"name": "secret", "running": true, "default": false},
            ]})
            .to_string()),
            ["runtime", "session", "stop", "--json", "--", "dead"] => {
                Err("{\"error\":{\"message\":\"session dead is not running\"}}".into())
            }
            ["runtime", "session", verb, "--json", "--", name, ..] => {
                let shown = if *verb == "rename" { a[6] } else { name };
                Ok(json!({
                    "ok": true,
                    "session": {"name": shown, "running": false, "default": shown == "default",
                                "socket_path": "/secret/candi.sock", "session_dir": "/secret"},
                })
                .to_string())
            }
            _ => Ok("(ok)".into()),
        }
    }

    /// The `runtime session <verb>` calls made.
    fn session_verbs(&self) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.len() > 2 && c[0] == "runtime" && c[1] == "session" && c[2] != "list")
            .map(|c| c[2..].join(" "))
            .collect()
    }
}

fn fake() -> FakeCli {
    FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    }
}

fn mode_cfg(mode: Mode, sessions: &[&str]) -> OperatorConfig {
    OperatorConfig {
        mode,
        ..cfg(sessions)
    }
}

fn entry(root: &Path, running: bool, session: Option<&str>, last: Option<&str>) -> Value {
    json!({
        "name": root.file_name().unwrap().to_str().unwrap(),
        "path": root.display().to_string(),
        "running": running,
        "session": session,
        "last_session": last,
    })
}

#[test]
fn session_list_shows_only_allowed_sessions() {
    let fake = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(&["team", "default"]), &run);
    let out: Value = serde_json::from_str(&op.call("session_list", &Map::new()).unwrap()).unwrap();
    let names: Vec<&str> = out["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["default", "team"]);
    // No limit: every session.
    let op = Operator::new(cfg(&[]), &run);
    let out = op.call("session_list", &Map::new()).unwrap();
    assert!(out.contains("secret"), "{out}");
}

#[test]
fn session_move_refuses_a_session_not_shared() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![entry(&a, true, Some("team"), Some("team"))],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(&["team", "default"]), &run);
    let e = op
        .call(
            "session_move",
            &args(json!({"project": "alpha", "target": "secret"})),
        )
        .unwrap_err();
    assert_eq!(e, "session secret is not shared by this operator");
    assert!(!fake
        .calls
        .borrow()
        .iter()
        .any(|c| c.iter().any(|x| x == "move")));
    op.call(
        "session_move",
        &args(json!({"project": "alpha", "target": "default"})),
    )
    .unwrap();
    assert!(fake
        .calls
        .borrow()
        .iter()
        .any(|c| c.iter().any(|x| x == "move")));
}

#[test]
fn projects_list_and_resolve_keep_allowed_sessions() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha"); // running in team
    let b = project(d.path(), "beta"); // running in secret
    let c = project(d.path(), "gamma"); // stopped, last in team
    let e = project(d.path(), "delta"); // stopped, last in secret
    let fake = FakeCli {
        projects: vec![
            entry(&a, true, Some("team"), Some("team")),
            entry(&b, true, Some("secret"), Some("team")),
            entry(&c, false, None, Some("team")),
            entry(&e, false, None, Some("secret")),
        ],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(&["team"]), &run);
    let list = op.call("projects_list", &Map::new()).unwrap();
    assert!(list.contains("alpha") && list.contains("gamma"), "{list}");
    assert!(!list.contains("beta") && !list.contains("delta"), "{list}");

    // By name or path, a recorded project in another session is refused.
    for p in [
        json!("beta"),
        json!(b.display().to_string()),
        json!("delta"),
        json!(e.display().to_string()),
    ] {
        let err = op
            .call("task_list", &args(json!({"project": p})))
            .unwrap_err();
        assert!(err.contains("no project"), "{err}");
        let err = op
            .call("project_open", &args(json!({"project": p})))
            .unwrap_err();
        assert!(err.contains("scope"), "{err}");
    }
    assert_eq!(
        op.call("task_list", &args(json!({"project": "gamma"})))
            .unwrap(),
        "[]"
    );

    // An unrecorded dir: only project_open takes it.
    let fresh = project(d.path(), "fresh");
    let p = json!(fresh.display().to_string());
    let err = op
        .call("task_list", &args(json!({"project": p})))
        .unwrap_err();
    assert!(err.contains("no project"), "{err}");
    op.call("project_open", &args(json!({"project": p})))
        .unwrap();
}

#[test]
fn instructions_name_the_allowed_sessions() {
    let run = |_: &[String]| -> ToolOut { Ok("(ok)".into()) };
    let op = Operator::new(cfg(&["team", "default"]), &run);
    let i = op.instructions();
    assert!(i.contains("`team`, `default`"), "{i}");
}

#[test]
fn config_resolves_allowed_sessions() {
    let flags = |session: Option<&str>, sessions: &[&str]| OperatorFlags {
        session: session.map(str::to_string),
        sessions: sessions.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    // The default session is allowed: kept.
    let c = OperatorConfig::resolve(None, &flags(None, &["a", "default"]), "default").unwrap();
    assert_eq!(
        (c.session.as_str(), c.sessions.clone()),
        ("default", vec!["a".into(), "default".into()])
    );
    // Not allowed and not explicit: the first allowed.
    let c = OperatorConfig::resolve(None, &flags(None, &["a", "b", "a"]), "default").unwrap();
    assert_eq!(c.session, "a");
    assert_eq!(c.sessions, ["a", "b"]);
    // An explicit --session outside the list is an error.
    let e = OperatorConfig::resolve(None, &flags(Some("x"), &["a"]), "default").unwrap_err();
    assert!(e.contains("not one of the allowed sessions"), "{e}");
    let c = OperatorConfig::resolve(None, &flags(Some("a"), &["a"]), "default").unwrap();
    assert_eq!(c.session, "a");
    // operator.sessions in the team file; flags win.
    let block = json!({"sessions": ["t1", "t2"]});
    let c = OperatorConfig::resolve(Some(&block), &flags(None, &[]), "default").unwrap();
    assert_eq!((c.session.as_str(), c.sessions.len()), ("t1", 2));
    let c = OperatorConfig::resolve(Some(&block), &flags(None, &["f"]), "default").unwrap();
    assert_eq!(c.sessions, ["f"]);
    // No limit by default.
    let c = OperatorConfig::resolve(None, &flags(None, &[]), "s").unwrap();
    assert!(c.sessions.is_empty() && c.allows_session("anything"));
    assert!(
        OperatorConfig::resolve(Some(&json!({"sessions": "a"})), &flags(None, &[]), "s").is_err()
    );
}

#[test]
fn session_create_runs_the_runtime_and_hides_paths() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::Control, &[]), &run);
    let out = op
        .call("session_create", &args(json!({"name": " work "})))
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["created"], json!(true));
    assert_eq!(v["session"]["name"], json!("work"));
    assert!(!out.contains("/secret"), "{out}");
    assert_eq!(fake.session_verbs(), ["create --json -- work"]);
    let e = op
        .call("session_create", &args(json!({"name": "default"})))
        .unwrap_err();
    assert_eq!(e, "the default session always exists");
}

#[test]
fn session_tools_respect_the_session_scope() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::Full, &["team", "scratch"]), &run);
    let refused = "session other is not shared by this operator";
    for (tool, a) in [
        ("session_create", json!({"name": "other"})),
        (
            "session_rename",
            json!({"session": "other", "name": "scratch"}),
        ),
        (
            "session_rename",
            json!({"session": "scratch", "name": "other"}),
        ),
        ("session_kill", json!({"session": "other"})),
    ] {
        assert_eq!(op.call(tool, &args(a)).unwrap_err(), refused, "{tool}");
    }
    assert!(fake.session_verbs().is_empty());
}

#[test]
fn session_rename_refuses_default_and_the_operators_own() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::Control, &[]), &run);
    for a in [
        json!({"session": "default", "name": "x"}),
        json!({"session": "x", "name": "default"}),
    ] {
        assert_eq!(
            op.call("session_rename", &args(a)).unwrap_err(),
            "the default session cannot be renamed"
        );
    }
    let e = op
        .call(
            "session_rename",
            &args(json!({"session": "team", "name": "x"})),
        )
        .unwrap_err();
    assert!(e.contains("this operator's own session"), "{e}");
    assert!(fake.session_verbs().is_empty());
    let out = op
        .call(
            "session_rename",
            &args(json!({"session": "old", "name": "new"})),
        )
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["from"], json!("old"));
    assert_eq!(v["session"]["name"], json!("new"));
    assert_eq!(fake.session_verbs(), ["rename --json -- old new"]);
}

#[test]
fn session_tools_are_refused_in_read_only_mode() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::ReadOnly, &[]), &run);
    for (tool, a) in [
        ("session_create", json!({"name": "x"})),
        ("session_rename", json!({"session": "x", "name": "y"})),
        ("session_kill", json!({"session": "x"})),
    ] {
        let e = op.call(tool, &args(a)).unwrap_err();
        assert!(e.contains("read-only"), "{tool}: {e}");
    }
    assert!(fake.session_verbs().is_empty());
}

#[test]
fn session_kill_confirms_in_control_mode() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let asked = RefCell::new(Vec::<String>::new());
    let deny = |a: &Ask| {
        asked.borrow_mut().push(a.why.clone());
        Verdict::Denied
    };
    let op = Operator::new(mode_cfg(Mode::Control, &[]), &run).with_confirmer(&deny);
    let e = op
        .call("session_kill", &args(json!({"session": "work"})))
        .unwrap_err();
    assert_eq!(e, "session_kill denied by the user in candi");
    assert_eq!(
        *asked.borrow(),
        ["kills a candi session and every pane in it"]
    );
    assert!(fake.session_verbs().is_empty());

    // "This kind" covers other named sessions, never default or the own one.
    let kind = |a: &Ask| {
        asked.borrow_mut().push(a.why.clone());
        Verdict::Kind
    };
    asked.borrow_mut().clear();
    let op = Operator::new(mode_cfg(Mode::Control, &[]), &run).with_confirmer(&kind);
    for s in ["a", "b", "default", "default", "team"] {
        op.call("session_kill", &args(json!({"session": s})))
            .unwrap();
    }
    assert_eq!(
        *asked.borrow(),
        [
            "kills a candi session and every pane in it",
            "kills the user's default candi session",
            "kills the user's default candi session",
            "kills the operator's own candi session",
        ]
    );
    assert_eq!(
        fake.session_verbs(),
        [
            "stop --json -- a",
            "stop --json -- b",
            "stop --json -- default",
            "stop --json -- default",
            "stop --json -- team"
        ]
    );
}

#[test]
fn session_kill_of_default_asks_even_in_full_mode() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let asked = RefCell::new(0);
    let deny = |_: &Ask| {
        *asked.borrow_mut() += 1;
        Verdict::Denied
    };
    let op = Operator::new(mode_cfg(Mode::Full, &[]), &run).with_confirmer(&deny);
    // Full mode: another session needs no confirm.
    op.call("session_kill", &args(json!({"session": "work"})))
        .unwrap();
    assert_eq!(*asked.borrow(), 0);
    for s in ["default", "team"] {
        assert!(op
            .call("session_kill", &args(json!({"session": s})))
            .is_err());
    }
    assert_eq!(*asked.borrow(), 2);
    // No confirmer at all: refused, not killed.
    let op = Operator::new(mode_cfg(Mode::Full, &[]), &run);
    let e = op
        .call("session_kill", &args(json!({"session": "default"})))
        .unwrap_err();
    assert!(e.contains("nobody attached"), "{e}");
    assert_eq!(fake.session_verbs(), ["stop --json -- work"]);
}

#[test]
fn session_kill_with_delete_removes_a_named_session() {
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::Full, &[]), &run);
    let v: Value = serde_json::from_str(
        &op.call(
            "session_kill",
            &args(json!({"session": "work", "delete": true})),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(v["killed"], json!(true));
    assert_eq!(v["deleted"], json!(true));
    // A stopped session is deleted all the same.
    let v: Value = serde_json::from_str(
        &op.call(
            "session_kill",
            &args(json!({"session": "dead", "delete": true})),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(v["killed"], json!(false));
    assert_eq!(v["deleted"], json!(true));
    // Without delete, a stopped session is an error.
    assert!(op
        .call("session_kill", &args(json!({"session": "dead"})))
        .unwrap_err()
        .contains("not running"));
    assert_eq!(
        op.call(
            "session_kill",
            &args(json!({"session": "default", "delete": true}))
        )
        .unwrap_err(),
        "the default session cannot be deleted"
    );
    assert_eq!(
        fake.session_verbs(),
        [
            "stop --json -- work",
            "delete --json -- work",
            "stop --json -- dead",
            "delete --json -- dead",
            "stop --json -- dead"
        ]
    );
}

#[test]
fn project_scoped_operator_cannot_kill_or_rename_another_projects_session() {
    let d = tempfile::tempdir().unwrap();
    let mine = project(d.path(), "mine");
    let theirs = project(d.path(), "theirs");
    let fake = FakeCli {
        projects: vec![
            entry(&mine, true, Some("own"), Some("own")),
            entry(&theirs, true, Some("other"), Some("other")),
            // Stopped, last ran in "parked": still that session's project.
            entry(&theirs, false, None, Some("parked")),
        ],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(
        OperatorConfig {
            projects: vec![mine.clone()],
            ..mode_cfg(Mode::Full, &[])
        },
        &run,
    );
    for (tool, a, s) in [
        ("session_kill", json!({"session": "other"}), "other"),
        ("session_kill", json!({"session": "parked"}), "parked"),
        (
            "session_rename",
            json!({"session": "other", "name": "x"}),
            "other",
        ),
        (
            "session_rename",
            json!({"session": "parked", "name": "x"}),
            "parked",
        ),
    ] {
        let e = op.call(tool, &args(a)).unwrap_err();
        assert_eq!(
            e,
            format!("session {s} holds project theirs outside this operator's scope"),
            "{tool}"
        );
        assert_eq!(error_code(&e), "out_of_scope");
    }
    assert!(fake.session_verbs().is_empty());

    // Its own project's session, an empty one and a new one are fine.
    op.call("session_kill", &args(json!({"session": "own"})))
        .unwrap();
    op.call(
        "session_rename",
        &args(json!({"session": "own", "name": "mine2"})),
    )
    .unwrap();
    op.call("session_kill", &args(json!({"session": "empty"})))
        .unwrap();
    op.call("session_create", &args(json!({"name": "fresh"})))
        .unwrap();
    assert_eq!(
        fake.session_verbs(),
        [
            "stop --json -- own",
            "rename --json -- own mine2",
            "stop --json -- empty",
            "create --json -- fresh"
        ]
    );
}

/// The session tools' results fit their output schemas (the spec's
/// result.schema the SDKs type from).
#[test]
fn session_results_fit_their_output_schemas() {
    use crate::operator_spec::schema::{output_schema, violation};
    let fake = fake();
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(mode_cfg(Mode::Full, &[]), &run);
    let calls = [
        ("session_list", json!({})),
        ("session_create", json!({"name": "work"})),
        (
            "session_rename",
            json!({"session": "work", "name": "client"}),
        ),
        ("session_kill", json!({"session": "client"})),
        ("session_kill", json!({"session": "client", "delete": true})),
    ];
    for (tool, a) in calls {
        let v: Value = serde_json::from_str(&op.call(tool, &args(a)).unwrap()).unwrap();
        let s = output_schema(tool).unwrap();
        assert_eq!(violation(&v, &s, "$"), None, "{tool}: {v}");
    }
}
