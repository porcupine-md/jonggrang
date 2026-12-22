//! End-to-end tests of the `jonggrang` binary: temp git projects, no candi,
//! no real agents.
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

struct Proj {
    dir: tempfile::TempDir,
}

fn git(root: &Path, args: &[&str]) -> Output {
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
    o
}

fn plan_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/todo-demo/plan.yaml")
}

impl Proj {
    fn new() -> Proj {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["config", "user.email", "test@example.com"]);
        git(dir.path(), &["config", "user.name", "Test"]);
        git(
            dir.path(),
            &["commit", "-q", "--allow-empty", "-m", "chore: init"],
        );
        Proj { dir }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    /// Run with `agent` as JG_AGENT (none = unset) and optional stdin.
    fn run(&self, agent: Option<&str>, args: &[&str], stdin: Option<&str>) -> Output {
        let mut c = Command::new(BIN);
        c.args(args)
            .current_dir(self.root())
            .env("JG_ROOT", self.root())
            .env("CANDI_SOCKET_PATH", self.root().join("no-candi.sock"))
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
            c.env("JG_AGENT", a).env("JG_ROLE", "worker");
        }
        let mut child = c.spawn().expect("spawn jonggrang");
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
            "jonggrang {args:?} failed ({:?}):\n{}\n{}",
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

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.root().join(rel)).unwrap_or_default()
    }

    fn write(&self, rel: &str, body: &str) {
        let p = self.root().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    /// init + import the todo demo + register worker-1 (claude), worker-2 (pi).
    fn demo() -> Proj {
        let p = Proj::new();
        p.ok(None, &["init"]);
        p.ok(None, &["task", "import", plan_path().to_str().unwrap()]);
        p.ok(
            None,
            &[
                "agent", "register", "--name", "worker-1", "--role", "worker", "--kind", "claude",
            ],
        );
        p.ok(
            None,
            &[
                "agent", "register", "--name", "worker-2", "--role", "worker", "--kind", "pi",
            ],
        );
        p
    }

    /// Claude PreToolUse payload.
    fn claude_pre(&self, tool: &str, input: Value) -> String {
        json!({
            "session_id": "s1",
            "transcript_path": "/nonexistent",
            "cwd": self.root(),
            "hook_event_name": "PreToolUse",
            "tool_name": tool,
            "tool_input": input,
        })
        .to_string()
    }

    fn hook(&self, agent: Option<&str>, event: &str, kind: &str, payload: &str) -> Output {
        self.run(agent, &["hook", event, "--agent", kind], Some(payload))
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

// 1 ─────────────────────────────────────────────────────────────────────────

#[test]
fn init_writes_wiring_and_is_idempotent() {
    let p = Proj::new();
    std::fs::write(p.root().join(".gitignore"), "target/").unwrap();
    p.ok(None, &["init"]);
    assert!(p.root().join(".jonggrang/state.db").is_file());
    let settings = p.read(".claude/settings.json");
    assert!(
        settings.contains("hook pre_tool --agent claude"),
        "{settings}"
    );
    let mcp: Value = serde_json::from_str(&p.read(".mcp.json")).unwrap();
    assert_eq!(mcp["mcpServers"]["jonggrang"]["args"], json!(["mcp"]));
    let ext = p.read(".pi/extensions/jonggrang.ts");
    assert!(ext.contains("registerTool") && !ext.contains("__JONGGRANG_BIN__"));
    assert_eq!(p.read(".gitignore"), "target/\n.jonggrang/\n__pycache__/\n*.pyc\n");

    let snapshot = |p: &Proj| {
        (
            p.read(".claude/settings.json"),
            p.read(".mcp.json"),
            p.read(".pi/extensions/jonggrang.ts"),
            p.read(".gitignore"),
        )
    };
    let first = snapshot(&p);
    let v = p.json(None, &["init", "--json"]);
    assert_eq!(v["created"], json!(false));
    assert_eq!(snapshot(&p), first, "second init changed files");
}

// 2 ─────────────────────────────────────────────────────────────────────────

#[test]
fn import_plan_lists_tasks_with_readiness() {
    let p = Proj::new();
    p.ok(None, &["init"]);
    p.ok(None, &["task", "import", plan_path().to_str().unwrap()]);
    let v = p.json(None, &["task", "list", "--json"]);
    let tasks = v.as_array().unwrap();
    let ids: Vec<&str> = tasks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["t1", "t2", "t3"]);
    let ready = |id: &str| tasks.iter().find(|t| t["id"] == id).unwrap()["ready"].clone();
    assert_eq!(ready("t1"), json!(true));
    assert_eq!(ready("t2"), json!(true));
    assert_eq!(ready("t3"), json!(false));
    // Re-import skips existing ids.
    let again = p.json(
        None,
        &["task", "import", plan_path().to_str().unwrap(), "--json"],
    );
    assert_eq!(again["added"], json!([]));
    assert_eq!(again["skipped"], json!(["t1", "t2", "t3"]));
}

// 3 ─────────────────────────────────────────────────────────────────────────

#[test]
fn next_routes_by_agent_kind() {
    let p = Proj::demo();
    let t = p.json(Some("worker-1"), &["task", "next", "--json"]);
    assert_eq!(t["id"], "t1");
    assert_eq!(t["status"], "claimed");
    let t = p.json(Some("worker-2"), &["task", "next", "--json"]);
    assert_eq!(t["id"], "t2");
    // Current task; and a second `next` returns the current one.
    assert_eq!(
        p.json(Some("worker-2"), &["task", "current", "--json"])["id"],
        "t2"
    );
    assert_eq!(
        p.json(None, &["task", "next", "--agent", "worker-1", "--json"])["id"],
        "t1"
    );
    // Nothing else ready (t3 waits on t1, t2).
    p.ok(
        None,
        &["agent", "register", "--name", "worker-3", "--kind", "pi"],
    );
    assert_eq!(
        p.json(Some("worker-3"), &["task", "next", "--json"]),
        Value::Null
    );
    assert_eq!(
        p.json(Some("worker-3"), &["task", "current", "--json"]),
        Value::Null
    );
}

// 4 ─────────────────────────────────────────────────────────────────────────

#[test]
fn lease_enforced_through_hook_and_diff_shows_change() {
    let p = Proj::demo();
    p.json(Some("worker-1"), &["task", "next", "--json"]);
    p.json(Some("worker-2"), &["task", "next", "--json"]);

    let fmt = p.root().join("todo/fmt.py");
    let o = p.hook(
        Some("worker-1"),
        "pre_tool",
        "claude",
        &p.claude_pre("Write", json!({"file_path": fmt, "content": "x = 1\n"})),
    );
    assert!(o.status.success());
    let v: Value = serde_json::from_str(&stdout(&o)).expect("deny JSON");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    let reason = v["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("t2") && reason.contains("worker-2"),
        "{reason}"
    );

    let store = p.root().join("todo/store.py");
    let o = p.hook(
        Some("worker-1"),
        "pre_tool",
        "claude",
        &p.claude_pre(
            "Write",
            json!({"file_path": store, "content": "class Store: pass\n"}),
        ),
    );
    assert!(o.status.success());
    assert!(!stdout(&o).contains("deny"), "{}", stdout(&o));
    // Base recorded ("absent") and the task is now running.
    assert_eq!(
        p.json(None, &["task", "get", "t1", "--json"])["status"],
        "running"
    );
    p.write("todo/store.py", "class Store:\n    pass\n");
    let d = p.ok(None, &["diff", "t1"]);
    assert!(d.contains("b/todo/store.py"), "{d}");
    assert!(d.contains("+class Store:"), "{d}");
    let leases = p.json(None, &["lease", "list", "--json"]);
    assert!(leases
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["glob"] == "todo/fmt.py" && l["holder"] == "worker-2"));
}

// 5 ─────────────────────────────────────────────────────────────────────────

#[test]
fn link_message_blocks_pi_stop_then_inbox_empty() {
    let p = Proj::demo();
    let out = p.ok(
        Some("worker-1"),
        &["link", "send", "worker-2", "hello", "there"],
    );
    assert!(out.contains("sent to worker-2"), "{out}");
    let payload =
        json!({"cwd": p.root(), "event": "agent_before_settle", "stop_hook_active": false});
    let o = p.hook(Some("worker-2"), "stop", "pi", &payload.to_string());
    let v: Value = serde_json::from_str(&stdout(&o)).expect("pi decision JSON");
    assert_eq!(v["decision"], "block");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("[Link: 1 message(s) received]"), "{reason}");
    assert!(
        reason.contains("From \"worker-1\":\nhello there"),
        "{reason}"
    );
    let inbox = p.json(Some("worker-2"), &["link", "inbox", "--json"]);
    assert_eq!(inbox["batch"], Value::Null);
    // link list shows both agents.
    let list = p.json(Some("worker-2"), &["link", "list", "--json"]);
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"worker-1") && names.contains(&"worker-2"));
    // From a human (no JG_AGENT).
    p.ok(None, &["link", "send", "worker-1", "-", "leading dash ok"]);
    let inbox = p.json(Some("worker-1"), &["link", "inbox", "--json"]);
    assert!(inbox["batch"]
        .as_str()
        .unwrap()
        .contains("From \"human\":\n- leading dash ok"));
}

// 6 ─────────────────────────────────────────────────────────────────────────

const STORE_PY: &str = r#"import json, os

class Store:
    def __init__(self, path):
        self.path = path

    def _load(self):
        if not os.path.exists(self.path):
            return []
        with open(self.path) as f:
            return json.load(f)

    def _save(self, items):
        with open(self.path, "w") as f:
            json.dump(items, f)

    def add(self, text):
        items = self._load()
        item = {"id": len(items) + 1, "text": text, "done": False}
        items.append(item)
        self._save(items)
        return item

    def list(self):
        return self._load()

    def done(self, id):
        items = self._load()
        for it in items:
            if it["id"] == id:
                it["done"] = True
        self._save(items)
        return next(it for it in items if it["id"] == id)
"#;

const TEST_STORE_PY: &str = r#"import os, tempfile, unittest
from todo.store import Store

class T(unittest.TestCase):
    def test_add_list_done(self):
        d = tempfile.mkdtemp()
        s = Store(os.path.join(d, "t.json"))
        self.assertEqual(s.add("milk")["id"], 1)
        self.assertEqual(len(s.list()), 1)
        self.assertTrue(s.done(1)["done"])
"#;

#[test]
fn done_runs_gate_commits_only_task_paths() {
    let p = Proj::demo();
    p.json(Some("worker-1"), &["task", "next", "--json"]);
    p.json(Some("worker-2"), &["task", "next", "--json"]);
    let files = [
        ("todo/__init__.py", ""),
        ("todo/store.py", STORE_PY),
        ("tests/__init__.py", ""),
        ("tests/test_store.py", TEST_STORE_PY),
    ];
    for (rel, body) in files {
        let o = p.hook(
            Some("worker-1"),
            "pre_tool",
            "claude",
            &p.claude_pre(
                "Write",
                json!({"file_path": p.root().join(rel), "content": body}),
            ),
        );
        assert!(!stdout(&o).contains("deny"), "{rel}: {}", stdout(&o));
        p.write(rel, body);
    }
    // worker-2 is mid-edit on its own file: must not be swept into t1's commit.
    p.hook(
        Some("worker-2"),
        "pre_tool",
        "claude",
        &p.claude_pre(
            "Write",
            json!({"file_path": p.root().join("todo/fmt.py"), "content": "x"}),
        ),
    );
    p.write("todo/fmt.py", "def render(items):\n    return ''\n");

    // A pending message refuses `done` (and is shown + acked).
    p.ok(
        Some("worker-2"),
        &["link", "send", "worker-1", "fmt API is render(items)"],
    );
    let o = p.run(Some("worker-1"), &["task", "done", "--json"], None);
    assert_eq!(o.status.code(), Some(1));
    let v: Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert!(v["messages"]
        .as_str()
        .unwrap()
        .contains("[Link: 1 message(s) received]"));

    let v = p.json(Some("worker-1"), &["task", "done", "--json"]);
    assert_eq!(v["gate"]["passed"], json!(true), "{v}");
    assert_eq!(v["task"]["status"], "done");

    let log = git(p.root(), &["log", "-1", "--name-only", "--format=%s"]);
    let log = String::from_utf8_lossy(&log.stdout).into_owned();
    assert!(log.starts_with("t1: Todo store"), "{log}");
    let mut files: Vec<&str> = log.lines().skip(1).filter(|l| !l.is_empty()).collect();
    files.sort();
    assert_eq!(
        files,
        [
            "tests/__init__.py",
            "tests/test_store.py",
            "todo/__init__.py",
            "todo/store.py"
        ]
    );

    let list = p.json(None, &["task", "list", "--json"]);
    let t3 = list
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "t3")
        .unwrap()
        .clone();
    assert_eq!(t3["ready"], json!(false), "t3 must wait for t2");

    // A failing gate: exit 1, task goes to review.
    p.write("tests/test_fmt.py", "import unittest\nclass T(unittest.TestCase):\n    def test_x(self):\n        self.fail('nope')\n");
    let o = p.run(Some("worker-2"), &["task", "done", "--json"], None);
    assert_eq!(o.status.code(), Some(1));
    let v: Value = serde_json::from_str(&stdout(&o)).unwrap();
    assert_eq!(v["gate"]["passed"], json!(false));
    assert_eq!(v["task"]["status"], "review");
    // Status board renders (human and JSON).
    let board = p.ok(None, &["status"]);
    assert!(
        board.contains("TASKS") && board.contains("Todo store"),
        "{board}"
    );
    let s = p.json(None, &["status", "--json"]);
    assert_eq!(s["counts"]["done"], json!(1));
    assert_eq!(s["counts"]["review"], json!(1));
}

// 7 ─────────────────────────────────────────────────────────────────────────

#[test]
fn secret_command_blocked() {
    let p = Proj::demo();
    for agent in [Some("worker-1"), None] {
        let o = p.hook(
            agent,
            "pre_tool",
            "claude",
            &p.claude_pre("Bash", json!({"command": "cat .env; printenv"})),
        );
        let v: Value = serde_json::from_str(&stdout(&o)).expect("deny JSON");
        assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    }
    // Without a project database, security policies still run.
    let bare = Proj::new();
    let o = bare.hook(
        None,
        "pre_tool",
        "claude",
        &bare.claude_pre("Bash", json!({"command": "printenv"})),
    );
    assert!(stdout(&o).contains("deny"), "{}", stdout(&o));
    // Garbage in: fail open, exit 0.
    let o = bare.hook(None, "pre_tool", "claude", "not json");
    assert!(o.status.success());
}

// 8 ─────────────────────────────────────────────────────────────────────────

#[test]
fn mcp_lists_thirteen_tools() {
    let p = Proj::demo();
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "task_next", "arguments": {}}}),
    ]
    .iter()
    .map(|v| v.to_string() + "\n")
    .collect::<String>();
    let o = p.run(Some("worker-1"), &["mcp"], Some(&input));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let replies: Vec<Value> = stdout(&o)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "jonggrang");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 13);
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Claimed task t1"), "{text}");
}

#[test]
fn commands_refuse_before_init() {
    let p = Proj::new();
    let o = p.run(None, &["task", "list"], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("jonggrang init"));
}

#[test]
fn events_ndjson() {
    let p = Proj::demo();
    let out = p.ok(None, &["events"]);
    let kinds: Vec<String> = out
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert!(
        kinds.iter().filter(|k| *k == "task.added").count() == 3,
        "{kinds:?}"
    );
    let first_seq = serde_json::from_str::<Value>(out.lines().next().unwrap()).unwrap()["seq"]
        .as_i64()
        .unwrap();
    let rest = p.ok(None, &["events", "--since", &first_seq.to_string()]);
    assert_eq!(rest.lines().count(), out.lines().count() - 1);
}

// validator regressions ────────────────────────────────────────────────────

/// D3/D9: import is order-independent, atomic, rejects in-plan duplicates,
/// and says when it skips ids already on the board.
#[test]
fn import_plan_forward_refs_atomic_and_duplicates() {
    let p = Proj::new();
    p.ok(None, &["init"]);
    p.write(
        "fwd.yaml",
        "- {id: f1, title: F1, deps: [f2]}\n- {id: f2, title: F2}\n",
    );
    p.ok(None, &["task", "import", "fwd.yaml"]);
    let out = p.ok(None, &["task", "import", "fwd.yaml"]);
    assert!(out.contains("skipped: already on the board"), "{out}");
    p.write(
        "bad.yaml",
        "- {id: p1, title: P1}\n- {id: p2, title: P2, deps: [zzz]}\n",
    );
    let o = p.run(None, &["task", "import", "bad.yaml"], None);
    assert!(!o.status.success());
    assert!(p.run(None, &["task", "get", "p1"], None).status.code() == Some(1));
    p.write("dup.yaml", "- {id: d1, title: A}\n- {id: d1, title: B}\n");
    let o = p.run(None, &["task", "import", "dup.yaml"], None);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("more than once"));
    p.write("unk.yaml", "- {id: u1, title: U, pathz: [x]}\n");
    let o = p.run(None, &["task", "import", "unk.yaml"], None);
    assert!(String::from_utf8_lossy(&o.stderr).contains("pathz"));
}

/// D6 + D7: `--agent` after the message; unknown recipients warn.
#[test]
fn link_send_trailing_agent_flag_and_unknown_warning() {
    let p = Proj::demo();
    let o = p.run(
        None,
        &[
            "link", "send", "worker-2", "please", "check", "--agent", "worker-1",
        ],
        None,
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stderr).is_empty());
    let inbox = p.json(Some("worker-2"), &["link", "inbox", "--json"]);
    let b = inbox["batch"].as_str().unwrap();
    assert!(b.contains("From \"worker-1\":\nplease check\n"), "{b}");
    // `--` lets a message start with a dash.
    p.ok(
        Some("worker-1"),
        &["link", "send", "worker-2", "--", "--verbose", "flag"],
    );
    let o = p.run(Some("worker-1"), &["link", "send", "ghost", "hello"], None);
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no such agent yet"));
}

/// D10: a non-assignee's `task done` is refused before its inbox is read.
#[test]
fn done_by_non_assignee_keeps_inbox() {
    let p = Proj::demo();
    p.ok(Some("worker-1"), &["task", "next"]);
    let tid = p.json(Some("worker-1"), &["task", "current", "--json"])["id"]
        .as_str()
        .unwrap()
        .to_string();
    p.ok(Some("worker-1"), &["link", "send", "worker-2", "keep me"]);
    let o = p.run(Some("worker-2"), &["task", "done", &tid], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("assigned to worker-1"));
    assert!(!stdout(&o).contains("gate"));
    let inbox = p.json(Some("worker-2"), &["link", "inbox", "--json"]);
    assert!(inbox["batch"].as_str().unwrap().contains("keep me"));
}
