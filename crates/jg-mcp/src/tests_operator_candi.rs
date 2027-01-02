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
        webhook: None,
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
    /// The first child's share of each agents tab's split (p1 | pB).
    ratio: RefCell<f64>,
    zoomed: RefCell<bool>,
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
            ratio: RefCell::new(0.5),
            zoomed: RefCell::new(false),
        }
    }

    /// candi's `layout.export` result for `tab`: the agents tab splits p1
    /// right of pB, the shell tab is p2 alone.
    fn layout(&self, tab: &str) -> Value {
        let (ws, t) = tab.split_once(':').unwrap();
        let root = if t == "t1" {
            json!({"type": "split", "direction": "right", "ratio": *self.ratio.borrow(),
                   "first": {"type": "pane", "pane_id": format!("{ws}:p1")},
                   "second": {"type": "pane", "pane_id": format!("{ws}:pB"), "label": "board"}})
        } else {
            json!({"type": "pane", "pane_id": format!("{ws}:p2")})
        };
        json!({"type": "layout_export", "layout": {"workspace_id": ws, "tab_id": tab,
               "zoomed": *self.zoomed.borrow(), "focused_pane_id": format!("{ws}:p1"), "root": root}})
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
            "layout.export" => Ok(self.layout(params["tab_id"].as_str().unwrap())),
            "layout.set_split_ratio" => {
                *self.ratio.borrow_mut() = params["ratio"].as_f64().unwrap();
                let tab = params["tab_id"].as_str().unwrap().to_string();
                self.calls.borrow_mut().push((method.into(), params));
                Ok(self.layout(&tab))
            }
            "tab.create" | "pane.split" => {
                let ws = params["workspace_id"].as_str().unwrap_or("w1").to_string();
                // Like candi: a split lands in its target pane's tab (the
                // focused pane's without a target); a new tab is t9.
                let tab = if method == "tab.create" {
                    format!("{ws}:t9")
                } else {
                    let panes = self.panes.borrow();
                    let target = match params["target_pane_id"].as_str() {
                        Some(id) => panes.iter().find(|p| p["pane_id"] == id),
                        None => panes
                            .iter()
                            .find(|p| p["workspace_id"] == ws.as_str() && p["focused"] == true),
                    };
                    target.map_or(format!("{ws}:t1"), |p| {
                        p["tab_id"].as_str().unwrap().to_string()
                    })
                };
                let pane =
                    json!({"pane_id": format!("{ws}:p9"), "workspace_id": ws, "tab_id": tab});
                self.calls.borrow_mut().push((method.into(), params));
                Ok(if method == "tab.create" {
                    json!({"type": "tab_created", "tab": {"tab_id": format!("{ws}:t9")}, "root_pane": pane})
                } else {
                    json!({"type": "pane_info", "pane": pane})
                })
            }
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

/// pane_split on a pane in a background tab: candi gets that pane as
/// `target_pane_id` (never the focused pane) and no focus, and the new
/// pane is in the background tab, with or without a `name`.
#[test]
fn pane_split_in_a_background_tab_targets_that_pane_and_keeps_focus() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha]), &r).with_candi(&c);
    for extra in [json!({}), json!({"name": "tests"})] {
        let mut a = json!({"pane": "w1:p2"});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let out = op.call("pane_split", &args(a)).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["pane"]["tab_id"], "w1:t2", "{out}");
    }
    let calls = fake.calls.borrow().clone();
    let splits: Vec<&Value> = calls
        .iter()
        .filter(|(m, _)| m == "pane.split")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(splits.len(), 2);
    for p in splits {
        assert_eq!(p["target_pane_id"], "w1:p2", "{p}");
        assert_eq!(p["focus"], false, "{p}");
    }
    assert!(!fake.methods().iter().any(|m| m.ends_with(".focus")));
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
        "layout_get",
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
        "tab_rename",
        "tab_move",
        "split_resize",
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

#[test]
fn layout_get_shows_the_split_tree_zoom_and_preset() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let argvs = RefCell::new(vec![]);
    let c = |m: &str, p: Value| fake.call(m, p);
    let r = |a: &[String]| -> ToolOut {
        argvs.borrow_mut().push(a.to_vec());
        if a.get(2).map(String::as_str) == Some("layout") && a.last().unwrap() == "agents" {
            return Ok(r#"{"tab": "agents", "layout": "columns", "board": "right"}"#.into());
        }
        Err("no tab \"shell\" in jonggrang.yaml".into())
    };
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()]), &r).with_candi(&c);
    let get = |tab: &str| -> Value {
        serde_json::from_str(&op.call("layout_get", &args(json!({"tab": tab}))).unwrap()).unwrap()
    };
    let v = get("w1:t1");
    assert_eq!(v["tab"], "w1:t1");
    assert_eq!(v["label"], "agents");
    assert_eq!(v["panes"], json!(["w1:p1", "w1:pB"]));
    assert_eq!(v["focused_pane"], "w1:p1");
    assert_eq!(v["zoomed"], Value::Null);
    assert_eq!(v["root"]["type"], "split");
    assert_eq!(v["root"]["direction"], "right");
    assert_eq!(v["root"]["ratio"], json!(0.5));
    assert_eq!(
        v["root"]["children"][1],
        json!({"type": "pane", "pane": "w1:pB"})
    );
    assert_eq!(v["preset"], json!({"layout": "columns", "board": "right"}));
    let a = argvs.borrow().last().unwrap().clone();
    assert_eq!(a[..2], ["--root".to_string(), alpha.display().to_string()]);

    // A plain tab: one pane, no preset; a zoomed tab names its pane.
    *fake.zoomed.borrow_mut() = true;
    let v = get("shell");
    assert_eq!(v["root"], json!({"type": "pane", "pane": "w1:p2"}));
    assert_eq!(v["preset"], Value::Null);
    assert_eq!(v["zoomed"], "w1:p1");
    // Out of scope.
    let e = op
        .call("layout_get", &args(json!({"tab": "w2:t1"})))
        .unwrap_err();
    assert!(e.contains("no tab w2:t1"), "{e}");
}

#[test]
fn split_resize_sets_the_panes_share_of_its_split() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha]), &r).with_candi(&c);
    let resize = |a: Value| op.call("split_resize", &args(a));
    // The board is the second child: its share 0.3 is a first ratio of 0.7.
    let v: Value =
        serde_json::from_str(&resize(json!({"pane": "w1:pB", "ratio": 0.3})).unwrap()).unwrap();
    assert_eq!(v["root"]["ratio"], json!(0.7));
    let last = fake.calls.borrow().last().unwrap().clone();
    assert_eq!(last.0, "layout.set_split_ratio");
    assert_eq!(last.1["path"], json!([]));
    assert_eq!(last.1["tab_id"], "w1:t1");
    // Grow the first pane by 0.1 (0.7 → 0.8), then past the cap (0.9).
    resize(json!({"pane": "w1:p1", "delta": 0.1})).unwrap();
    assert_eq!(*fake.ratio.borrow(), 0.8);
    resize(json!({"pane": "w1:p1", "delta": 0.5})).unwrap();
    assert_eq!(*fake.ratio.borrow(), 0.9);
    // Refusals: both or neither, out of range, a pane alone in its tab.
    for (a, want) in [
        (json!({"pane": "w1:p1"}), "pass ratio or delta"),
        (
            json!({"pane": "w1:p1", "ratio": 0.5, "delta": 0.1}),
            "pass ratio or delta",
        ),
        (
            json!({"pane": "w1:p1", "ratio": 1.5}),
            "ratio must be 0.1 to 0.9",
        ),
        (json!({"pane": "w1:p2", "ratio": 0.5}), "no split to resize"),
        (json!({"pane": "w2:p1", "ratio": 0.5}), "no pane w2:p1"),
    ] {
        let e = resize(a).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
    // No confirm in control mode: the resize ran without a prompt.
    assert_eq!(
        fake.methods(),
        [
            "layout.set_split_ratio",
            "layout.set_split_ratio",
            "layout.set_split_ratio"
        ]
    );
}

#[test]
fn tab_create_and_pane_split_title_the_new_pane_with_name() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha]), &r).with_candi(&c);
    let out = op
        .call("tab_create", &args(json!({"name": "build"})))
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["root_pane"]["label"], "build", "{out}");
    let out = op
        .call(
            "pane_split",
            &args(json!({"pane": "w1:p2", "name": "tests", "cwd": "/x"})),
        )
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["pane"]["label"], "tests", "{out}");
    // A name and a label: the tab keeps the label.
    op.call(
        "tab_create",
        &args(json!({"name": "srv", "label": "servers"})),
    )
    .unwrap();
    // No name: no rename.
    op.call("pane_split", &args(json!({"pane": "w1:p2"})))
        .unwrap();
    let calls = fake.calls.borrow().clone();
    let got: Vec<(String, Value)> = calls
        .into_iter()
        .map(|(m, p)| {
            let keep = match m.as_str() {
                "tab.create" => json!({"label": p["label"]}),
                "pane.split" => json!({"cwd": p["cwd"]}),
                _ => p,
            };
            (m, keep)
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("tab.create".into(), json!({"label": "build"})),
            (
                "pane.rename".into(),
                json!({"pane_id": "w1:p9", "label": "build"})
            ),
            ("pane.split".into(), json!({"cwd": "/x"})),
            (
                "pane.rename".into(),
                json!({"pane_id": "w1:p9", "label": "tests"})
            ),
            ("tab.create".into(), json!({"label": "servers"})),
            (
                "pane.rename".into(),
                json!({"pane_id": "w1:p9", "label": "srv"})
            ),
            ("pane.split".into(), json!({"cwd": null})),
        ]
    );
    // pane_list shows a pane's label as name (null without one).
    let list: Value =
        serde_json::from_str(&op.call("pane_list", &args(json!({}))).unwrap()).unwrap();
    let by = |id: &str| {
        list["panes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by("w1:pB")["name"], "board");
    assert_eq!(by("w1:p2")["name"], Value::Null);
    let e = op
        .call("tab_create", &args(json!({"name": "x".repeat(65)})))
        .unwrap_err();
    assert_eq!(error_code(&e), "bad_argument", "{e}");
}

#[test]
fn tab_rename_and_move_run_without_a_confirm() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::Control, vec![alpha]), &r).with_candi(&c);
    op.call(
        "tab_rename",
        &args(json!({"tab": "shell", "label": "logs"})),
    )
    .unwrap();
    // Positions are 1-based; candi takes the slot before the tab is removed.
    op.call("tab_move", &args(json!({"tab": "w1:t1", "position": 2})))
        .unwrap();
    op.call("tab_move", &args(json!({"tab": "w1:t2", "position": 1})))
        .unwrap();
    assert_eq!(
        op.call("tab_move", &args(json!({"tab": "w1:t1", "position": 1})))
            .unwrap(),
        "(ok)"
    );
    let calls = fake.calls.borrow().clone();
    assert_eq!(
        calls[0],
        (
            "tab.rename".into(),
            json!({"tab_id": "w1:t2", "label": "logs"})
        )
    );
    assert_eq!(
        calls[1],
        (
            "tab.move".into(),
            json!({"tab_id": "w1:t1", "insert_index": 2})
        )
    );
    assert_eq!(
        calls[2],
        (
            "tab.move".into(),
            json!({"tab_id": "w1:t2", "insert_index": 0})
        )
    );
    assert_eq!(calls.len(), 3);
    for (a, want) in [
        (
            json!({"tab": "w1:t1", "position": 3}),
            "position must be 1 to 2",
        ),
        (
            json!({"tab": "w1:t1", "position": 0}),
            "position must be 1 to 2",
        ),
        (
            json!({"tab": "w1:t1"}),
            "missing required argument `position`",
        ),
    ] {
        let e = op.call("tab_move", &args(a)).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
    let e = op
        .call("tab_rename", &args(json!({"tab": "w1:t1", "label": " "})))
        .unwrap_err();
    assert!(e.contains("missing required argument `label`"), "{e}");
}

#[test]
fn events_wait_reports_layout_changes_and_tab_moves() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let fake = Fake::new();
    fake.tabs
        .borrow_mut()
        .push(json!({"tab_id": "w1:t3", "workspace_id": "w1", "label": "logs", "pane_count": 0}));
    let cli = Cli::new(vec![]);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha]), &r).with_candi(&c);
    let wait = |a: Value| -> Value {
        serde_json::from_str(&op.call("events_wait", &args(a)).unwrap()).unwrap()
    };
    let cur = wait(json!({"timeout": 0}))["cursor"]
        .as_str()
        .unwrap()
        .to_string();
    // A resize changes the agents tab's tree; t1 moves to the end.
    *fake.ratio.borrow_mut() = 0.7;
    let t1 = fake.tabs.borrow_mut().remove(0);
    fake.tabs.borrow_mut().push(t1);
    let got = wait(json!({"timeout": 0, "cursor": cur, "kinds": ["tab", "layout"]}));
    let ev = got["events"].as_array().unwrap();
    assert_eq!(ev.len(), 2, "{got}");
    assert_eq!(ev[0]["kind"], "tab.moved");
    assert_eq!(ev[0]["tab"], "w1:t1");
    assert_eq!(ev[0]["position"], 3);
    assert_eq!(ev[1]["kind"], "layout.changed");
    assert_eq!(ev[1]["tab"], "w1:t1");
    assert_eq!(ev[1]["workspace"], "w1");
    // A closed tab moves nobody.
    let cur = got["cursor"].as_str().unwrap().to_string();
    fake.tabs.borrow_mut().retain(|t| t["tab_id"] != "w1:t2");
    let got = wait(json!({"timeout": 0, "cursor": cur, "kinds": ["tab", "layout"]}));
    let kinds: Vec<&str> = got["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["tab.closed"], "{got}");
}

#[test]
fn panes_and_team_status_link_agents_both_ways() {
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
    let op = Operator::new(cfg(Mode::ReadOnly, vec![alpha.clone()]), &r).with_candi(&c);
    let v: Value = serde_json::from_str(&op.call("pane_list", &Map::new()).unwrap()).unwrap();
    assert_eq!(
        v["panes"][2]["agent"],
        json!({"id": "a2", "name": "worker-2", "role": "worker", "harness": "pi",
               "status": "working", "project": alpha.display().to_string()})
    );
    // An agent candi detected outside the team: no id or role.
    assert_eq!(
        v["panes"][0]["agent"],
        json!({"name": "claude", "harness": "claude", "status": "idle"})
    );
    let b: Value = serde_json::from_str(&op.call("team_status", &Map::new()).unwrap()).unwrap();
    let a2 = b["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "a2")
        .unwrap();
    assert_eq!(a2["pane"], "w1:p2");
}

/// Pane tools across candi sessions: the own session (SESSION, project
/// alpha in w1), a second session running project beta (its pane ids
/// repeat: w1:p1 …) and a third one no project in scope runs (like the
/// user's `default`). Every session is an in-memory fake.
mod cross_session {
    use super::*;

    const OTHER: &str = "scratch-op-other";
    const STRAY: &str = "scratch-op-stray";

    fn project_in(d: &Path, name: &str, session: &str) -> PathBuf {
        let root = project(d, name, "w1");
        std::fs::write(
            root.join(".jonggrang/runtime.json"),
            json!({"session": session, "workspace": "w1", "board_pane": "w1:pB"}).to_string(),
        )
        .unwrap();
        root
    }

    struct World {
        _d: tempfile::TempDir,
        alpha: PathBuf,
        beta: PathBuf,
        own: Fake,
        other: Fake,
        stray: Fake,
        /// Sessions whose candi server is stopped.
        down: RefCell<Vec<&'static str>>,
        /// Every CLI call but `projects --json`.
        runs: RefCell<Vec<Vec<String>>>,
    }

    impl World {
        fn new() -> World {
            let d = tempfile::tempdir().unwrap();
            let alpha = project_in(d.path(), "alpha", SESSION);
            let beta = project_in(d.path(), "beta", OTHER);
            World {
                _d: d,
                alpha,
                beta,
                own: Fake::new(),
                other: Fake::new(),
                stray: Fake::new(),
                down: RefCell::new(vec![]),
                runs: RefCell::new(vec![]),
            }
        }

        fn candi(&self, session: &str, method: &str, params: Value) -> Result<Value, String> {
            if self.down.borrow().contains(&session) {
                return Err(format!("candi is not running (session {session})"));
            }
            let fake = match session {
                SESSION => &self.own,
                OTHER => &self.other,
                STRAY => &self.stray,
                s => return Err(format!("candi is not running (session {s})")),
            };
            if method == "pane.read" {
                let p = params["pane_id"].as_str().unwrap_or("");
                return Ok(json!({"read": {"text": format!("screen of {session}/{p}")}}));
            }
            fake.call(method, params)
        }

        fn cli(&self, argv: &[String]) -> ToolOut {
            if argv == ["projects", "--json"] {
                let row = |p: &Path, s: &str| {
                    json!({"name": p.file_name().unwrap().to_str().unwrap(),
                           "path": p.display().to_string(), "running": true, "session": s})
                };
                return Ok(
                    json!({"projects": [row(&self.alpha, SESSION), row(&self.beta, OTHER)]})
                        .to_string(),
                );
            }
            self.runs.borrow_mut().push(argv.to_vec());
            Ok("(ok)".into())
        }
    }

    fn panes(out: &str) -> Vec<Value> {
        let v: Value = serde_json::from_str(out).unwrap();
        v["panes"].as_array().unwrap().clone()
    }

    #[test]
    fn pane_list_per_session_and_all_sessions() {
        let w = World::new();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        let op = Operator::new(cfg(Mode::Full, vec![]), &r).with_session_candi(&c);

        // Default: the own session, bare ids, as before.
        let own = panes(&op.call("pane_list", &Map::new()).unwrap());
        assert_eq!(own.len(), 6);
        assert_eq!(own[0]["id"], "w1:p1");
        assert_eq!(own[0]["session"], SESSION);
        assert_eq!(own[0]["qualified_id"], format!("{SESSION}/w1:p1"));

        // By session or by project: the other session, qualified ids.
        for a in [json!({"session": OTHER}), json!({"project": "beta"})] {
            let p = panes(&op.call("pane_list", &args(a.clone())).unwrap());
            assert_eq!(p[0]["id"], format!("{OTHER}/w1:p1"), "{a}");
            assert_eq!(p[0]["session"], OTHER);
            assert_eq!(p[0]["project"], w.beta.display().to_string());
        }

        // all_sessions: the own session first, then beta's; no stray one.
        let all = panes(
            &op.call("pane_list", &args(json!({"all_sessions": true})))
                .unwrap(),
        );
        let q: Vec<&str> = all
            .iter()
            .map(|p| p["qualified_id"].as_str().unwrap())
            .collect();
        assert_eq!(q.len(), 12);
        assert_eq!(q[0], format!("{SESSION}/w1:p1"));
        assert!(q.contains(&format!("{OTHER}/w1:p1").as_str()));
        assert!(!q.iter().any(|x| x.starts_with(STRAY)), "{q:?}");
        let mut uniq = q.clone();
        uniq.dedup();
        assert_eq!(uniq.len(), q.len());
        let e = op
            .call(
                "pane_list",
                &args(json!({"all_sessions": true, "session": OTHER})),
            )
            .unwrap_err();
        assert!(e.contains("not with session"), "{e}");
    }

    #[test]
    fn read_send_keys_reach_the_named_session_only() {
        let w = World::new();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        let op = Operator::new(cfg(Mode::Full, vec![]), &r).with_session_candi(&c);
        let q = format!("{OTHER}/w1:p1");
        assert_eq!(
            op.call("pane_read", &args(json!({"pane": q}))).unwrap(),
            format!("screen of {OTHER}/w1:p1")
        );
        assert_eq!(
            op.call(
                "pane_read",
                &args(json!({"pane": "w1:p1", "project": "beta"}))
            )
            .unwrap(),
            format!("screen of {OTHER}/w1:p1")
        );
        // Bare: the own session, as today.
        assert_eq!(
            op.call("pane_read", &args(json!({"pane": "w1:p1"})))
                .unwrap(),
            format!("screen of {SESSION}/w1:p1")
        );

        op.call("pane_send", &args(json!({"pane": q, "text": "go"})))
            .unwrap();
        op.call(
            "pane_keys",
            &args(json!({"pane": "w1:p1", "session": OTHER, "keys": ["ctrl+c"]})),
        )
        .unwrap();
        assert_eq!(w.other.methods(), ["pane.send_input", "pane.send_keys"]);
        assert_eq!(w.other.calls.borrow()[0].1["pane_id"], "w1:p1");
        assert!(w.own.methods().is_empty(), "{:?}", w.own.methods());

        let e = op
            .call("pane_read", &args(json!({"pane": q, "session": SESSION})))
            .unwrap_err();
        assert!(e.contains("is in session"), "{e}");
        let e = op
            .call(
                "pane_read",
                &args(json!({"pane": format!("{OTHER}/w1:p7")})),
            )
            .unwrap_err();
        assert!(
            e.contains(&format!("no pane {OTHER}/w1:p7 in this operator's scope")),
            "{e}"
        );
    }

    #[test]
    fn sessions_outside_the_scope_are_refused() {
        let w = World::new();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        // A session no project in scope runs: refused for every pane tool.
        let op = Operator::new(cfg(Mode::Full, vec![]), &r).with_session_candi(&c);
        let stray = format!("{STRAY}/w1:p1");
        for (tool, a) in [
            ("pane_list", json!({"session": STRAY})),
            ("pane_read", json!({"pane": stray})),
            ("pane_send", json!({"pane": stray, "text": "hi"})),
            (
                "pane_keys",
                json!({"pane": "w1:p1", "session": STRAY, "keys": ["esc"]}),
            ),
            ("pane_focus", json!({"pane": stray})),
            ("events_wait", json!({"timeout": 0, "session": STRAY})),
        ] {
            let e = op.call(tool, &args(a)).unwrap_err();
            assert!(e.contains("outside this operator's scope"), "{tool}: {e}");
            assert_eq!(error_code(&e), "out_of_scope", "{e}");
        }
        assert!(w.stray.methods().is_empty());

        // A project allowlist: beta (and its session) are out of scope.
        let scoped =
            Operator::new(cfg(Mode::Full, vec![w.alpha.clone()]), &r).with_session_candi(&c);
        let e = scoped
            .call(
                "pane_send",
                &args(json!({"pane": format!("{OTHER}/w1:p1"), "text": "x"})),
            )
            .unwrap_err();
        assert!(e.contains("outside this operator's scope"), "{e}");
        let all = panes(
            &scoped
                .call("pane_list", &args(json!({"all_sessions": true})))
                .unwrap(),
        );
        assert!(all.iter().all(|p| p["session"] == SESSION), "{all:?}");
        assert!(w.other.methods().is_empty());

        // The operator config names the stray session: allowed.
        let mut allowed = cfg(Mode::Full, vec![]);
        allowed.sessions = vec![SESSION.into(), OTHER.into(), STRAY.into()];
        let op = Operator::new(allowed, &r).with_session_candi(&c);
        assert_eq!(
            op.call("pane_read", &args(json!({"pane": stray}))).unwrap(),
            format!("screen of {STRAY}/w1:p1")
        );
    }

    #[test]
    fn events_and_pane_stream_follow_the_session() {
        let w = World::new();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &r).with_session_candi(&c);
        let wait = |a: Value| -> Value {
            serde_json::from_str(&op.call("events_wait", &args(a)).unwrap()).unwrap()
        };
        let first = wait(json!({"timeout": 0, "session": OTHER}));
        let cur = first["cursor"].as_str().unwrap().to_string();
        w.other.panes.borrow_mut()[0]["agent_status"] = json!("working");
        let got = wait(json!({"timeout": 0, "session": OTHER, "cursor": cur}));
        let e = &got["events"][0];
        assert_eq!(e["kind"], "pane.agent_status_changed", "{got}");
        assert_eq!(e["session"], OTHER);
        assert_eq!(e["pane"], format!("{OTHER}/w1:p1"));
        // A qualified pane filter watches its session.
        let cur = got["cursor"].as_str().unwrap().to_string();
        w.other.panes.borrow_mut()[0]["agent_status"] = json!("idle");
        let got = wait(json!({"timeout": 0, "cursor": cur, "pane": format!("{OTHER}/w1:p1")}));
        assert_eq!(got["events"][0]["pane"], format!("{OTHER}/w1:p1"), "{got}");
        // A cursor of another session starts over.
        let own = wait(json!({"timeout": 0, "cursor": cur}));
        assert_eq!(own["reset"], json!(true));

        // The pane stream's scope check takes a qualified id.
        use crate::operator_pane_stream::check_scope;
        assert_eq!(
            check_scope(&op, &format!("{OTHER}/w1:p1")).unwrap(),
            (OTHER.to_string(), "w1:p1".to_string())
        );
        let e = check_scope(&op, &format!("{STRAY}/w1:p1")).unwrap_err();
        assert!(e.contains("outside this operator's scope"), "{e}");
    }

    /// Agent-scoped calls go to the session the agent's project runs in:
    /// an operator bound to a stale, stopped session still interrupts,
    /// prompts and stops an agent of a running project.
    #[test]
    fn agent_calls_use_the_project_session_not_the_connection() {
        let w = World::new();
        w.down.borrow_mut().push(SESSION);
        jg_core::SqliteLedger::open(&w.beta)
            .unwrap()
            .register_agent(AgentInfo {
                id: "a2".into(),
                name: "worker-1".into(),
                aliases: vec![],
                role: Role::Worker,
                kind: "claude".into(),
                pane_id: Some("w1:p1".into()),
                status: "idle".into(),
                context_used: None,
                last_seen: 0,
            })
            .unwrap();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        let op = Operator::new(cfg(Mode::Full, vec![]), &r).with_session_candi(&c);
        let beta = |extra: Value| {
            let mut a = args(json!({"project": "beta", "agent": "worker-1"}));
            a.extend(args(extra));
            a
        };

        let v: Value =
            serde_json::from_str(&op.call("agent_interrupt", &beta(json!({}))).unwrap()).unwrap();
        assert_eq!(v["interrupted"], true);
        assert_eq!(v["session"], OTHER);
        assert_eq!(v["pane"], format!("{OTHER}/w1:p1"));
        let calls = w.other.calls.borrow().clone();
        let (_, p) = calls.iter().find(|(m, _)| m == "pane.send_keys").unwrap();
        assert_eq!(p["pane_id"], "w1:p1");
        assert_eq!(p["keys"], json!(["esc"]));

        op.call("agent_prompt", &beta(json!({"text": "go", "queue": false})))
            .unwrap();
        op.call("agent_stop", &beta(json!({}))).unwrap();
        op.call("agent_restart", &beta(json!({}))).unwrap();
        let runs = w.runs.borrow().clone();
        let cmds: Vec<&str> = runs.iter().map(|a| a[2].as_str()).collect();
        assert_eq!(cmds, ["pane", "agent", "agent"], "{runs:?}");
        assert!(runs.iter().all(|a| a[1] == w.beta.display().to_string()));
        // events_history reads ledgers: the stopped own session is no bar.
        op.call("events_history", &args(json!({"project": "beta"})))
            .unwrap();

        // The project's own session stopped: a clear refusal, nothing sent.
        w.down.borrow_mut().push(OTHER);
        w.runs.borrow_mut().clear();
        let want = format!(
            "not running: project beta's candi session {OTHER} is stopped (start it with session_create or jonggrang up)"
        );
        for (tool, extra) in [
            ("agent_interrupt", json!({})),
            ("agent_prompt", json!({"text": "go", "queue": false})),
            ("agent_stop", json!({})),
            ("agent_restart", json!({})),
        ] {
            let e = op.call(tool, &beta(extra)).unwrap_err();
            assert_eq!(e, want, "{tool}");
            assert_eq!(error_code(&e), "not_running");
        }
        assert!(w.runs.borrow().is_empty());
        // A queued prompt needs no candi: it waits in the ledger.
        let q: Value = serde_json::from_str(
            &op.call(
                "agent_prompt",
                &beta(json!({"text": "later", "queue": true})),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(q["queued"], true);
    }

    /// Session-scoped tools (workspace_*, tab_*, layout_get, notify,
    /// notifications, mark_seen, candi_call, events_wait) take `project` /
    /// `session`; with neither and the connection's own session stopped
    /// they go to the one running session of a project in scope.
    #[test]
    fn session_tools_follow_project_not_a_stopped_connection() {
        let w = World::new();
        let (c, r) = (
            |s: &str, m: &str, p: Value| w.candi(s, m, p),
            |a: &[String]| w.cli(a),
        );
        let mut conf = cfg(Mode::Full, vec![]);
        conf.candi_call = true;
        let op = Operator::new(conf, &r).with_session_candi(&c);
        let call = |tool: &str, a: Value| -> Result<Value, String> {
            op.call(tool, &args(a))
                .map(|o| serde_json::from_str(&o).unwrap_or_else(|_| json!(o)))
        };

        // Own session running: project / session name another session.
        for a in [json!({"project": "beta"}), json!({"session": OTHER})] {
            let v = call("workspace_list", a.clone()).unwrap();
            assert_eq!(v["session"], OTHER, "{a}");
            assert_eq!(v["workspaces"][0]["project"], w.beta.display().to_string());
        }
        let mut a = args(json!({"tab": "w2:t2", "project": "beta"}));
        op.call("tab_focus", &a).unwrap();
        assert_eq!(w.other.methods(), ["tab.focus"]);
        assert!(w.own.methods().is_empty());
        a.insert("session".into(), json!(STRAY));
        a.remove("project");
        let e = op.call("tab_focus", &a).unwrap_err();
        assert!(e.contains("outside this operator's scope"), "{e}");
        // Default while it runs: the own session, as before.
        assert_eq!(
            call("workspace_list", json!({})).unwrap()["session"],
            SESSION
        );
        op.call("notify", &args(json!({"title": "hi"}))).unwrap();
        assert_eq!(w.own.methods(), ["notification.show"]);
        w.own.calls.borrow_mut().clear();
        w.other.calls.borrow_mut().clear();

        // The connection's own session stopped: beta's is the only other
        // running one, so every call without project / session goes there.
        w.down.borrow_mut().push(SESSION);
        assert_eq!(call("workspace_list", json!({})).unwrap()["session"], OTHER);
        let tabs = call("tab_list", json!({})).unwrap();
        assert_eq!(tabs["tabs"].as_array().unwrap().len(), 4);
        let l = call("layout_get", json!({"tab": "w1:t1"})).unwrap();
        assert_eq!(l["panes"], json!(["w1:p1", "w1:pB"]));
        for (tool, a) in [
            ("workspace_focus", json!({"workspace": "w1"})),
            ("workspace_close", json!({"workspace": "w2"})),
            ("tab_create", json!({"workspace": "w1", "label": "x"})),
            ("tab_rename", json!({"tab": "w1:t2", "label": "y"})),
            ("tab_move", json!({"tab": "w1:t2", "position": 1})),
            ("tab_close", json!({"tab": "w1:t2"})),
            ("notify", json!({"title": "hi"})),
            (
                "candi_call",
                json!({"method": "pane.scroll", "params": {"pane_id": "w1:p1"}}),
            ),
        ] {
            call(tool, a).unwrap_or_else(|e| panic!("{tool}: {e}"));
        }
        assert_eq!(
            w.other.methods(),
            [
                "workspace.focus",
                "workspace.close",
                "tab.create",
                "tab.rename",
                "tab.move",
                "tab.close",
                "notification.show",
                "pane.scroll"
            ]
        );
        call("notifications", json!({})).unwrap();
        w.other.panes.borrow_mut()[0]["agent_status"] = json!("done");
        let seen = call("mark_seen", json!({"all": true})).unwrap();
        assert_eq!(seen["panes"], json!([format!("{OTHER}/w1:p1")]));
        let seen = call("mark_seen", json!({"pane": format!("{OTHER}/w1:p2")})).unwrap();
        assert_eq!(seen["panes"], json!([format!("{OTHER}/w1:p2")]));
        let marks: Vec<Value> = w
            .other
            .calls
            .borrow()
            .iter()
            .filter(|(m, _)| m == "pane.mark_seen")
            .map(|(_, p)| p["pane_id"].clone())
            .collect();
        assert_eq!(marks, [json!("w1:p1"), json!("w1:p2")]);
        // events_wait with no filter watches beta's session too.
        let ev = call("events_wait", json!({"timeout": 0})).unwrap();
        assert!(ev["cursor"].is_string(), "{ev}");
        w.other.panes.borrow_mut()[0]["agent_status"] = json!("working");
        let ev = call(
            "events_wait",
            json!({"timeout": 0, "cursor": ev["cursor"], "kinds": ["pane.agent_status_changed"]}),
        )
        .unwrap();
        assert_eq!(ev["events"][0]["session"], OTHER, "{ev}");
        assert_eq!(ev["events"][0]["pane"], format!("{OTHER}/w1:p1"));
        assert!(w.own.methods().is_empty());

        // A session named but stopped: said plainly.
        w.down.borrow_mut().push(OTHER);
        let e = op
            .call("tab_list", &args(json!({"session": OTHER})))
            .unwrap_err();
        assert_eq!(
            e,
            format!("not running: candi session {OTHER} is stopped (start it with session_create or jonggrang up)")
        );
        assert_eq!(error_code(&e), "not_running");
        // No session runs at all: every tool refuses the same way.
        let want = format!(
            "not running: this operator's candi session {SESSION} is stopped and no project in scope runs in another (start it with session_create or jonggrang up)"
        );
        for (tool, a) in [
            ("workspace_list", json!({})),
            ("workspace_focus", json!({"workspace": "w1"})),
            ("tab_list", json!({})),
            ("tab_focus", json!({"tab": "w1:t1"})),
            ("layout_get", json!({"tab": "w1:t1"})),
            ("notify", json!({"title": "hi"})),
            ("notifications", json!({})),
            ("mark_seen", json!({"all": true})),
            ("candi_call", json!({"method": "pane.scroll"})),
            ("events_wait", json!({"timeout": 0})),
        ] {
            let e = call(tool, a).unwrap_err();
            assert_eq!(e, want, "{tool}");
            assert_eq!(error_code(&e), "not_running", "{tool}");
        }
    }
}

/// pane_read must never ask candi to scroll the harness for history
/// (`scroll_history`): that drives an idle full-screen agent with wheel
/// events, and every viewer (the TUI, pane streams) sees it jump.
#[test]
fn pane_read_never_asks_candi_to_scroll_the_harness() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let cli = Cli::new(vec![alpha.clone()]);
    let fake = Fake::new();
    let reads: RefCell<Vec<Value>> = RefCell::new(vec![]);
    let c = |m: &str, p: Value| {
        if m == "pane.read" {
            reads.borrow_mut().push(p);
            return Ok(json!({"read": {"text": "x"}}));
        }
        fake.call(m, p)
    };
    let r = |a: &[String]| cli.run(a);
    let op = Operator::new(cfg(Mode::Full, vec![alpha.clone()]), &r).with_candi(&c);
    for a in [
        json!({"pane": "w1:p1"}),
        json!({"pane": "w1:p1", "lines": 400}),
        json!({"pane": "w1:p1", "screen": true}),
        json!({"pane": "w1:p1", "lines": 200, "offset": 10, "ansi": true}),
    ] {
        op.call("pane_read", &args(a)).unwrap();
    }
    let reads = reads.borrow();
    assert_eq!(reads.len(), 4);
    for p in reads.iter() {
        assert!(p.get("scroll_history").is_none(), "{p}");
    }
}
