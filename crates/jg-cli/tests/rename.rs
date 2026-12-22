//! `jonggrang agent rename` against a fake candi: ledger alias, pane and
//! agent label, team file, and the two announcements.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env_remove("JG_AGENT")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("HERDR_SOCKET_PATH")
        .output()
        .expect("spawn jonggrang")
}

fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let ok = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    };
    ok(&["init", "-q"]);
    ok(&["config", "user.email", "t@example.com"]);
    ok(&["config", "user.name", "T"]);
    let o = run(d.path(), &["init"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    d
}

struct Fake {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    fn start(dir: &Path) -> Fake {
        let socket = dir.join("candi.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        thread::spawn(move || {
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
                log.lock().unwrap().push(req.clone());
                let reply = json!({"id": req["id"], "result": {"type": "ok"}});
                let mut stream = stream;
                let _ = stream.write_all(format!("{reply}\n").as_bytes());
            }
        });
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        std::fs::write(
            dir.join(".jonggrang/runtime.json"),
            json!({"socket": socket}).to_string(),
        )
        .unwrap();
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

#[test]
fn rename_keeps_the_alias_tells_everyone_and_saves() {
    let d = project();
    let fake = Fake::start(d.path());
    std::fs::write(
        d.path().join("jonggrang.yaml"),
        "tabs:\n  - name: team\n    layout: rows\n    board: right\nagents:\n  - {name: lead, role: lead, harness: claude, tab: team}\n  - {name: worker-1, harness: claude, tab: team}\n  - {name: worker-2, harness: pi, tab: team}\n",
    )
    .unwrap();
    for (name, pane) in [("lead", "p1"), ("worker-1", "p2"), ("worker-2", "p3")] {
        let o = run(
            d.path(),
            &[
                "agent",
                "register",
                "--name",
                name,
                "--role",
                if name == "lead" { "lead" } else { "worker" },
                "--pane",
                pane,
            ],
        );
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let o = run(
        d.path(),
        &[
            "agent",
            "rename",
            "worker-1",
            "w1b",
            "--save",
            "--json",
        ],
    );
    assert!(
        o.status.success(),
        "stdout {}\nstderr {}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["name"], "w1b");
    assert!(v["aliases"].as_array().unwrap().iter().any(|a| a == "worker-1"));

    let renamed = fake.calls("agent.rename");
    assert_eq!(renamed.len(), 1, "{renamed:?}");
    assert_eq!(renamed[0]["params"]["target"], "p2");
    assert_eq!(renamed[0]["params"]["name"], "w1b");
    let label = fake.calls("pane.rename");
    assert_eq!(label[0]["params"]["pane_id"], "p2");
    assert_eq!(label[0]["params"]["label"], "w1b");

    let yaml = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(yaml.contains("name: w1b"), "{yaml}");
    assert!(!yaml.contains("name: worker-1\n"), "{yaml}");

    let inbox = |agent: &str| {
        let o = run(d.path(), &["link", "inbox", "--agent", agent, "--json"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    let others = inbox("worker-2");
    assert!(
        others.contains("worker-1 is now w1b") && others.contains("messages to worker-1 still arrive"),
        "{others}"
    );
    let mine = inbox("worker-1");
    assert!(
        mine.contains("You were renamed") && mine.contains("w1b"),
        "{mine}"
    );
}
