//! Barrier end-to-end test (M4): a scripted multi-agent run through the real
//! `jonggrang` binary, with a fake candi (Unix socket in the test) and fake
//! agents (this test, acting as each agent through the CLI and hooks). No
//! real claude/pi.
//!
//! Plan: `a` and `b` run in parallel, `c` claims and then `task wait`s on
//! `a`, `d` depends on all three. `b`'s gate fails once (review → retry).
//! A `jonggrang watch` engine runs in the background against the fake candi
//! and wakes `c` when `a` is done; it exits once every task is done.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

const PLAN: &str = r#"tasks:
  - id: a
    title: Part A
    goal: Write src/a/lib.txt.
    paths: ["src/a/**"]
    agent: claude
    accept: test -s src/a/lib.txt
  - id: b
    title: Part B
    goal: Write src/b/lib.txt and the marker src/b/ok.
    paths: ["src/b/**"]
    agent: claude
    accept: test -f src/b/ok
  - id: c
    title: Part C
    goal: Write src/c/lib.txt once A is done.
    paths: ["src/c/**"]
    agent: claude
    accept: test -s src/a/lib.txt && test -s src/c/lib.txt
  - id: d
    title: Part D
    goal: Join A, B and C into src/d/all.txt.
    paths: ["src/d/**"]
    deps: [a, b, c]
    agent: claude
    accept: test -s src/d/all.txt
"#;

/// Agents and their panes in the fake candi.
const AGENTS: [(&str, &str); 3] = [
    ("worker-1", "w1:p1"),
    ("worker-2", "w1:p2"),
    ("worker-3", "w1:p3"),
];

/// Fake candi: every pane exists and its agent is idle and interactive;
/// `agent.prompt` is accepted. Every request is recorded.
struct FakeCandi {
    requests: Arc<Mutex<Vec<Value>>>,
}

impl FakeCandi {
    fn start(socket: &Path) -> FakeCandi {
        let listener = UnixListener::bind(socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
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
                let result = match req["method"].as_str().unwrap_or("") {
                    "agent.get" => {
                        let pane = p["target"].as_str().unwrap_or("?");
                        json!({"type": "agent_info", "agent": {
                            "terminal_id": "t1", "agent_status": "idle", "workspace_id": "w1",
                            "tab_id": "w1:t1", "pane_id": pane, "focused": false,
                            "revision": 1, "agent": "claude", "interactive_ready": true,
                        }})
                    }
                    "agent.prompt" => json!({"type": "agent_prompted"}),
                    _ => json!({"type": "ok"}),
                };
                let reply = json!({"id": req["id"], "result": result});
                log.lock().unwrap().push(req);
                let mut out = stream;
                let _ = out.write_all(format!("{reply}\n").as_bytes());
            }
        });
        FakeCandi { requests }
    }

    /// Texts prompted into `pane`, in order.
    fn prompts_to(&self, pane: &str) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == "agent.prompt" && r["params"]["target"] == pane)
            .map(|r| r["params"]["text"].as_str().unwrap_or("").to_string())
            .collect()
    }
}

struct Proj {
    dir: tempfile::TempDir,
}

fn git(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git");
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

impl Proj {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn sock(&self) -> std::path::PathBuf {
        self.root().join("candi.sock")
    }

    fn cmd(&self, agent: Option<&str>, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .current_dir(self.root())
            .env("JG_ROOT", self.root())
            .env("CANDI_SOCKET_PATH", self.sock())
            .env("NO_COLOR", "1")
            .env_remove("JG_AGENT")
            .env_remove("JG_ROLE")
            .env_remove("JG_KIND")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_PANE_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(a) = agent {
            c.env("JG_AGENT", a)
                .env("JG_ROLE", "worker")
                .env("JG_KIND", "claude");
        }
        c
    }

    fn run(&self, agent: Option<&str>, args: &[&str], stdin: Option<&str>) -> Output {
        let mut child = self.cmd(agent, args).spawn().expect("spawn jonggrang");
        {
            let mut si = child.stdin.take().unwrap();
            if let Some(s) = stdin {
                si.write_all(s.as_bytes()).unwrap();
            }
        }
        child.wait_with_output().unwrap()
    }

    fn ok(&self, agent: Option<&str>, args: &[&str]) -> String {
        let o = self.run(agent, args, None);
        assert!(
            o.status.success(),
            "jonggrang {args:?} as {agent:?} failed ({:?}):\n{}\n{}",
            o.status.code(),
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }

    fn json(&self, agent: Option<&str>, args: &[&str]) -> Value {
        let out = self.ok(agent, args);
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {out}"))
    }

    fn status_of(&self, id: &str) -> String {
        self.json(None, &["task", "get", id, "--json"])["status"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// The agent's PreToolUse hook for a Write of `rel`: `true` if allowed.
    fn may_write(&self, agent: &str, rel: &str) -> bool {
        let payload = json!({
            "session_id": "s1",
            "transcript_path": "/nonexistent",
            "cwd": self.root(),
            "hook_event_name": "PreToolUse",
            "tool_name": "Write",
            "tool_input": {"file_path": self.root().join(rel), "content": "x"},
        })
        .to_string();
        let o = self.run(
            Some(agent),
            &["hook", "pre_tool", "--agent", "claude"],
            Some(&payload),
        );
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        !String::from_utf8_lossy(&o.stdout).contains("\"deny\"")
    }

    /// A fake agent's edit: ask the hook, then write the file.
    fn edit(&self, agent: &str, rel: &str, body: &str) {
        assert!(self.may_write(agent, rel), "{agent} must be allowed {rel}");
        let p = self.root().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn next(&self, agent: &str) -> String {
        self.json(Some(agent), &["task", "next", "--json"])["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{agent} got no task"))
            .to_string()
    }

    /// `task done` as `agent`: (gate passed, task status).
    fn done(&self, agent: &str) -> (bool, String) {
        let o = self.run(Some(agent), &["task", "done", "--json"], None);
        let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
            panic!(
                "task done as {agent}: not JSON ({e}): {}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        });
        (
            v["gate"]["passed"] == json!(true),
            v["task"]["status"].as_str().unwrap_or("").to_string(),
        )
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        self.ok(None, &["events"])
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|e| e["kind"] == kind)
            .collect()
    }
}

/// Poll `cond` until true or panic after `secs`.
fn eventually(secs: u64, what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for: {what}");
}

/// Kills the background engine if the test panics.
struct Reap(Option<Child>);
impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(c) = self.0.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Commits made by tasks, oldest first: (subject, sorted files).
fn task_commits(root: &Path) -> Vec<(String, Vec<String>)> {
    let log = git(
        root,
        &["log", "--reverse", "--name-only", "--format=@@%s", "HEAD"],
    );
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in log.lines() {
        if let Some(s) = line.strip_prefix("@@") {
            out.push((s.to_string(), vec![]));
        } else if !line.is_empty() {
            out.last_mut().unwrap().1.push(line.to_string());
        }
    }
    out.retain(|(s, _)| !s.starts_with("chore:"));
    for (_, f) in &mut out {
        f.sort();
    }
    out
}

#[test]
fn barrier_four_tasks_three_agents() {
    let p = Proj {
        dir: tempfile::tempdir().unwrap(),
    };
    let root = p.root();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "test@example.com"]);
    git(root, &["config", "user.name", "Test"]);
    p.ok(None, &["up", "--no-start"]);
    std::fs::write(root.join("plan.yaml"), PLAN).unwrap();
    // A clean tree to start from: only task commits come after this.
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
    std::fs::write(root.join(".gitignore"), format!("{ignore}candi.sock\n")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "chore: init"]);
    p.ok(None, &["task", "import", "plan.yaml"]);
    for (name, pane) in AGENTS {
        p.ok(
            None,
            &[
                "agent", "register", "--name", name, "--role", "worker", "--kind", "claude",
                "--pane", pane,
            ],
        );
    }

    let candi = FakeCandi::start(&p.sock());
    let watch = p
        .cmd(None, &["watch", "--interval", "1", "--json"])
        .stdin(Stdio::null())
        .spawn()
        .expect("spawn watch");
    let mut engine = Reap(Some(watch));

    // a and b in parallel; c starts, then waits on a.
    assert_eq!(p.next("worker-1"), "a");
    assert_eq!(p.next("worker-2"), "b");
    assert_eq!(p.next("worker-3"), "c");
    let out = p.ok(
        Some("worker-3"),
        &["task", "wait", "--on", "a", "--reason", "needs A's output"],
    );
    assert!(out.contains("c waiting on a"), "{out}");
    assert_eq!(p.status_of("c"), "waiting");

    // Leases keep everyone in their own paths.
    assert!(!p.may_write("worker-1", "src/b/lib.txt"));
    assert!(!p.may_write("worker-2", "src/a/lib.txt"));
    assert!(!p.may_write("worker-3", "src/a/lib.txt"));

    // b's first attempt forgets the marker: gate fails, task goes to review.
    p.edit("worker-2", "src/b/lib.txt", "B\n");
    assert_eq!(p.done("worker-2"), (false, "review".into()));

    // a finishes; the engine wakes c, exactly once.
    p.edit("worker-1", "src/a/lib.txt", "A\n");
    assert_eq!(p.done("worker-1"), (true, "done".into()));
    eventually(30, "c resumed", || p.status_of("c") == "running");
    eventually(30, "worker-3 prompted to resume", || {
        candi
            .prompts_to("w1:p3")
            .iter()
            .any(|t| t.starts_with("▶ resume c: a is done"))
    });
    p.edit("worker-3", "src/c/lib.txt", "C\n");
    assert_eq!(p.done("worker-3"), (true, "done".into()));

    // The lead retries b; worker-2 claims it again and gets it right.
    let list = p.json(None, &["task", "list", "--json"]);
    let d = list.as_array().unwrap().iter().find(|t| t["id"] == "d");
    assert_eq!(d.unwrap()["ready"], json!(false), "d must wait for b");
    p.ok(None, &["task", "retry", "b"]);
    assert_eq!(p.next("worker-2"), "b");
    p.edit("worker-2", "src/b/lib.txt", "B\n");
    p.edit("worker-2", "src/b/ok", "");
    assert_eq!(p.done("worker-2"), (true, "done".into()));

    // d joins everything.
    assert_eq!(p.next("worker-1"), "d");
    p.edit("worker-1", "src/d/all.txt", "A\nB\nC\n");
    assert_eq!(p.done("worker-1"), (true, "done".into()));

    // The engine sees every task done and exits on its own.
    let mut child = engine.0.take().unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() > end {
            let _ = child.kill();
            panic!("watch did not exit after all tasks were done");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success(), "watch exited with {status}");

    // Every commit holds exactly its task's touched paths.
    assert_eq!(
        task_commits(root),
        vec![
            ("a: Part A".to_string(), vec!["src/a/lib.txt".to_string()]),
            ("c: Part C".to_string(), vec!["src/c/lib.txt".to_string()]),
            (
                "b: Part B".to_string(),
                vec!["src/b/lib.txt".to_string(), "src/b/ok".to_string()]
            ),
            ("d: Part D".to_string(), vec!["src/d/all.txt".to_string()]),
        ]
    );
    assert_eq!(
        git(root, &["status", "--porcelain"]),
        "",
        "nothing left over"
    );

    // The waiting task was woken once.
    let resumed = p.events("task.resumed");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["task_id"], "c", "{resumed:?}");
    assert_eq!(p.events("agent.woken").len(), 1);
    let wakes: Vec<String> = candi
        .prompts_to("w1:p3")
        .into_iter()
        .filter(|t| t.starts_with("▶ resume"))
        .collect();
    assert_eq!(wakes.len(), 1, "{wakes:?}");

    // The ledger shows all done.
    let s = p.json(None, &["status", "--json"]);
    assert_eq!(s["counts"]["done"], json!(4), "{s}");
    for t in s["tasks"].as_array().unwrap() {
        assert_eq!(t["status"], "done", "{t}");
    }
}
