//! The watchdog end to end: the hook records failed tool calls, and a
//! `watch` round marks the agent stuck after the same call failed 3 times.
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn cmd(root: &Path, agent: Option<&str>, args: &[&str]) -> Command {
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
        .env_remove("HERDR_SOCKET_PATH");
    if let Some(a) = agent {
        c.env("JG_AGENT", a);
    }
    c
}

fn run(root: &Path, agent: Option<&str>, args: &[&str], stdin: &str) -> Output {
    let mut child = cmd(root, agent, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn jonggrang");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn ok(root: &Path, agent: Option<&str>, args: &[&str]) -> String {
    let o = run(root, agent, args, "");
    assert!(
        o.status.success(),
        "jonggrang {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn events(root: &Path) -> Vec<Value> {
    ok(root, None, &["events"])
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn failed_bash(root: &Path, agent: &str) {
    let payload = json!({
        "hook_event_name": "PostToolUseFailure",
        "tool_name": "Bash",
        "tool_input": {"command": "cargo   test -p nope"},
        "error": "exit status 101",
        "cwd": root.display().to_string(),
    });
    let o = run(
        root,
        Some(agent),
        &["hook", "post_tool", "--agent", "claude"],
        &payload.to_string(),
    );
    assert!(o.status.success(), "{o:?}");
}

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_same_failing_call_three_times_marks_the_agent_stuck() {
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
        &[
            "task", "add", "--id", "t1", "--title", "x", "--paths", "src/**",
        ],
    );
    ok(root, Some("worker-1"), &["task", "next"]);

    let _watch = Kill(
        cmd(root, None, &["watch", "--interval", "1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn watch"),
    );
    for _ in 0..3 {
        failed_bash(root, "worker-1");
    }
    let failed: Vec<Value> = events(root)
        .into_iter()
        .filter(|e| e["kind"] == "tool.failed")
        .collect();
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_eq!(failed[0]["data"]["sig"], "Bash: cargo test -p nope");

    let deadline = Instant::now() + Duration::from_secs(30);
    let stuck = loop {
        if let Some(e) = events(root)
            .into_iter()
            .find(|e| e["kind"] == "agent.stuck")
        {
            break e;
        }
        assert!(
            Instant::now() < deadline,
            "no agent.stuck: {:?}",
            events(root)
        );
        std::thread::sleep(Duration::from_millis(300));
    };
    assert_eq!(stuck["task_id"], "t1");
    assert_eq!(stuck["data"]["kind"], "repeating");
    assert!(
        stuck["data"]["reason"]
            .as_str()
            .unwrap()
            .starts_with("same call failed 3x"),
        "{stuck}"
    );
}
