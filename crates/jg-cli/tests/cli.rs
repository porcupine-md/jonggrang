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
            // Shared harness files from launches stay out of the real ~/.config.
            .env("XDG_CONFIG_HOME", self.root().join(".jonggrang/xdg"))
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
        p.ok(None, &["up", "--no-start"]);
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

/// Every file under `root` but `.git/` and `.jonggrang/`, sorted.
fn project_files(root: &Path) -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(base).unwrap().display().to_string();
            if rel == ".git" || rel == ".jonggrang" {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Hooks and tools come at launch: init writes no harness file into the
/// project (only its `.gitignore` entries), for every harness it is asked
/// about, and a second init changes nothing.
#[test]
fn init_writes_no_harness_files_and_is_idempotent() {
    let p = Proj::new();
    std::fs::write(p.root().join(".gitignore"), "target/").unwrap();
    let before = project_files(p.root());
    p.ok(
        None,
        &["up", "--no-start", "--agents", "claude,pi,codex,opencode"],
    );
    assert!(p.root().join(".jonggrang/state.db").is_file());
    let mut expect = before.clone();
    expect.push("jonggrang.yaml".into()); // the team file, not a harness file
    assert_eq!(project_files(p.root()), expect, "init added harness files");
    assert_eq!(
        p.read(".gitignore"),
        "target/\n/.jonggrang/*\n!/.jonggrang/memory/\n__pycache__/\n*.pyc\n"
    );
    let first = p.read(".gitignore");
    let v = p.json(None, &["up", "--no-start", "--json"]);
    assert_eq!(v["created"], json!(false));
    assert!(
        v["written"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f.as_str().unwrap().contains("/.jonggrang/")),
        "{v}"
    );
    assert!(
        v["integration"][0]["where"]
            .as_str()
            .unwrap()
            .starts_with("launch flags"),
        "{v}"
    );
    assert_eq!(p.read(".gitignore"), first);
    assert_eq!(project_files(p.root()), expect);
}

/// The reviewer's repro: a user settings file with empty values and
/// nothing of ours stays byte-identical through init.
#[test]
fn init_leaves_user_settings_untouched() {
    let p = Proj::new();
    let body = r#"{"env": {}, "permissions": {"deny": []}, "model": "opus"}"#;
    p.write(".claude/settings.json", body);
    p.ok(None, &["up", "--no-start"]);
    assert_eq!(p.read(".claude/settings.json"), body);
    p.write(".claude/settings.json", r#"{"hooks": {}}"#);
    p.ok(None, &["up", "--no-start"]);
    assert_eq!(p.read(".claude/settings.json"), r#"{"hooks": {}}"#);
}

/// Files an older init wrote are migrated away: ours removed (and said
/// so), the user's own files and settings kept.
#[test]
fn init_migrates_old_project_files() {
    let p = Proj::new();
    p.ok(None, &["up", "--no-start"]);
    let bin = Path::new(BIN);
    jg_hook::install("pi", p.root(), bin).unwrap();
    jg_hook::install("claude", p.root(), bin).unwrap();
    p.write(".pi/extensions/mine.ts", "// mine\n");
    let s = p
        .read(".claude/settings.json")
        .replacen('{', "{\"model\":\"opus\",", 1);
    p.write(".claude/settings.json", &s);
    let o = p.run(None, &["up", "--no-start"], None);
    assert!(o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains(".pi/extensions/jonggrang.ts") && err.contains(".mcp.json"),
        "{err}"
    );
    assert!(!p.root().join(".pi/extensions/jonggrang.ts").exists());
    assert!(!p.root().join(".mcp.json").exists());
    assert_eq!(p.read(".pi/extensions/mine.ts"), "// mine\n");
    let s: Value = serde_json::from_str(&p.read(".claude/settings.json")).unwrap();
    assert_eq!(s, json!({"model": "opus"}));
}

// 2 ─────────────────────────────────────────────────────────────────────────

#[test]
fn import_plan_lists_tasks_with_readiness() {
    let p = Proj::new();
    p.ok(None, &["up", "--no-start"]);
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

    let v = p.json(
        Some("worker-1"),
        &[
            "task",
            "done",
            "--json",
            "--what",
            "Adds the todo store.",
            "--why",
            "Handlers need one.",
            "--caveats",
            "none",
        ],
    );
    assert_eq!(v["gate"]["passed"], json!(true), "{v}");
    assert_eq!(v["task"]["status"], "done");
    // Commit convention flags land in the body, in order, before trailers.
    let body = git(p.root(), &["log", "-1", "--format=%B"]);
    let body = String::from_utf8_lossy(&body.stdout).into_owned();
    assert!(
        body.contains("\nWhat: Adds the todo store.\nWhy: Handlers need one.\nCaveats: none\n\nJonggrang-Task: t1"),
        "{body}"
    );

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
fn mcp_lists_all_tools() {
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
    assert_eq!(
        replies[1]["result"]["tools"].as_array().unwrap().len(),
        jg_mcp::tool_defs().len()
    );
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Claimed task t1"), "{text}");
}

#[test]
fn commands_refuse_before_init() {
    let p = Proj::new();
    let o = p.run(None, &["task", "list"], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("jonggrang up"));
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
    p.ok(None, &["up", "--no-start"]);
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

// project memory ─────────────────────────────────────────────────────────────

#[test]
fn init_migrates_old_jonggrang_ignore_rule() {
    let p = Proj::new();
    p.write(
        ".gitignore",
        "target/\n.jonggrang/\nnode_modules/\n/.jonggrang\n",
    );
    p.ok(None, &["up", "--no-start"]);
    assert_eq!(
        p.read(".gitignore"),
        "target/\n/.jonggrang/*\n!/.jonggrang/memory/\nnode_modules/\n__pycache__/\n*.pyc\n"
    );
    // Memory is visible to git, the rest of .jonggrang/ is not.
    p.write(".jonggrang/memory/nodes/x.md", "x");
    let st = String::from_utf8(git(p.root(), &["status", "--porcelain", "-uall"]).stdout).unwrap();
    assert!(st.contains(".jonggrang/memory/nodes/x.md"), "{st}");
    assert!(!st.contains("state.db"), "{st}");
}

impl Proj {
    /// As `w1`: claim the next task, write `file` through the hooks (so it is
    /// tracked), then `task done` with `learnings`. Returns the done JSON.
    fn work(&self, file: &str, learnings: Value) -> Value {
        self.json(Some("w1"), &["task", "next", "--json"]);
        let abs = self.root().join(file);
        let o = self.hook(
            Some("w1"),
            "pre_tool",
            "claude",
            &self.claude_pre("Write", json!({"file_path": abs})),
        );
        assert!(!stdout(&o).contains("deny"), "{}", stdout(&o));
        self.write(file, "content\n");
        self.json(
            Some("w1"),
            &[
                "task",
                "done",
                "--json",
                "--learnings",
                &learnings.to_string(),
            ],
        )
    }
}

#[test]
fn memory_per_branch_merges_cleanly_and_reports_forks() {
    let p = Proj::new();
    let r = p.root();
    p.ok(None, &["up", "--no-start"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-q", "-m", "chore: jonggrang init"]);
    p.ok(
        None,
        &["agent", "register", "--name", "w1", "--kind", "claude"],
    );
    p.ok(
        None,
        &[
            "task", "add", "--id", "t0", "--title", "base", "--paths", "a/**",
        ],
    );
    let d = p.work(
        "a/base.txt",
        json!([{"kind": "decision", "title": "Store todos as JSON", "body": "simple; why: no db yet", "about": ["a/**"]}]),
    );
    assert_eq!(d["task"]["status"], "done");
    let x = d["memory"][0]["id"].as_str().unwrap().to_string();
    // The node is in the task's commit, next to its code.
    let files =
        String::from_utf8(git(r, &["show", "--name-only", "--format=", "HEAD"]).stdout).unwrap();
    assert!(
        files.contains(&format!(".jonggrang/memory/nodes/{x}.md")),
        "{files}"
    );
    assert!(files.contains("a/base.txt"), "{files}");

    // Two branches each revise the same decision.
    let main = String::from_utf8(git(r, &["symbolic-ref", "--short", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    git(r, &["branch", "feat"]);
    p.ok(
        None,
        &[
            "task",
            "add",
            "--id",
            "t1",
            "--title",
            "main work",
            "--paths",
            "a/**",
        ],
    );
    let d = p.work(
        "a/main.txt",
        json!([{"kind": "decision", "title": "Store todos in SQLite", "body": "why: queries", "about": ["a/**"], "supersedes": [x]}]),
    );
    let on_main = d["memory"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(d["memory"][0]["by"]["branch"], json!(main));

    git(r, &["checkout", "-q", "feat"]);
    // The feature branch does not see main's node: x is still current here.
    let list = p.json(None, &["memory", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    p.ok(
        None,
        &[
            "task",
            "add",
            "--id",
            "t2",
            "--title",
            "feat work",
            "--paths",
            "b/**",
        ],
    );
    let d = p.work(
        "b/feat.txt",
        json!([
            {"kind": "decision", "title": "Store todos in Postgres", "body": "why: scale", "about": ["a/**"], "supersedes": [x]},
            {"kind": "gotcha", "title": "b needs a restart", "body": "cache; why: config read once", "about": ["b/**"]}
        ]),
    );
    assert_eq!(d["task"]["status"], "done", "{d}");
    let on_feat = d["memory"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(d["memory"][0]["by"]["branch"], "feat");

    git(r, &["checkout", "-q", &main]);
    let o = Command::new("git")
        .arg("-C")
        .arg(r)
        .args(["merge", "--no-edit", "-q", "feat"])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "merge: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    for id in [&x, &on_main, &on_feat] {
        assert!(r.join(format!(".jonggrang/memory/nodes/{id}.md")).is_file());
    }
    let list = p.json(None, &["memory", "list", "--json"]);
    let titles: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert!(
        titles.contains(&"Store todos in SQLite") && titles.contains(&"Store todos in Postgres")
    );

    // Both revisions of x are current: a fork, shown by doctor (exit 1).
    let o = p.run(None, &["memory", "doctor"], None);
    assert_eq!(o.status.code(), Some(1));
    let out = stdout(&o);
    assert!(
        out.contains("fork:") && out.contains("2 current versions"),
        "{out}"
    );
    assert!(
        out.contains("(feat)") && out.contains(&format!("({main})")),
        "{out}"
    );
    let v: Value =
        serde_json::from_slice(&p.run(None, &["memory", "doctor", "--json"], None).stdout).unwrap();
    assert_eq!(v["forks"][0][0], json!(x));

    // Claiming a task on a/** brings both versions along.
    p.ok(
        None,
        &[
            "task", "add", "--id", "t3", "--title", "more a", "--paths", "a/**",
        ],
    );
    let t = p.json(Some("w1"), &["task", "next", "--json"]);
    let mem = t["memory"].as_str().unwrap();
    assert!(mem.starts_with("Project memory for these paths"), "{mem}");
    assert!(
        mem.contains("Store todos in SQLite") && mem.contains("Store todos in Postgres"),
        "{mem}"
    );
    assert!(!mem.contains("as JSON"), "superseded node shown: {mem}");
    assert!(!mem.contains("b needs a restart"), "unrelated path: {mem}");

    // Resolve the fork as a human; doctor is happy again.
    let o = p.ok(
        None,
        &[
            "memory",
            "add",
            "--kind",
            "decision",
            "--title",
            "Store todos in SQLite, Postgres later",
            "--body",
            "merged both; why: ship first",
            "--about",
            "a/**",
            "--supersedes",
            &format!("{on_main},{on_feat}"),
        ],
    );
    assert!(o.contains("commit it with your change"), "{o}");
    p.ok(None, &["memory", "doctor"]);
    let s = p.ok(None, &["memory", "search", "postgres"]);
    assert!(s.contains("human · "), "{s}");
    let s = p.json(None, &["memory", "search", "postgres", "--json"]);
    assert_eq!(
        s[0]["node"]["title"],
        "Store todos in SQLite, Postgres later"
    );
    let show = p.ok(None, &["memory", "show", &on_feat]);
    assert!(show.contains("superseded by"), "{show}");

    // Agents cannot write memory files directly.
    let o = p.hook(
        Some("w1"),
        "pre_tool",
        "claude",
        &p.claude_pre(
            "Write",
            json!({"file_path": r.join(format!(".jonggrang/memory/nodes/{x}.md"))}),
        ),
    );
    assert!(stdout(&o).contains("MEMORY GUARD"), "{}", stdout(&o));
}

#[test]
fn task_done_rejects_bad_learnings_and_keeps_the_task() {
    let p = Proj::new();
    p.ok(None, &["up", "--no-start"]);
    p.ok(
        None,
        &["agent", "register", "--name", "w1", "--kind", "claude"],
    );
    p.ok(None, &["task", "add", "--title", "x", "--paths", "a/**"]);
    p.ok(Some("w1"), &["task", "next"]);
    for bad in [
        json!([{"kind": "diary", "title": "t", "body": "b"}]),
        json!([{"kind": "fact", "title": "key", "body": "AWS key AKIAABCDEFGHIJKLMNOP"}]),
        json!((0..6)
            .map(|i| json!({"kind": "fact", "title": format!("t{i}"), "body": "b"}))
            .collect::<Vec<_>>()),
    ] {
        let o = p.run(
            Some("w1"),
            &["task", "done", "--learnings", &bad.to_string()],
            None,
        );
        assert_eq!(o.status.code(), Some(1), "{bad}");
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("learnings"),
            "{:?}",
            o
        );
    }
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["status"], "claimed");
    assert!(
        !p.root().join(".jonggrang/memory/nodes").is_dir()
            || std::fs::read_dir(p.root().join(".jonggrang/memory/nodes"))
                .unwrap()
                .count()
                == 0
    );
}

/// `task wait` (what Pi's jg_task_wait runs): t2 waits on t1, keeps its
/// task; `status --json` shows the wait; the stop hook lets it stop.
#[test]
fn task_wait_from_the_cli() {
    let p = Proj::demo();
    p.json(Some("worker-1"), &["task", "next", "--json"]);
    p.json(Some("worker-2"), &["task", "next", "--json"]);
    let o = p.run(
        Some("worker-2"),
        &["task", "wait", "--on", "t1", "--reason", "needs the store"],
        None,
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = stdout(&o);
    assert!(out.contains("t2 waiting on t1"), "{out}");
    let s = p.json(None, &["status", "--json"]);
    let t2 = s["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "t2")
        .unwrap();
    assert_eq!(t2["status"], "waiting");
    assert_eq!(t2["wait"]["on_task"], "t1");
    assert_eq!(t2["wait"]["reason"], "needs the store");
    assert_eq!(s["counts"]["waiting"], 1);
    let o = p.hook(
        Some("worker-2"),
        "stop",
        "pi",
        &json!({"event": "agent_before_settle", "cwd": p.root()}).to_string(),
    );
    let d: Value = serde_json::from_str(stdout(&o).trim()).unwrap();
    assert_eq!(d["decision"], "allow", "{d}");
    // Own task: refused, non-zero exit.
    let o = p.run(Some("worker-2"), &["task", "wait", "--on", "t2"], None);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("your own task"));
    // Nothing to wait on: a free path.
    let o = p.run(
        Some("worker-1"),
        &["task", "wait", "--path", "nowhere/x"],
        None,
    );
    assert!(stdout(&o).contains("not waiting"), "{}", stdout(&o));
}

#[test]
fn skill_prints_anywhere_and_init_allows_it() {
    // No project at all: `skill` still works (it needs no root).
    let empty = tempfile::tempdir().unwrap();
    let o = Command::new(BIN)
        .args(["skill"])
        .current_dir(empty.path())
        .env("JG_ROOT", empty.path().join("nope"))
        .env("JG_AGENT", "worker-2")
        .env("JG_KIND", "pi")
        .output()
        .unwrap();
    assert!(o.status.success());
    let s = stdout(&o);
    assert!(s.contains("You are `worker-2`") && s.contains("use the `jg_` tool names"));
    assert!(s.contains("`jg_task_wait`") && s.contains("`task_wait`"));
    let o = Command::new(BIN)
        .args(["skill", "--list"])
        .current_dir(empty.path())
        .output()
        .unwrap();
    assert!(stdout(&o).contains("jonggrang skill hooks"));

    // init never installs skill files (nor any harness file); the launch
    // settings let Claude run `skill` unprompted.
    let p = Proj::new();
    p.ok(None, &["up", "--no-start"]);
    assert!(!p.root().join(".claude").exists());
    assert!(!p.root().join(".pi").exists());
    let home = p.root().join(".jonggrang/xdg/jonggrang");
    let l = jg_hook::harness::launch_in("claude", p.root(), Path::new(BIN), &home).unwrap();
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(&l.files[0]).unwrap()).unwrap();
    let allow = settings["permissions"]["allow"].as_array().unwrap();
    assert_eq!(allow.len(), 1, "{allow:?}");
    assert!(allow[0].as_str().unwrap().ends_with(" skill:*)"));

    // The session-start hook points at the skill, managed or not.
    let payload =
        json!({"session_id":"s1","hook_event_name":"SessionStart","cwd":p.root()}).to_string();
    let un = stdout(&p.hook(None, "session_start", "claude", &payload));
    assert!(un.contains("skill` first and follow it"), "{un}");
    let man = stdout(&p.hook(Some("worker-1"), "session_start", "claude", &payload));
    assert!(man.contains("skill` first and follow it"), "{man}");
}

/// Agents get stable ids (a1, a2, …) at registration; data stores the id,
/// every command accepts id or name (old JG_AGENT values are names), and
/// output shows names. `link send '*'` reaches every other agent.
#[test]
fn agent_ids_resolve_names_show_and_broadcast() {
    let p = Proj::new();
    p.ok(None, &["up", "--no-start"]);
    for n in ["w1", "w2", "w3"] {
        p.ok(
            None,
            &["agent", "register", "--name", n, "--kind", "claude"],
        );
    }
    let rows = p.json(None, &["link", "list", "--json"]);
    let id_of = |n: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == n)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        (id_of("w1"), id_of("w2"), id_of("w3")),
        ("a1".into(), "a2".into(), "a3".into())
    );
    p.ok(None, &["task", "add", "--title", "x", "--paths", "a/**"]);
    // Claimed through the id (what `jonggrang up` puts in JG_AGENT) …
    p.ok(Some("a1"), &["task", "next"]);
    // … shown by name.
    let t = p.json(None, &["task", "get", "t1", "--json"]);
    assert_eq!(t["assignee"], "w1", "{t}");
    let leases = p.json(None, &["lease", "list", "--json"]);
    assert_eq!(leases[0]["holder"], "w1", "{leases}");
    assert!(p.ok(None, &["status"]).contains("w1"));
    // Hook identity by id and by legacy name: both own the task's lease.
    let write = p.claude_pre(
        "Write",
        json!({"file_path": p.root().join("a/x.rs"), "content": "x"}),
    );
    for who in ["a1", "w1"] {
        let o = p.hook(Some(who), "pre_tool", "claude", &write);
        assert!(!stdout(&o).contains("deny"), "{who}: {}", stdout(&o));
    }
    p.ok(None, &["task", "add", "--title", "y", "--paths", "b/**"]);
    p.ok(Some("w2"), &["task", "next"]);
    let o = p.hook(Some("a2"), "pre_tool", "claude", &write);
    assert!(stdout(&o).contains("held by w1"), "{}", stdout(&o));
    // Broadcast from w1 (by id): w2 and w3 each get one copy, w1 none.
    let out = p.ok(Some("a1"), &["link", "send", "*", "rebasing", "now"]);
    assert!(out.contains("sent to all 2 agents (w2, w3)"), "{out}");
    for who in ["w2", "a3"] {
        let b = p.json(Some(who), &["link", "inbox", "--json"]);
        let batch = b["batch"].as_str().unwrap_or_default();
        assert!(batch.contains("From \"w1\":\nrebasing now"), "{who}: {b}");
    }
    let b = p.json(Some("w1"), &["link", "inbox", "--json"]);
    assert!(b["batch"].is_null(), "{b}");
    // Done by legacy name finishes the task claimed by id.
    let v = p.json(Some("w1"), &["task", "done", "--json"]);
    assert_eq!(v["task"]["status"], "done", "{v}");
}

#[test]
fn task_cancel_from_the_cli() {
    let p = Proj::demo();
    p.json(Some("worker-1"), &["task", "next", "--json"]);
    // Only the lead (or a human) may cancel.
    let o = p.run(
        Some("worker-2"),
        &["task", "cancel", "t1", "--reason", "mine now"],
        None,
    );
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("only the lead"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // A reason is required.
    assert!(!p
        .run(None, &["task", "cancel", "t1", "--reason", " "], None)
        .status
        .success());

    let out = p.ok(
        None,
        &["task", "cancel", "t1", "--reason", "replaced by t9"],
    );
    assert!(
        out.contains("⊘ t1 cancelled (was claimed): replaced by t9"),
        "{out}"
    );
    assert!(out.contains("worker-1 is idle now and was told"), "{out}");
    assert!(out.contains("t3 blocked: dep t1 cancelled"), "{out}");

    let list = p.ok(None, &["task", "list"]);
    let t1 = list.lines().find(|l| l.contains(" t1 ")).unwrap();
    assert!(t1.starts_with('⊘') && t1.contains("cancelled"), "{list}");
    let s = p.json(None, &["status", "--json"]);
    assert_eq!(s["counts"]["cancelled"], 1);
    assert_eq!(s["counts"]["blocked"], 1);
    assert!(s["leases"].as_array().unwrap().is_empty(), "{s}");
    let status = p.ok(None, &["status"]);
    assert!(status.contains("1/3 (1 cancelled)"), "{status}");
    assert!(status.contains("⊘ 1 cancelled"), "{status}");
    assert_eq!(
        p.json(Some("worker-1"), &["task", "current", "--json"]),
        Value::Null
    );
    let inbox = p.ok(Some("worker-1"), &["link", "inbox"]);
    assert!(
        inbox.contains("Your task t1 was cancelled by human: replaced by t9"),
        "{inbox}"
    );

    // Terminal: not again, and the id stays taken.
    let o = p.run(None, &["task", "cancel", "t1", "--reason", "x"], None);
    assert!(String::from_utf8_lossy(&o.stderr).contains("already cancelled"));
    assert!(!p
        .run(
            None,
            &["task", "add", "--id", "t1", "--title", "again"],
            None
        )
        .status
        .success());
    let report = p.ok(None, &["report"]);
    assert!(
        report.contains("⊘ cancelled by human: replaced by t9"),
        "{report}"
    );
    assert!(report.contains("⊘ 1 cancelled"), "{report}");
}
