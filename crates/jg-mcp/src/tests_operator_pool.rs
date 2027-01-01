//! The concurrent stdio server (`serve_pool`): a pending events_wait does
//! not hold up other calls, notifications/cancelled ends it without a
//! reply, events/subscribe pushes, and pane/subscribe streams a pane as
//! `pane/output` notifications.
use crate::operator::*;
use crate::operator_pane_stream::{Out, PaneConn};
use crate::ToolOut;
use jg_proto::Ledger;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn cfg(projects: Vec<PathBuf>, session: &str) -> OperatorConfig {
    OperatorConfig {
        mode: Mode::Full,
        session: session.into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        webhook: None,
        confirm_timeout: Duration::from_secs(5),
    }
}

fn project(d: &Path) -> PathBuf {
    let root = d.join("p");
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    root
}

fn cli(_: &[String]) -> ToolOut {
    Ok("{}".into())
}

fn empty_candi(m: &str, _: Value) -> Result<Value, String> {
    Ok(match m {
        "workspace.list" => json!({"workspaces": []}),
        "tab.list" => json!({"tabs": []}),
        "pane.list" => json!({"panes": []}),
        _ => json!({}),
    })
}

/// A candi with workspaces w1 and w2, one pane each.
fn two_ws_candi(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "workspace.list" => Ok(json!({"workspaces": [
            {"workspace_id": "w1"}, {"workspace_id": "w2"}]})),
        "pane.list" => {
            let ws = params["workspace_id"].as_str().unwrap_or("").to_string();
            Ok(json!({"panes": [{"pane_id": format!("{ws}:p1"), "workspace_id": ws}]}))
        }
        "tab.list" => Ok(json!({"tabs": []})),
        _ => Ok(json!({})),
    }
}

fn init(caps: Value) -> String {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
           "params": {"protocolVersion": "2025-06-18", "capabilities": caps,
                      "clientInfo": {"name": "t", "version": "0"}}})
    .to_string()
}

fn call(id: u64, tool: &str, args: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
           "params": {"name": tool, "arguments": args}})
    .to_string()
}

fn lines(buf: &Arc<Mutex<Vec<u8>>>) -> Vec<Value> {
    String::from_utf8_lossy(&buf.lock().unwrap())
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn reply(r: &[Value], id: u64) -> Option<&Value> {
    r.iter().find(|m| m["id"] == id)
}

/// Runs `serve_pool` over `feed`'s lines; returns everything written.
fn run_pool<'s>(
    op: Operator<'s>,
    make: &(dyn Fn(ConnState) -> Operator<'s> + Sync),
    feed: impl FnOnce(std::sync::mpsc::Sender<String>, Arc<Mutex<Vec<u8>>>) + Send,
) -> Vec<Value> {
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out: Out = buf.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let b = buf.clone();
        s.spawn(move || feed(tx, b));
        serve_pool(op, &make, 4, &rx, out);
    });
    lines(&buf)
}

#[test]
fn operator_pool_answers_while_events_wait_is_pending_and_cancels_it() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path());
    let c = cfg(vec![p.clone()], "scratch-op-pool");
    let mut op = Operator::new(c.clone(), &cli).with_candi(&empty_candi);
    op.poll = Duration::from_millis(20);
    let make = move |conn: ConnState| {
        let mut w = Operator::with_conn(c.clone(), &cli, conn).with_candi(&empty_candi);
        w.poll = Duration::from_millis(20);
        w
    };
    let proj = p.display().to_string();
    let seen_early = Arc::new(Mutex::new(None));
    let early = seen_early.clone();
    let start = Instant::now();
    let r = run_pool(op, &make, move |tx, buf| {
        tx.send(init(json!({}))).unwrap();
        tx.send(call(
            2,
            "events_wait",
            json!({"project": proj, "timeout": 30}),
        ))
        .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        tx.send(call(3, "team_status", json!({"project": proj})))
            .unwrap();
        // team_status answers while events_wait still waits.
        let t = Instant::now();
        while reply(&lines(&buf), 3).is_none() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let now = lines(&buf);
        *early.lock().unwrap() = Some((reply(&now, 3).is_some(), reply(&now, 2).is_some()));
        tx.send(
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                   "params": {"requestId": 2, "reason": "done"}})
            .to_string(),
        )
        .unwrap();
        tx.send(call(
            4,
            "events_wait",
            json!({"project": proj, "timeout": 1}),
        ))
        .unwrap();
        let t = Instant::now();
        while reply(&lines(&buf), 4).is_none() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    assert_eq!(*seen_early.lock().unwrap(), Some((true, false)), "{r:?}");
    let ts = reply(&r, 3).unwrap();
    assert_eq!(ts["result"]["isError"], false, "{ts}");
    // The cancelled call gets no reply; the later one times out normally.
    assert!(reply(&r, 2).is_none(), "{r:?}");
    let w = reply(&r, 4).unwrap();
    assert_eq!(w["result"]["isError"], false, "{w}");
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn operator_pool_pushes_subscribed_events() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path());
    let c = cfg(vec![p.clone()], "scratch-op-pool");
    let mut op = Operator::new(c.clone(), &cli).with_candi(&empty_candi);
    op.poll = Duration::from_millis(20);
    let make =
        move |conn: ConnState| Operator::with_conn(c.clone(), &cli, conn).with_candi(&empty_candi);
    let proj = p.display().to_string();
    let root = p.clone();
    let r = run_pool(op, &make, move |tx, buf| {
        tx.send(init(json!({"experimental": {"jonggrang/events": {}}})))
            .unwrap();
        tx.send(
            json!({"jsonrpc": "2.0", "id": 2, "method": "events/subscribe",
                   "params": {"subscription": "b", "project": proj, "kinds": ["task"]}})
            .to_string(),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(150));
        let l = jg_core::SqliteLedger::open(&root).unwrap();
        l.emit("task.added", Some("t9"), None, json!({})).unwrap();
        let t = Instant::now();
        while !lines(&buf)
            .iter()
            .any(|m| m["method"] == "notifications/jonggrang/events")
            && t.elapsed() < Duration::from_secs(10)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let caps = &r[0]["result"]["capabilities"]["experimental"];
    assert_eq!(caps["jonggrang/events"]["push"], true, "{}", r[0]);
    assert_eq!(caps["jonggrang/pane"]["stream"], true, "{}", r[0]);
    assert_eq!(reply(&r, 2).unwrap()["result"]["subscription"], "b");
    let n = r
        .iter()
        .find(|m| m["method"] == "notifications/jonggrang/events")
        .unwrap();
    assert_eq!(n["params"]["subscription"], "b");
    assert_eq!(n["params"]["events"][0]["kind"], "task.added", "{n}");
}

#[test]
fn operator_pool_streams_a_pane_as_notifications_and_unsubscribes() {
    let d = tempfile::tempdir().unwrap();
    let p = project(d.path());
    let session = "scratch-op-pool-pane";
    std::fs::write(
        p.join(".jonggrang/runtime.json"),
        json!({"session": session, "workspace": "w1"}).to_string(),
    )
    .unwrap();
    let c = cfg(vec![p.clone()], session);
    let snap = "{\"id\":\"jg_pane_stream\",\"result\":{\"subscribe\":{\"cols\":80,\"rows\":24,\
                \"alternate_screen\":false,\"scrollback\":\"old\",\"screen\":\"$ ls\"}}}\n";
    let stopped = Arc::new(Mutex::new(0u32));
    let opened = Mutex::new(0u32);
    let keep = Mutex::new(vec![]);
    let st = stopped.clone();
    // The first stream ends by itself; the second stays open until stopped.
    let open = |_s: &str, pane: &str, _n: Option<u32>| -> Result<PaneConn, String> {
        assert_eq!(pane, "w1:p1");
        let (a, mut b) = std::os::unix::net::UnixStream::pair().unwrap();
        b.write_all(snap.as_bytes()).unwrap();
        let n = {
            let mut o = opened.lock().unwrap();
            *o += 1;
            *o
        };
        if n == 1 {
            b.write_all(
                b"{\"event\":\"data\",\"b64\":\"aGk=\"}\n{\"event\":\"resize\",\"cols\":100,\"rows\":30}\n{\"event\":\"exit\"}\n",
            )
            .unwrap();
        } else {
            keep.lock().unwrap().push(b);
        }
        let st = st.clone();
        let reader = a.try_clone().unwrap();
        Ok(PaneConn {
            reader: Box::new(std::io::BufReader::new(reader)),
            stop: Box::new(move || {
                *st.lock().unwrap() += 1;
                let _ = a.shutdown(std::net::Shutdown::Both);
            }),
        })
    };
    let mut op = Operator::new(c.clone(), &cli).with_candi(&two_ws_candi);
    op.pane_open = Some(&open);
    let make =
        move |conn: ConnState| Operator::with_conn(c.clone(), &cli, conn).with_candi(&two_ws_candi);
    let sub = |id: u64, pane: &str| {
        json!({"jsonrpc": "2.0", "id": id, "method": "pane/subscribe", "params": {"pane": pane}})
            .to_string()
    };
    let (s2, s3, s4) = (sub(2, "w1:p1"), sub(3, "w1:p1"), sub(4, "w2:p1"));
    let r = run_pool(op, &make, move |tx, buf| {
        tx.send(init(json!({}))).unwrap();
        tx.send(s2).unwrap();
        let t = Instant::now();
        while !lines(&buf).iter().any(|m| m["params"]["kind"] == "exit")
            && t.elapsed() < Duration::from_secs(10)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        tx.send(s3).unwrap();
        tx.send(s4).unwrap();
        let unsub = |id: u64| {
            json!({"jsonrpc": "2.0", "id": id, "method": "pane/unsubscribe",
                   "params": {"stream": "p2"}})
            .to_string()
        };
        tx.send(unsub(5)).unwrap();
        tx.send(unsub(6)).unwrap();
        let t = Instant::now();
        while reply(&lines(&buf), 6).is_none() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let r2 = reply(&r, 2).unwrap();
    assert_eq!(
        r2["result"],
        json!({"stream": "p1", "pane": "w1:p1"}),
        "{r2}"
    );
    let p1: Vec<&Value> = r
        .iter()
        .filter(|m| m["method"] == "pane/output" && m["params"]["stream"] == "p1")
        .collect();
    let kinds: Vec<&str> = p1
        .iter()
        .map(|m| m["params"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["snapshot", "data", "resize", "exit"], "{r:?}");
    assert_eq!(p1[0]["params"]["snapshot"]["screen"], "$ ls");
    assert_eq!(p1[1]["params"]["b64"], "aGk=");
    assert_eq!(
        (
            p1[2]["params"]["cols"].clone(),
            p1[2]["params"]["rows"].clone()
        ),
        (json!(100), json!(30))
    );
    // The reply comes before the stream's first notification.
    let at = |pred: &dyn Fn(&Value) -> bool| r.iter().position(pred).unwrap();
    assert!(at(&|m| m["id"] == 2) < at(&|m| m["params"]["stream"] == "p1"));
    // Second stream: subscribed, then unsubscribed (stopped once); again is an error.
    assert_eq!(reply(&r, 3).unwrap()["result"]["stream"], "p2");
    assert_eq!(reply(&r, 5).unwrap()["result"], json!({}));
    assert_eq!(
        reply(&r, 6).unwrap()["error"]["code"],
        crate::INVALID_PARAMS
    );
    // A pane outside the project's workspace is refused.
    let e = reply(&r, 4).unwrap();
    assert_eq!(e["error"]["code"], crate::INVALID_PARAMS, "{e}");
    assert!(*stopped.lock().unwrap() >= 1);
}
