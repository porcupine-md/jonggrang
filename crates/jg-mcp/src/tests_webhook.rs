//! The push webhook (`webhook.rs`) against a local HTTP listener: the
//! signature, retries, the agent tools (task_block / task_done), the
//! operator's confirm and program-status events, and the config block.
use crate::operator::*;
use crate::operator_confirm::{Ask, Verdict};
use crate::tests::*;
use crate::webhook::*;
use jg_core::SqliteLedger;
use jg_proto::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

const SECRET: &str = "test-secret-0123456789";

/// One received request: headers (lower-case names) and the body.
struct Got {
    headers: std::collections::HashMap<String, String>,
    body: Value,
    raw: String,
}

/// A listener on 127.0.0.1 answering each request with the next status
/// of `statuses` (the last one repeats); requests arrive on the channel.
fn listener(statuses: Vec<u16>) -> (String, mpsc::Receiver<Got>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hook", l.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().enumerate() {
            let Ok(s) = s else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut headers = std::collections::HashMap::new();
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /hook HTTP/1.1"), "{line}");
            loop {
                line.clear();
                r.read_line(&mut line).unwrap();
                let l = line.trim_end();
                if l.is_empty() {
                    break;
                }
                let (k, v) = l.split_once(':').unwrap();
                headers.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
            let len: usize = headers["content-length"].parse().unwrap();
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).unwrap();
            let raw = String::from_utf8(body).unwrap();
            let status = statuses[n.min(statuses.len() - 1)];
            let mut w = s;
            let _ = write!(
                w,
                "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = tx.send(Got {
                headers,
                body: serde_json::from_str(&raw).unwrap(),
                raw,
            });
        }
    });
    (url, rx)
}

fn hook(url: &str) -> WebhookConfig {
    let mut c = WebhookConfig::from_value(Some(&json!({
        "url": url, "secret": SECRET, "timeout": 2, "retries": 2,
    })))
    .unwrap()
    .unwrap();
    c.backoff = Duration::from_millis(10);
    c
}

fn recv(rx: &mpsc::Receiver<Got>) -> Got {
    rx.recv_timeout(Duration::from_secs(10))
        .expect("no webhook request")
}

#[test]
fn delivery_is_signed_and_carries_the_headers() {
    let (url, rx) = listener(vec![204]);
    let (tx, done) = mpsc::channel();
    notify_with(
        &hook(&url),
        "task.blocked",
        json!({"task": {"id": "t1"}}),
        Some(Box::new(move |o| tx.send(o).unwrap())),
    );
    let got = recv(&rx);
    let ts = &got.headers["x-jonggrang-timestamp"];
    assert_eq!(
        got.headers["x-jonggrang-signature"],
        signature(SECRET, ts, &got.raw)
    );
    assert_eq!(got.headers["x-jonggrang-event"], "task.blocked");
    assert_eq!(got.headers["x-jonggrang-delivery"], got.body["id"]);
    assert_eq!(got.headers["content-type"], "application/json");
    assert_eq!(got.body["version"], 1);
    assert_eq!(got.body["event"], "task.blocked");
    assert_eq!(got.body["task"]["id"], "t1");
    assert!(got.body["at_ms"].as_u64().unwrap() > 0);
    assert!(!got.raw.contains(SECRET));
    let o = done.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!((o.attempts, o.status, o.ok()), (1, Some(204), true));
}

#[test]
fn server_errors_are_retried_and_client_errors_are_final() {
    let (url, rx) = listener(vec![500, 503, 200]);
    let o = deliver(&hook(&url), &payload("task.done", json!({})));
    assert_eq!((o.attempts, o.status), (3, Some(200)), "{o:?}");
    for _ in 0..3 {
        recv(&rx);
    }

    let (url, _rx) = listener(vec![400]);
    let o = deliver(&hook(&url), &payload("task.done", json!({})));
    assert_eq!((o.attempts, o.status, o.ok()), (1, Some(400), false));

    // Nothing listens: every attempt fails, the error is kept.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}/", l.local_addr().unwrap());
    drop(l);
    let o = deliver(&hook(&dead), &payload("task.done", json!({})));
    assert_eq!(o.attempts, 3);
    assert!(o.error.is_some() && o.status.is_none(), "{o:?}");
}

#[test]
fn unwanted_events_are_not_sent_and_the_caller_never_waits() {
    let (url, rx) = listener(vec![200]);
    let mut c = hook(&url);
    c.events = vec!["task.done".into()];
    notify_with(&c, "task.blocked", json!({}), None);
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());

    // A listener that never answers: notify_with still returns at once.
    let slow = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", slow.local_addr().unwrap());
    let t = std::time::Instant::now();
    notify_with(&hook(&url), "task.done", json!({}), None);
    assert!(t.elapsed() < Duration::from_millis(500));
    drop(slow);
}

fn ledger() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    l.register_agent(AgentInfo {
        id: "a1".into(),
        name: "w1".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
    for (id, title) in [
        ("t1", "rotate key postgres://app:hunter2hunter2@db"),
        ("t2", "parser"),
    ] {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: title.into(),
            goal: "g".into(),
            role: Role::Worker,
            paths: vec![format!("{id}/**")],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    }
    (d, l)
}

#[test]
fn task_block_and_task_done_notify_with_titles_only() {
    let (url, rx) = listener(vec![200]);
    set_override(Some(Some(hook(&url))));
    let (d, l) = ledger();
    let i = FakeInbox::default();
    let me = ident(Some("w1"), Some(Role::Worker));
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    let (out, err) = call(
        "task_block",
        json!({"reason": "needs the prod token sk-live-abc"}),
        &me,
        &l,
        &i,
    );
    assert!(!err, "{out}");
    let got = recv(&rx);
    assert_eq!(got.body["event"], "task.blocked");
    assert_eq!(got.body["task"]["id"], "t1");
    assert_eq!(got.body["task"]["status"], "blocked");
    assert_eq!(got.body["agent"], "w1");
    assert_eq!(got.body["project"]["root"], d.path().display().to_string());
    // The reason is never sent; the title's secret is redacted.
    assert!(!got.raw.contains("sk-live"), "{}", got.raw);
    assert!(!got.raw.contains("hunter2hunter2"), "{}", got.raw);
    assert!(got.body["task"]["title"]
        .as_str()
        .unwrap()
        .starts_with("rotate key"));

    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t2");
    let (out, err) = call("task_done", json!({"allow_stray": "test"}), &me, &l, &i);
    assert!(!err, "{out}");
    let got = recv(&rx);
    assert_eq!(got.body["event"], "task.done");
    assert_eq!(got.body["task"]["id"], "t2");
    assert_eq!(got.body["task"]["title"], "parser");
    set_override(None);
}

#[test]
fn without_a_webhook_the_tools_send_nothing() {
    set_override(Some(None));
    let (_d, l) = ledger();
    let i = FakeInbox::default();
    let me = ident(Some("w1"), Some(Role::Worker));
    l.next_task("w1").unwrap();
    let (out, err) = call("task_block", json!({"reason": "x"}), &me, &l, &i);
    assert!(!err, "{out}");
    set_override(None);
}

fn op_cfg(mode: Mode, webhook: Option<WebhookConfig>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op".into(),
        projects: vec![],
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        webhook,
        confirm_timeout: Duration::from_secs(30),
    }
}

#[test]
fn a_pending_confirm_notifies_without_the_arguments() {
    let (url, rx) = listener(vec![200]);
    let cli = |_: &[String]| -> crate::ToolOut { Ok(String::new()) };
    let ask = |_: &Ask| Verdict::Denied;
    let op = Operator::new(op_cfg(Mode::Control, Some(hook(&url))), &cli).with_confirmer(&ask);
    assert!(op.confirm("team_down", Some("stops a team")).is_err());
    let got = recv(&rx);
    assert_eq!(got.body["event"], "confirm.pending");
    assert_eq!(got.body["confirm"]["tool"], "team_down");
    assert_eq!(got.body["confirm"]["why"], "stops a team");
    assert_eq!(got.body["confirm"]["secs"], 30);
    assert!(got.body["confirm"]["id"].as_str().unwrap().ends_with("-1"));
    assert!(got.body["confirm"].get("args").is_none());

    // Full mode does not ask, so nothing is sent.
    let op = Operator::new(op_cfg(Mode::Full, Some(hook(&url))), &cli).with_confirmer(&ask);
    assert!(op.confirm("team_down", Some("stops a team")).is_ok());
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn program_blocked_and_error_notify_once_per_change() {
    let (url, rx) = listener(vec![200]);
    let c = hook(&url);
    let ev = |state: &str| {
        json!({"kind": "pane.program_status_changed", "workspace": "w1", "pane": "wh-p9",
               "project": "/tmp/proj",
               "program_status": {"state": state, "source": "osc7501", "app": "build",
                                  "msg": "secret message body"}})
    };
    crate::webhook::program_event(&c, &ev("working"));
    crate::webhook::program_event(&c, &ev("blocked"));
    crate::webhook::program_event(&c, &ev("blocked"));
    let got = recv(&rx);
    assert_eq!(got.body["event"], "program.blocked");
    assert_eq!(got.body["pane"], "wh-p9");
    assert_eq!(got.body["program"]["app"], "build");
    assert_eq!(got.body["project"]["name"], "proj");
    assert!(!got.raw.contains("secret message body"));
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    crate::webhook::program_event(&c, &ev("error"));
    assert_eq!(recv(&rx).body["event"], "program.error");
    // Back to working, then blocked again: a new change.
    crate::webhook::program_event(&c, &ev("working"));
    crate::webhook::program_event(&c, &ev("blocked"));
    assert_eq!(recv(&rx).body["event"], "program.blocked");
}

#[test]
fn operator_config_resolves_the_webhook_block() {
    let flags = OperatorFlags::default();
    let c = OperatorConfig::resolve(Some(&json!({})), &flags, "s").unwrap();
    assert!(c.webhook.is_none());
    let block = json!({"webhook": {"url": "https://example.test/h", "secret": SECRET,
                                    "events": ["confirm.pending"]}});
    let c = OperatorConfig::resolve(Some(&block), &flags, "s").unwrap();
    let w = c.webhook.unwrap();
    assert_eq!(w.url, "https://example.test/h");
    assert_eq!(w.events, ["confirm.pending"]);
    let bad = json!({"webhook": {"url": "https://example.test/h"}});
    let e = OperatorConfig::resolve(Some(&bad), &flags, "s").unwrap_err();
    assert!(e.contains("secret"), "{e}");
}
