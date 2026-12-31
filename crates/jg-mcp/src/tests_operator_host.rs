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
