//! `jonggrang agent add|stop` against a fake candi session (the one `up`
//! records in runtime.json): board p0, lead p1, worker-1 p2 in tab t1 "team".
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

/// A small stateful candi: panes live in tab t1; `pane.split` adds one,
/// `pane.close` removes it. Every request is recorded.
struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    fn start(socket: &Path) -> Fake {
        let listener = UnixListener::bind(socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let panes = Arc::new(Mutex::new(
            vec!["p0", "p1", "p2"]
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>(),
        ));
        std::thread::spawn(move || {
            let mut next = 3;
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<Value>(line.trim()) else {
                    continue;
                };
                let p = &req["params"];
                let reply = match req["method"].as_str().unwrap_or("") {
                    // candi_name: a free name answers not found.
                    "agent.get" => {
                        json!({"id": req["id"], "error": {"code": "agent_not_found", "message": "no"}})
                    }
                    "pane.list" => {
                        let ps: Vec<Value> = panes
                            .lock()
                            .unwrap()
                            .iter()
                            .map(|id| json!({"pane_id": id, "tab_id": "t1", "workspace_id": "w1"}))
                            .collect();
                        json!({"id": req["id"], "result": {"panes": ps}})
                    }
                    "tab.list" => json!({"id": req["id"], "result": {"tabs": [
                        {"tab_id": "t1", "workspace_id": "w1", "label": "team"}]}}),
                    "pane.split" => {
                        let id = format!("p{next}");
                        next += 1;
                        panes.lock().unwrap().push(id.clone());
                        json!({"id": req["id"], "result": {"pane": {"pane_id": id}}})
                    }
                    "pane.close" => {
                        let id = p["pane_id"].as_str().unwrap_or("").to_string();
                        panes.lock().unwrap().retain(|x| *x != id);
                        json!({"id": req["id"], "result": {"type": "ok"}})
                    }
                    "pane.move" => {
                        json!({"id": req["id"], "result": {"created_tab": {"tab_id": "t9"}}})
                    }
                    _ => json!({"id": req["id"], "result": {"type": "ok"}}),
                };
                log.lock().unwrap().push(req);
                let mut out = stream;
                let _ = out.write_all(format!("{reply}\n").as_bytes());
            }
        });
        Fake { requests }
    }

    fn calls(&self, method: &str) -> Vec<Value> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == method)
            .cloned()
            .collect()
    }
}

struct Proj {
    dir: tempfile::TempDir,
    fake: Fake,
}

impl Proj {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn run(&self, agent: Option<&str>, args: &[&str]) -> Output {
        let mut c = Command::new(BIN);
        c.args(args)
            .current_dir(self.root())
            .env("JG_ROOT", self.root())
            .env("NO_COLOR", "1")
            .env("CANDI_SOCKET_PATH", self.root().join("candi.sock"))
            .env("XDG_CONFIG_HOME", self.root().join(".xdg"))
            .env_remove("JG_AGENT")
            .env_remove("CANDI_SESSION");
        if let Some(a) = agent {
            c.env("JG_AGENT", a);
        }
        c.output().expect("spawn jonggrang")
    }

    fn ok(&self, agent: Option<&str>, args: &[&str]) -> String {
        let o = self.run(agent, args);
        assert!(
            o.status.success(),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn json(&self, agent: Option<&str>, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(agent, args)).unwrap()
    }

    /// The next inbox batch of `agent` (text).
    fn inbox(&self, agent: &str) -> String {
        let v = self.json(Some(agent), &["link", "inbox", "--json"]);
        v["batch"].as_str().unwrap_or_default().to_string()
    }
}

/// An initialised project with a running team: lead (p1) and worker-1 (p2).
fn team() -> Proj {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    let fake = Fake::start(&dir.path().join("candi.sock"));
    let p = Proj { dir, fake };
    p.ok(None, &["init"]);
    std::fs::write(
        p.root().join(".jonggrang/runtime.json"),
        json!({"socket": p.root().join("candi.sock"), "session": "s1",
               "workspace": "w1", "board_pane": "p0"})
        .to_string(),
    )
    .unwrap();
    p.ok(
        None,
        &[
            "agent", "register", "--name", "lead", "--role", "lead", "--pane", "p1",
        ],
    );
    p.ok(
        None,
        &["agent", "register", "--name", "worker-1", "--pane", "p2"],
    );
    p
}

#[test]
fn add_spawns_kicks_off_relayouts_saves_and_announces() {
    let p = team();
    let v = p.json(
        None,
        &["--json", "agent", "add", "--harness", "pi", "--save"],
    );
    // worker-1 is taken (ledger): worker-2.
    assert_eq!(v["name"], "worker-2", "{v}");
    assert_eq!(v["id"], "a3");
    assert_eq!(v["tab"], "team");
    let pane = v["pane_id"].as_str().unwrap().to_string();
    // Spawned beside the tab's last agent with its own JG_AGENT, then started.
    let split = &p.fake.calls("pane.split")[0]["params"];
    assert_eq!(split["target_pane_id"], "p2");
    assert_eq!(split["env"]["JG_AGENT"], "a3");
    let start = &p.fake.calls("agent.start")[0]["params"];
    assert_eq!(
        (start["pane_id"].as_str(), start["kind"].as_str()),
        (Some(pane.as_str()), Some("pi"))
    );
    // Registered as starting with its pane; the kickoff waits for the board.
    // (The ledger's view; `link list` would show candi's live status.)
    let st = p.json(None, &["status", "--json"]);
    let row = st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "worker-2")
        .unwrap();
    assert_eq!(
        (row["status"].as_str(), row["pane_id"].as_str()),
        (Some("starting"), Some(pane.as_str()))
    );
    // The tab's preset re-applied: every pane but the lead's parked, then moved back.
    let moves = p.fake.calls("pane.move");
    let parked: Vec<&str> = moves
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap())
        .collect();
    assert_eq!(parked, ["p2", pane.as_str(), "p0"]);
    assert_eq!(moves.len(), 6, "3 parked + 3 placed");
    // --save: in jonggrang.yaml, which still validates.
    let yaml = std::fs::read_to_string(p.root().join("jonggrang.yaml")).unwrap();
    assert!(yaml.contains("worker-2"), "{yaml}");
    p.ok(None, &["up", "--dry-run"]);
    // Everyone hears about it.
    for who in ["lead", "worker-1"] {
        let b = p.inbox(who);
        assert!(
            b.contains("From \"jonggrang\":\nworker-2 joined as worker (pi)"),
            "{who}: {b}"
        );
    }
    // A taken name, a lead or an unknown harness refuse.
    assert!(!p
        .run(None, &["agent", "add", "--name", "worker-1"])
        .status
        .success());
    assert!(!p
        .run(None, &["agent", "add", "--role", "lead"])
        .status
        .success());
    assert!(!p
        .run(None, &["agent", "add", "--harness", "codex"])
        .status
        .success());
    // max_agents caps the team (3 live agents now).
    std::fs::write(
        p.root().join("jonggrang.yaml"),
        yaml.replacen("max_agents: 6", "max_agents: 3", 1),
    )
    .unwrap();
    let o = p.run(None, &["agent", "add"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("team is at max_agents (3)"),
        "{o:?}"
    );
    // A human may pass --force; the lead's tools never do.
    let o = p.run(None, &["agent", "add", "--force", "--name", "over-cap"]);
    assert!(
        !String::from_utf8_lossy(&o.stderr).contains("team is at max_agents"),
        "--force must skip the cap: {o:?}"
    );
}

#[test]
fn stop_closes_the_pane_requeues_the_task_and_announces() {
    let p = team();
    p.ok(None, &["task", "add", "--title", "x", "--paths", "src/**"]);
    p.ok(Some("worker-1"), &["task", "next"]);
    // The lead needs --force.
    let o = p.run(None, &["agent", "stop", "lead"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--force"));

    let v = p.json(None, &["--json", "agent", "stop", "a2"]);
    assert_eq!(
        (v["name"].as_str(), v["requeued"].as_str()),
        (Some("worker-1"), Some("t1")),
        "{v}"
    );
    assert_eq!(p.fake.calls("pane.close")[0]["params"]["pane_id"], "p2");
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["status"], "queued");
    assert!(t["assignee"].is_null());
    let rows = p.json(None, &["link", "list", "--json"]);
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "worker-1")
        .unwrap();
    assert_eq!(row["pane_id"], Value::Null);
    assert!(p
        .inbox("lead")
        .contains("worker-1 left; its task t1 is back in the queue"));
    // The tab re-laid out without it: only the board is parked (lead stays).
    let parked: Vec<String> = p
        .fake
        .calls("pane.move")
        .iter()
        .filter(|m| m["params"]["destination"]["type"] == "new_tab")
        .map(|m| m["params"]["pane_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(parked, ["p0"]);
    // Stopping the lead with --force works; nothing to requeue.
    let v = p.json(None, &["--json", "agent", "stop", "lead", "--force"]);
    assert!(v["requeued"].is_null());
}
