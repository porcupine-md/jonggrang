//! The stdio transport against a fake operator child (a Python script that
//! speaks the operator's JSON-RPC lines): initialize, out-of-order replies,
//! push events, pane/output streams with unsubscribe on drop, and the
//! child's exit reason.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use jonggrang_sdk::{EventFilter, Operator, OperatorCommand, PaneEvent};
use serde_json::{json, Value};

const FAKE: &str = r#"
import json, sys

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

def reply(id, result):
    send({"jsonrpc": "2.0", "id": id, "result": result})

def text(id, value):
    reply(id, {"content": [{"type": "text", "text": json.dumps(value)}], "isError": False})

def note(method, params):
    send({"jsonrpc": "2.0", "method": method, "params": params})

seen = []
held = None
for line in sys.stdin:
    msg = json.loads(line)
    method = msg.get("method")
    seen.append(method)
    id = msg.get("id")
    p = msg.get("params") or {}
    if method == "initialize":
        reply(id, {
            "protocolVersion": p["protocolVersion"],
            "serverInfo": {"name": "fake", "version": "0"},
            "capabilities": {"tools": {}, "experimental": {
                "jonggrang/events": {"push": True},
                "jonggrang/pane": {"stream": True}}},
            "jonggrang": {"mode": "read-only", "session": "default", "args": sys.argv[1:]},
        })
    elif method == "tools/call":
        name = p["name"]
        if name == "slow":
            held = id
        elif name == "fast":
            text(id, "fast")
            text(held, "slow")
        elif name == "seen":
            text(id, seen)
        elif name == "die":
            sys.stderr.write("boom: fake operator failed\n")
            sys.stderr.flush()
            sys.exit(3)
        else:
            text(id, {"tool": name, "arguments": p.get("arguments")})
    elif method == "events/subscribe":
        sub = p["subscription"]
        reply(id, {"subscription": sub, "cursor": "c0"})
        note("notifications/jonggrang/events",
             {"subscription": sub, "cursor": "c1", "events": [{"kind": "task.done", "task": "t1"}]})
    elif method == "events/unsubscribe":
        reply(id, {})
    elif method == "pane/subscribe":
        pane = p["pane"]
        stream = "p-" + pane
        reply(id, {"stream": stream, "pane": pane})
        note("pane/output", {"stream": stream, "pane": pane, "kind": "snapshot",
             "snapshot": {"cols": 80, "rows": 24, "scrollback": "", "screen": "$ ",
                          "alternate_screen": False}})
        if pane == "w1:p1":
            note("pane/output", {"stream": stream, "pane": pane, "kind": "data", "b64": "aGk="})
            note("pane/output", {"stream": stream, "pane": pane, "kind": "resize", "cols": 100, "rows": 30})
            note("pane/output", {"stream": stream, "pane": pane, "kind": "exit", "code": 0})
    elif method == "pane/unsubscribe":
        reply(id, {})
    elif id is not None:
        send({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no " + str(method)}})
"#;

/// The fake server script, or `None` when there is no python3 to run it.
fn fake() -> Option<(tempfile::TempDir, PathBuf)> {
    let ok = Command::new("python3")
        .arg("-c")
        .arg("pass")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("skipped: no python3");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake_operator.py");
    std::fs::write(&script, FAKE).unwrap();
    Some((dir, script))
}

async fn open(script: &PathBuf) -> Operator {
    let mut cmd = Command::new("python3");
    cmd.arg("-I").arg(script).arg("--mode").arg("read-only");
    tokio::time::timeout(Duration::from_secs(10), Operator::stdio(cmd))
        .await
        .expect("initialize timed out")
        .expect("initialize")
}

async fn within<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), f)
        .await
        .expect("timed out")
}

#[tokio::test]
async fn stdio_operator_calls_events_and_panes() {
    let Some((_dir, script)) = fake() else { return };
    let op = open(&script).await;
    assert!(op.pushes_events());
    assert!(op.streams_panes());
    assert_eq!(op.mode(), Some(jonggrang_sdk::Mode::ReadOnly));
    assert_eq!(op.server_info()["serverInfo"]["name"], "fake");

    // A typed call.
    let v = within(op.team_status()).await.unwrap();
    assert_eq!(v["tool"], "team_status");

    // Replies come back out of order, matched by id.
    let slow = tokio::spawn({
        let op = op.clone();
        async move { op.call("slow", json!({})).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(within(op.call("fast", json!({}))).await.unwrap(), "fast");
    assert_eq!(within(slow).await.unwrap().unwrap(), "slow");

    // Events use push.
    let mut events = op.events(EventFilter::default());
    assert!(events.is_push());
    let ev = within(events.next()).await.unwrap().unwrap();
    assert_eq!(ev["kind"], "task.done");
    assert_eq!(events.cursor().as_deref(), Some("c1"));
    drop(events);

    // A pane stream to its end.
    let mut pane = within(op.pane_stream("w1:p1")).await.unwrap();
    match within(pane.next()).await {
        Some(Ok(PaneEvent::Snapshot(s))) => assert_eq!((s.cols, s.screen.as_str()), (80, "$ ")),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        within(pane.next()).await.unwrap().unwrap(),
        PaneEvent::Data(b"hi".to_vec())
    );
    assert_eq!(
        within(pane.next()).await.unwrap().unwrap(),
        PaneEvent::Resize {
            cols: 100,
            rows: 30
        }
    );
    assert_eq!(within(pane.next()).await.unwrap().unwrap(), PaneEvent::Exit);
    assert!(within(pane.next()).await.is_none());
    drop(pane);

    // A stream dropped while live unsubscribes.
    let mut live = within(op.pane_stream("w1:p2")).await.unwrap();
    assert!(matches!(
        within(live.next()).await,
        Some(Ok(PaneEvent::Snapshot(_)))
    ));
    drop(live);
    let mut seen = Value::Null;
    for _ in 0..50 {
        seen = within(op.call("seen", json!({}))).await.unwrap();
        if seen
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == "pane/unsubscribe")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen: Vec<&str> = seen
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(seen.contains(&"events/unsubscribe"), "{seen:?}");
    // The stream that ended by itself is not unsubscribed.
    assert_eq!(
        seen.iter().filter(|m| **m == "pane/unsubscribe").count(),
        1,
        "{seen:?}"
    );

    // A bad pane id never reaches the server.
    assert_eq!(op.pane_stream("").await.unwrap_err().code(), "invalid");

    op.close().await;
    let e = within(op.team_status()).await.unwrap_err();
    assert_eq!(e.code(), "closed", "{e}");
}

#[tokio::test]
async fn stdio_child_exit_is_explained() {
    let Some((_dir, script)) = fake() else { return };
    let op = open(&script).await;
    let e = within(op.call("die", json!({}))).await.unwrap_err();
    assert_eq!(e.code(), "closed");
    let msg = e.to_string();
    assert!(msg.contains("boom: fake operator failed"), "{msg}");
    assert!(msg.contains("exited"), "{msg}");
}

#[tokio::test]
async fn operator_command_passes_its_arguments() {
    let Some((_dir, script)) = fake() else { return };
    let op = within(
        OperatorCommand::new()
            .binary("python3")
            .args([std::ffi::OsString::from("-I"), script.clone().into()])
            .arg("--extra")
            .client_name("stdio-test")
            .spawn(),
    )
    .await
    .unwrap();
    assert_eq!(op.server_info()["jonggrang"]["args"], json!(["--extra"]));
    op.close().await;
}

#[tokio::test]
async fn a_missing_binary_is_unreachable() {
    let e = OperatorCommand::new()
        .binary("/nonexistent/jonggrang-for-test")
        .spawn()
        .await
        .unwrap_err();
    assert_eq!(e.code(), "unreachable", "{e}");
}

#[tokio::test]
async fn a_startup_failure_is_typed() {
    let Some((_dir, _script)) = fake() else {
        return;
    };
    let child = r#"
import sys
sys.stderr.write("jonggrang: operator: invalid mode `root`\n")
sys.stderr.write('{"jonggrang_error":{"code":"mode","message":"invalid mode `root`","hint":"pass --mode read-only, control or full"}}\n')
sys.exit(84)
"#;
    let mut cmd = Command::new("python3");
    cmd.arg("-I").arg("-c").arg(child);
    let e = within(Operator::stdio(cmd)).await.unwrap_err();
    assert_eq!(e.code(), "mode", "{e}");
    match e {
        jonggrang_sdk::Error::Startup {
            message,
            hint,
            exit_code,
            ..
        } => {
            assert_eq!(message, "invalid mode `root`");
            assert!(hint.contains("--mode"));
            assert_eq!(exit_code, Some(84));
        }
        other => panic!("{other:?}"),
    }
    assert!(jonggrang_sdk::STARTUP_CODES.contains(&("mode", 84)));
}
