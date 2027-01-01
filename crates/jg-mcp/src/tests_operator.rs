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
        webhook: None,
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
            "review_list",
            "host_info",
            "ping",
            "memory_search",
            "memory_get",
            "team_get",
            "branch",
            "report",
            "workspace_list",
            "tab_list",
            "layout_get",
            "pane_list",
            "pane_read",
            "notifications",
            "events_wait",
            "events_history",
            "gate_log",
            "diff",
            "files_read",
            "files_list",
            "grep",
            "git_status",
            "git_log",
            "git_branches",
            "git_diff",
            "peer_list",
            "peer_log",
            "link_list",
            "peer_status",
            "tunnel_status",
            "autostart_status",
            "disk_status",
            "settings_get",
            "agent_transcript",
            "agent_prompt_list",
            "harness_status",
            "lease_requests"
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
        "session_create",
        "session_rename",
        "session_kill",
        "task_add",
        "task_cancel",
        "agent_add",
        "agent_stop",
        "agent_restart",
        "agent_prompt",
        "agent_prompt_cancel",
        "agent_prompt_send_now",
        "agent_interrupt",
        "review_approve",
        "review_reject",
        "lease_release",
        "lease_keep",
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
    assert_eq!(op.call("task_list", &Map::new()).unwrap(), "[]");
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
    assert_eq!(first.scope, vec![p.display().to_string()]);
    assert_eq!(first.pane, None);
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

// ---- program status, pane and host events (events_wait, pane_list) ----

use crate::operator_events::{program_status, throttle_output, Snap};

/// A tiny mutable candi: one workspace `w1`, tab `w1:t1`, panes `w1:p1`
/// (shell) and `w1:p2` (agent `claude`). Per pane: title, cwd, screen
/// text, OSC 7501 records and the foreground program (None: the shell).
struct Live {
    panes: RefCell<Vec<Value>>,
    screen: RefCell<std::collections::HashMap<String, String>>,
    records: RefCell<std::collections::HashMap<String, Vec<Value>>>,
    fg: RefCell<std::collections::HashMap<String, (u64, String)>>,
    reads: RefCell<usize>,
}

impl Live {
    fn new() -> Live {
        Live {
            panes: RefCell::new(vec![
                json!({"pane_id": "w1:p1", "workspace_id": "w1", "tab_id": "w1:t1", "focused": true,
                       "agent_status": "unknown", "title": "zsh", "cwd": "/a"}),
                json!({"pane_id": "w1:p2", "workspace_id": "w1", "tab_id": "w1:t1", "focused": false,
                       "agent": "claude", "agent_status": "idle", "title": "claude", "cwd": "/a"}),
            ]),
            screen: RefCell::default(),
            records: RefCell::default(),
            fg: RefCell::default(),
            reads: RefCell::new(0),
        }
    }

    fn set(&self, pane: &str, key: &str, v: Value) {
        for p in self.panes.borrow_mut().iter_mut() {
            if p["pane_id"] == pane {
                p[key] = v.clone();
            }
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let pane = params["pane_id"].as_str().unwrap_or("").to_string();
        match method {
            "workspace.list" => {
                Ok(json!({"workspaces": [{"workspace_id": "w1", "label": "w1", "focused": true}]}))
            }
            "tab.list" => Ok(
                json!({"tabs": [{"tab_id": "w1:t1", "workspace_id": "w1", "label": "t", "focused": true}]}),
            ),
            "pane.list" => Ok(json!({"panes": self.panes.borrow().clone()})),
            "pane.read" => {
                *self.reads.borrow_mut() += 1;
                let text = self.screen.borrow().get(&pane).cloned().unwrap_or_default();
                Ok(json!({"type": "pane_read", "read": {"pane_id": pane, "text": text}}))
            }
            "pane.program_status" => {
                let panes: Vec<Value> = self
                    .records
                    .borrow()
                    .iter()
                    .map(|(id, r)| json!({"pane_id": id, "workspace_id": "w1", "tab_id": "w1:t1", "records": r}))
                    .collect();
                Ok(json!({"type": "pane_program_status", "panes": panes}))
            }
            "pane.process_info" => {
                let mut info =
                    json!({"pane_id": pane, "shell_pid": 100, "foreground_process_group_id": 100});
                if let Some((pid, name)) = self.fg.borrow().get(&pane) {
                    info["foreground_process_group_id"] = json!(pid);
                    info["foreground_processes"] =
                        json!([{"pid": pid, "name": name, "cmdline": format!("{name} --watch")}]);
                }
                Ok(json!({"type": "pane_process_info", "process_info": info}))
            }
            "notification.show" => Ok(json!({"type": "ok"})),
            _ => Err(format!("unexpected {method}")),
        }
    }
}

fn wait_events(op: &Operator, cursor: &str, extra: Value) -> (String, Vec<Value>) {
    let mut a = json!({"cursor": cursor, "timeout": 0});
    if let (Value::Object(o), Value::Object(e)) = (&mut a, extra) {
        o.extend(e);
    }
    let v: Value = serde_json::from_str(&op.call("events_wait", &args(a)).unwrap()).unwrap();
    (
        v["cursor"].as_str().unwrap().to_string(),
        v["events"].as_array().unwrap().clone(),
    )
}

fn kinds(evs: &[Value]) -> Vec<String> {
    evs.iter()
        .map(|e| e["kind"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn program_status_prefers_osc7501_then_agent_then_process() {
    let rec = json!({"id": "", "state": "blocked", "kind": "permission", "message": "allow rm?",
                     "app": "tool", "seen": false, "updated_at_ms": 1});
    let v = program_status(&[rec], "working", "claude", true, None);
    assert_eq!(
        v,
        json!({"state": "blocked", "kind": "permission", "msg": "allow rm?", "app": "tool",
               "seen": false, "source": "osc7501"})
    );
    let v = program_status(&[], "working", "claude", true, None);
    assert_eq!(
        v,
        json!({"state": "working", "app": "claude", "seen": true, "source": "agent"})
    );
    let p = (7, "cargo".to_string(), "cargo build".to_string());
    let v = program_status(&[], "unknown", "", true, Some(&p));
    assert_eq!(
        v,
        json!({"state": "working", "app": "cargo", "seen": true, "source": "process"})
    );
    assert_eq!(program_status(&[], "", "", true, None)["state"], "idle");
    assert_eq!(program_status(&[], "", "", false, None)["state"], "unknown");
    // Progress passes through.
    let rec = json!({"id": "", "state": "working", "progress": 40, "seen": true});
    assert_eq!(program_status(&[rec], "", "", true, None)["progress"], 40);
}

#[test]
fn pane_list_carries_program_status_for_every_pane() {
    let live = Live::new();
    live.fg
        .borrow_mut()
        .insert("w1:p1".into(), (42, "make".into()));
    let cli = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &r).with_candi(&c);
    let v: Value = serde_json::from_str(&op.call("pane_list", &Map::new()).unwrap()).unwrap();
    let panes = v["panes"].as_array().unwrap();
    assert_eq!(panes.len(), 2);
    assert_eq!(panes[0]["program_status"]["state"], "working");
    assert_eq!(panes[0]["program_status"]["source"], "process");
    assert_eq!(
        panes[0]["process"],
        json!({"pid": 42, "name": "make", "cmdline": "make --watch"})
    );
    assert_eq!(panes[1]["program_status"]["state"], "idle");
    assert_eq!(panes[1]["program_status"]["source"], "agent");
    assert!(panes[1].get("process").is_none());
}

#[test]
fn events_wait_reports_program_status_title_cwd_and_process() {
    let live = Live::new();
    let cli = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &r).with_candi(&c);
    let (cur, evs) = wait_events(&op, "", json!({}));
    assert!(evs.is_empty(), "{evs:?}");

    live.records.borrow_mut().insert(
        "w1:p1".into(),
        vec![json!({"id": "", "state": "working", "progress": 10, "app": "build", "seen": true})],
    );
    live.set("w1:p1", "title", json!("vim notes"));
    live.set("w1:p1", "cwd", json!("/b"));
    live.fg
        .borrow_mut()
        .insert("w1:p1".into(), (42, "vim".into()));
    let (cur, evs) = wait_events(&op, &cur, json!({}));
    assert_eq!(
        kinds(&evs),
        [
            "pane.program_status_changed",
            "pane.title",
            "pane.cwd",
            "pane.process"
        ],
        "{evs:?}"
    );
    assert_eq!(evs[0]["pane"], "w1:p1");
    assert_eq!(evs[0]["from"]["state"], "idle");
    assert_eq!(evs[0]["program_status"]["progress"], 10);
    assert_eq!(evs[1]["title"], "vim notes");
    assert_eq!(evs[1]["from"], "zsh");
    assert_eq!(evs[2]["cwd"], "/b");
    assert_eq!(evs[3]["state"], "started");
    assert_eq!(evs[3]["pid"], 42);
    assert_eq!(evs[3]["name"], "vim");

    // The program exits: exited (no exit code) and the status idles.
    live.fg.borrow_mut().clear();
    live.records.borrow_mut().clear();
    let (cur, evs) = wait_events(&op, &cur, json!({"kinds": ["pane.process"]}));
    assert_eq!(kinds(&evs), ["pane.process"], "{evs:?}");
    assert_eq!(evs[0]["state"], "exited");
    assert_eq!(evs[0]["name"], "vim");
    // No exit_code: the shell reaps a foreground job, candi never sees it.
    assert!(evs[0].get("exit_code").is_none(), "{evs:?}");

    // An agent status change is pane.agent_status_changed only.
    live.set("w1:p2", "agent_status", json!("working"));
    let (_, evs) = wait_events(&op, &cur, json!({"kinds": ["pane"]}));
    assert_eq!(kinds(&evs), ["pane.agent_status_changed"], "{evs:?}");
}

#[test]
fn pane_output_is_signalled_without_content_and_screens_are_read_only_when_wanted() {
    let live = Live::new();
    let cli = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &r).with_candi(&c);
    let (cur, _) = wait_events(&op, "", json!({"kinds": ["task"]}));
    assert_eq!(
        *live.reads.borrow(),
        0,
        "no screen reads unless pane.output is wanted"
    );

    // A cursor without screens takes today's as the baseline: no event yet.
    live.screen
        .borrow_mut()
        .insert("w1:p1".into(), "$ ls".into());
    let (cur, evs) = wait_events(&op, &cur, json!({"kinds": ["pane.output"]}));
    assert!(evs.is_empty(), "{evs:?}");
    live.screen
        .borrow_mut()
        .insert("w1:p1".into(), "$ ls\na b".into());
    let (_, evs) = wait_events(&op, &cur, json!({"kinds": ["pane.output"]}));
    assert_eq!(evs.len(), 1, "{evs:?}");
    assert_eq!(evs[0]["kind"], "pane.output");
    assert_eq!(evs[0]["pane"], "w1:p1");
    assert!(!evs[0].to_string().contains("a b"), "no content: {evs:?}");
}

fn snap_with_output(pane: &str, out: u64) -> Snap {
    let mut s = Snap::default();
    s.set_output(pane, out);
    s
}

#[test]
fn pane_output_is_throttled_per_pane() {
    let mut last = std::collections::HashMap::new();
    let t0 = std::time::Instant::now();
    let ev = |p: &str| json!({"kind": "pane.output", "pane": p});
    let base = snap_with_output("p1", 1);

    let mut now = snap_with_output("p1", 2);
    let mut evs = vec![ev("p1")];
    throttle_output(&mut last, &base, &mut now, &mut evs, t0);
    assert_eq!(evs.len(), 1, "first one goes out");

    // 100 ms later: dropped, and the old hash stays so it is not lost.
    let base = now.clone();
    let mut now = snap_with_output("p1", 3);
    let mut evs = vec![
        ev("p1"),
        ev("p2"),
        json!({"kind": "pane.title", "pane": "p1"}),
    ];
    throttle_output(
        &mut last,
        &base,
        &mut now,
        &mut evs,
        t0 + std::time::Duration::from_millis(100),
    );
    assert_eq!(kinds(&evs), ["pane.output", "pane.title"]);
    assert_eq!(evs[0]["pane"], "p2", "other panes are not throttled");
    assert_eq!(now.output_of("p1"), Some(2), "kept the reported hash");

    // After OUTPUT_EVERY it goes out again.
    let mut evs = vec![ev("p1")];
    throttle_output(
        &mut last,
        &base,
        &mut snap_with_output("p1", 3),
        &mut evs,
        t0 + crate::operator_events::OUTPUT_EVERY + std::time::Duration::from_millis(1),
    );
    assert_eq!(evs.len(), 1);
}

#[test]
fn host_events_notify_and_confirms_reach_events_wait() {
    let d = tempfile::tempdir().unwrap();
    let log = d
        .path()
        .join("operator-confirm")
        .join(crate::operator_events::HOST_LOG);
    crate::operator_events::set_host_log(Some(log.clone()));
    let live = Live::new();
    let cli = FakeCli {
        projects: vec![],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Full, vec![], None), &r).with_candi(&c);
    let (cur, _) = wait_events(&op, "", json!({}));

    op.call(
        "notify",
        &args(json!({"title": "build done", "body": "ok"})),
    )
    .unwrap();
    // Another operator process's confirm, as its broker logs it.
    crate::operator_events::host_emit(
        &log,
        "confirm_pending",
        json!({"id": "9-1", "tool": "team_down", "why": "stops a team", "client": "x"}),
    );
    let (cur, evs) = wait_events(&op, &cur, json!({"kinds": ["host"]}));
    assert_eq!(
        kinds(&evs),
        ["host.notify", "host.confirm_pending"],
        "{evs:?}"
    );
    assert_eq!(evs[0]["title"], "build done");
    assert_eq!(evs[0]["body"], "ok");
    assert_eq!(evs[0]["source"], "notify");
    assert_eq!(evs[1]["id"], "9-1");
    assert!(evs[1]["at_ms"].as_u64().unwrap() > 0);

    crate::operator_events::host_emit(
        &log,
        "confirm_resolved",
        json!({"id": "9-1", "outcome": "denied"}),
    );
    let (_, evs) = wait_events(&op, &cur, json!({}));
    assert_eq!(kinds(&evs), ["host.confirm_resolved"], "{evs:?}");
    assert_eq!(evs[0]["outcome"], "denied");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
        0o600
    );
    crate::operator_events::set_host_log(None);
}

/// A project whose team comes up or goes down (as `jonggrang projects
/// --json` says) is a project.opened / project.closed with its session and
/// workspace; a move is a closed then an opened; a project outside the
/// operator's scope says nothing.
#[test]
fn project_opened_and_closed_follow_the_running_projects() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha");
    let beta = project(d.path(), "beta");
    // path → (session, workspace) of the running ones
    let running: RefCell<Vec<(PathBuf, String, String)>> = RefCell::new(vec![]);
    let all = [alpha.clone(), beta.clone()];
    let r = |argv: &[String]| -> ToolOut {
        if argv == ["projects", "--json"] {
            let ps: Vec<Value> = all
                .iter()
                .map(|p| {
                    let live = running.borrow().iter().find(|(q, _, _)| q == p).cloned();
                    json!({"name": p.file_name().unwrap().to_str().unwrap(),
                           "path": p.display().to_string(), "running": live.is_some(),
                           "session": live.as_ref().map(|l| l.1.clone()),
                           "workspace": live.as_ref().map(|l| l.2.clone())})
                })
                .collect();
            return Ok(json!({ "projects": ps }).to_string());
        }
        Ok("(ok)".into())
    };
    let live = Live::new();
    let c = |m: &str, p: Value| live.call(m, p);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()], None), &r).with_candi(&c);
    let a = alpha.display().to_string();
    let (cur, evs) = wait_events(&op, "", json!({}));
    assert!(evs.is_empty(), "{evs:?}");

    running
        .borrow_mut()
        .push((alpha.clone(), "jg-app".into(), "w3".into()));
    running
        .borrow_mut()
        .push((beta.clone(), "jg-app".into(), "w4".into()));
    let (cur, evs) = wait_events(&op, &cur, json!({}));
    assert_eq!(kinds(&evs), ["project.opened"], "{evs:?}");
    assert_eq!(evs[0]["project"], a.as_str());
    assert_eq!(evs[0]["session"], "jg-app");
    assert_eq!(evs[0]["workspace"], "w3");

    // Nothing changed: nothing said.
    let (cur, evs) = wait_events(&op, &cur, json!({}));
    assert!(evs.is_empty(), "{evs:?}");

    // Moved to another session: closed, then opened.
    running.borrow_mut()[0] = (alpha.clone(), "other".into(), "w1".into());
    let (cur, evs) = wait_events(&op, &cur, json!({"kinds": ["project"]}));
    assert_eq!(kinds(&evs), ["project.closed", "project.opened"], "{evs:?}");
    assert_eq!(evs[0]["session"], "jg-app");
    assert_eq!(evs[1]["session"], "other");

    running.borrow_mut().clear();
    let (cur, evs) = wait_events(&op, &cur, json!({}));
    assert_eq!(kinds(&evs), ["project.closed"], "{evs:?}");
    assert_eq!(evs[0]["project"], a.as_str());
    assert_eq!(evs[0]["workspace"], "w1");

    // The kinds filter leaves them out.
    running
        .borrow_mut()
        .push((alpha.clone(), "jg-app".into(), "w3".into()));
    let (_, evs) = wait_events(&op, &cur, json!({"kinds": ["task"]}));
    assert!(evs.is_empty(), "{evs:?}");
}

/// candi's own toasts (host.notify, source candi) reach events_wait: one
/// about a workspace of a project in scope is seen, one about another
/// project or none (unscoped) only by a whole-session operator.
#[test]
fn candi_toasts_are_host_notify_with_source_candi() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha");
    let beta = project(d.path(), "beta");
    let log = d
        .path()
        .join("operator-confirm")
        .join(crate::operator_events::HOST_LOG);
    crate::operator_events::set_host_log(Some(log.clone()));
    let live = Live::new();
    let cli = FakeCli {
        projects: vec![alpha.clone(), beta.clone()],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let mine = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()], None), &r).with_candi(&c);
    let all = Operator::new(cfg(Mode::ReadOnly, vec![], None), &r).with_candi(&c);
    let (cur_mine, _) = wait_events(&mine, "", json!({}));
    let (cur_all, _) = wait_events(&all, "", json!({}));
    // The lines candi writes (candi/src/server/host_events.rs).
    let toast = |title: &str, root: Option<&PathBuf>| {
        let projects: Vec<String> = root.map(|r| r.display().to_string()).into_iter().collect();
        json!({"source": "candi", "client": "candi", "title": title, "toast": "finished",
               "workspace": "w1", "pane": "w1:p2", "scope": {"projects": projects}})
    };
    crate::operator_events::host_emit(&log, "notify", toast("claude finished", Some(&alpha)));
    crate::operator_events::host_emit(&log, "notify", toast("other", Some(&beta)));
    crate::operator_events::host_emit(&log, "notify", toast("reloaded config", None));

    let (_, evs) = wait_events(&mine, &cur_mine, json!({"kinds": ["host.notify"]}));
    assert_eq!(kinds(&evs), ["host.notify"], "{evs:?}");
    assert_eq!(evs[0]["source"], "candi");
    assert_eq!(evs[0]["title"], "claude finished");
    assert_eq!(evs[0]["toast"], "finished");
    assert_eq!(evs[0]["pane"], "w1:p2");
    assert!(evs[0].get("scope").is_none());

    let (_, evs) = wait_events(&all, &cur_all, json!({}));
    let titles: Vec<&str> = evs.iter().filter_map(|e| e["title"].as_str()).collect();
    assert_eq!(
        titles,
        ["claude finished", "other", "reloaded config"],
        "{evs:?}"
    );
    crate::operator_events::set_host_log(None);
}

/// Two operators of one session with different project allowlists share one
/// host log: each sees only its own notify and confirms, a whole-session
/// operator sees both, and no call arguments (pane_send text) leak.
#[test]
fn host_events_are_scoped_to_the_operator_projects() {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha");
    let b = project(d.path(), "beta");
    let log = d
        .path()
        .join("operator-confirm")
        .join(crate::operator_events::HOST_LOG);
    crate::operator_events::set_host_log(Some(log.clone()));
    let live = Live::new();
    let cli = FakeCli {
        projects: vec![a.clone(), b.clone()],
        calls: RefCell::new(vec![]),
    };
    let (c, r) = (
        |m: &str, p: Value| live.call(m, p),
        |x: &[String]| cli.run(x),
    );
    // A confirmer that logs like the broker does, then denies.
    let n = std::cell::Cell::new(0);
    let confirm = |ask: &Ask| {
        n.set(n.get() + 1);
        let id = format!("t-{}", n.get());
        crate::operator_events::host_emit(
            &log,
            "confirm_pending",
            crate::operator_confirm::pending_data(&id, ask, 120),
        );
        Verdict::Denied
    };
    let op_a = Operator::new(cfg(Mode::Control, vec![a.clone()], None), &r)
        .with_candi(&c)
        .with_confirmer(&confirm);
    let op_b = Operator::new(cfg(Mode::Control, vec![b.clone()], None), &r)
        .with_candi(&c)
        .with_confirmer(&confirm);
    let op_all = Operator::new(cfg(Mode::Full, vec![], None), &r).with_candi(&c);
    let (ca, _) = wait_events(&op_a, "", json!({"kinds": ["host"]}));
    let (cb, _) = wait_events(&op_b, "", json!({"kinds": ["host"]}));
    let (call, _) = wait_events(&op_all, "", json!({"kinds": ["host"]}));

    op_a.call(
        "notify",
        &args(json!({"title": "alpha built", "body": "ok"})),
    )
    .unwrap();
    op_b.call("notify", &args(json!({"title": "beta built"})))
        .unwrap();
    assert!(op_a
        .call("team_down", &args(json!({"project": "alpha"})))
        .is_err());
    assert!(op_b
        .call("team_down", &args(json!({"project": "beta"})))
        .is_err());
    let raw = std::fs::read_to_string(&log).unwrap();
    assert!(!raw.contains("\"args\""), "{raw}");

    let (_, ea) = wait_events(&op_a, &ca, json!({"kinds": ["host"]}));
    assert_eq!(
        kinds(&ea),
        ["host.notify", "host.confirm_pending"],
        "{ea:?}"
    );
    assert_eq!(ea[0]["title"], "alpha built");
    assert_eq!(ea[1]["id"], "t-1");
    let (_, eb) = wait_events(&op_b, &cb, json!({"kinds": ["host"]}));
    assert_eq!(
        kinds(&eb),
        ["host.notify", "host.confirm_pending"],
        "{eb:?}"
    );
    assert_eq!(eb[0]["title"], "beta built");
    assert_eq!(eb[1]["id"], "t-2");
    let (_, eall) = wait_events(&op_all, &call, json!({"kinds": ["host"]}));
    assert_eq!(eall.len(), 4, "{eall:?}");
    for e in ea.iter().chain(&eb).chain(&eall) {
        assert!(e.get("args").is_none() && e.get("text").is_none(), "{e}");
        assert!(e.get("scope").is_none(), "scope is stripped: {e}");
    }
    crate::operator_events::set_host_log(None);
}

fn serve_lines(op: &Operator, input: &str) -> Vec<Value> {
    let mut out = Vec::new();
    op.serve(&mut input.as_bytes(), &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn initialize_reports_the_granted_mode_and_refusals_carry_codes() {
    let run = |_: &[String]| -> ToolOut { Ok("(ok)".into()) };
    let mut c = cfg(Mode::ReadOnly, vec![], None);
    c.sessions = vec!["scratch-op".into()];
    let op = Operator::new(c, &run);
    let lines = serve_lines(
        &op,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"task_add","arguments":{"title":"x"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"host_info","arguments":{}}}"#,
            "\n"
        ),
    );
    let g = &lines[0]["result"]["jonggrang"];
    assert_eq!(g["mode"], "read-only");
    assert_eq!(g["session"], "scratch-op");
    assert_eq!(g["sessions"], json!(["scratch-op"]));
    assert_eq!(g["candi_call"], false);
    assert_eq!(lines[1]["result"]["isError"], true);
    assert_eq!(lines[1]["result"]["jonggrang"]["code"], "mode");
    assert_eq!(lines[2]["result"]["jonggrang"]["code"], "unknown_tool");
    // host_info: read-only, no paired devices in read-only mode.
    assert_eq!(lines[3]["result"]["isError"], false);
    assert!(lines[3]["result"].get("jonggrang").is_none());
    let info: Value =
        serde_json::from_str(lines[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    // path: the running binary (here the test binary), canonical.
    let exe = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(info["path"], exe.display().to_string());
    assert!(std::path::Path::new(info["path"].as_str().unwrap()).is_absolute());
    assert_eq!(info["os"], std::env::consts::OS);
    assert_eq!(info["mode"], "read-only");
    assert!(info.get("paired_devices").is_none(), "{info}");
}

#[test]
fn host_info_names_other_paired_devices_in_control_mode() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("devices.json");
    std::fs::write(
        &file,
        r#"{"devices":[{"id":"k3x9","name":"phone","mode":"control","added":1},{"id":"z1","name":"laptop","mode":"full","added":1}]}"#,
    )
    .unwrap();
    let run = |_: &[String]| -> ToolOut { Ok("(ok)".into()) };
    let mut c = cfg(Mode::Control, vec![], None);
    c.device = Some("phone (k3x9)".into());
    let mut op = Operator::new(c, &run);
    op.devices_file = Some(file);
    let info: Value = serde_json::from_str(&op.call("host_info", &Map::new()).unwrap()).unwrap();
    assert_eq!(info["device"], "phone (k3x9)");
    assert_eq!(info["paired_devices"], json!(["laptop"]));
    assert!(!info.to_string().contains("z1"), "never device ids: {info}");
}

#[test]
fn a_confirm_is_announced_with_an_id_before_it_blocks() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path(), "alpha");
    let fake = FakeCli {
        projects: vec![p.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |a: &[String]| fake.run(a);
    let sent: RefCell<Vec<Value>> = RefCell::new(vec![]);
    let notify = |v: &Value| sent.borrow_mut().push(v.clone());
    let asked: RefCell<Vec<Ask>> = RefCell::new(vec![]);
    let confirm = |a: &Ask| {
        // The client was told before the user is asked.
        assert_eq!(sent.borrow().len(), asked.borrow().len() + 1);
        asked.borrow_mut().push(a.clone());
        Verdict::Denied
    };
    let op = Operator::new(cfg(Mode::Control, vec![p.clone()], None), &run)
        .with_confirmer(&confirm)
        .with_notifier(&notify);
    let lines = serve_lines(
        &op,
        concat!(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"team_down","arguments":{"project":"alpha"}}}"#,
            "\n"
        ),
    );
    let n = sent.borrow()[0].clone();
    assert_eq!(n["method"], CONFIRM_PENDING);
    assert!(n.get("id").is_none(), "a notification has no id");
    assert_eq!(n["params"]["request"], 7);
    assert_eq!(n["params"]["tool"], "team_down");
    assert_eq!(n["params"]["secs"], 120);
    let id = n["params"]["id"].as_str().unwrap().to_string();
    assert_eq!(asked.borrow()[0].id.as_deref(), Some(id.as_str()));
    let r = &lines[0]["result"];
    assert_eq!(r["isError"], true);
    assert_eq!(r["jonggrang"]["code"], "confirm_denied");
    assert_eq!(
        r["jonggrang"]["confirm"],
        json!({"id": id, "outcome": "denied"})
    );
    // Ids are unique per connection.
    let _ = op.call("team_down", &args(json!({"project": "alpha"})));
    let id2 = sent.borrow()[1]["params"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(id, id2);
}

#[test]
fn refusal_texts_map_to_codes() {
    for (text, code) in [
        ("unknown tool: x", "unknown_tool"),
        (
            "task_add refused: this operator server runs in read-only mode",
            "mode",
        ),
        ("team_down denied by the user in candi", "confirm_denied"),
        (
            "team_down denied: timed out after 120s waiting for the user's confirm in candi",
            "confirm_timeout",
        ),
        (
            "team_down denied: nobody attached to confirm (…)",
            "confirm_nobody",
        ),
        (
            "no project beta in this operator's scope (see projects_list)",
            "project_not_found",
        ),
        (
            "pass project: more than one project (or none) is in scope",
            "project_ambiguous",
        ),
        (
            "/p has no jonggrang board yet: team_up / project_open sets it up",
            "no_board",
        ),
        (
            "no pane w1-9 in this operator's scope (see pane_list)",
            "out_of_scope",
        ),
        (
            "refused: env files are never read or passed by the operator",
            "refused",
        ),
        ("missing required argument `title`", "bad_argument"),
        ("wait must be a whole number of seconds", "bad_argument"),
        ("no task x", "not_found"),
        ("cannot run git: boom", "failed"),
        (
            "unsupported: this host's candi (0.48.0) lacks pane.mark_seen; upgrade jonggrang on the host",
            "unsupported",
        ),
        (
            "not running: project beta's candi session s1 is stopped (start it with session_create or jonggrang up)",
            "not_running",
        ),
    ] {
        assert_eq!(error_code(text), code, "{text}");
    }
    for (code, _) in ERROR_CODES {
        assert!(!code.is_empty());
    }
}

#[test]
fn host_codes_cover_every_code_class() {
    for (text, code) in [
        ("unknown tool: nope", "not_found"),
        ("no task x", "not_found"),
        (
            "no project beta in this operator's scope (see projects_list)",
            "not_found",
        ),
        (
            "/p has no jonggrang board yet: team_up / project_open sets it up",
            "not_found",
        ),
        (
            "refused: env files are never read or passed by the operator",
            "refused",
        ),
        (
            "no pane w1-9 in this operator's scope (see pane_list)",
            "refused",
        ),
        ("task_add denied by the user in candi", "confirm_denied"),
        (
            "task_add denied: timed out after 60s waiting for the user's confirm in candi",
            "confirm_timeout",
        ),
        (
            "task_add denied: nobody attached to confirm (no candi client)",
            "confirm_nobody",
        ),
        (
            "not running: project beta's candi session s1 is stopped (start it with session_create or jonggrang up)",
            "not_running",
        ),
        (
            "unsupported: this host's candi (0.48.0) lacks pane.mark_seen; upgrade jonggrang on the host",
            "unsupported",
        ),
        (
            "task_add refused: this operator server runs in read-only mode",
            "mode",
        ),
        (
            "candi_call refused: it needs `candi_call: true` in the operator config and --mode full",
            "mode",
        ),
        ("missing required argument `title`", "invalid_args"),
        ("wait must be a whole number of seconds", "invalid_args"),
        (
            "pass project: more than one project (or none) is in scope",
            "invalid_args",
        ),
        ("session dev already exists", "conflict"),
        ("session dev is running; stop it before renaming", "conflict"),
        (
            "not released: the task t1 already touched `a.rs` under `*.rs`",
            "conflict",
        ),
        ("too many pane streams: at most 8 per connection", "busy"),
        ("cannot run git: boom", "internal"),
        // User-explainable conditions get their own code, not internal.
        ("project beta is not running in a candi session", "not_running"),
        (
            "not running: project /p has no workspace in its candi session s1 (bring its team up with team_up or `jonggrang up`)",
            "not_running",
        ),
        (
            "cannot reach candi session s1: connection refused",
            "not_running",
        ),
        ("pane streams need a unix host", "unsupported"),
        ("cwd /p/x does not exist", "not_found"),
        ("cwd /p/x is not a directory", "invalid_args"),
        ("agent worker-1 has no pane (gone or not started)", "not_found"),
        ("/p is not a git repository", "not_found"),
        ("message is empty", "invalid_args"),
        ("name must not start with -", "invalid_args"),
        ("pass ratio or delta (one of them)", "invalid_args"),
        ("more than one tab is labelled logs: pass its id", "invalid_args"),
        ("offset pages the scrollback: not with screen", "invalid_args"),
        ("data is not valid base64 (or pass encoding: utf8)", "invalid_args"),
        ("not a branch name: -x", "invalid_args"),
        ("nothing staged: git_stage files first", "conflict"),
        ("task t1 has no holder", "conflict"),
        ("tab logs has no pane to split", "conflict"),
        ("the default session always exists", "conflict"),
        ("the default session cannot be deleted", "refused"),
    ] {
        assert_eq!(host_code(text), code, "{text}");
    }
    // Every fine code maps into the stable enum.
    let stable: Vec<&str> = HOST_ERROR_CODES.iter().map(|(c, _)| *c).collect();
    for (fine, _) in ERROR_CODES {
        let text = match *fine {
            "failed" => "boom".to_string(),
            f => f.to_string(),
        };
        assert!(stable.contains(&host_code(&text)), "{fine}");
    }
    // JSON-RPC errors.
    use crate::{INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR};
    for (code, msg, want) in [
        (PARSE_ERROR, "parse error: eof", "invalid_args"),
        (
            INVALID_REQUEST,
            "invalid request: expected a JSON object",
            "invalid_args",
        ),
        (INVALID_REQUEST, "server closing", "busy"),
        (METHOD_NOT_FOUND, "method not found: x/y", "not_found"),
        (
            METHOD_NOT_FOUND,
            "events/subscribe needs capabilities.experimental[\"jonggrang/events\"] at initialize",
            "unsupported",
        ),
        (
            INVALID_PARAMS,
            "tools/call: missing tool name",
            "invalid_args",
        ),
        (INVALID_PARAMS, "subscription s1 already exists", "conflict"),
        (INVALID_PARAMS, "no subscription s9", "not_found"),
        (
            INVALID_PARAMS,
            "too many subscriptions: at most 8 per connection",
            "busy",
        ),
    ] {
        assert_eq!(rpc_host_code(code, msg), want, "{msg}");
    }
}

#[test]
fn errors_carry_data_code_on_the_wire_and_ping_answers() {
    let run = |_: &[String]| -> ToolOut { Ok("(ok)".into()) };
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &run);
    let lines = serve_lines(
        &op,
        concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"task_add","arguments":{"title":"x"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"method":"nope/nope"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{}}"#,
            "\n",
            "not json\n",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"ping","arguments":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":6,"method":"ping"}"#,
            "\n"
        ),
    );
    // A tool refusal: data.code beside the older jonggrang.code, text unchanged.
    assert_eq!(lines[0]["result"]["data"]["code"], "mode");
    assert_eq!(lines[0]["result"]["jonggrang"]["code"], "mode");
    assert_eq!(
        lines[0]["result"]["content"][0]["text"],
        "task_add refused: this operator server runs in read-only mode"
    );
    assert_eq!(lines[1]["result"]["data"]["code"], "not_found");
    assert_eq!(lines[1]["result"]["jonggrang"]["code"], "unknown_tool");
    // JSON-RPC errors.
    assert_eq!(lines[2]["error"]["code"], -32601);
    assert_eq!(lines[2]["error"]["message"], "method not found: nope/nope");
    assert_eq!(lines[2]["error"]["data"]["code"], "not_found");
    assert_eq!(lines[3]["error"]["data"]["code"], "invalid_args");
    assert_eq!(lines[4]["error"]["code"], -32700);
    assert_eq!(lines[4]["error"]["data"]["code"], "invalid_args");
    // ping: every mode, a success has no data.
    let r = &lines[5]["result"];
    assert_eq!(r["isError"], false);
    assert!(
        r.get("data").is_none() && r.get("jonggrang").is_none(),
        "{r}"
    );
    let pong: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(pong["version"], env!("CARGO_PKG_VERSION"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let t = pong["server_time_ms"].as_u64().unwrap();
    assert!(t <= now && now - t < 60_000, "{t} vs {now}");
    let schema = crate::operator_spec::schema::output_schema("ping").unwrap();
    assert_eq!(
        crate::operator_spec::schema::violation(&pong, &schema, "$"),
        None
    );
    // The MCP keep-alive stays {}.
    assert_eq!(lines[6]["result"], json!({}));
}

fn team_agent(l: &jg_core::SqliteLedger, id: &str, role: jg_proto::Role) {
    l.register_agent(jg_proto::AgentInfo {
        id: id.into(),
        name: format!("{id}-name"),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: Some(format!("w1:{id}")),
        status: "idle".into(),
        context_used: Some(0.25),
        last_seen: 0,
    })
    .unwrap();
}

#[test]
fn team_status_shows_agent_task_model_usage_and_review_list_the_queue() {
    use jg_proto::{NewTask, Role, Usage};
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "alpha");
    let l = jg_core::SqliteLedger::open(&a).unwrap();
    team_agent(&l, "w1", Role::Worker);
    team_agent(&l, "r1", Role::Reviewer);
    l.set_agent_model(
        "w1",
        &jg_core::AgentModel {
            model: Some("opus".into()),
            effort: Some("high".into()),
            ..Default::default()
        },
    )
    .unwrap();
    for id in ["t1", "t2"] {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: format!("title {id}"),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![format!("src/{id}/**")],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    }
    // t1 waits in approval; w1 then works on t2.
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    l.finish("t1", "w1").unwrap();
    // A reviewer that joins later, on another lane.
    team_agent(&l, "r2", Role::Reviewer);
    l.set_agent_model(
        "r2",
        &jg_core::AgentModel {
            focus: Some("security".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t2");
    let u = |input, cost| Usage {
        input,
        output: 10,
        cache_read: 0,
        cache_write: 0,
        cost_usd: cost,
    };
    assert!(l
        .record_usage("w1", Some("t1"), "s", None, "c1", &u(100, Some(0.5)))
        .unwrap());
    assert!(l
        .record_usage("w1", Some("t2"), "s", Some("c1"), "c2", &u(50, None))
        .unwrap());

    let fake = FakeCli {
        projects: vec![a.clone()],
        calls: RefCell::new(vec![]),
    };
    let run = |x: &[String]| fake.run(x);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![], None), &run);
    let v: Value = serde_json::from_str(&op.call("team_status", &Map::new()).unwrap()).unwrap();
    let agents = v["agents"].as_array().unwrap();
    let w = agents.iter().find(|x| x["id"] == "w1").unwrap();
    assert_eq!(w["task"], "t2");
    assert_eq!(w["harness"], "claude");
    assert_eq!(w["model"], "opus");
    assert_eq!(w["effort"], "high");
    assert_eq!(w["usage"]["input"], 150);
    assert_eq!(w["usage"]["output"], 20);
    assert_eq!(w["usage"]["tokens"], 170);
    assert_eq!(w["usage"]["cost_usd"], 0.5);
    // As `jonggrang status --json`: context_used × the project's budget.
    let budget = jg_hook::context_budget(&a) as u64;
    assert_eq!(w["context_budget"], budget);
    assert_eq!(w["context_tokens"], (budget as f64 * 0.25).round() as u64);
    let r = agents.iter().find(|x| x["id"] == "r1").unwrap();
    assert_eq!(r["task"], Value::Null);
    assert_eq!(r["usage"], Value::Null);
    assert_eq!(r["focus"], Value::Null);
    let r2 = agents.iter().find(|x| x["id"] == "r2").unwrap();
    assert_eq!(r2["focus"], "security");
    assert_eq!(v["approvals"][0]["task"], "t1");
    assert_eq!(v["approvals"][0]["assignee"], "w1-name");

    let q: Value = serde_json::from_str(&op.call("review_list", &Map::new()).unwrap()).unwrap();
    assert_eq!(q["approvals"], v["approvals"]);
    let lanes = q["approvals"][0]["lanes"].as_array().unwrap();
    assert_eq!(
        lanes,
        &[json!({"lane": "code", "approved": false, "reviewer": null, "since": null})],
        "{q}"
    );
    assert_eq!(
        q["reviewers"],
        json!([
            {"id": "r1", "name": "r1-name", "lane": "code", "harness": "claude", "status": "idle", "task": null},
            {"id": "r2", "name": "r2-name", "lane": "security", "harness": "claude", "status": "idle", "task": null}
        ])
    );
    // A claimed lane names its reviewer and since when.
    assert_eq!(l.review_next("r1").unwrap().unwrap().id, "t1");
    let q: Value = serde_json::from_str(&op.call("review_list", &Map::new()).unwrap()).unwrap();
    let lane = &q["approvals"][0]["lanes"][0];
    assert_eq!(lane["reviewer"], "r1-name");
    assert!(lane["since"].as_i64().unwrap() > 0, "{q}");
}
