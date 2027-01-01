//! Operator MCP host tools: peers, tunnel, autostart, disk, settings. Each
//! runs its CLI command with `--json`; results are cut to the operator's
//! scope and never carry the tunnel ticket.
use crate::operator::*;
use crate::ToolOut;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op".into(),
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

fn project(d: &Path, name: &str) -> PathBuf {
    let root = d.join(name);
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    root
}

/// Answers each command with a canned document and records the calls.
struct Cli {
    calls: RefCell<Vec<Vec<String>>>,
    inside: String,
    outside: String,
}

impl Cli {
    fn run(&self, argv: &[String]) -> ToolOut {
        self.calls.borrow_mut().push(argv.to_vec());
        let has = |w: &[&str]| argv.windows(w.len()).any(|x| x == w);
        let doc = if has(&["projects", "--json"]) {
            json!({"projects": [
                {"name": "app", "path": self.inside, "running": true, "session": "scratch-op"},
                {"name": "other", "path": self.outside, "running": true, "session": "scratch-op"}
            ]})
        } else if has(&["peer", "list"]) {
            json!([
                {"name": "box", "id": "ab12", "online": true,
                 "projects": ["app", "other"], "received_projects": ["far"]},
                {"name": "lab", "id": "cd34", "online": false,
                 "projects": ["other"], "received_projects": null}
            ])
        } else if has(&["peer", "log"]) {
            json!([
                {"ts": 1, "event": "pair", "device": "ab12", "name": "box", "kind": "peer"},
                {"ts": 2, "event": "connect", "device": "cd34", "name": "lab", "kind": "peer"},
                {"ts": 3, "event": "message", "device": "ab12", "name": "box", "kind": "peer"},
                {"ts": 4, "event": "refuse", "device": "ab12", "name": "box", "kind": "peer"}
            ])
        } else if has(&["link", "list"]) {
            json!([
                {"name": "worker-1", "kind": "claude", "role": "worker", "status": "idle"},
                {"peer": "box", "id": "ab12", "status": "paired", "address": "<agent>@box",
                 "queued": 1, "delivered": 4, "refused": 0, "expired": 2,
                 "agents": [{"address": "worker-9@box", "role": "worker", "status": "working", "task": "t7"}]},
                {"peer": "lab", "id": "cd34", "status": "paired", "address": "<agent>@lab",
                 "queued": 0, "delivered": 0, "refused": 0, "expired": 0, "agents": "not shared"},
                {"peer": "gone", "id": "ef56", "status": "removed",
                 "queued": 0, "delivered": 1, "refused": 0, "expired": 0}
            ])
        } else if has(&["link", "send"]) {
            let to = argv[argv.len() - 2].clone();
            json!({"id": "01X", "peer_name": to.split('@').nth(1), "recipient": to.split('@').next(),
                   "status": "queued"})
        } else if has(&["status", "--peers"]) {
            json!({"tasks": [], "peers": [{"peer": "box", "tasks": []}]})
        } else if has(&["tunnel", "status"]) {
            json!({"running": true, "ticket": "jgt1secretish", "node_id": "n1",
                   "connections": [{"device": "d1", "name": "phone", "kind": "operator",
                                    "mode": "control", "since": 5, "transport": "iroh"}],
                   "scope": {"projects": [self.inside, self.outside], "sessions": []}})
        } else if has(&["tunnel", "devices"]) {
            json!([{"id": "d1", "name": "phone", "mode": "control"}])
        } else if has(&["autostart", "status"]) {
            json!({"installed": true, "service": "/x.service", "projects": [
                {"path": self.inside, "skip": null}, {"path": self.outside, "skip": null}
            ]})
        } else if has(&["clean", "--dry-run"]) {
            json!({"dry_run": true, "gates": [], "freed_bytes": 0})
        } else {
            return Err(format!("unexpected {argv:?}"));
        };
        Ok(doc.to_string())
    }
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let a = project(d.path(), "app");
    let b = project(d.path(), "other");
    (d, a, b)
}

fn call(op: &Operator, name: &str, a: Value) -> Value {
    let out = op
        .call(name, &args(a))
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&out).unwrap()
}

#[test]
fn host_tools_run_their_commands_and_stay_in_scope() {
    let (_d, a, b) = setup();
    let cli = Cli {
        calls: RefCell::new(vec![]),
        inside: a.display().to_string(),
        outside: b.display().to_string(),
    };
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::Control, vec![a.clone()]), &run);

    // Scoped by project "app": only that project's name in each peer's
    // scope, and "lab" (shares only "other") is left out entirely.
    let pl = call(&op, "peer_list", json!({}));
    assert_eq!(pl.as_array().unwrap().len(), 1, "{pl}");
    assert_eq!(pl[0]["name"], "box");
    assert_eq!(pl[0]["projects"], json!(["app"]));
    assert_eq!(pl[0]["received_projects"], json!([]));
    assert!(!pl.to_string().contains("other"), "{pl}");
    let ps = call(&op, "peer_status", json!({}));
    assert_eq!(ps["peers"][0]["peer"], "box");
    assert_eq!(ps["project"], a.display().to_string());

    let ts = call(&op, "tunnel_status", json!({}));
    assert!(ts.get("ticket").is_none(), "ticket leaked: {ts}");
    assert_eq!(ts["scope"]["projects"], json!([a.display().to_string()]));
    // Control mode sees who is connected.
    assert_eq!(ts["connections"][0]["device"], "d1");
    assert_eq!(ts["connections"][0]["name"], "phone");

    assert_eq!(call(&op, "tunnel_devices", json!({}))[0]["name"], "phone");

    let au = call(&op, "autostart_status", json!({}));
    assert_eq!(au["projects"].as_array().unwrap().len(), 1);
    assert_eq!(au["projects"][0]["path"], a.display().to_string());

    let ds = call(
        &op,
        "disk_status",
        json!({"older_than": "2d", "gates_only": true}),
    );
    assert_eq!(ds["dry_run"], true);
    assert!(ds["disk"].is_object());
    let last = cli.calls.borrow().last().cloned().unwrap();
    for w in ["--dry-run", "--json", "--gates-only", "2d"] {
        assert!(last.iter().any(|x| x == w), "{w} missing in {last:?}");
    }
    assert!(!last.iter().any(|x| x == "--force"));

    let st = call(&op, "settings_get", json!({}));
    assert_eq!(st["resume_agents"], true);

    // Out of scope and bad arguments are refused before any command runs.
    let n = cli.calls.borrow().len();
    let e = op
        .call(
            "disk_status",
            &args(json!({"project": b.display().to_string()})),
        )
        .unwrap_err();
    assert!(e.contains("scope"), "{e}");
    let e = op
        .call("disk_status", &args(json!({"older_than": "--force"})))
        .unwrap_err();
    assert!(e.contains("must not start with -"), "{e}");
    assert!(!cli.calls.borrow()[n..]
        .iter()
        .any(|c| c.iter().any(|x| x == "clean")));
}

#[test]
fn read_only_mode_lists_host_reads_but_not_device_names() {
    let names: Vec<String> = list_tools(Mode::ReadOnly)
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    for t in [
        "peer_list",
        "peer_status",
        "tunnel_status",
        "autostart_status",
        "disk_status",
        "settings_get",
    ] {
        assert!(names.iter().any(|n| n == t), "{t} not in read-only");
    }
    assert!(!names.iter().any(|n| n == "tunnel_devices"));
    let (_d, a, b) = setup();
    let cli = Cli {
        calls: RefCell::new(vec![]),
        inside: a.display().to_string(),
        outside: b.display().to_string(),
    };
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![a]), &run);
    assert!(op.call("tunnel_devices", &Map::new()).is_err());
    // Read-only: connections without device ids or names.
    let ts = call(&op, "tunnel_status", json!({}));
    let c = &ts["connections"][0];
    assert!(c.get("device").is_none() && c.get("name").is_none(), "{ts}");
    assert_eq!(c["transport"], "iroh");
    assert!(!ts.to_string().contains("phone") && !ts.to_string().contains("d1"));
}

#[test]
fn unscoped_peer_list_is_whole() {
    let (_d, a, b) = setup();
    let cli = Cli {
        calls: RefCell::new(vec![]),
        inside: a.display().to_string(),
        outside: b.display().to_string(),
    };
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::Control, vec![]), &run);
    let pl = call(&op, "peer_list", json!({}));
    assert_eq!(pl.as_array().unwrap().len(), 2);
    assert_eq!(pl[0]["projects"], json!(["app", "other"]));
    assert_eq!(pl[0]["received_projects"], json!(["far"]));
}

fn cli_for(a: &Path, b: &Path) -> Cli {
    Cli {
        calls: RefCell::new(vec![]),
        inside: a.display().to_string(),
        outside: b.display().to_string(),
    }
}

#[test]
fn peer_list_with_project_adds_counts_and_shared_agents() {
    let (_d, a, b) = setup();
    let cli = cli_for(&a, &b);
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &run);
    let pl = call(&op, "peer_list", json!({"project": "app"}));
    assert_eq!(pl[0]["messages"]["expired"], 2, "{pl}");
    assert_eq!(pl[0]["messages"]["queued"], 1);
    assert_eq!(pl[0]["shared_agents"][0]["address"], "worker-9@box");
    assert_eq!(pl[1]["shared_agents"], "not shared");
    assert_eq!(pl[1]["messages"]["delivered"], 0);
    // Without project: no counts (and no link list call).
    let pl = call(&op, "peer_list", json!({}));
    assert!(pl[0].get("messages").is_none(), "{pl}");
    let root = a.display().to_string();
    let links = cli
        .calls
        .borrow()
        .iter()
        .filter(|c| c.iter().any(|x| x == "link"))
        .count();
    assert_eq!(links, 1);
    assert!(cli.calls.borrow().iter().any(|c| c.contains(&root)));
    // Scoped: a project outside the scope is refused.
    let op = Operator::new(cfg(Mode::ReadOnly, vec![a.clone()]), &run);
    let e = op
        .call(
            "peer_list",
            &args(json!({"project": b.display().to_string()})),
        )
        .unwrap_err();
    assert!(e.contains("scope") || e.contains("unknown"), "{e}");
}

#[test]
fn peer_log_pages_and_keeps_to_scope() {
    let (_d, a, b) = setup();
    let cli = cli_for(&a, &b);
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &run);
    let all = call(&op, "peer_log", json!({}));
    assert_eq!(all.as_array().unwrap().len(), 4);
    let last = cli.calls.borrow().last().cloned().unwrap();
    assert!(last.windows(2).any(|w| w == ["-n", "50"]), "{last:?}");
    // limit 2, offset 1: the two events before the newest.
    let page = call(&op, "peer_log", json!({"limit": 2, "offset": 1}));
    let ts: Vec<u64> = page
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["ts"].as_u64().unwrap())
        .collect();
    assert_eq!(ts, vec![2, 3]);
    let last = cli.calls.borrow().last().cloned().unwrap();
    assert!(last.windows(2).any(|w| w == ["-n", "3"]), "{last:?}");
    assert!(op.call("peer_log", &args(json!({"limit": "x"}))).is_err());
    // Scoped to "app": lab (shares only "other") has no events here.
    let op = Operator::new(cfg(Mode::ReadOnly, vec![a]), &run);
    let sc = call(&op, "peer_log", json!({}));
    assert_eq!(sc.as_array().unwrap().len(), 3, "{sc}");
    assert!(!sc.to_string().contains("lab"), "{sc}");
}

#[test]
fn link_list_shows_agents_and_peers_in_scope() {
    let (_d, a, b) = setup();
    let cli = cli_for(&a, &b);
    let run = |argv: &[String]| cli.run(argv);
    let op = Operator::new(cfg(Mode::ReadOnly, vec![]), &run);
    let ll = call(&op, "link_list", json!({"project": "app"}));
    assert_eq!(ll["rows"].as_array().unwrap().len(), 4, "{ll}");
    assert_eq!(ll["project"], a.display().to_string());
    // Scoped to "app": no "lab" row; the agent, box and removed rows stay.
    let op = Operator::new(cfg(Mode::ReadOnly, vec![a.clone()]), &run);
    let ll = call(&op, "link_list", json!({}));
    let rows = ll["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{ll}");
    assert!(!ll.to_string().contains("\"lab\""), "{ll}");
    assert_eq!(rows[1]["agents"][0]["address"], "worker-9@box");
    let e = op
        .call(
            "link_list",
            &args(json!({"project": b.display().to_string()})),
        )
        .unwrap_err();
    assert!(e.contains("scope") || e.contains("unknown"), "{e}");
}

#[test]
fn link_send_reaches_only_peers_in_scope_and_needs_control() {
    let (_d, a, b) = setup();
    let cli = cli_for(&a, &b);
    let run = |argv: &[String]| cli.run(argv);
    // Read-only: not listed, refused.
    let ro = Operator::new(cfg(Mode::ReadOnly, vec![a.clone()]), &run);
    let names: Vec<String> = list_tools(Mode::ReadOnly)
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert!(!names.iter().any(|n| n == "link_send"));
    assert!(ro
        .call("link_send", &args(json!({"to": "w@box", "message": "hi"})))
        .is_err());
    assert!(cli
        .calls
        .borrow()
        .iter()
        .all(|c| !c.iter().any(|x| x == "send")));

    let op = Operator::new(cfg(Mode::Control, vec![a.clone()]), &run);
    let out = call(
        &op,
        "link_send",
        json!({"to": "worker-9@box", "message": "-rebase please"}),
    );
    assert_eq!(out["status"], "queued");
    let last = cli.calls.borrow().last().cloned().unwrap();
    let n = last.len();
    assert_eq!(&last[n - 3..], ["--", "worker-9@box", "-rebase please"]);
    assert!(last.contains(&a.display().to_string()));

    // A peer outside the scope, a local agent, a bad address: refused.
    let before = cli.calls.borrow().len();
    for (to, want) in [
        ("w@lab", "no peer lab"),
        ("worker-1", "name@peer"),
        ("@box", "name@peer"),
        ("w@-x", "name@peer"),
    ] {
        let e = op
            .call("link_send", &args(json!({"to": to, "message": "hi"})))
            .unwrap_err();
        assert!(e.contains(want), "{to}: {e}");
    }
    let e = op
        .call("link_send", &args(json!({"to": "w@box", "message": "  "})))
        .unwrap_err();
    assert!(e.contains("empty") || e.contains("missing"), "{e}");
    assert!(cli.calls.borrow()[before..]
        .iter()
        .all(|c| !c.iter().any(|x| x == "send")));
}

#[test]
fn macos_boottime_parses_and_uptime_is_a_number_on_linux_and_macos() {
    use crate::operator::boottime_secs;
    assert_eq!(
        boottime_secs("{ sec = 1798000000, usec = 123456 } Thu Dec 31 10:00:00 2026\n"),
        Some(1798000000)
    );
    assert_eq!(boottime_secs("garbage"), None);
    assert_eq!(boottime_secs(""), None);
    let run = |_: &[String]| -> crate::ToolOut { Err("no cli".into()) };
    let op = crate::operator::Operator::new(
        crate::operator::OperatorConfig {
            mode: crate::operator::Mode::ReadOnly,
            session: "scratch-uptime".into(),
            projects: vec![],
            sessions: vec![],
            candi_call: false,
            log_file: None,
            device: None,
            webhook: None,
            confirm_timeout: std::time::Duration::from_secs(120),
        },
        &run,
    );
    let up = &op.host_info()["uptime_secs"];
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        assert!(up.as_u64().is_some(), "{up}");
    } else {
        assert!(up.is_null(), "{up}");
    }
}
