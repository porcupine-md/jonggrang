//! Operator MCP candi tools: scope filtering, confirm classification,
//! the events cursor, candi_call, diff and file-read refusals. candi is an
//! in-memory fake: no socket, never the user's `default` session.
use crate::operator::*;
use crate::operator_candi::{candi_call_refusal, PaneKind, Target};
use crate::ToolOut;
use jg_proto::{AgentInfo, Ledger, Role};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const SESSION: &str = "scratch-op-candi";

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: SESSION.into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// A project with a board in workspace `ws` of the scratch session; its
/// board pane is `<ws>:pB`.
fn project(d: &Path, name: &str, ws: &str) -> PathBuf {
    let root = d.join(name);
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    std::fs::write(
        root.join(".jonggrang/runtime.json"),
        json!({"session": SESSION, "workspace": ws, "board_pane": format!("{ws}:pB")}).to_string(),
    )
    .unwrap();
    root
}

/// The fake candi: two workspaces, each with an agents tab (agent pane
/// p1, board pB) and a shell tab (shell pane p2).
struct Fake {
    ws: RefCell<Vec<Value>>,
    tabs: RefCell<Vec<Value>>,
    panes: RefCell<Vec<Value>>,
    calls: RefCell<Vec<(String, Value)>>,
}

impl Fake {
    fn new() -> Fake {
        let mut ws = vec![];
        let mut tabs = vec![];
        let mut panes = vec![];
        for (n, w) in ["w1", "w2"].iter().enumerate() {
            ws.push(
                json!({"workspace_id": w, "number": n + 1, "label": format!("{w}-label"),
                           "focused": n == 0, "tab_count": 2, "pane_count": 3}),
            );
            tabs.push(json!({"tab_id": format!("{w}:t1"), "workspace_id": w, "label": "agents", "focused": true, "pane_count": 2}));
            tabs.push(json!({"tab_id": format!("{w}:t2"), "workspace_id": w, "label": "shell", "focused": false, "pane_count": 1}));
            panes.push(json!({"pane_id": format!("{w}:p1"), "workspace_id": w, "tab_id": format!("{w}:t1"),
                              "focused": true, "agent": "claude", "agent_status": "idle", "cwd": "/x"}));
            panes.push(
                json!({"pane_id": format!("{w}:pB"), "workspace_id": w, "tab_id": format!("{w}:t1"),
                              "focused": false, "agent_status": "unknown", "label": "board"}),
            );
            panes.push(
                json!({"pane_id": format!("{w}:p2"), "workspace_id": w, "tab_id": format!("{w}:t2"),
                              "focused": false, "agent_status": "unknown"}),
            );
        }
        Fake {
            ws: RefCell::new(ws),
            tabs: RefCell::new(tabs),
            panes: RefCell::new(panes),
            calls: RefCell::new(vec![]),
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let in_ws = |v: &Vec<Value>| -> Vec<Value> {
            v.iter()
                .filter(|x| match params.get("workspace_id") {
                    Some(w) => x["workspace_id"] == *w,
                    None => true,
                })
                .cloned()
                .collect()
        };
        match method {
            "workspace.list" => Ok(json!({"workspaces": self.ws.borrow().clone()})),
            "tab.list" => Ok(json!({"tabs": in_ws(&self.tabs.borrow())})),
            "pane.list" => Ok(json!({"panes": in_ws(&self.panes.borrow())})),
            "pane.read" => Ok(
                json!({"read": {"text": format!("screen of {}\nline 2", params["pane_id"].as_str().unwrap())}}),
            ),
            "pane.wait_for_output" => Ok(json!({"matched_line": "BUILD OK"})),
            "pane.program_status" => Ok(json!({"type": "pane_program_status", "panes": []})),
            "pane.process_info" => Ok(json!({"type": "pane_process_info",
                "process_info": {"pane_id": params["pane_id"], "shell_pid": 10, "foreground_process_group_id": 10}})),
            _ => {
                self.calls.borrow_mut().push((method.into(), params));
                Ok(json!({"type": "ok"}))
            }
        }
    }

    fn methods(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|(m, _)| m.clone()).collect()
    }
}

/// A CLI that lists `projects` (empty-allowlist mapping) and records calls.
struct Cli {
    projects: Vec<PathBuf>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl Cli {
    fn new(projects: Vec<PathBuf>) -> Cli {
        Cli {
            projects,
            calls: RefCell::new(vec![]),
        }
    }

    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        if argv == ["projects", "--json"] {
            let ps: Vec<Value> = self
                .projects
                .iter()
                .map(|p| json!({"name": p.file_name().unwrap().to_str().unwrap(),
                                "path": p.display().to_string(), "running": true, "session": SESSION}))
                .collect();
            return Ok(json!({ "projects": ps }).to_string());
        }
        Ok("(ok)".into())
    }
}

fn ids(out: &str, list: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(out).unwrap();
    v[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn scope_is_the_allowlisted_projects_workspaces() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![alpha.clone()]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Full, vec![alpha.clone()]), &r).with_candi(&c);

    let out = op.call("workspace_list", &Map::new()).unwrap();
    assert_eq!(ids(&out, "workspaces"), ["w1"]);
    assert!(out.contains(alpha.to_str().unwrap()), "{out}");
    let out = op.call("pane_list", &Map::new()).unwrap();
    assert_eq!(ids(&out, "panes"), ["w1:p1", "w1:pB", "w1:p2"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["panes"][0]["kind"], "agent");
    assert_eq!(v["panes"][1]["kind"], "board");
    assert_eq!(v["panes"][2]["kind"], "shell");
    let out = op.call("tab_list", &Map::new()).unwrap();
    assert_eq!(ids(&out, "tabs"), ["w1:t1", "w1:t2"]);

    // Other workspaces are invisible and refused.
    for (tool, a) in [
        ("pane_read", json!({"pane": "w2:p1"})),
        ("pane_send", json!({"pane": "w2:p1", "text": "hi"})),
        ("pane_focus", json!({"pane": "w2:p2"})),
        ("tab_focus", json!({"tab": "w2:t1"})),
        ("workspace_focus", json!({"workspace": "w2"})),
    ] {
        let e = op.call(tool, &args(a)).unwrap_err();
        assert!(e.contains("scope"), "{tool}: {e}");
    }
    assert!(
        fake.methods().is_empty(),
        "nothing ran: {:?}",
        fake.methods()
    );

    let out = op
        .call("pane_read", &args(json!({"pane": "w1:p1", "lines": 1})))
        .unwrap();
    assert_eq!(out, "line 2");
    op.call("workspace_focus", &args(json!({"workspace": "w1-label"})))
        .unwrap();
    assert_eq!(fake.calls.borrow()[0].1, json!({"workspace_id": "w1"}));

    // An empty allowlist: every workspace, plain shell ones included.
    let op = Operator::new(cfg(Mode::Full, vec![]), &r).with_candi(&c);
    let out = op.call("workspace_list", &Map::new()).unwrap();
    assert_eq!(ids(&out, "workspaces"), ["w1", "w2"]);
}

#[test]
fn team_agents_label_their_panes() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let l = jg_core::SqliteLedger::open(&alpha).unwrap();
    l.register_agent(AgentInfo {
        id: "a2".into(),
        name: "worker-2".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "pi".into(),
        pane_id: Some("w1:p2".into()),
        status: "working".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha]), &r).with_candi(&c);
    let v: Value = serde_json::from_str(&op.call("pane_list", &Map::new()).unwrap()).unwrap();
    let p2 = &v["panes"][2];
    assert_eq!(p2["kind"], "agent");
    assert_eq!(p2["agent"]["name"], "worker-2");
    assert_eq!(p2["agent"]["role"], "worker");
    // A team agent's pane takes input in control mode.
    op.call("pane_send", &args(json!({"pane": "w1:p2", "text": "go"})))
        .unwrap();
    assert_eq!(fake.methods(), ["pane.send_input"]);
}

#[test]
fn confirm_classification_of_each_action() {
    use PaneKind::*;
    let none = |t: &str, x| assert_eq!(candi_confirm(t, x), None, "{t} {x:?}");
    let some = |t: &str, x| assert!(candi_confirm(t, x).is_some(), "{t} {x:?}");
    some("workspace_close", Target::Workspace);
    none("workspace_focus", Target::Workspace);
    some("tab_close", Target::Tab { holds_other: true });
    none("tab_close", Target::Tab { holds_other: false });
    none("tab_focus", Target::Tab { holds_other: true });
    none("tab_create", Target::Other);
    for t in ["pane_send", "pane_keys", "pane_close"] {
        none(t, Target::Pane(Agent));
        some(t, Target::Pane(Shell));
        some(t, Target::Pane(Board));
    }
    for t in ["pane_split", "pane_focus", "pane_zoom", "pane_read"] {
        none(t, Target::Pane(Shell));
        none(t, Target::Pane(Board));
    }
    for t in [
        "layout_apply",
        "notify",
        "events_wait",
        "diff",
        "files_read",
    ] {
        none(t, Target::Other);
    }
}

#[test]
fn control_refuses_risky_candi_actions_full_allows() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha.clone()]), &r).with_candi(&c);
    let risky = [
        (
            "pane_send",
            json!({"pane": "w1:p2", "text": "rm -rf build"}),
        ),
        ("pane_keys", json!({"pane": "w1:p2", "keys": ["ctrl+c"]})),
        ("pane_close", json!({"pane": "w1:pB"})),
        ("pane_close", json!({"pane": "w1:p2"})),
        ("tab_close", json!({"tab": "w1:t1"})),
        ("tab_close", json!({"tab": "shell"})),
        ("workspace_close", json!({"workspace": "w1"})),
    ];
    // Nobody to confirm: refused, nothing reaches candi.
    for (tool, a) in &risky {
        let e = op.call(tool, &args(a.clone())).unwrap_err();
        assert!(e.contains("nobody attached to confirm"), "{tool}: {e}");
    }
    assert!(fake.methods().is_empty(), "{:?}", fake.methods());
    // The user denies each: still nothing; the prompt names tool and why.
    let asked: RefCell<Vec<Ask>> = RefCell::new(vec![]);
    let deny = |a: &Ask| {
        asked.borrow_mut().push(a.clone());
        Verdict::Denied
    };
    let op2 = Operator::new(cfg(Mode::Control, vec![alpha.clone()]), &r)
        .with_candi(&c)
        .with_confirmer(&deny);
    for (tool, a) in &risky {
        let e = op2.call(tool, &args(a.clone())).unwrap_err();
        assert!(e.contains("denied by the user"), "{tool}: {e}");
    }
    assert!(fake.methods().is_empty(), "{:?}", fake.methods());
    let asked = asked.borrow();
    assert_eq!(asked.len(), risky.len());
    assert_eq!(asked[0].tool, "pane_send");
    assert!(
        asked[0].args.contains("text: rm -rf build"),
        "{:?}",
        asked[0]
    );
    assert_eq!(
        asked[6].why,
        "closes a whole workspace and every pane in it"
    );
    // Safe in control mode.
    op.call(
        "pane_send",
        &args(json!({"pane": "w1:p1", "text": "hi", "enter": false})),
    )
    .unwrap();
    op.call(
        "pane_keys",
        &args(json!({"pane": "w1:p1", "keys": ["esc"]})),
    )
    .unwrap();
    op.call("pane_close", &args(json!({"pane": "w1:p1"})))
        .unwrap();
    op.call(
        "pane_split",
        &args(json!({"pane": "w1:p2", "direction": "down"})),
    )
    .unwrap();
    op.call("pane_zoom", &args(json!({"pane": "w1:p2"})))
        .unwrap();
    op.call("tab_create", &args(json!({"label": "logs"})))
        .unwrap();
    op.call("notify", &args(json!({"title": "hello"}))).unwrap();
    assert_eq!(
        fake.methods(),
        [
            "pane.send_text",
            "pane.send_keys",
            "pane.close",
            "pane.split",
            "pane.zoom",
            "tab.create",
            "notification.show"
        ]
    );
    let calls = fake.calls.borrow().clone();
    assert_eq!(calls[3].1["direction"], "down");
    assert_eq!(calls[5].1["workspace_id"], "w1");

    let op = Operator::new(cfg(Mode::Full, vec![alpha]), &r).with_candi(&c);
    for (tool, a) in risky {
        op.call(tool, &args(a)).unwrap();
    }
    assert!(fake.methods().ends_with(&["workspace.close".to_string()]));
}

#[test]
fn read_only_lists_the_candi_read_tools_and_refuses_the_rest() {
    let ro: Vec<String> = list_tools(Mode::ReadOnly)
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for t in [
        "workspace_list",
        "tab_list",
        "pane_list",
        "pane_read",
        "events_wait",
        "diff",
        "files_read",
    ] {
        assert!(ro.contains(&t.to_string()), "{t}");
    }
    for t in [
        "pane_send",
        "pane_keys",
        "pane_close",
        "pane_split",
        "workspace_close",
        "tab_close",
        "tab_create",
        "layout_apply",
        "candi_call",
        "notify",
    ] {
        assert!(!ro.contains(&t.to_string()), "{t}");
        assert!(gate(Mode::ReadOnly, t, &Map::new()).is_err(), "{t}");
    }
}

#[test]
fn candi_call_needs_the_config_and_full_mode() {
    let name = |c: &OperatorConfig| list_tools_for(c).iter().any(|t| t["name"] == "candi_call");
    let mut c = cfg(Mode::Full, vec![]);
    assert!(!name(&c));
    assert!(gate_cfg(&c, "candi_call", &Map::new()).is_err());
    c.candi_call = true;
    assert!(name(&c));
    assert!(gate_cfg(&c, "candi_call", &Map::new()).is_ok());
    c.mode = Mode::Control;
    assert!(!name(&c));
    assert!(gate_cfg(&c, "candi_call", &Map::new()).is_err());
    c.mode = Mode::ReadOnly;
    assert!(!name(&c));

    for m in [
        "server.stop",
        "session.delete",
        "jonggrang.exec",
        "jonggrang.exec.result",
        "pane.report_agent",
        "client.window_title.set",
        "plugin.action.invoke",
        "events.subscribe",
    ] {
        assert!(candi_call_refusal(m).is_some(), "{m}");
    }
    for m in [
        "pane.scroll",
        "session.snapshot",
        "jonggrang.root",
        "plugin.list",
    ] {
        assert!(candi_call_refusal(m).is_none(), "{m}");
    }

    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (cf, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let mut c = cfg(Mode::Full, vec![alpha]);
    c.candi_call = true;
    let op = Operator::new(c, &r).with_candi(&cf);
    let e = op
        .call(
            "candi_call",
            &args(json!({"method": "pane.scroll", "params": {"pane_id": "w2:p1"}})),
        )
        .unwrap_err();
    assert!(e.contains("outside"), "{e}");
    let e = op
        .call("candi_call", &args(json!({"method": "server.stop"})))
        .unwrap_err();
    assert!(e.contains("never exposed"), "{e}");
    op.call(
        "candi_call",
        &args(json!({"method": "pane.scroll", "params": {"pane_id": "w1:p1"}})),
    )
    .unwrap();
    assert_eq!(fake.methods(), ["pane.scroll"]);
}

#[test]
fn events_wait_reports_changes_since_the_cursor() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()]), &r).with_candi(&c);
    let wait = |a: Value| -> Value {
        serde_json::from_str(&op.call("events_wait", &args(a)).unwrap()).unwrap()
    };
    let first = wait(json!({"timeout": 0}));
    assert_eq!(first["events"], json!([]));
    let cur = first["cursor"].as_str().unwrap().to_string();

    // Nothing changed: an empty answer and a new cursor.
    let same = wait(json!({"timeout": 0, "cursor": cur}));
    assert_eq!(same["events"], json!([]));
    assert_ne!(same["cursor"], json!(cur));

    // candi changes (w2 is out of scope and stays silent) and a board event.
    fake.panes.borrow_mut()[0]["agent_status"] = json!("working");
    fake.panes.borrow_mut().push(json!({"pane_id": "w1:p9", "workspace_id": "w1", "tab_id": "w1:t2", "agent_status": "unknown"}));
    fake.panes.borrow_mut().push(json!({"pane_id": "w2:p9", "workspace_id": "w2", "tab_id": "w2:t2", "agent_status": "unknown"}));
    fake.tabs
        .borrow_mut()
        .push(json!({"tab_id": "w1:t3", "workspace_id": "w1", "label": "logs", "pane_count": 0}));
    jg_core::SqliteLedger::open(&alpha)
        .unwrap()
        .emit("task.done", Some("t1"), Some("a2"), json!({}))
        .unwrap();
    let got = wait(json!({"timeout": 0, "cursor": cur}));
    let kinds: Vec<&str> = got["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "tab.created",
            "pane.agent_status_changed",
            "pane.created",
            "task.done"
        ],
        "{got}"
    );
    assert_eq!(got["events"][1]["agent_status"], "working");
    assert_eq!(got["events"][3]["task"], "t1");
    assert_eq!(got["events"][3]["project"], alpha.display().to_string());
    let next = got["cursor"].as_str().unwrap().to_string();

    // Filters: kinds and pane.
    fake.panes.borrow_mut().retain(|p| p["pane_id"] != "w1:p9");
    fake.panes.borrow_mut()[0]["agent_status"] = json!("idle");
    let only = wait(json!({"timeout": 0, "cursor": next, "kinds": ["pane.closed"]}));
    assert_eq!(only["events"].as_array().unwrap().len(), 1, "{only}");
    assert_eq!(only["events"][0]["pane"], "w1:p9");
    let only = wait(json!({"timeout": 0, "cursor": next, "pane": "w1:p1"}));
    assert_eq!(only["events"][0]["kind"], "pane.agent_status_changed");

    // Output match through pane.wait_for_output.
    let m = wait(json!({"timeout": 0, "pane": "w1:p1", "output": "BUILD (OK|FAILED)"}));
    assert_eq!(m["events"][0]["kind"], "pane.output_matched");
    assert_eq!(m["events"][0]["matched_line"], "BUILD OK");
    let e = op
        .call("events_wait", &args(json!({"timeout": 0, "output": "x"})))
        .unwrap_err();
    assert!(e.contains("needs pane"), "{e}");

    // An unknown cursor starts over.
    let reset = wait(json!({"timeout": 0, "cursor": "c999"}));
    assert_eq!(reset["reset"], json!(true));
    assert_eq!(reset["events"], json!([]));
}

#[test]
fn files_read_refuses_secrets_and_escapes() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    std::fs::write(alpha.join("README.md"), "hello\nworld\n").unwrap();
    std::fs::write(alpha.join(".env"), "TOKEN=x").unwrap();
    std::fs::write(alpha.join(".env.local"), "TOKEN=x").unwrap();
    std::fs::write(alpha.join("local-mcp.toml"), "[x]").unwrap();
    std::fs::write(alpha.join("id_rsa"), "key").unwrap();
    std::fs::write(d.path().join("outside.txt"), "no").unwrap();
    std::os::unix::fs::symlink(alpha.join(".env"), alpha.join("notes.txt")).unwrap();
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()]), &r).with_candi(&c);
    let read = |p: &str| op.call("files_read", &args(json!({"path": p})));
    assert_eq!(read("README.md").unwrap(), "hello\nworld\n");
    for p in [
        ".env",
        ".env.local",
        "local-mcp.toml",
        "id_rsa",
        "../outside.txt",
        "notes.txt",
        "/etc/hostname",
    ] {
        let e = read(p).unwrap_err();
        assert!(
            e.contains("refused") || e.contains("DENIED") || e.contains("relative"),
            "{p}: {e}"
        );
    }
    let cut = op
        .call(
            "files_read",
            &args(json!({"path": "README.md", "max_bytes": 5})),
        )
        .unwrap();
    assert!(cut.starts_with("hello\n… (first 5 of 12 bytes"), "{cut}");
}

#[test]
fn diff_is_the_working_tree_without_env_files() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let git = |a: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&alpha)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(a)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {a:?}");
    };
    std::fs::write(alpha.join("a.txt"), "one\n").unwrap();
    std::fs::write(alpha.join(".env"), "A=1\n").unwrap();
    git(&["init", "-q"]);
    git(&["add", "a.txt", ".env"]);
    git(&["commit", "-qm", "init"]);
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()]), &r).with_candi(&c);
    assert_eq!(
        op.call("diff", &Map::new()).unwrap(),
        "(no changes against HEAD)"
    );
    std::fs::write(alpha.join("a.txt"), "two\n").unwrap();
    std::fs::write(alpha.join(".env"), "A=2\n").unwrap();
    let out = op.call("diff", &Map::new()).unwrap();
    assert!(out.contains("+two") && out.contains("a.txt"), "{out}");
    assert!(!out.contains(".env") && !out.contains("A=2"), "{out}");
    let cut = op.call("diff", &args(json!({"max_bytes": 10}))).unwrap();
    assert!(cut.contains("cut at 10"), "{cut}");
    op.call("diff", &args(json!({"task": "t1"}))).unwrap();
    let last = cli.calls.borrow().last().cloned().unwrap();
    assert_eq!(
        last,
        [
            "--root",
            alpha.to_str().unwrap(),
            "diff",
            "--json",
            "--",
            "t1"
        ]
    );
}

#[test]
fn candi_actions_are_logged_in_the_owning_projects_event_log() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let deny = |_: &Ask| Verdict::Denied;
    let op = Operator::new(cfg(Mode::Control, vec![alpha.clone()]), &r)
        .with_candi(&c)
        .with_confirmer(&deny);
    op.call("pane_read", &args(json!({"pane": "w1:p1"})))
        .unwrap();
    op.call("pane_send", &args(json!({"pane": "w1:p2", "text": "make"})))
        .unwrap_err();
    let l = jg_core::SqliteLedger::open(&alpha).unwrap();
    let calls: Vec<Value> = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == CALL_EVENT)
        .map(|e| e.data)
        .collect();
    let seen: Vec<(String, String)> = calls
        .iter()
        .map(|d| {
            (
                d["tool"].as_str().unwrap().to_string(),
                d["outcome"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("pane_read".to_string(), "ok".to_string()),
            ("pane_send".to_string(), "denied".to_string())
        ]
    );
}

/// A pane with `n` history lines (`l1` … `ln`) plus blank rows below the
/// cursor; pane.read returns the last `lines` rows and records its params.
fn history_fake(n: usize) -> impl Fn(&str, Value) -> Result<Value, String> {
    let fake = Fake::new();
    let reads: RefCell<Vec<Value>> = RefCell::new(vec![]);
    move |m: &str, p: Value| {
        if m != "pane.read" {
            return fake.call(m, p);
        }
        reads.borrow_mut().push(p.clone());
        let mut rows: Vec<String> = (1..=n).map(|i| format!("\x1b[1ml{i}\x1b[0m")).collect();
        rows.extend(std::iter::repeat_n(String::new(), 5));
        let want = p["lines"].as_u64().unwrap() as usize;
        let rows = &rows[rows.len().saturating_sub(want)..];
        let ansi = p["format"] == "ansi" && p["strip_ansi"] == false;
        let text = rows
            .iter()
            .map(|r| {
                if ansi {
                    r.clone()
                } else {
                    r.replace("\x1b[1m", "").replace("\x1b[0m", "")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        Ok(json!({"read": {"text": text}, "params": p}))
    }
}

#[test]
fn pane_read_pages_back_and_keeps_ansi_on_request() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let cli = Cli::new(vec![alpha.clone()]);
    let c = history_fake(10);
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::Full, vec![alpha.clone()]), &r).with_candi(&c);
    let read = |a: Value| op.call("pane_read", &args(a));

    assert_eq!(
        read(json!({"pane": "w1:p1", "lines": 3})).unwrap(),
        "l8\nl9\nl10"
    );
    assert_eq!(
        read(json!({"pane": "w1:p1", "lines": 3, "offset": 3})).unwrap(),
        "l5\nl6\nl7"
    );
    // Past the top: fewer lines than asked.
    assert_eq!(
        read(json!({"pane": "w1:p1", "lines": 3, "offset": 8})).unwrap(),
        "l1\nl2"
    );
    assert_eq!(
        read(json!({"pane": "w1:p1", "lines": 3, "offset": 10})).unwrap(),
        ""
    );
    assert_eq!(
        read(json!({"pane": "w1:p1", "lines": 2, "ansi": true})).unwrap(),
        "\x1b[1ml9\x1b[0m\n\x1b[1ml10\x1b[0m"
    );
    for (a, want) in [
        (
            json!({"pane": "w1:p1", "offset": -1}),
            "offset must be a whole number",
        ),
        (
            json!({"pane": "w1:p1", "offset": 2000}),
            "offset must be below 2000",
        ),
        (
            json!({"pane": "w1:p1", "lines": 0}),
            "lines must be a positive",
        ),
        (
            json!({"pane": "w1:p1", "screen": true, "offset": 1}),
            "not with screen",
        ),
    ] {
        let e = read(a.clone()).unwrap_err();
        assert!(e.contains(want), "{a}: {e}");
    }
    // offset + lines is capped at READ_LINES_MAX.
    let out = read(json!({"pane": "w1:p1", "lines": 2000, "offset": 1990})).unwrap();
    assert_eq!(out, "", "only 10 lines exist");
}

#[test]
fn pane_keys_names_match_the_spec_and_description() {
    use crate::operator_candi::{pane_key_names, PANE_KEYS, PANE_KEY_MODIFIERS};
    let def = crate::operator_candi::defs()
        .into_iter()
        .find(|t| t.name == "pane_keys")
        .unwrap();
    let desc = def.def["description"].as_str().unwrap().to_string();
    for (k, _) in PANE_KEYS.iter().chain(PANE_KEY_MODIFIERS) {
        assert!(desc.contains(k), "pane_keys description misses {k}");
    }
    let v = pane_key_names();
    assert_eq!(v["keys"].as_array().unwrap().len(), PANE_KEYS.len());
    assert_eq!(
        v["keys"][0],
        json!({"name": "enter", "aliases": ["return"]})
    );
    assert!(v["rules"].as_str().unwrap().contains("ctrl+c"));
}
