use super::*;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::mpsc;
use std::thread;

/// One canned reply per connection: `reply(request) -> lines to write`.
type Responder = Box<dyn Fn(&Value) -> Vec<String> + Send>;

/// Fake candi: answers `responders.len()` connections in order, sends every
/// received request back through the channel.
fn fake_server(responders: Vec<Responder>) -> (tempfile::TempDir, Candi, mpsc::Receiver<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("candi.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for respond in responders {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let req: Value = serde_json::from_str(line.trim()).unwrap();
            let mut out = stream;
            for l in respond(&req) {
                out.write_all(l.as_bytes()).unwrap();
                out.write_all(b"\n").unwrap();
            }
            tx.send(req).unwrap();
        }
    });
    let h = Candi::with_socket(path);
    (dir, h, rx)
}

fn ok(result: Value) -> Responder {
    Box::new(move |req| vec![json!({ "id": req["id"], "result": result }).to_string()])
}

fn err(code: &'static str, message: &'static str) -> Responder {
    Box::new(move |req| {
        vec![json!({ "id": req["id"], "error": { "code": code, "message": message } }).to_string()]
    })
}

fn spec() -> PaneSpec {
    let mut env = BTreeMap::new();
    env.insert("JG_AGENT".to_string(), "w1".to_string());
    PaneSpec {
        cwd: PathBuf::from("/tmp/proj"),
        env,
    }
}

fn agent(status: &str) -> Value {
    json!({ "type": "agent_info", "agent": {
        "terminal_id": "t1", "agent_status": status, "workspace_id": "w1",
        "tab_id": "w1:t1", "pane_id": "w1-p1", "focused": false, "revision": 1 } })
}

#[test]
fn resolve_socket_order() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    };
    let e = env(&[
        ("CANDI_SOCKET_PATH", "/x/s.sock"),
        ("CANDI_SESSION", "work"),
        ("HOME", "/h"),
    ]);
    assert_eq!(resolve_socket(&e), Some(PathBuf::from("/x/s.sock")));
    let e = env(&[("CANDI_SESSION", "work"), ("HOME", "/h")]);
    assert_eq!(
        resolve_socket(&e),
        Some(PathBuf::from("/h/.config/candi/sessions/work/candi.sock"))
    );
    let e = env(&[("CANDI_SESSION", "default"), ("HOME", "/h")]);
    assert_eq!(
        resolve_socket(&e),
        Some(PathBuf::from("/h/.config/candi/candi.sock"))
    );
    let e = env(&[("CANDI_SESSION", "bad/name"), ("HOME", "/h")]);
    assert_eq!(
        resolve_socket(&e),
        Some(PathBuf::from("/h/.config/candi/candi.sock"))
    );
    let e = env(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]);
    assert_eq!(
        resolve_socket(&e),
        Some(PathBuf::from("/xdg/candi/candi.sock"))
    );
    assert_eq!(resolve_socket(&env(&[])), None);
}

#[test]
fn resolve_socket_ignores_upstream_herdr_env() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    };
    // An inherited herdr socket/session (running inside a herdr pane) must not
    // redirect the client to herdr.
    let e = env(&[
        ("HERDR_SOCKET_PATH", "/h/.config/herdr/herdr.sock"),
        ("HERDR_SESSION", "work"),
        ("HOME", "/h"),
    ]);
    assert_eq!(
        resolve_socket(&e),
        Some(PathBuf::from("/h/.config/candi/candi.sock"))
    );
}

#[test]
fn not_running_is_clear() {
    let dir = tempfile::tempdir().unwrap();
    let h = Candi::with_socket(dir.path().join("nope.sock"));
    let e = h.ping().unwrap_err().to_string();
    assert!(
        e.contains("candi is not running: start it with `jonggrang up`"),
        "{e}"
    );
    let e = h.check_running().unwrap_err().to_string();
    assert!(e.starts_with("candi is not running"), "{e}");
}

#[test]
fn ping_request_shape_and_unique_ids() {
    let pong = json!({ "type": "pong", "version": "0.9.5", "protocol": 22 });
    let (_d, h, rx) = fake_server(vec![ok(pong.clone()), ok(pong)]);
    h.ping().unwrap();
    h.ping().unwrap();
    let a = rx.recv().unwrap();
    let b = rx.recv().unwrap();
    assert_eq!(a["method"], "ping");
    assert_eq!(a["params"], json!({}));
    assert!(a["id"].is_string());
    assert_ne!(a["id"], b["id"]);
}

#[test]
fn error_response_maps_to_other() {
    let (_d, h, _rx) = fake_server(vec![err("pane_not_found", "pane w9-p1 not found")]);
    let e = h
        .call("pane.get", json!({ "pane_id": "w9-p1" }))
        .unwrap_err();
    match e {
        Error::Other(m) => assert_eq!(m, "candi pane.get: pane_not_found: pane w9-p1 not found"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn skips_unrelated_and_garbage_lines() {
    let r: Responder = Box::new(|req| {
        vec![
            "not json at all".to_string(),
            json!({ "event": "pane.output", "data": {} }).to_string(),
            json!({ "id": "someone_else", "result": { "type": "ok" } }).to_string(),
            json!({ "id": req["id"], "result": { "type": "agent_list", "agents": [] } })
                .to_string(),
        ]
    });
    let (_d, h, rx) = fake_server(vec![r]);
    let v = h.list_agents().unwrap();
    assert_eq!(v["type"], "agent_list");
    assert_eq!(rx.recv().unwrap()["method"], "agent.list");
}

#[test]
fn closed_without_response_is_error() {
    let (_d, h, _rx) = fake_server(vec![Box::new(|_| vec![])]);
    let e = h.ping().unwrap_err().to_string();
    assert!(e.contains("connection closed"), "{e}");
}

#[test]
fn create_workspace_uses_root_pane() {
    let (_d, h, rx) = fake_server(vec![ok(json!({
        "type": "workspace_created",
        "workspace": { "workspace_id": "w3" },
        "tab": { "tab_id": "w3:t1" },
        "root_pane": { "pane_id": "w3-p1" },
    }))]);
    let (ws, p) = h.create_workspace("lead", &spec()).unwrap();
    assert_eq!((ws.as_str(), p.as_str()), ("w3", "w3-p1"));
    let req = rx.recv().unwrap();
    assert_eq!(req["method"], "workspace.create");
    assert_eq!(
        req["params"],
        json!({ "cwd": "/tmp/proj", "env": { "JG_AGENT": "w1" }, "label": "lead", "focus": false })
    );
}

#[test]
fn create_workspace_in_a_branch_clone_asks_for_a_worktree_space() {
    let (_d, h, rx) = fake_server(vec![ok(json!({
        "type": "workspace_created",
        "workspace": { "workspace_id": "w4" },
        "root_pane": { "pane_id": "w4-p1" },
    }))]);
    let mut pane = spec();
    pane.cwd = PathBuf::from("/tmp/app.clones/feat-x");
    h.create_workspace("feat-x", &pane).unwrap();
    let req = rx.recv().unwrap();
    assert_eq!(req["method"], "workspace.create");
    assert_eq!(req["params"]["worktree"], json!(true));
    assert_eq!(req["params"]["cwd"], "/tmp/app.clones/feat-x");
}

#[test]
fn in_branch_clone_needs_a_dot_clones_parent() {
    use crate::in_branch_clone;
    assert!(in_branch_clone(Path::new("/x/app.clones/feat-x")));
    assert!(!in_branch_clone(Path::new("/x/app")));
    assert!(!in_branch_clone(Path::new("/x/.clones/feat-x")));
    assert!(!in_branch_clone(Path::new("/x/app.clones/feat-x/sub")));
    assert!(!in_branch_clone(Path::new("/")));
}

#[test]
fn create_workspace_falls_back_to_pane_list() {
    let (_d, h, rx) = fake_server(vec![
        ok(json!({ "type": "workspace_created", "workspace": { "workspace_id": "w3" } })),
        ok(json!({ "type": "pane_list", "panes": [{ "pane_id": "w3-p7" }] })),
    ]);
    let (ws, p) = h.create_workspace("lead", &spec()).unwrap();
    assert_eq!((ws.as_str(), p.as_str()), ("w3", "w3-p7"));
    rx.recv().unwrap();
    let list = rx.recv().unwrap();
    assert_eq!(list["method"], "pane.list");
    assert_eq!(list["params"], json!({ "workspace_id": "w3" }));
}

#[test]
fn split_shape() {
    let (_d, h, rx) = fake_server(vec![ok(
        json!({ "type": "pane_info", "pane": { "pane_id": "w3-p2" } }),
    )]);
    assert_eq!(h.split("w3-p1", "right", &spec()).unwrap(), "w3-p2");
    let req = rx.recv().unwrap();
    assert_eq!(req["method"], "pane.split");
    assert_eq!(
        req["params"],
        json!({ "target_pane_id": "w3-p1", "direction": "right", "cwd": "/tmp/proj",
                "env": { "JG_AGENT": "w1" }, "focus": false })
    );
    assert!(matches!(
        h.split("w3-p1", "left", &spec()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn start_prompt_notify_shapes() {
    let (_d, h, rx) = fake_server(vec![
        ok(json!({ "type": "agent_started", "agent": {}, "argv": ["claude"] })),
        ok(json!({ "type": "agent_prompted", "agent": {} })),
        ok(json!({ "type": "notification_show", "shown": true, "reason": "shown" })),
    ]);
    h.start_agent("w3-p1", "w1", "claude", &["--model".into(), "x".into()])
        .unwrap();
    h.prompt("w1", "hello").unwrap();
    h.notify("t", "b").unwrap();
    let a = rx.recv().unwrap();
    assert_eq!(a["method"], "agent.start");
    assert_eq!(
        a["params"],
        json!({ "pane_id": "w3-p1", "name": "w1", "kind": "claude",
                "args": ["--model", "x"], "timeout_ms": 60000 })
    );
    let p = rx.recv().unwrap();
    assert_eq!(p["method"], "agent.prompt");
    assert_eq!(p["params"], json!({ "target": "w1", "text": "hello" }));
    let n = rx.recv().unwrap();
    assert_eq!(n["method"], "notification.show");
    assert_eq!(n["params"], json!({ "title": "t", "body": "b" }));
}

#[test]
fn start_agent_scrubbed_sends_removal_patterns() {
    let (_d, h, rx) = fake_server(vec![
        ok(json!({ "type": "agent_started", "agent": {}, "argv": ["sh"] })),
        ok(json!({ "type": "agent_started", "agent": {}, "argv": ["claude"] })),
    ]);
    let scrub = EnvScrub {
        remove: vec!["*TOKEN*".into(), "AWS_*".into()],
        keep: vec!["ANTHROPIC_API_KEY".into()],
    };
    h.start_agent_scrubbed("w3-p1", "w1", "claude", &[], &scrub)
        .unwrap();
    let a = rx.recv().unwrap();
    assert_eq!(
        a["params"],
        json!({ "pane_id": "w3-p1", "name": "w1", "kind": "claude", "args": [],
                "timeout_ms": 60000, "env_remove": ["*TOKEN*", "AWS_*"],
                "env_keep": ["ANTHROPIC_API_KEY"] })
    );
    // Nothing to remove: the plain request.
    h.start_agent_scrubbed("w3-p1", "w1", "claude", &[], &EnvScrub::default())
        .unwrap();
    let b = rx.recv().unwrap();
    assert!(b["params"].get("env_remove").is_none(), "{b}");
    assert_eq!(
        scrub.pane_env(),
        vec![
            (ENV_REMOVE_KEY.to_string(), "*TOKEN* AWS_*".to_string()),
            (ENV_KEEP_KEY.to_string(), "ANTHROPIC_API_KEY".to_string()),
        ]
    );
    assert!(EnvScrub::default().pane_env().is_empty());
}

#[test]
fn older_candi_gets_blanks_instead_of_removal_keys() {
    let params = json!({ "cwd": "/p", "env": {
        "JG_AGENT": "a1", "=remove": "*TOKEN* AWS_*", "=keep": "KEEP_TOKEN" } });
    let names = || {
        ["GH_TOKEN", "KEEP_TOKEN", "AWS_REGION", "HOME", "JG_AGENT"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    let older = blank_instead_of_remove(&params, &names).unwrap();
    assert_eq!(
        older["env"],
        json!({ "JG_AGENT": "a1", "GH_TOKEN": "", "AWS_REGION": "" })
    );
    assert_eq!(older["cwd"], "/p");
    // No reserved keys: nothing to retry.
    assert!(blank_instead_of_remove(&json!({ "env": { "A": "1" } }), &names).is_none());
    assert!(blank_instead_of_remove(&json!({}), &names).is_none());
    assert!(glob_match("A*B*C", "AxBxC") && !glob_match("A*B*C", "AxC"));

    // Over the socket: invalid_env once, then the blanked retry.
    let (_d, h, rx) = fake_server(vec![
        err("invalid_env", "env key =remove must not contain '='"),
        ok(json!({ "type": "pane_info", "pane": { "pane_id": "p9" } })),
    ]);
    h.call("pane.split", params).unwrap();
    let first = rx.recv().unwrap();
    assert!(first["params"]["env"].get("=remove").is_some());
    let retry = rx.recv().unwrap();
    assert!(retry["params"]["env"].get("=remove").is_none(), "{retry}");
    assert_eq!(retry["params"]["env"]["JG_AGENT"], "a1");
}

fn named(status: &str, interactive: bool, pending: bool) -> Value {
    json!({ "type": "agent_info", "agent": {
        "terminal_id": "t1", "agent_status": status, "workspace_id": "w1",
        "tab_id": "w1:t1", "pane_id": "w1-p1", "focused": false, "revision": 1,
        "name": "worker-1", "interactive_ready": interactive, "launch_pending": pending } })
}

/// The kickoff race: right after `agent.start` the name is unbound, then
/// `agent_not_ready`, then launch pending, then the shell looks idle before
/// the agent is interactive; even a "ready" agent may refuse the first
/// prompt. The prompt must go out exactly once, by name, after all that.
#[test]
fn prompt_when_ready_waits_for_named_interactive_idle_agent() {
    let (_d, h, rx) = fake_server(vec![
        err("agent_not_found", "agent target worker-1 not found"),
        err(
            "agent_not_ready",
            "agent worker-1 is not an active named agent",
        ),
        ok(named("idle", false, true)),
        ok(named("working", true, false)),
        ok(named("idle", false, false)),
        ok(named("idle", true, false)),
        err(
            "agent_not_ready",
            "agent worker-1 is no longer the pane foreground process",
        ),
        ok(named("idle", true, false)),
        ok(json!({ "type": "ok" })),
    ]);
    h.prompt_when_ready(
        "worker-1",
        "hello",
        Duration::from_secs(5),
        Duration::from_millis(5),
    )
    .unwrap();
    let reqs: Vec<Value> = rx.try_iter().collect();
    assert_eq!(reqs.len(), 9);
    for r in &reqs[..6] {
        assert_eq!(r["method"], "agent.get");
        assert_eq!(r["params"]["target"], "worker-1");
    }
    assert_eq!(reqs[6]["method"], "agent.prompt");
    assert_eq!(reqs[7]["method"], "agent.get");
    assert_eq!(reqs[8]["method"], "agent.prompt");
    assert_eq!(
        reqs[8]["params"],
        json!({"target": "worker-1", "text": "hello"})
    );
}

#[test]
fn readiness_rules() {
    let ready = |v: Value| readiness_of(&v["agent"]);
    // Named managed agent: needs interactive_ready and no pending launch.
    assert_eq!(ready(named("idle", true, false)), Readiness::Ready);
    // Pi reports `done` when it waits for input.
    assert_eq!(ready(named("done", true, false)), Readiness::Ready);
    assert_eq!(
        ready(named("idle", false, false)),
        Readiness::Starting("starting".into())
    );
    assert_eq!(
        ready(named("done", true, true)),
        Readiness::Starting("starting".into())
    );
    assert_eq!(
        ready(named("working", true, false)),
        Readiness::Starting("working".into())
    );
    // Name dropped by candi (e.g. after Claude's trust dialog): the pane
    // still hosts a detected agent, so idle/done is enough.
    let mut lost = named("idle", false, false);
    lost["agent"]["name"] = Value::Null;
    lost["agent"]["agent"] = json!("claude");
    assert_eq!(ready(lost.clone()), Readiness::Ready);
    lost["agent"]["agent_status"] = json!("blocked");
    assert_eq!(ready(lost), Readiness::Starting("blocked".into()));
    // Named again by `agent.rename` after candi cleared the launch (the
    // live reviewer: name, `agent: claude`, neither flag): ready.
    let mut renamed = named("idle", false, false);
    renamed["agent"]["agent"] = json!("claude");
    assert_eq!(ready(renamed.clone()), Readiness::Ready);
    // Still launching: never ready, whatever candi detects.
    renamed["agent"]["launch_pending"] = json!(true);
    assert_eq!(ready(renamed), Readiness::Starting("starting".into()));
    // Typing a kickoff into the pane: only a pending launch whose detected
    // agent sits idle at its prompt.
    let mut stuck = named("idle", false, true);
    stuck["agent"]["agent"] = json!("claude");
    assert!(stuck_launch(&stuck["agent"]));
    for st in ["blocked", "working"] {
        let mut v = stuck.clone();
        v["agent"]["agent_status"] = json!(st);
        assert!(!stuck_launch(&v["agent"]), "{st}");
    }
    assert!(
        !stuck_launch(&named("idle", false, true)["agent"]),
        "bare shell"
    );
    assert!(
        !stuck_launch(&named("idle", true, false)["agent"]),
        "not pending"
    );
    // No name and no detected agent: not an agent yet.
    assert_eq!(ready(agent("idle")), Readiness::Starting("starting".into()));
    assert!(is_ready_status("done") && is_ready_status("idle") && !is_ready_status("working"));
}

/// The live failure: candi drops the name after Claude's trust dialog and
/// Pi reports `done`. Readiness and the prompt go by pane id, so neither
/// matters; `agent_not_found` while the pane is not yet an agent is retried.
#[test]
fn prompt_by_pane_id_survives_lost_name_and_done_status() {
    let mut lost = named("done", false, false);
    lost["agent"]["name"] = Value::Null;
    lost["agent"]["agent"] = json!("pi");
    let (_d, h, rx) = fake_server(vec![
        err("agent_not_found", "agent target w2:p3 not found"),
        ok(lost.clone()),
        err(
            "agent_not_ready",
            "agent w2:p3 is not an active named agent",
        ),
        ok(lost),
        ok(json!({ "type": "agent_prompted" })),
        ok(named("idle", true, false)),
    ]);
    h.prompt_when_ready(
        "w2:p3",
        "kick",
        Duration::from_secs(5),
        Duration::from_millis(5),
    )
    .unwrap();
    h.rename_agent("w2:p3", "worker-2").unwrap();
    let reqs: Vec<Value> = rx.try_iter().collect();
    let methods: Vec<&str> = reqs.iter().map(|r| r["method"].as_str().unwrap()).collect();
    assert_eq!(
        methods,
        [
            "agent.get",
            "agent.get",
            "agent.prompt",
            "agent.get",
            "agent.prompt",
            "agent.rename"
        ]
    );
    for r in &reqs {
        assert_eq!(r["params"]["target"], "w2:p3");
    }
    assert_eq!(reqs[4]["params"]["text"], "kick");
    assert_eq!(reqs[5]["params"]["name"], "worker-2");
}

#[test]
fn wait_ready_times_out_and_fails_on_other_errors() {
    let (_d, h, _rx) = fake_server(vec![
        ok(named("working", true, false)),
        ok(named("working", true, false)),
        ok(named("working", true, false)),
    ]);
    let e = h
        .wait_ready("w", Duration::from_millis(1), Duration::from_millis(1))
        .unwrap_err()
        .to_string();
    assert!(e.contains("not ready after"), "{e}");
    assert!(e.contains("working"), "{e}");
    let (_d, h, _rx) = fake_server(vec![err("agent_target_ambiguous", "two")]);
    let e = h
        .wait_ready("w", Duration::from_secs(5), Duration::from_millis(1))
        .unwrap_err()
        .to_string();
    assert!(e.contains("agent_target_ambiguous"), "{e}");
}

#[test]
fn layout_helpers_shapes() {
    let (_d, h, rx) = fake_server(vec![
        ok(json!({ "type": "pane_info", "pane": { "pane_id": "w1-p2" } })),
        ok(json!({ "type": "ok" })),
        ok(json!({ "type": "ok" })),
        ok(json!({ "type": "ok" })),
        ok(json!({ "type": "pane_info", "pane": { "pane_id": "w1-p2" } })),
        err("pane_not_found", "pane w1-p9 not found"),
    ]);
    assert_eq!(
        h.split_ratio("w1-p1", "right", &spec(), 0.64).unwrap(),
        "w1-p2"
    );
    h.set_title("w1-p2", "board").unwrap();
    h.focus_pane("w1-p2").unwrap();
    h.run_in_pane("w1-p2", "jonggrang board").unwrap();
    assert!(h.pane_exists("w1-p2").unwrap());
    assert!(!h.pane_exists("w1-p9").unwrap());
    let r: Vec<Value> = rx.try_iter().collect();
    assert_eq!(r[0]["method"], "pane.split");
    assert!((r[0]["params"]["ratio"].as_f64().unwrap() - 0.64).abs() < 1e-6);
    assert_eq!(r[0]["params"]["direction"], "right");
    assert_eq!(r[1]["method"], "pane.report_metadata");
    assert_eq!(
        r[1]["params"],
        json!({"pane_id": "w1-p2", "source": "jonggrang", "title": "board"})
    );
    assert_eq!(r[2]["method"], "pane.focus");
    assert_eq!(r[3]["method"], "pane.send_input");
    assert_eq!(r[3]["params"]["keys"], json!(["Enter"]));
    assert_eq!(r[4]["method"], "pane.get");
}

#[test]
fn status_and_fallback_to_pane() {
    let (_d, h, rx) = fake_server(vec![
        ok(agent("working")),
        ok(agent("something_new")),
        err("agent_not_found", "agent target w3-p2 not found"),
        ok(
            json!({ "type": "pane_info", "pane": { "pane_id": "w3-p2", "agent_status": "unknown" } }),
        ),
        err("agent_not_found", "agent target zz not found"),
        err("pane_not_found", "pane zz not found"),
    ]);
    assert_eq!(h.agent_status("w1").unwrap(), "working");
    assert_eq!(h.agent_status("w1").unwrap(), "unknown");
    assert_eq!(h.agent_status("w3-p2").unwrap(), "unknown");
    let e = h.agent_status("zz").unwrap_err().to_string();
    assert!(e.contains("agent.get: agent_not_found"), "{e}");
    let r = rx.recv().unwrap();
    assert_eq!(r["method"], "agent.get");
    assert_eq!(r["params"], json!({ "target": "w1" }));
    rx.recv().unwrap();
    rx.recv().unwrap();
    let pg = rx.recv().unwrap();
    assert_eq!(pg["method"], "pane.get");
    assert_eq!(pg["params"], json!({ "pane_id": "w3-p2" }));
}

#[test]
fn wait_shape_and_timeout() {
    let (_d, h, rx) = fake_server(vec![
        ok(agent("idle")),
        err("timeout", "timed out waiting for agent status"),
        ok(agent("working")),
        err("agent_not_running", "agent is no longer running"),
    ]);
    assert_eq!(h.wait("w1", &["idle", "done"], 5000).unwrap(), "idle");
    let req = rx.recv().unwrap();
    assert_eq!(req["method"], "agent.wait");
    assert_eq!(
        req["params"],
        json!({ "target": "w1", "until": ["idle", "done"], "timeout_ms": 5000 })
    );
    // timeout -> current status via agent.get
    assert_eq!(h.wait("w1", &["idle"], 10).unwrap(), "working");
    let e = h.wait("w1", &["idle"], 10).unwrap_err().to_string();
    assert!(e.contains("agent_not_running"), "{e}");
    assert!(matches!(
        h.wait("w1", &["bogus"], 10),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn read_pane_then_agent_fallback() {
    let read =
        |text: &str| json!({ "type": "pane_read", "read": { "pane_id": "w3-p1", "text": text } });
    let (_d, h, rx) = fake_server(vec![
        ok(read("$ ls\nfoo\n")),
        err("pane_not_found", "pane w1 not found"),
        ok(read("agent text")),
    ]);
    assert_eq!(h.read("w3-p1", 50).unwrap(), "$ ls\nfoo\n");
    let r = rx.recv().unwrap();
    assert_eq!(r["method"], "pane.read");
    assert_eq!(
        r["params"],
        json!({ "pane_id": "w3-p1", "source": "recent", "lines": 50, "format": "text", "strip_ansi": true })
    );
    assert_eq!(h.read("w1", 10).unwrap(), "agent text");
    rx.recv().unwrap();
    let a = rx.recv().unwrap();
    assert_eq!(a["method"], "agent.read");
    assert_eq!(a["params"]["target"], "w1");
}

#[test]
fn read_timeouts() {
    assert_eq!(read_timeout_for(&json!({})), Some(DEFAULT_READ_TIMEOUT));
    assert_eq!(
        read_timeout_for(&json!({ "timeout_ms": 60000 })),
        Some(Duration::from_secs(75))
    );
    assert_eq!(
        read_timeout_for(&json!({ "wait": { "timeout_ms": 1000 } })),
        Some(Duration::from_secs(16))
    );
    assert_eq!(
        read_timeout_for(&json!({ "target": "a", "until": [] })),
        None
    );
}

/// Live test against a real, named, headless candi session. Never the default.
///
/// ```text
/// setsid nohup candi --session jgtest-rt server >/dev/null 2>&1 &
/// CANDI_SOCKET_PATH=$HOME/.config/candi/sessions/jgtest-rt/candi.sock \
///   cargo test -p jg-runtime -- --ignored --nocapture live_candi
/// candi --session jgtest-rt server stop && candi session delete jgtest-rt
/// ```
#[test]
#[ignore]
fn live_candi() {
    let sock = std::env::var("CANDI_SOCKET_PATH").expect("set CANDI_SOCKET_PATH");
    assert!(
        sock.contains("/sessions/"),
        "refusing to run against a non-named session: {sock}"
    );
    assert!(
        sock.contains("candi") && !sock.contains("herdr"),
        "refusing to run against a non-candi socket: {sock}"
    );
    let h = Candi::connect().expect("connect");
    h.ping().unwrap();
    println!("ping ok via {}", h.socket.display());

    let scratch = tempfile::tempdir().unwrap();
    let mut env = BTreeMap::new();
    env.insert("JG_LIVE".to_string(), "rt-ok".to_string());
    let p = PaneSpec {
        cwd: scratch.path().to_path_buf(),
        env,
    };
    let (ws, p1) = h.create_workspace("jgtest", &p).unwrap();
    println!("workspace {ws} root pane {p1}");
    let p2 = h.split(&p1, "right", &p).unwrap();
    println!("split -> {p2}");

    h.call(
        "pane.send_text",
        json!({ "pane_id": p2, "text": "echo marker-$JG_LIVE; pwd\n" }),
    )
    .unwrap();
    let mut text = String::new();
    for _ in 0..50 {
        text = h.read(&p2, 20).unwrap();
        if text.contains("marker-rt-ok") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("read {p2}:\n{text}");
    assert!(text.contains("marker-rt-ok"), "env not applied: {text}");
    assert!(
        text.contains(scratch.path().file_name().unwrap().to_str().unwrap()),
        "cwd not applied"
    );

    let st = h.agent_status(&p2).unwrap();
    println!("plain pane status: {st}");
    assert!(STATUSES.contains(&st.as_str()));
    let e = h.prompt(&p2, "hi").unwrap_err().to_string();
    println!("prompt on plain pane: {e}");
    let e = h.wait(&p2, &["idle"], 500).unwrap_err().to_string();
    println!("wait on plain pane: {e}");
    // agent.start only accepts interactive agent kinds; a real claude/pi
    // would cost money, so only check the error path.
    let e = h
        .start_agent(&p2, "jgt", "bash", &[])
        .unwrap_err()
        .to_string();
    println!("start_agent kind=bash: {e}");
    assert!(e.contains("unsupported_agent_kind"), "{e}");
    let agents = h.list_agents().unwrap();
    println!("agent.list type={}", agents["type"]);
    match h.notify("jg-runtime", "live test") {
        Ok(()) => println!("notify ok"),
        Err(e) => println!("notify: {e}"),
    }
    h.call("workspace.close", json!({ "workspace_id": ws }))
        .unwrap();
}

#[test]
fn pane_move_tab_create_list_rename_close_shapes() {
    let (_d, h, rx) = fake_server(vec![
        ok(fixtures::value(fixtures::PANE_MOVE_TAB)),
        ok(fixtures::value(fixtures::PANE_MOVE_NEW_TAB)),
        ok(fixtures::value(fixtures::TAB_CREATE)),
        ok(json!({
            "type": "tab_list",
            "tabs": [{
                "tab_id": "w1:t1", "workspace_id": "w1", "label": "team",
                "number": 1, "focused": true, "pane_count": 2, "agent_status": "idle"
            }]
        })),
        ok(json!({ "type": "pane_renamed", "pane": { "pane_id": "p1" } })),
        ok(json!({ "type": "pane_closed" })),
    ]);
    h.move_pane("p2", "w1:t1", "down", "p1", 0.5).unwrap();
    // Real candi nests the new tab: move_result.created_tab.tab_id.
    assert_eq!(h.new_tab("p3", Some("w1"), Some("git")).unwrap(), "w1:t3");
    assert_eq!(
        h.tab_create(Some("w1"), Some("files"), Some("/tmp/proj"))
            .unwrap(),
        ("w1:t2".into(), "w1:p3".into())
    );
    assert_eq!(
        h.tab_list(Some("w1")).unwrap(),
        vec![TabSummary {
            tab_id: "w1:t1".into(),
            workspace_id: "w1".into(),
            label: "team".into(),
        }]
    );
    h.rename_pane("p1", "board").unwrap();
    h.close_pane("p9").unwrap();

    let mv = rx.recv().unwrap();
    assert_eq!(mv["method"], "pane.move");
    assert_eq!(
        mv["params"],
        json!({
            "pane_id": "p2",
            "focus": false,
            "destination": {
                "type": "tab",
                "tab_id": "w1:t1",
                "target_pane_id": "p1",
                "split": "down",
                "ratio": 0.5
            }
        })
    );
    let nt = rx.recv().unwrap();
    assert_eq!(nt["method"], "pane.move");
    assert_eq!(
        nt["params"],
        json!({
            "pane_id": "p3",
            "focus": false,
            "destination": { "type": "new_tab", "workspace_id": "w1", "label": "git" }
        })
    );
    let tc = rx.recv().unwrap();
    assert_eq!(tc["method"], "tab.create");
    assert_eq!(
        tc["params"],
        json!({ "focus": false, "workspace_id": "w1", "label": "files", "cwd": "/tmp/proj" })
    );
    let tl = rx.recv().unwrap();
    assert_eq!(tl["method"], "tab.list");
    assert_eq!(tl["params"], json!({ "workspace_id": "w1" }));
    let rn = rx.recv().unwrap();
    assert_eq!(rn["method"], "pane.rename");
    assert_eq!(rn["params"], json!({ "pane_id": "p1", "label": "board" }));
    let cl = rx.recv().unwrap();
    assert_eq!(cl["method"], "pane.close");
    assert_eq!(cl["params"], json!({ "pane_id": "p9" }));

    assert!(matches!(
        h.move_pane("p2", "t", "left", "p1", 0.5),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn fixtures_are_real_candi_shapes() {
    let nt = fixtures::value(fixtures::PANE_MOVE_NEW_TAB);
    assert_eq!(nt["type"], "pane_move");
    assert!(
        nt["created_tab"].is_null(),
        "created_tab is nested, not top level"
    );
    assert_eq!(nt["move_result"]["created_tab"]["label"], "hidden");
    let mt = fixtures::value(fixtures::PANE_MOVE_TAB);
    assert!(mt["move_result"]["created_tab"].is_null());
    assert!(mt["move_result"]["closed_tab_id"].is_string());
    assert!(fixtures::value(fixtures::PANE_SPLIT)["pane"]["pane_id"].is_string());
    let tc = fixtures::value(fixtures::TAB_CREATE);
    assert!(tc["tab"]["tab_id"].is_string() && tc["root_pane"]["pane_id"].is_string());
    assert_eq!(
        fixtures::value(fixtures::AGENT_RENAME_LAUNCH_PENDING)["code"],
        "agent_launch_pending"
    );
    assert_eq!(
        fixtures::value(fixtures::AGENT_RENAME_OK)["type"],
        "agent_info"
    );
}

#[test]
fn split_parses_the_real_reply() {
    let (_d, h, _rx) = fake_server(vec![ok(fixtures::value(fixtures::PANE_SPLIT))]);
    assert_eq!(
        h.split_ratio("w1:p1", "right", &spec(), 0.5).unwrap(),
        "w1:p2"
    );
}

fn from_error(fixture: &'static str) -> Responder {
    Box::new(move |req| {
        vec![json!({ "id": req["id"], "error": fixtures::value(fixture) }).to_string()]
    })
}

#[test]
fn relabel_agent_waits_out_a_pending_launch() {
    let (_d, h, rx) = fake_server(vec![
        ok(json!({ "type": "ok" })),
        from_error(fixtures::AGENT_RENAME_LAUNCH_PENDING),
        ok(named("idle", true, false)),
        ok(fixtures::value(fixtures::AGENT_RENAME_OK)),
    ]);
    h.relabel_agent(
        "w1:p5",
        "ui",
        Duration::from_secs(5),
        Duration::from_millis(5),
    )
    .unwrap();
    let methods: Vec<String> = (0..4)
        .map(|_| rx.recv().unwrap()["method"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        methods,
        ["pane.rename", "agent.rename", "agent.get", "agent.rename"]
    );
}

#[test]
fn relabel_agent_gives_up_at_the_deadline_and_on_other_errors() {
    let (_d, h, _rx) = fake_server(vec![
        ok(json!({ "type": "ok" })),
        from_error(fixtures::AGENT_RENAME_LAUNCH_PENDING),
    ]);
    let e = h
        .relabel_agent("w1:p5", "ui", Duration::ZERO, Duration::from_millis(1))
        .unwrap_err();
    assert!(e.to_string().contains("agent_launch_pending"), "{e}");
    let (_d, h, _rx) = fake_server(vec![
        ok(json!({ "type": "ok" })),
        from_error(fixtures::AGENT_RENAME_NOT_FOUND),
    ]);
    assert!(h
        .relabel_agent(
            "w1:p1",
            "x",
            Duration::from_secs(5),
            Duration::from_millis(1)
        )
        .is_err());
}
