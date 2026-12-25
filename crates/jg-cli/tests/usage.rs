//! Token and cost use, end to end: the hook reads a Claude transcript and a
//! Pi session file named in its payloads, the ledger sums them per agent and
//! task, and `report` and `status` show them.
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn run(root: &Path, agent: Option<&str>, args: &[&str], stdin: Option<&str>) -> Output {
    let mut c = Command::new(BIN);
    c.args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("HOME", root)
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_SOCKET_PATH")
        .env_remove("CANDI_PANE_ID")
        .env_remove("HERDR_SOCKET_PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(a) = agent {
        c.env("JG_AGENT", a);
    }
    let mut child = c.spawn().expect("spawn jonggrang");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.unwrap_or("").as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn ok(root: &Path, agent: Option<&str>, args: &[&str]) -> String {
    let o = run(root, agent, args, None);
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

const CLAUDE_1: &str = r#"{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":10,"output_tokens":100,"cache_read_input_tokens":1000,"cache_creation_input_tokens":500}}}
{"type":"assistant","message":{"id":"m1","usage":{"input_tokens":10,"output_tokens":100,"cache_read_input_tokens":1000,"cache_creation_input_tokens":500}}}
"#;
const CLAUDE_2: &str = r#"{"type":"assistant","message":{"id":"m2","usage":{"input_tokens":5,"output_tokens":50,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}
"#;
const PI: &str = r#"{"type":"message","id":"b","message":{"role":"assistant","usage":{"input":200,"output":20,"cacheRead":0,"cacheWrite":0,"cost":{"total":0.5}}}}
"#;

fn post_tool(root: &Path, agent: &str, kind: &str, extra: Value) {
    let mut payload = json!({
        "hook_event_name": "PostToolUse",
        "tool_name": "Read",
        "tool_input": {"file_path": root.join("README").display().to_string()},
        "tool_response": {},
        "cwd": root.display().to_string(),
    });
    for (k, v) in extra.as_object().unwrap() {
        payload[k] = v.clone();
    }
    let o = run(
        root,
        Some(agent),
        &["hook", "post_tool", "--agent", kind],
        Some(&payload.to_string()),
    );
    assert!(o.status.success(), "{o:?}");
}

#[test]
fn usage_is_read_from_session_files_and_shown_per_agent_and_task() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
    ok(root, None, &["up", "--no-start"]);
    ok(root, None, &["agent", "register", "--name", "worker-1"]);
    ok(
        root,
        None,
        &["agent", "register", "--name", "worker-2", "--kind", "pi"],
    );
    ok(
        root,
        None,
        &["agent", "register", "--name", "worker-3", "--kind", "codex"],
    );
    ok(
        root,
        None,
        &[
            "task", "add", "--id", "t1", "--title", "x", "--paths", "src/**",
        ],
    );
    ok(root, Some("worker-1"), &["task", "next"]);

    // worker-1 (claude) works on t1: m1 is written twice, counted once.
    let transcript = root.join("claude.jsonl");
    std::fs::write(&transcript, CLAUDE_1).unwrap();
    let tp = json!({"transcript_path": transcript.display().to_string()});
    post_tool(root, "worker-1", "claude", tp.clone());
    // Nothing new: nothing added.
    post_tool(root, "worker-1", "claude", tp.clone());
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&transcript)
        .unwrap();
    f.write_all(CLAUDE_2.as_bytes()).unwrap();
    post_tool(root, "worker-1", "claude", tp);

    // worker-2 (pi) holds no task.
    let session = root.join("pi.jsonl");
    std::fs::write(&session, PI).unwrap();
    post_tool(
        root,
        "worker-2",
        "pi",
        json!({"session_file": session.display().to_string()}),
    );

    let v: Value = serde_json::from_str(&ok(root, None, &["report", "--all", "--json"])).unwrap();
    let u = &v["usage"];
    let agent = |n: &str| {
        u["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == n)
            .unwrap_or_else(|| panic!("{n} in {u}"))
            .clone()
    };
    let w1 = agent("worker-1");
    assert_eq!(
        (
            w1["input"].as_u64(),
            w1["output"].as_u64(),
            w1["tokens"].as_u64()
        ),
        (Some(15), Some(150), Some(1665)),
        "{w1}"
    );
    assert_eq!(w1["cost_usd"], Value::Null);
    let w2 = agent("worker-2");
    assert_eq!(w2["tokens"], 220);
    assert_eq!(w2["cost_usd"], 0.5);
    // codex sends no session file: no data.
    assert_eq!(agent("worker-3")["tokens"], Value::Null);
    assert_eq!(u["tasks"][0]["id"], "t1");
    assert_eq!(u["tasks"][0]["tokens"], 1665);
    assert_eq!(u["no_task"]["tokens"], 220);
    assert_eq!(u["total"]["tokens"], 1885);
    assert_eq!(u["total"]["cost_usd"], 0.5);

    let text = ok(root, None, &["report", "--all"]);
    assert!(text.contains("USAGE BY AGENT"), "{text}");
    assert!(text.contains("USAGE BY TASK"), "{text}");
    assert!(text.contains("(no task)"), "{text}");
    let html_file = root.join("r.html");
    ok(
        root,
        None,
        &["report", "--all", "--html", html_file.to_str().unwrap()],
    );
    let html = std::fs::read_to_string(&html_file).unwrap();
    assert!(
        html.contains("Usage by agent") && html.contains("$0.50"),
        "{html}"
    );

    // The board's usage column: tokens, cost when known, — without data.
    let board = ok(root, None, &["status"]);
    let line = |n: &str| {
        board
            .lines()
            .find(|l| l.trim_start().starts_with(n) && l.contains(" worker "))
            .unwrap_or_else(|| panic!("{n} in {board}"))
            .to_string()
    };
    assert!(line("worker-1").contains("1.7k"), "{board}");
    assert!(line("worker-2").contains("220 $0.50"), "{board}");
    assert!(board.contains("usage"), "{board}");
    let st: Value = serde_json::from_str(&ok(root, None, &["--json", "status"])).unwrap();
    let w2 = st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "worker-2")
        .unwrap();
    assert_eq!(w2["usage"]["cost_usd"], 0.5, "{st}");
}
