//! `link_send` to `name@peer` and peers in `link_list`, on a temp project
//! ledger and a temp peers.json (never the user's).
use super::tests::*;
use super::*;
use crate::tools_peer::TEST_PEERS;
use jg_core::SqliteLedger;
use std::time::Duration;

struct Sandbox {
    _d: tempfile::TempDir,
    ledger: FakeLedger,
    real: SqliteLedger,
}

/// A project root with a real ledger (the outbox) next to the fake one the
/// server reads agents from, and a peers.json holding `lab` (active) and
/// `gone` (revoked us).
fn sandbox() -> Sandbox {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let peers = d.path().join("peers.json");
    std::fs::write(
        &peers,
        r#"{"peers":[
          {"id":"aaaa1111bbbb","name":"lab","granted":"read-only","received":"read-only","added":1,"projects":["proj"]},
          {"id":"cccc2222dddd","name":"gone","granted":"read-only","received":"read-only","added":1,"revoked_by_peer":true}]}"#,
    )
    .unwrap();
    TEST_PEERS.with(|t| *t.borrow_mut() = Some((peers, Duration::ZERO)));
    let mut ledger = running_for("worker-1");
    ledger.root = root.clone();
    let real = SqliteLedger::open(&root).unwrap();
    Sandbox {
        _d: d,
        ledger,
        real,
    }
}

#[test]
fn send_to_peer_queues_in_the_ledger() {
    let s = sandbox();
    let i = FakeInbox::default();
    let (t, err) = call(
        "link_send",
        json!({"to": "lead@lab", "message": "need the schema"}),
        &worker(),
        &s.ledger,
        &i,
    );
    assert!(!err, "{t}");
    assert!(t.starts_with("queued for lab (offline): message "), "{t}");
    assert!(t.contains("lead@lab"), "{t}");
    let rows = s.real.peer_pending("aaaa1111bbbb").unwrap();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!(
        (
            r.sender.as_str(),
            r.recipient.as_str(),
            r.project.as_str(),
            r.body.as_str()
        ),
        ("worker-1", "lead", "", "need the schema")
    );
    // Nothing went into the local link bus.
    assert!(i.msgs.borrow().is_empty());
    // With a project and to everyone there; by id prefix.
    let (t, err) = call(
        "link_send",
        json!({"to": "*@aaaa1111/api", "message": "hello all"}),
        &worker(),
        &s.ledger,
        &i,
    );
    assert!(!err, "{t}");
    let rows = s.real.peer_pending("aaaa1111bbbb").unwrap();
    assert_eq!(
        (rows[1].recipient.as_str(), rows[1].project.as_str()),
        ("*", "api")
    );
}

#[test]
fn bad_addresses_and_peers_are_refused_before_queueing() {
    let s = sandbox();
    let i = FakeInbox::default();
    for (to, want) in [
        ("lead@nobody", "unknown peer"),
        ("lead@gone", "expired or revoked"),
        ("lead@lab/../x", "bad"),
        ("lead@", "bad peer"),
        ("a b@lab", "bad agent"),
    ] {
        let (t, err) = call(
            "link_send",
            json!({"to": to, "message": "x"}),
            &worker(),
            &s.ledger,
            &i,
        );
        assert!(err, "{to}: {t}");
        assert!(t.contains(want), "{to}: {t}");
    }
    let big = "x".repeat(64 * 1024 + 1);
    let (t, err) = call(
        "link_send",
        json!({"to": "lead@lab", "message": big}),
        &worker(),
        &s.ledger,
        &i,
    );
    assert!(err && t.contains("64 KiB"), "{t}");
    assert!(s.real.peer_waiting().unwrap().is_empty());
}

#[test]
fn delivered_and_refused_answers() {
    let s = sandbox();
    TEST_PEERS.with(|t| {
        let mut t = t.borrow_mut();
        let (p, _) = t.clone().unwrap();
        *t = Some((p, Duration::from_secs(5)));
    });
    // A fake daemon settles whatever is queued.
    let root = s.ledger.root.clone();
    let settle = |status: &'static str| {
        let root = root.clone();
        std::thread::spawn(move || {
            let l = SqliteLedger::open(&root).unwrap();
            for _ in 0..200 {
                if let Some(r) = l.peer_pending("aaaa1111bbbb").unwrap().first() {
                    l.peer_settle("aaaa1111bbbb", &r.id, status).unwrap();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    };
    let i = FakeInbox::default();
    let h = settle("delivered");
    let (t, _) = call(
        "link_send",
        json!({"to": "lead@lab", "message": "hi"}),
        &worker(),
        &s.ledger,
        &i,
    );
    h.join().unwrap();
    assert!(t.starts_with("delivered to lead@lab"), "{t}");
    let h = settle("unknown_agent");
    let (t, _) = call(
        "link_send",
        json!({"to": "ghost@lab", "message": "hi"}),
        &worker(),
        &s.ledger,
        &i,
    );
    h.join().unwrap();
    assert!(t.starts_with("refused by lab: unknown_agent"), "{t}");
}

#[test]
fn link_list_shows_peers_with_counts_not_their_agents() {
    let s = sandbox();
    let i = FakeInbox::default();
    for to in ["lead@lab", "x@lab"] {
        call(
            "link_send",
            json!({"to": to, "message": "m"}),
            &worker(),
            &s.ledger,
            &i,
        );
    }
    let first = s.real.peer_pending("aaaa1111bbbb").unwrap()[0].id.clone();
    s.real
        .peer_settle("aaaa1111bbbb", &first, "delivered")
        .unwrap();
    let (t, err) = call("link_list", json!({}), &worker(), &s.ledger, &i);
    assert!(!err, "{t}");
    let v: Value = serde_json::from_str(&t).unwrap();
    let rows = v.as_array().unwrap();
    let lab = rows
        .iter()
        .find(|r| r["peer"] == "lab")
        .expect("lab listed");
    assert_eq!(
        (&lab["queued"], &lab["delivered"], &lab["agents"]),
        (&json!(1), &json!(1), &json!("not shared"))
    );
    assert_eq!(lab["status"], "paired");
    let gone = rows.iter().find(|r| r["peer"] == "gone").unwrap();
    assert_eq!(gone["status"], "expired or revoked");
}

/// A peer that shares its agents (`received_agents` in peers.json): its
/// agents come as `<agent>@peer` rows, read over the tunnel daemon's
/// `peer_board` (a fake daemon here); no daemon: why not.
#[test]
fn link_list_shows_a_sharing_peers_agents() {
    use std::io::{BufRead, BufReader, Write};
    let s = sandbox();
    let dir = s._d.path().to_path_buf();
    std::fs::write(
        dir.join("peers.json"),
        r#"{"peers":[
          {"id":"aaaa1111bbbb","name":"lab","granted":"read-only","received":"read-only","added":1,"projects":["proj"],"received_agents":true}]}"#,
    )
    .unwrap();
    let i = FakeInbox::default();
    let lab = |t: &str| -> Value {
        let v: Value = serde_json::from_str(t).unwrap();
        v.as_array()
            .unwrap()
            .iter()
            .find(|r| r["peer"] == "lab")
            .cloned()
            .unwrap()
    };
    let (t, _) = call("link_list", json!({}), &worker(), &s.ledger, &i);
    assert_eq!(
        lab(&t)["agents"],
        "unavailable: the tunnel daemon is not running here"
    );

    let listener = std::os::unix::net::UnixListener::bind(dir.join("ctl.sock")).unwrap();
    let daemon = std::thread::spawn(move || {
        let (c, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(c.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        let req: Value = serde_json::from_str(&line).unwrap();
        let answer = json!({"board": {"boards": [{"project": "api", "agents_shared": true,
            "agents": [{"name": "worker-1", "role": "worker", "status": "working", "task": "t3"},
                       {"name": "lead", "role": "lead", "status": "idle", "task": null}]}]}});
        (&c).write_all(format!("{answer}\n").as_bytes()).unwrap();
        req
    });
    let (t, err) = call("link_list", json!({}), &worker(), &s.ledger, &i);
    assert!(!err, "{t}");
    let req = daemon.join().unwrap();
    assert_eq!(
        (&req["op"], &req["peer"], &req["project"]),
        (&json!("peer_board"), &json!("aaaa1111bbbb"), &json!(""))
    );
    assert_eq!(
        lab(&t)["agents"],
        json!([
            {"name": "worker-1", "address": "worker-1@lab", "project": "api",
             "role": "worker", "status": "working", "task": "t3"},
            {"name": "lead", "address": "lead@lab", "project": "api",
             "role": "lead", "status": "idle", "task": null},
        ])
    );
}

#[test]
fn task_add_to_a_peer_board_needs_control_and_makes_a_proxy() {
    let s = sandbox();
    let i = FakeInbox::default();
    let lead = ident(Some("worker-1"), Some(Role::Lead));
    let add = json!({"id": "users-schema", "board": "@lab", "title": "schema",
                     "goal": "add /v2/users", "paths": ["api/**"], "accept": "cargo test"});
    // lab gave us read-only: refused, nothing queued.
    let (t, err) = call("task_add", add.clone(), &lead, &s.ledger, &i);
    assert!(err && t.contains("needs mode control"), "{t}");
    assert!(s.real.peer_pending("aaaa1111bbbb").unwrap().is_empty());
    // A worker may not delegate either.
    let (t, err) = call("task_add", add.clone(), &worker(), &s.ledger, &i);
    assert!(err && t.contains("only the lead"), "{t}");

    let peers = s._d.path().join("peers.json");
    let text = std::fs::read_to_string(&peers).unwrap().replacen(
        r#""received":"read-only""#,
        r#""received":"control""#,
        1,
    );
    std::fs::write(&peers, text).unwrap();
    let (t, err) = call("task_add", add, &lead, &s.ledger, &i);
    assert!(!err, "{t}");
    assert!(t.contains("users-schema@lab"), "{t}");
    let rows = s.real.peer_pending("aaaa1111bbbb").unwrap();
    assert_eq!((rows.len(), rows[0].kind.as_str()), (1, "task_offer"));
    assert!(rows[0].body.contains("cargo test"));

    let (t, err) = call(
        "task_get",
        json!({"id": "users-schema@lab"}),
        &lead,
        &s.ledger,
        &i,
    );
    assert!(!err, "{t}");
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(
        (v["status"].as_str(), v["remote_status"].as_str()),
        (Some("queued"), Some("offered"))
    );
    let (t, err) = call("task_get", json!({"id": "nope@lab"}), &lead, &s.ledger, &i);
    assert!(err && t.contains("no peer task"), "{t}");
    // Bad boards.
    for b in ["lab", "@nobody", "@gone"] {
        let (t, err) = call(
            "task_add",
            json!({"id": "x", "board": b, "title": "x"}),
            &lead,
            &s.ledger,
            &i,
        );
        assert!(err, "{b}: {t}");
    }
}
