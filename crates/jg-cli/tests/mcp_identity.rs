//! `jonggrang mcp` spawned by a harness that strips the environment (kimi
//! via fastmcp, MCP SDK clients): the agent comes from the nearest ancestor
//! process that runs as an agent, the role from the ledger.
#![cfg(target_os = "linux")]
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_jonggrang");

fn jg(root: &Path, args: &[&str]) {
    let o = Command::new(BIN)
        .args(args)
        .current_dir(root)
        .env("JG_ROOT", root)
        .env("NO_COLOR", "1")
        .env("CANDI_SOCKET_PATH", root.join("no-candi.sock"))
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("CANDI_SESSION")
        .env_remove("CANDI_PANE_ID")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A git project with worker-1 registered as a reviewer.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "t@example.com"],
        &["config", "user.name", "T"],
        &["commit", "-q", "--allow-empty", "-m", "init"],
    ] {
        let o = Command::new("git")
            .arg("-C")
            .arg(d.path())
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}");
    }
    jg(d.path(), &["init"]);
    jg(
        d.path(),
        &[
            "agent", "register", "--name", "worker-1", "--role", "reviewer", "--kind", "claude",
        ],
    );
    d
}

/// Run `jonggrang mcp` in `cwd` with only `inner` as its environment, under
/// a shell (the fake ancestor) whose environment is `outer`. The shell
/// waits for it, so it stays the server's parent.
fn mcp(cwd: &Path, outer: &[(&str, &Path)], inner: &[(&str, &str)]) -> (Vec<Value>, String) {
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "task_current", "arguments": {}}}),
    ]
    .iter()
    .map(|v| v.to_string() + "\n")
    .collect::<String>();
    let mut sh = Command::new("sh");
    sh.arg("-c")
        .arg(r#"env -i "$@"; exit $?"#)
        .arg("sh")
        .args(inner.iter().map(|(k, v)| format!("{k}={v}")))
        .arg(BIN)
        .arg("mcp")
        .current_dir(cwd)
        .env_remove("JG_AGENT")
        .env_remove("JG_ROLE")
        .env_remove("JG_ROOT")
        .env_remove("CANDI_PANE_ID")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in outer {
        sh.env(k, v);
    }
    let mut child = sh.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let o: Output = child.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let replies = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    (replies, String::from_utf8_lossy(&o.stderr).into_owned())
}

fn instructions(replies: &[Value]) -> String {
    replies[0]["result"]["instructions"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn tool_text(replies: &[Value]) -> (String, bool) {
    let r = &replies[1]["result"];
    (
        r["content"][0]["text"].as_str().unwrap_or_default().into(),
        r["isError"].as_bool().unwrap_or(false),
    )
}

/// The ancestor's JG_AGENT names the agent; the ledger's row gives the
/// role (reviewer), not the ancestor's JG_ROLE (lead).
#[test]
fn stripped_env_takes_the_agent_from_the_ancestor_in_the_project() {
    let d = project();
    let lead = Path::new("lead");
    let (replies, _) = mcp(
        d.path(),
        &[
            ("JG_AGENT", Path::new("worker-1")),
            ("JG_ROOT", d.path()),
            ("JG_ROLE", lead),
        ],
        &[("PATH", "/usr/bin:/bin")],
    );
    let ins = instructions(&replies);
    assert!(
        ins.contains("You are agent \"worker-1\" with role reviewer."),
        "{ins}"
    );
    let (text, err) = tool_text(&replies);
    assert!(!err, "{text}");
}

/// Started outside the project (cwd elsewhere, no JG_ROOT): the ancestor's
/// JG_ROOT is the project.
#[test]
fn stripped_env_outside_the_project_takes_the_ancestors_root() {
    let d = project();
    let elsewhere = tempfile::tempdir().unwrap();
    let (replies, _) = mcp(
        elsewhere.path(),
        &[("JG_AGENT", Path::new("worker-1")), ("JG_ROOT", d.path())],
        &[("PATH", "/usr/bin:/bin")],
    );
    let ins = instructions(&replies);
    assert!(
        ins.contains("You are agent \"worker-1\" with role reviewer."),
        "{ins}"
    );
    let (text, err) = tool_text(&replies);
    assert!(!err, "{text}");
}

/// Explicit JG_* env wins over the ancestor.
#[test]
fn explicit_env_wins_over_the_ancestor() {
    let d = project();
    jg(
        d.path(),
        &[
            "agent", "register", "--name", "worker-2", "--role", "worker", "--kind", "claude",
        ],
    );
    let root = d.path().to_str().unwrap();
    let (replies, _) = mcp(
        d.path(),
        &[("JG_AGENT", Path::new("worker-1")), ("JG_ROOT", d.path())],
        &[
            ("PATH", "/usr/bin:/bin"),
            ("JG_AGENT", "worker-2"),
            ("JG_ROLE", "worker"),
            ("JG_ROOT", root),
        ],
    );
    let ins = instructions(&replies);
    assert!(
        ins.contains("You are agent \"worker-2\" with role worker."),
        "{ins}"
    );
}

/// No ancestor runs as an agent of the project: tools fail with an error
/// that names the stripped harness environment. (JG_ROOT pins the project,
/// so the agent running this test suite, an ancestor of another project,
/// does not count.)
#[test]
fn no_ancestor_agent_fails_clearly() {
    let d = project();
    let root = d.path().to_str().unwrap();
    let (replies, stderr) = mcp(
        d.path(),
        &[],
        &[("PATH", "/usr/bin:/bin"), ("JG_ROOT", root)],
    );
    let (text, err) = tool_text(&replies);
    assert!(err, "{text}");
    assert!(text.starts_with("JG_AGENT not set"), "{text}");
    assert!(text.contains("stripped environment"), "{text}");
    assert!(stderr.contains("no agent"), "{stderr}");
}
