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
            _ => Ok("(ok)".into()),
        }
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
        "no tasks"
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
