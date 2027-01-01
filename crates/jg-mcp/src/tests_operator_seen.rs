//! Operator MCP unseen state: workspace_list's branch, pane_list's unseen,
//! notifications and mark_seen. candi is an in-memory fake (never the
//! user's `default` session); the host log is a temp file.
use crate::operator::*;
use crate::ToolOut;
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const SESSION: &str = "scratch-op-seen";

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

/// Workspace w1 (branch main): p1 an agent that finished unseen, p2 a
/// shell with an unseen error record, p3 an idle agent. Workspace w2 (no
/// repo): p4 finished unseen.
struct Fake {
    panes: RefCell<Vec<Value>>,
    records: RefCell<Vec<Value>>,
    marked: RefCell<Vec<String>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            panes: RefCell::new(vec![
                json!({"pane_id": "w1:p1", "workspace_id": "w1", "tab_id": "w1:t1", "agent": "claude", "agent_status": "done"}),
                json!({"pane_id": "w1:p2", "workspace_id": "w1", "tab_id": "w1:t1", "agent_status": "unknown"}),
                json!({"pane_id": "w1:p3", "workspace_id": "w1", "tab_id": "w1:t1", "agent": "pi", "agent_status": "idle"}),
                json!({"pane_id": "w2:p4", "workspace_id": "w2", "tab_id": "w2:t1", "agent": "pi", "agent_status": "done"}),
            ]),
            records: RefCell::new(vec![
                json!({"pane_id": "w1:p2", "workspace_id": "w1", "tab_id": "w1:t1",
                "records": [{"id": "", "state": "error", "message": "tests failed", "seen": false}]}),
            ]),
            marked: RefCell::new(vec![]),
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "workspace.list" => Ok(json!({"workspaces": [
                {"workspace_id": "w1", "number": 1, "label": "app", "focused": true, "tab_count": 1, "pane_count": 3, "branch": "main"},
                {"workspace_id": "w2", "number": 2, "label": "scratch", "focused": false, "tab_count": 1, "pane_count": 1}]})),
            "pane.list" => {
                let panes: Vec<Value> = self
                    .panes
                    .borrow()
                    .iter()
                    .filter(|p| {
                        params
                            .get("workspace_id")
                            .is_none_or(|w| p["workspace_id"] == *w)
                    })
                    .cloned()
                    .collect();
                Ok(json!({"panes": panes}))
            }
            "pane.program_status" => Ok(json!({"panes": self.records.borrow().clone()})),
            "pane.process_info" => Ok(json!({})),
            "pane.mark_seen" => {
                let id = params["pane_id"].as_str().unwrap().to_string();
                for p in self.panes.borrow_mut().iter_mut() {
                    if p["pane_id"] == id.as_str() && p["agent_status"] == "done" {
                        p["agent_status"] = json!("idle");
                    }
                }
                for p in self.records.borrow_mut().iter_mut() {
                    if p["pane_id"] == id.as_str() {
                        for r in p["records"].as_array_mut().unwrap() {
                            r["seen"] = json!(true);
                        }
                    }
                }
                self.marked.borrow_mut().push(id);
                Ok(json!({"type": "pane_info"}))
            }
            m => Err(format!("unexpected candi call {m}")),
        }
    }
}

fn cli_for(projects: Vec<PathBuf>) -> impl Fn(&[String]) -> ToolOut {
    move |argv: &[String]| {
        if argv == ["projects", "--json"] {
            let ps: Vec<Value> = projects
                .iter()
                .map(|p| json!({"name": p.file_name().unwrap().to_str().unwrap(),
                                "path": p.display().to_string(), "running": true, "session": SESSION}))
                .collect();
            return Ok(json!({ "projects": ps }).to_string());
        }
        Ok("(ok)".into())
    }
}

fn parse(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out}"))
}

#[test]
fn operator_workspace_list_carries_the_branch() {
    let fake = Fake::new();
    let r = cli_for(vec![]);
    let c = |m: &str, p: Value| fake.call(m, p);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &r).with_candi(&c);
    let v = parse(&op.call("workspace_list", &Map::new()).unwrap());
    assert_eq!(v["workspaces"][0]["branch"], "main");
    assert!(v["workspaces"][1].get("branch").is_none(), "{v}");
}

#[test]
fn operator_pane_list_and_notifications_show_unseen_panes() {
    let fake = Fake::new();
    let r = cli_for(vec![]);
    let c = |m: &str, p: Value| fake.call(m, p);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &r).with_candi(&c);
    let v = parse(&op.call("pane_list", &Map::new()).unwrap());
    let unseen: Vec<(&str, bool)> = v["panes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["unseen"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        unseen,
        [
            ("w1:p1", true),
            ("w1:p2", true),
            ("w1:p3", false),
            ("w2:p4", true)
        ]
    );

    let v = parse(&op.call("notifications", &Map::new()).unwrap());
    let ids: Vec<&str> = v["panes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["w1:p1", "w1:p2", "w2:p4"]);
    assert_eq!(v["panes"][1]["records"][0]["state"], "error");
    assert_eq!(v["notifications"], json!([]));
    // Read-only mode refuses mark_seen.
    let e = op
        .call("mark_seen", &args(json!({"all": true})))
        .unwrap_err();
    assert!(e.contains("read-only"), "{e}");
}

#[test]
fn operator_mark_seen_clears_panes_and_toasts_and_logs_host_seen() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let log = d.path().join("host/events.jsonl");
    crate::operator_events::set_host_log(Some(log.clone()));
    let l = jg_core::SqliteLedger::open(&alpha).unwrap();
    l.emit(
        "notify.sent",
        None,
        Some("jonggrang"),
        json!({"kinds": ["done"], "title": "t1 done", "channel": "candi", "results": {}}),
    )
    .unwrap();

    let fake = Fake::new();
    let r = cli_for(vec![alpha.clone()]);
    let c = |m: &str, p: Value| fake.call(m, p);
    let op = Operator::new(cfg(Mode::Control, vec![]), &r).with_candi(&c);
    crate::operator_events::host_emit(
        &log,
        "notify",
        json!({"title": "Build done", "client": "test", "scope": {"projects": []}}),
    );

    let v = parse(&op.call("notifications", &Map::new()).unwrap());
    assert_eq!(v["unseen_notifications"], 2, "{v}");
    let kinds: Vec<&str> = v["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["notify.sent", "host.notify"]);
    assert_eq!(v["notifications"][0]["title"], "t1 done");
    assert!(v["notifications"][1].get("scope").is_none());

    let e = op.call("mark_seen", &Map::new()).unwrap_err();
    assert!(e.contains("pass pane"), "{e}");
    let e = op
        .call("mark_seen", &args(json!({"pane": "w9:p1"})))
        .unwrap_err();
    assert!(e.contains("scope"), "{e}");

    // One workspace: only its unseen panes.
    let v = parse(
        &op.call("mark_seen", &args(json!({"workspace": "w1"})))
            .unwrap(),
    );
    assert_eq!(v["panes"], json!(["w1:p1", "w1:p2"]));
    assert_eq!(v["notifications"], 0);
    assert_eq!(*fake.marked.borrow(), ["w1:p1", "w1:p2"]);
    let v = parse(
        &op.call("pane_list", &args(json!({"workspace": "w1"})))
            .unwrap(),
    );
    assert!(v["panes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["unseen"] == false));

    // Toasts: both become seen, and stay unseen-free.
    let v = parse(
        &op.call("mark_seen", &args(json!({"notifications": true})))
            .unwrap(),
    );
    assert_eq!(v, json!({"panes": [], "notifications": 2}));
    let v = parse(
        &op.call("notifications", &args(json!({"unseen_only": true})))
            .unwrap(),
    );
    assert_eq!(v["unseen_notifications"], 0);
    assert_eq!(v["notifications"], json!([]));
    assert_eq!(v["panes"][0]["id"], "w2:p4");

    // The host log records each call as host.seen; events_history shows it.
    let h = parse(
        &op.call("events_history", &args(json!({"kinds": ["host.seen"]})))
            .unwrap(),
    );
    let seen = h["events"].as_array().unwrap();
    assert_eq!(seen.len(), 2, "{h}");
    assert_eq!(seen[0]["panes"], json!(["w1:p1", "w1:p2"]));
    assert_eq!(seen[1]["notifications"], true);

    // A later toast is unseen again.
    std::thread::sleep(std::time::Duration::from_millis(5));
    crate::operator_events::host_emit(
        &log,
        "notify",
        json!({"title": "Again", "client": "test", "scope": {"projects": []}}),
    );
    let v = parse(&op.call("notifications", &Map::new()).unwrap());
    assert_eq!(v["unseen_notifications"], 1);
    crate::operator_events::set_host_log(None);
}

#[test]
fn operator_scoped_mark_seen_does_not_cover_other_projects_toasts() {
    let d = tempfile::tempdir().unwrap();
    let alpha = project(d.path(), "alpha", "w1");
    let beta = project(d.path(), "beta", "w2");
    let log = d.path().join("host/events.jsonl");
    crate::operator_events::set_host_log(Some(log.clone()));
    for (root, title) in [(&alpha, "alpha done"), (&beta, "beta done")] {
        crate::operator_events::host_emit(
            &log,
            "notify",
            json!({"title": title, "client": "test",
                   "scope": {"projects": [root.display().to_string()]}}),
        );
    }
    let fake = Fake::new();
    let r = cli_for(vec![alpha.clone(), beta.clone()]);
    let c = |m: &str, p: Value| fake.call(m, p);
    let scoped = Operator::new(cfg(Mode::Control, vec![alpha.clone()]), &r).with_candi(&c);
    let v = parse(&scoped.call("notifications", &Map::new()).unwrap());
    assert_eq!(v["unseen_notifications"], 1, "only alpha's: {v}");
    scoped
        .call("mark_seen", &args(json!({"all": true})))
        .unwrap();
    assert_eq!(*fake.marked.borrow(), ["w1:p1", "w1:p2"], "only w1's panes");

    let whole = Operator::new(cfg(Mode::Control, vec![]), &r).with_candi(&c);
    let v = parse(&whole.call("notifications", &Map::new()).unwrap());
    let unseen: Vec<&str> = v["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["seen"] == false)
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(unseen, ["beta done"]);
    crate::operator_events::set_host_log(None);
}

#[test]
fn operator_candi_method_an_older_host_lacks_is_unsupported() {
    // An older candi fails to parse a request whose method it does not
    // know: serde's `unknown variant` with the whole method list.
    let fake = Fake::new();
    let old = |m: &str, p: Value| {
        match m {
        "pane.mark_seen" => Err(format!(
            "candi {m}: invalid_request: invalid request: unknown variant `{m}`, expected one of `ping`, `pane.list`, `pane.read` at line 1 column 52"
        )),
        "ping" => Ok(json!({"type": "pong", "version": "0.48.0", "protocol": 3})),
        "pane.read" => Err("candi pane.read: pane_not_found: no pane w9:p1".into()),
        _ => fake.call(m, p),
    }
    };
    let r = cli_for(vec![]);
    let op = Operator::new(cfg(Mode::Control, vec![]), &r).with_candi(&old);
    let e = op
        .call("mark_seen", &args(json!({"pane": "w1:p1"})))
        .unwrap_err();
    assert_eq!(
        e,
        "unsupported: this host's candi (0.48.0) lacks pane.mark_seen; upgrade jonggrang on the host"
    );
    // Other errors pass through unchanged.
    let e = op
        .candi("pane.read", json!({"pane_id": "w9:p1"}))
        .unwrap_err();
    assert!(e.contains("pane_not_found"), "{e}");
    // A method named only in the expected list is not the unknown one.
    assert!(!unsupported_method(
        "unknown variant `nope`, expected one of `pane.mark_seen`",
        "pane.mark_seen"
    ));

    // No version from ping: still unsupported, with the version unknown.
    let older = |m: &str, _p: Value| -> Result<Value, String> {
        Err(format!("unknown variant `{m}`, expected one of `x`"))
    };
    let op = Operator::new(cfg(Mode::Control, vec![]), &r).with_candi(&older);
    let e = op.candi("pane.mark_seen", json!({})).unwrap_err();
    assert!(
        e.starts_with("unsupported: this host's candi (unknown version) lacks pane.mark_seen"),
        "{e}"
    );
}
