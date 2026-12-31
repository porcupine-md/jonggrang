//! Operator MCP: mode filtering, allowlist, the confirm hook, the event
//! log and secret redaction.
use crate::operator::*;
use crate::ToolOut;
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

fn cfg(mode: Mode, projects: Vec<PathBuf>, log: Option<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op".into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: log,
        device: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

/// A project with a board, canonical root.
fn project(d: &Path, name: &str) -> PathBuf {
    let root = d.join(name);
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    root
}

/// A fake CLI that lists `projects` and records every call.
struct FakeCli {
    projects: Vec<PathBuf>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl FakeCli {
    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        if argv.first().map(String::as_str) == Some("projects") && argv.len() == 2 {
            let ps: Vec<Value> = self
                .projects
                .iter()
                .map(|p| {
                    json!({"name": p.file_name().unwrap().to_str().unwrap(),
                           "path": p.display().to_string(), "running": true,
                           "session": "scratch-op"})
                })
                .collect();
            return Ok(json!({ "projects": ps }).to_string());
        }
        Ok("(ok)".into())
    }
}

#[test]
fn read_only_lists_only_read_tools() {
    let ro = names(&list_tools(Mode::ReadOnly));
    assert_eq!(
        ro,
        [
            "projects_list",
            "session_list",
            "team_status",
            "task_list",
            "task_get",
            "memory_search",
            "memory_get",
            "team_get",
            "branch",
            "report",
            "workspace_list",
            "tab_list",
            "pane_list",
            "pane_read",
            "events_wait",
            "diff",
            "files_read",
            "files_list",
            "grep",
            "git_status",
            "git_log",
            "git_branches",
            "git_diff"
        ]
    );
    let all = names(&list_tools(Mode::Control));
    for t in [
        "project_open",
        "project_clone",
        "project_new",
        "team_up",
        "team_down",
        "session_move",
        "task_add",
        "task_cancel",
        "agent_add",
        "agent_stop",
        "agent_restart",
        "agent_prompt",
        "review_approve",
        "review_reject",
    ] {
        assert!(all.contains(&t.to_string()), "{t}");
        assert!(!ro.contains(&t.to_string()), "{t}");
    }
    assert_eq!(names(&list_tools(Mode::Full)), all);
    assert!(!all.contains(&"candi_call".to_string()));
}

#[test]
fn read_only_refuses_write_calls() {
    let fake = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let run = |a: &[String]| fake.run(a);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &run);
    let e = op
        .call("task_add", &args(json!({"title": "x"})))
        .unwrap_err();
    assert!(e.contains("read-only"), "{e}");
    let e = op.call("team_up", &Map::new()).unwrap_err();
    assert!(e.contains("read-only"), "{e}");
    assert!(fake.calls.borrow().is_empty(), "nothing ran");
    assert!(op.call("projects_list", &Map::new()).is_ok());
}

#[test]
fn confirm_gate_lets_risky_through_and_full_runs_them() {
    let a = args(json!({"target": "elsewhere"}));
    assert!(needs_confirm("team_down", &a));
    assert!(needs_confirm("session_move", &a));
    assert!(!needs_confirm("task_add", &a));
    // The gate lets it through; the confirm comes after.
    assert!(gate(Mode::Control, "team_down", &a).is_ok());
    assert!(gate(Mode::ReadOnly, "team_down", &a).is_err());
    assert!(gate(Mode::Control, "task_add", &a).is_ok());
    assert!(gate(Mode::Full, "team_down", &a).is_ok());
    assert!(gate(Mode::Full, "session_move", &a).is_ok());
    assert!(gate(Mode::Full, "nope", &a).is_err());

    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![p.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |a: &[String]| fake.run(a);
    let op = Operator::new(cfg(Mode::Full, vec![p.clone()], None), &run);
    op.call("team_down", &Map::new()).unwrap();
    let last = fake.calls.borrow().last().cloned().unwrap();
    assert_eq!(
        last,
        ["--root", p.to_str().unwrap(), "down", "--yes", "--json"]
    );
}

#[test]
fn allowlist_hides_and_refuses_other_projects() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha");
    let b = project(d.path(), "beta");
    let fake = FakeCli {
        projects: vec![a.clone(), b.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(Mode::Full, vec![a.clone()], None), &run);
    let list = op.call("projects_list", &Map::new()).unwrap();
    assert!(list.contains("alpha") && !list.contains("beta"), "{list}");
    for p in [json!("beta"), json!(b.display().to_string())] {
        let e = op
            .call("task_list", &args(json!({"project": p})))
            .unwrap_err();
        assert!(e.contains("not") || e.contains("no project"), "{e}");
        let e = op
            .call("project_open", &args(json!({"project": p})))
            .unwrap_err();
        assert!(e.contains("scope"), "{e}");
    }
    // The only allowed project is the default.
    assert_eq!(op.call("task_list", &Map::new()).unwrap(), "no tasks");
}

#[test]
fn board_tools_act_as_lead_and_log_to_the_project() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![a.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(Mode::Control, vec![], None), &run);
    let out = op
        .call(
            "task_add",
            &args(json!({"project": "alpha", "id": "op-task", "title": "from the operator"})),
        )
        .unwrap();
    assert!(out.contains("added task op-task"), "{out}");
    let status = op.call("team_status", &Map::new()).unwrap();
    let v: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(v["tasks"][0]["id"], "op-task");
    let got = op
        .call("task_get", &args(json!({"id": "op-task"})))
        .unwrap();
    assert!(got.contains("from the operator"), "{got}");
    let e = op
        .call("review_approve", &args(json!({"task": "op-task"})))
        .unwrap_err();
    assert!(e.contains("not awaiting approval"), "{e}");
    op.call(
        "task_cancel",
        &args(json!({"task": "op-task", "reason": "not needed"})),
    )
    .unwrap();

    let l = jg_core::SqliteLedger::open(&a).unwrap();
    let calls: Vec<_> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == CALL_EVENT)
        .collect();
    let tools: Vec<&str> = calls
        .iter()
        .map(|e| e.data["tool"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        [
            "task_add",
            "team_status",
            "task_get",
            "review_approve",
            "task_cancel"
        ]
    );
    assert!(calls.iter().all(|e| e.agent.as_deref() == Some(OPERATOR)));
    assert_eq!(calls[0].data["mode"], "control");
    assert_eq!(calls[0].data["args"]["title"], "from the operator");
    assert_eq!(calls[3].data["ok"], false);
}

#[test]
fn project_less_calls_go_to_the_session_log() {
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("state").join("operator.ndjson");
    let fake = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], Some(log.clone())), &run);
    op.call("projects_list", &Map::new()).unwrap();
    let _ = op.call("team_down", &Map::new());
    let text = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["tool"], "projects_list");
    assert_eq!(lines[1]["ok"], false);
    assert_eq!(lines[1]["session"], "scratch-op");
    assert!(lines[0].get("device").is_none());
}

#[test]
fn tunnel_device_is_logged_and_named_in_prompts() {
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("operator.ndjson");
    let fake = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let mut c = cfg(Mode::ReadOnly, vec![], Some(log.clone()));
    c.device = Some("phone (abcdef0123)".into());
    let op = Operator::new(c, &run);
    assert_eq!(*op.client.borrow(), "tunnel device phone (abcdef0123)");
    // The client cannot hide the device behind its own name.
    op.set_client("hermes");
    assert_eq!(
        *op.client.borrow(),
        "hermes (tunnel device phone (abcdef0123))"
    );
    op.call("projects_list", &Map::new()).unwrap();
    let line: Value = serde_json::from_str(std::fs::read_to_string(&log).unwrap().trim()).unwrap();
    assert_eq!(line["device"], "phone (abcdef0123)");
    assert_eq!(line["client"], "hermes (tunnel device phone (abcdef0123))");
}

#[test]
fn secrets_are_redacted_and_refused() {
    let long = "x".repeat(LOG_TEXT_CHARS + 50);
    let a = args(json!({
        "text": long,
        "api_token": "abc",
        "goal": "use postgres://u:hunter2secret@db/x",
    }));
    let r = redact_args(&a);
    assert_eq!(r["api_token"], "<redacted>");
    assert!(r["text"]
        .as_str()
        .unwrap()
        .ends_with(&format!("… ({} chars)", LOG_TEXT_CHARS + 50)));
    assert!(
        !r["goal"].as_str().unwrap().contains("hunter2secret"),
        "{r}"
    );

    for bad in [
        json!({"project": "/home/u/app/.env"}),
        json!({"text": "cat ~/.config/jonggrang/local-mcp.toml"}),
    ] {
        assert!(secret_guard(&args(bad.clone())).is_err(), "{bad}");
    }
    assert!(secret_guard(&args(json!({"project": "app/.env.example"}))).is_ok());

    // Results pass the redactor too.
    let leak = |_: &[String]| -> ToolOut {
        Ok(r#"{"projects":[{"name":"postgres://u:hunter2secret@db/x","path":"/"}]}"#.into())
    };
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &leak);
    let out = op.call("projects_list", &Map::new()).unwrap();
    assert!(!out.contains("hunter2secret"), "{out}");
}

#[test]
fn config_block_and_flags() {
    let block = json!({"mode": "read-only", "projects": ["/nonexistent/a"], "candi_call": true});
    let c = OperatorConfig::resolve(Some(&block), &OperatorFlags::default(), "default").unwrap();
    assert_eq!(c.mode, Mode::ReadOnly);
    assert_eq!(c.session, "default");
    assert_eq!(c.projects, [PathBuf::from("/nonexistent/a")]);
    assert!(c.candi_call);
    let flags = OperatorFlags {
        mode: Some("full".into()),
        session: Some("other".into()),
        projects: vec!["/nonexistent/b".into()],
        sessions: vec![],
    };
    let c = OperatorConfig::resolve(Some(&block), &flags, "default").unwrap();
    assert_eq!(c.mode, Mode::Full);
    assert_eq!(c.session, "other");
    assert_eq!(c.projects, [PathBuf::from("/nonexistent/b")]);
    let c = OperatorConfig::resolve(None, &OperatorFlags::default(), "s").unwrap();
    assert_eq!(c.mode, Mode::Control);
    assert!(c.projects.is_empty() && !c.candi_call);
    let bad = OperatorFlags {
        mode: Some("god".into()),
        ..Default::default()
    };
    assert!(OperatorConfig::resolve(None, &bad, "s").is_err());
}

#[test]
fn serve_answers_initialize_and_tools_list() {
    let run = |_: &[String]| -> ToolOut { Ok("(ok)".into()) };
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &run);
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"task_add","arguments":{"title":"x"}}}"#,
        "\n"
    );
    let mut out = Vec::new();
    op.serve(&mut input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3);
    let instr = lines[0]["result"]["instructions"].as_str().unwrap();
    assert!(
        instr.contains("operator") && instr.contains("read-only"),
        "{instr}"
    );
    assert_eq!(
        lines[1]["result"]["tools"].as_array().unwrap().len(),
        list_tools(Mode::ReadOnly).len()
    );
    assert_eq!(lines[2]["result"]["isError"], true);
}

/// Control mode: every answer path of the confirm, the per-connection
/// "this kind" grant and the outcome in the event log.
#[test]
fn control_asks_the_user_and_logs_the_outcome() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![p.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |a: &[String]| fake.run(a);
    let downs = || {
        fake.calls
            .borrow()
            .iter()
            .filter(|c| c.iter().any(|x| x == "down"))
            .count()
    };
    // No confirmer (no broker): nobody attached, nothing runs.
    let op = Operator::new(cfg(Mode::Control, vec![p.clone()], None), &run);
    let e = op.call("team_down", &Map::new()).unwrap_err();
    assert!(e.contains("nobody attached to confirm"), "{e}");
    assert_eq!(downs(), 0);
    // Scripted answers.
    let answers = RefCell::new(vec![
        Verdict::Denied,
        Verdict::TimedOut,
        Verdict::Nobody,
        Verdict::Once,
        Verdict::Kind,
    ]);
    let asked: RefCell<Vec<Ask>> = RefCell::new(vec![]);
    let confirm = |a: &Ask| {
        asked.borrow_mut().push(a.clone());
        answers.borrow_mut().remove(0)
    };
    let op =
        Operator::new(cfg(Mode::Control, vec![p.clone()], None), &run).with_confirmer(&confirm);
    op.set_client("hermes");
    let a = args(json!({"project": "alpha"}));
    let e = op.call("team_down", &a).unwrap_err();
    assert!(e.contains("denied by the user"), "{e}");
    let e = op.call("team_down", &a).unwrap_err();
    assert!(e.contains("timed out after 120s"), "{e}");
    let e = op.call("team_down", &a).unwrap_err();
    assert!(e.contains("nobody attached to confirm"), "{e}");
    assert_eq!(downs(), 0, "refused calls never run");
    op.call("team_down", &a).unwrap();
    assert_eq!(downs(), 1);
    op.call("team_down", &a).unwrap();
    assert_eq!(downs(), 2);
    // "This kind": not asked again on this connection.
    op.call("team_down", &a).unwrap();
    assert_eq!(downs(), 3);
    assert_eq!(asked.borrow().len(), 5);
    let first = asked.borrow()[0].clone();
    assert_eq!(first.client, "hermes");
    assert_eq!(first.tool, "team_down");
    assert_eq!(first.why, "stops a project's team");
    assert_eq!(first.args, "project: alpha");
    // A safe action is never asked.
    op.call("task_list", &a).unwrap();
    assert_eq!(asked.borrow().len(), 5);
    // A new connection (server) starts without grants.
    let again = RefCell::new(vec![Verdict::Denied]);
    let confirm2 = |_: &Ask| again.borrow_mut().remove(0);
    let op2 =
        Operator::new(cfg(Mode::Control, vec![p.clone()], None), &run).with_confirmer(&confirm2);
    assert!(op2.call("team_down", &a).is_err());

    let l = jg_core::SqliteLedger::open(&p).unwrap();
    let outcomes: Vec<String> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == CALL_EVENT && e.data["tool"] == "team_down")
        .map(|e| {
            assert_eq!(e.data["mode"], "control");
            e.data["outcome"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            "no_confirmer",
            "denied",
            "timed_out",
            "no_confirmer",
            "confirmed",
            "confirmed_kind",
            "confirmed_kind",
            "denied"
        ]
    );
}

#[test]
fn confirm_timeout_config() {
    let block = json!({"confirm_timeout": 30});
    let c = OperatorConfig::resolve(Some(&block), &OperatorFlags::default(), "s").unwrap();
    assert_eq!(c.confirm_timeout, std::time::Duration::from_secs(30));
    let c = OperatorConfig::resolve(None, &OperatorFlags::default(), "s").unwrap();
    assert_eq!(c.confirm_timeout, std::time::Duration::from_secs(120));
    for bad in [
        json!({"confirm_timeout": 0}),
        json!({"confirm_timeout": "x"}),
    ] {
        assert!(OperatorConfig::resolve(Some(&bad), &OperatorFlags::default(), "s").is_err());
    }
}

/// The live broker end to end: an operator call in control mode waits for
/// a candi client stand-in that answers through the broker socket.
#[test]
fn live_broker_round_trip() {
    use std::io::{BufRead, BufReader, Write};
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![p.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |a: &[String]| fake.run(a);
    let broker = Broker::start(
        &d.path().join("operator-confirm"),
        std::time::Duration::from_secs(10),
    )
    .unwrap();
    let ask = |a: &Ask| broker.ask(a);
    let op = Operator::new(cfg(Mode::Control, vec![p.clone()], None), &run).with_confirmer(&ask);
    let token = std::fs::read_to_string(broker.dir().join("token")).unwrap();
    let c = std::os::unix::net::UnixStream::connect(broker.dir().join("c")).unwrap();
    (&c).write_all(format!("{}\n", json!({"token": token.trim()})).as_bytes())
        .unwrap();
    let client = std::thread::spawn(move || {
        let mut r = BufReader::new(c.try_clone().unwrap());
        let mut l = String::new();
        r.read_line(&mut l).unwrap();
        let v: Value = serde_json::from_str(&l).unwrap();
        let a = json!({"op": "answer", "id": v["id"], "answer": "deny"});
        (&c).write_all(format!("{a}\n").as_bytes()).unwrap();
        v
    });
    for _ in 0..300 {
        if broker.clients() == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let e = op.call("team_down", &Map::new()).unwrap_err();
    assert!(e.contains("denied by the user"), "{e}");
    let v = client.join().unwrap();
    assert_eq!(v["kind"], "operator");
    assert_eq!(v["tool"], "team_down");
    assert!(fake
        .calls
        .borrow()
        .iter()
        .all(|c| !c.iter().any(|x| x == "down")));
}
