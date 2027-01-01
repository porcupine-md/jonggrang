use super::*;
use crate::daemon::{CLOSE_MODE_CHANGED, CLOSE_REVOKED};
use crate::store::Device;
use tokio::task::JoinHandle;

fn row(id: &str, name: &str, granted: PeerMode) -> Peer {
    Peer {
        id: id.into(),
        name: name.into(),
        iroh: None,
        lite: vec![],
        transport: None,
        granted,
        received: PeerMode::ReadOnly,
        projects: vec!["api".into()],
        added: now(),
        expires: None,
        revoked_by_peer: false,
        received_projects: None,
        agents: false,
        received_agents: false,
    }
}

fn msg(to: &str, project: &str, body: &str) -> Envelope {
    Envelope {
        id: String::new(),
        seq: 0,
        kind: "msg".into(),
        from: "worker-2".into(),
        to: to.into(),
        project: project.into(),
        at: 0,
        body: body.into(),
    }
}

#[derive(Default)]
struct RecInbox {
    got: Mutex<Vec<Envelope>>,
}

impl Inbox for RecInbox {
    fn deliver(&self, _peer: &Peer, env: &Envelope) -> AckStatus {
        if env.to == "ghost" {
            return AckStatus::UnknownAgent;
        }
        self.got.lock().unwrap().push(env.clone());
        AckStatus::Delivered
    }

    fn board(&self, _peer: &Peer, project: &str) -> Result<serde_json::Value, String> {
        Ok(serde_json::json!({
            "tasks": [{"id": "t1", "title": project, "status": "running",
                       "assignee": "worker-1", "goal": "secret"}],
            "leases": [{"glob": "src/**"}],
            "agents": [{"name": "worker-1", "role": "worker", "status": "working",
                        "task": "t1", "pane": "secret pane output", "context": 0.5}],
        }))
    }
}

/// One server in a test: its id, its row for the other side, its queues.
struct Side {
    id: String,
    other: Peer,
    outbox: Arc<MemOutbox>,
    inbox: Arc<RecInbox>,
    state: Arc<PeerState>,
    v: u32,
    /// Hello features (`None`: this build's).
    features: Option<Vec<String>>,
    /// Sends no grant in its hello (an older peer).
    old_hello: bool,
    /// Grants the other side told this one about ([`LinkCtx::on_grant`]).
    grants: Arc<Mutex<Vec<Grant>>>,
}

impl Side {
    fn new(id: &str, other: Peer) -> Side {
        Side {
            id: id.into(),
            other,
            outbox: Arc::new(MemOutbox::default()),
            inbox: Arc::new(RecInbox::default()),
            state: PeerState::new(),
            v: PEER_VERSION,
            features: None,
            old_hello: false,
            grants: Arc::default(),
        }
    }

    fn ctx(&self, close: watch::Receiver<Option<(u32, String)>>) -> LinkCtx {
        let mut local = Hello::local(&self.id, "me");
        if !self.old_hello {
            local = local.with_grant(Grant::of(&self.other));
        }
        local.v = self.v;
        if let Some(f) = &self.features {
            local.features = f.clone();
        }
        LinkCtx {
            local,
            peer: self.other.clone(),
            outbox: self.outbox.clone(),
            inbox: self.inbox.clone(),
            state: self.state.clone(),
            wake: self.outbox.wake.clone(),
            close,
            log: None,
            on_grant: Some({
                let g = self.grants.clone();
                Arc::new(move |_: &Peer, x: &Grant| g.lock().unwrap().push(x.clone()))
            }),
        }
    }
}

type Closer = watch::Sender<Option<(u32, String)>>;
type End = JoinHandle<Result<LinkEnd>>;

/// Links `a` and `b` over an in-memory stream.
fn link(a: &Side, b: &Side) -> (Closer, End, Closer, End) {
    let (x, y) = tokio::io::duplex(1 << 20);
    let (xr, xw) = tokio::io::split(x);
    let (yr, yw) = tokio::io::split(y);
    let (ca, ra) = watch::channel(None);
    let (cb, rb) = watch::channel(None);
    let ea = tokio::spawn(run_link(xr, xw, a.ctx(ra)));
    let eb = tokio::spawn(run_link(yr, yw, b.ctx(rb)));
    (ca, ea, cb, eb)
}

fn pair() -> (Side, Side) {
    let a = Side::new("host-a", row("host-b", "b", PeerMode::ReadOnly));
    let b = Side::new("host-b", row("host-a", "a", PeerMode::ReadOnly));
    (a, b)
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

fn statuses(o: &MemOutbox) -> Vec<String> {
    o.log.lock().unwrap().iter().map(|x| x.2.clone()).collect()
}

#[tokio::test]
async fn send_ack_in_order_both_ways() {
    let (a, b) = pair();
    for i in 0..5 {
        a.outbox
            .push("host-b", msg("lead", "api", &format!("m{i}")))
            .unwrap();
    }
    let (ca, ea, _cb, eb) = link(&a, &b);
    until("5 delivered", || b.inbox.got.lock().unwrap().len() == 5).await;
    // And the other way, queued while the link is up.
    b.outbox.push("host-a", msg("lead", "api", "back")).unwrap();
    until("reply delivered", || a.inbox.got.lock().unwrap().len() == 1).await;
    until("acks", || a.outbox.unacked("host-b").is_empty()).await;
    let got: Vec<(u64, String)> = b
        .inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .map(|e| (e.seq, e.body.clone()))
        .collect();
    assert_eq!(
        got,
        (0..5)
            .map(|i| (i as u64 + 1, format!("m{i}")))
            .collect::<Vec<_>>()
    );
    assert_eq!(statuses(&a.outbox), vec!["delivered"; 5]);
    assert_eq!(a.inbox.got.lock().unwrap()[0].from, "worker-2");
    let ids: std::collections::HashSet<_> = b
        .inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(ids.len(), 5);
    ca.send(Some((crate::daemon::CLOSE_DONE, "bye".into())))
        .unwrap();
    assert!(matches!(ea.await.unwrap().unwrap(), LinkEnd::Closed(0, _)));
    assert!(matches!(
        eb.await.unwrap().unwrap(),
        LinkEnd::PeerClosed(0, _)
    ));
}

#[tokio::test]
async fn refusals_are_final_acks() {
    let (a, b) = pair();
    a.outbox.push("host-b", msg("ghost", "api", "x")).unwrap();
    a.outbox.push("host-b", msg("lead", "other", "x")).unwrap();
    a.outbox.push("host-b", msg("lead", "../api", "x")).unwrap();
    let mut offer = msg("lead", "api", "do it");
    offer.kind = "task_offer".into();
    a.outbox.push("host-b", offer).unwrap();
    a.outbox.push("host-b", msg("lead", "api", "fine")).unwrap();
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("5 acks", || statuses(&a.outbox).len() == 5).await;
    assert_eq!(
        statuses(&a.outbox),
        [
            "unknown_agent",
            "out_of_scope",
            "out_of_scope",
            "mode",
            "delivered"
        ]
    );
    assert!(a.outbox.unacked("host-b").is_empty(), "refusals are final");
    assert_eq!(b.inbox.got.lock().unwrap().len(), 1);
    // The sender refuses an oversized body before it is queued.
    let big = "x".repeat(MAX_BODY + 1);
    assert!(a.outbox.push("host-b", msg("lead", "api", &big)).is_err());
}

#[tokio::test]
async fn task_replies_name_our_project_and_skip_the_scope() {
    // b's scope for a is only `api`; a's replies about b's offer name b's
    // own project `web`, and still arrive. A plain message there does not.
    let (a, b) = pair();
    let mut reply = msg("lead", "web", r#"{"id":"t1","local":"t1"}"#);
    reply.kind = "task_accept".into();
    a.outbox.push("host-b", reply).unwrap();
    a.outbox.push("host-b", msg("lead", "web", "x")).unwrap();
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("2 acks", || statuses(&a.outbox).len() == 2).await;
    assert_eq!(statuses(&a.outbox), ["delivered", "out_of_scope"]);
    assert!(is_task_reply("task_result") && !is_task_reply("task_offer"));
}

fn env(id: &str, seq: u64, body: &str) -> Envelope {
    Envelope {
        id: id.into(),
        seq,
        at: now(),
        ..msg("lead", "api", body)
    }
}

#[test]
fn receive_orders_dedupes_and_caps() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::ReadOnly);
    let ack = |acks: Vec<(Ack, usize)>| -> Vec<(u64, AckStatus)> {
        acks.into_iter().map(|(a, _)| (a.seq, a.status)).collect()
    };
    assert_eq!(
        ack(st.receive(&p, &inbox, env("i1", 1, "1"))),
        [(1, AckStatus::Delivered)]
    );
    // Ahead of a gap: held, no ack yet.
    assert!(st.receive(&p, &inbox, env("i3", 3, "3")).is_empty());
    assert_eq!(
        ack(st.receive(&p, &inbox, env("i2", 2, "2"))),
        [(2, AckStatus::Delivered), (3, AckStatus::Delivered)]
    );
    // A resend after a lost ack: acked again, delivered once.
    assert_eq!(
        ack(st.receive(&p, &inbox, env("i2", 2, "2"))),
        [(2, AckStatus::Delivered)]
    );
    let bodies: Vec<String> = inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.body.clone())
        .collect();
    assert_eq!(bodies, ["1", "2", "3"]);
    // Too large, checked on the way in too.
    let big = "x".repeat(MAX_BODY + 1);
    assert_eq!(
        ack(st.receive(&p, &inbox, env("i4", 4, &big))),
        [(4, AckStatus::TooLarge)]
    );
}

#[test]
fn rate_limits_per_peer() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::Control);
    let mut last = None;
    for i in 1..=(MSGS_PER_MIN as u64 + 1) {
        last = st.receive(&p, &inbox, env(&format!("m{i}"), i, "x")).pop();
    }
    assert_eq!(last.unwrap().0.status, AckStatus::RateLimited);
    assert_eq!(inbox.got.lock().unwrap().len(), MSGS_PER_MIN);
    // Task offers have their own hourly budget.
    let st = PeerState::new();
    let mut statuses = Vec::new();
    for i in 1..=(OFFERS_PER_HOUR as u64 + 1) {
        let mut e = env(&format!("o{i}"), i, "x");
        e.kind = "task_offer".into();
        statuses.push(st.receive(&p, &inbox, e).pop().unwrap().0.status);
    }
    assert_eq!(statuses.last(), Some(&AckStatus::RateLimited));
    assert!(statuses[..OFFERS_PER_HOUR]
        .iter()
        .all(|s| *s == AckStatus::Delivered));
}

#[test]
fn board_gets_are_rate_limited_per_peer() {
    let st = PeerState::new();
    let t0 = Instant::now();
    for _ in 0..BOARD_GETS_PER_MIN {
        assert!(st.board_get_allowed(t0));
    }
    assert!(!st.board_get_allowed(t0), "one past the minute's budget");
    // A refused read does not count: the window still frees a minute on.
    let later = t0 + Duration::from_secs(61);
    assert!(st.board_get_allowed(later));
    // Board reads do not eat the message budget, nor messages theirs.
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::Control);
    let got = st.receive_at(&p, &inbox, env("m1", 1, "x"), later);
    assert_eq!(got[0].0.status, AckStatus::Delivered);
    // Another peer has its own window.
    assert!(PeerState::new().board_get_allowed(t0));
}

#[test]
fn board_view_redacts_and_cuts_titles() {
    // A credential URL, put together here so no secret shape sits in the source.
    let secret = ["postgres:", "//u:", "hunter2", "@db/x"].concat();
    let full = serde_json::json!({
        "tasks": [
            {"id": "t1", "title": format!("rotate {secret}"), "status": "queued",
             "deps": [], "goal": "never leaves", "paths": ["src/**"]},
            {"id": "t2", "title": "x".repeat(BOARD_TITLE_MAX + 50), "status": "done",
             "deps": ["t1"], "extra": "dropped"},
        ],
        "approvals": [{"id": "t3", "title": format!("check {secret}"),
                       "lanes": [{"lane": "code", "note": secret.clone()}]}],
    });
    let v = board_view(&full, "api", false);
    let text = v.to_string();
    assert!(!text.contains("hunter2"), "{text}");
    assert!(text.contains("<REDACTED>"), "{text}");
    assert!(!text.contains("never leaves") && !text.contains("src/**"));
    assert!(!text.contains("dropped"), "unknown fields do not leave");
    assert_eq!(v["approvals"][0]["lanes"][0]["lane"], "code");
    let long = v["tasks"][1]["title"].as_str().unwrap();
    assert_eq!(
        long.chars().count(),
        BOARD_TITLE_MAX + 1,
        "cut, with an ellipsis"
    );
    assert_eq!(v["tasks"][1]["deps"], serde_json::json!(["t1"]));
    assert_eq!(v["counts"]["queued"], 1);
}

#[test]
fn hourly_message_limit_fires() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::ReadOnly);
    let t0 = Instant::now();
    // 50 a minute stays under 60/min; the 1001st within the hour is refused.
    let mut statuses = Vec::new();
    for i in 0..(MSGS_PER_HOUR as u64 + 1) {
        let at = t0 + Duration::from_secs(i / 50 * 60);
        let e = env(&format!("h{i}"), i + 1, "x");
        statuses.push(st.receive_at(&p, &inbox, e, at).pop().unwrap().0.status);
    }
    assert!(statuses[..MSGS_PER_HOUR]
        .iter()
        .all(|s| *s == AckStatus::Delivered));
    assert_eq!(statuses[MSGS_PER_HOUR], AckStatus::RateLimited);
    // An hour after the first ones, there is budget again.
    let later = t0 + Duration::from_secs(3600 + 1200);
    let e = env("late", MSGS_PER_HOUR as u64 + 2, "x");
    assert_eq!(
        st.receive_at(&p, &inbox, e, later).pop().unwrap().0.status,
        AckStatus::Delivered
    );
}

#[test]
fn sender_seq_reset_is_resynced_and_acked() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::ReadOnly);
    for i in 1..=5 {
        st.receive(&p, &inbox, env(&format!("r{i}"), i, "old"));
    }
    // Something held ahead of a gap in the old run is dropped by a reset.
    assert!(st.receive(&p, &inbox, env("r7", 7, "held")).is_empty());
    // The sender lost its seq state and starts again at 1 with new ids.
    let acks = st.receive(&p, &inbox, env("n1", 1, "new1"));
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0].0.status, AckStatus::Delivered);
    let acks = st.receive(&p, &inbox, env("n2", 2, "new2"));
    assert_eq!(acks[0].0.status, AckStatus::Delivered);
    let bodies: Vec<String> = inbox
        .got
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.body.clone())
        .collect();
    assert_eq!(bodies.last().map(String::as_str), Some("new2"));
    assert!(!bodies.iter().any(|b| b == "held"));
}

#[test]
fn duplicate_filling_gap_drains_held() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::ReadOnly);
    st.receive(&p, &inbox, env("d1", 1, "1"));
    st.receive(&p, &inbox, env("d2", 2, "2"));
    // A sender reset puts the receive position back to 1 ...
    st.receive(&p, &inbox, env("e1", 1, "e1"));
    // ... e3 waits for seq 2 ...
    assert!(st.receive(&p, &inbox, env("e3", 3, "e3")).is_empty());
    // ... and a resend of the already-seen d2 at seq 2 fills that gap.
    let acks = st.receive(&p, &inbox, env("d2", 2, "2"));
    let seqs: Vec<u64> = acks.iter().map(|(a, _)| a.seq).collect();
    assert_eq!(seqs, [2, 3], "the dup's ack, then the held e3 delivered");
    assert_eq!(acks[1].0.status, AckStatus::Delivered);
}

#[tokio::test]
async fn reconnect_resends_unacked() {
    let (a, b) = pair();
    for i in 0..3 {
        a.outbox
            .push("host-b", msg("lead", "api", &format!("m{i}")))
            .unwrap();
    }
    // A first link to a side that reads but never acks, then drops.
    {
        let (x, y) = tokio::io::duplex(1 << 20);
        let (xr, xw) = tokio::io::split(x);
        let (_c, r) = watch::channel(None);
        let ea = tokio::spawn(run_link(xr, xw, a.ctx(r)));
        let (yr, mut yw) = tokio::io::split(y);
        let mut yr = BufReader::new(yr);
        let mut hello = serde_json::to_vec(&Hello::local("host-b", "b")).unwrap();
        hello.push(b'\n');
        yw.write_all(&hello).await.unwrap();
        let mut seen = 0;
        while seen < 4 {
            read_line(&mut yr, MAX_PEER_LINE).await.unwrap().unwrap();
            seen += 1; // the hello and three envelopes
        }
        drop(yr);
        drop(yw);
        assert!(matches!(ea.await.unwrap().unwrap(), LinkEnd::Lost(_)));
    }
    assert_eq!(a.outbox.unacked("host-b").len(), 3, "nothing acked yet");
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("resent and acked", || a.outbox.unacked("host-b").is_empty()).await;
    let seqs: Vec<u64> = b.inbox.got.lock().unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 2, 3]);
}

/// Seqs given out and then gone from the outbox (a project root dropped
/// from the sender's served roots) must not block later seqs: the link
/// with the gap ends once all before it is acked, and the next link's
/// first envelope rebases the receiver.
#[tokio::test]
async fn a_seq_gone_from_the_outbox_does_not_block_later_ones() {
    let (a, b) = pair();
    a.outbox.push("host-b", msg("lead", "api", "m1")).unwrap();
    let (_ca, ea, _cb, eb) = link(&a, &b);
    until("m1 acked", || a.outbox.unacked("host-b").is_empty()).await;
    // Seqs 2 and 3 were numbered in a project that left the roots.
    a.outbox.queues.lock().unwrap().get_mut("host-b").unwrap().0 += 2;
    let m4 = a.outbox.push("host-b", msg("lead", "api", "m4")).unwrap();
    assert_eq!(m4.seq, 4);
    let end = ea.await.unwrap().unwrap();
    assert!(
        matches!(&end, LinkEnd::Lost(w) if w.contains("seq 2")),
        "{end:?}"
    );
    let _ = eb.await;
    // The redial: delivered at once, not held behind 2 and 3.
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("m4 acked", || a.outbox.unacked("host-b").is_empty()).await;
    let seqs: Vec<u64> = b.inbox.got.lock().unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 4]);
}

#[test]
fn the_first_envelope_of_a_link_rebases_the_receiver() {
    let st = PeerState::new();
    let inbox = RecInbox::default();
    let p = row("host-a", "a", PeerMode::ReadOnly);
    st.link_up(&[]);
    st.receive(&p, &inbox, env("f1", 1, "1"));
    // Same link: a gap holds.
    assert!(st.receive(&p, &inbox, env("f3", 3, "3")).is_empty());
    // A new link starts at 5 (2 to 4 are settled or gone at the sender).
    st.link_up(&[]);
    let acks = st.receive(&p, &inbox, env("f5", 5, "5"));
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0].0.status, AckStatus::Delivered);
    // The held 3 is gone; 6 follows in order.
    assert_eq!(st.receive(&p, &inbox, env("f6", 6, "6")).len(), 1);
    let got: Vec<u64> = inbox.got.lock().unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(got, [1, 5, 6]);
}

#[tokio::test]
async fn in_flight_is_capped() {
    let (a, _b) = pair();
    for i in 0..(MAX_IN_FLIGHT + 10) {
        a.outbox
            .push("host-b", msg("lead", "api", &i.to_string()))
            .unwrap();
    }
    let (x, y) = tokio::io::duplex(1 << 22);
    let (xr, xw) = tokio::io::split(x);
    let (_c, r) = watch::channel(None);
    let _ea = tokio::spawn(run_link(xr, xw, a.ctx(r)));
    let (yr, mut yw) = tokio::io::split(y);
    let mut yr = BufReader::new(yr);
    let mut hello = serde_json::to_vec(&Hello::local("host-b", "b")).unwrap();
    hello.push(b'\n');
    yw.write_all(&hello).await.unwrap();
    read_line(&mut yr, 4096).await.unwrap().unwrap();
    let mut first = Vec::new();
    for _ in 0..MAX_IN_FLIGHT {
        let l = read_line(&mut yr, MAX_PEER_LINE).await.unwrap().unwrap();
        let Line::Envelope(e) = Line::decode(&l).unwrap() else {
            panic!()
        };
        first.push(e);
    }
    let more = tokio::time::timeout(
        Duration::from_millis(200),
        read_line(&mut yr, MAX_PEER_LINE),
    )
    .await;
    assert!(more.is_err(), "no 65th envelope before an ack");
    let ack = Line::Ack(Ack {
        id: first[0].id.clone(),
        seq: first[0].seq,
        status: AckStatus::Delivered,
    });
    yw.write_all(&ack.encode()).await.unwrap();
    let l = read_line(&mut yr, MAX_PEER_LINE).await.unwrap().unwrap();
    let Line::Envelope(e) = Line::decode(&l).unwrap() else {
        panic!()
    };
    assert_eq!(e.seq, MAX_IN_FLIGHT as u64 + 1);
}

#[tokio::test]
async fn revoke_closes_the_link_and_the_peer_stops() {
    let (a, b) = pair();
    let (ca, ea, _cb, eb) = link(&a, &b);
    // B has something queued for A that will never go.
    b.outbox.push("host-a", msg("lead", "api", "late")).unwrap();
    until("delivered", || a.inbox.got.lock().unwrap().len() == 1).await;
    ca.send(Some((CLOSE_REVOKED, "removed by a".into())))
        .unwrap();
    assert_eq!(
        ea.await.unwrap().unwrap(),
        LinkEnd::Closed(CLOSE_REVOKED, "removed by a".into())
    );
    assert_eq!(
        eb.await.unwrap().unwrap(),
        LinkEnd::Revoked("removed by a".into())
    );
}

#[tokio::test]
async fn newer_protocol_is_refused_cleanly() {
    let (a, mut b) = pair();
    b.v = 2;
    let (_ca, ea, _cb, eb) = link(&a, &b);
    let e = ea.await.unwrap().unwrap_err().to_string();
    assert!(e.contains("upgrade jonggrang here"), "{e}");
    let e = eb.await.unwrap().unwrap_err().to_string();
    assert!(e.contains("upgrade jonggrang on the peer"), "{e}");
}

#[test]
fn hello_negotiation() {
    let local = Hello::local("a", "a");
    let mut remote = Hello::local("b", "b");
    remote.features = vec!["msg".into(), "task".into(), "board".into(), "x".into()];
    assert_eq!(
        negotiate(&local, &remote, "b").unwrap(),
        ["msg", "task", "board"]
    );
    remote.features = vec!["msg".into()];
    assert_eq!(negotiate(&local, &remote, "b").unwrap(), ["msg"]);
    assert!(negotiate(&local, &remote, "c")
        .unwrap_err()
        .contains("not the key"));
    let line = serde_json::to_string(&local).unwrap();
    assert!(
        line.starts_with(r#"{"v":1,"host":"a","name":"a","version":""#),
        "{line}"
    );
}

#[test]
fn lines_round_trip() {
    let e = env("01J", 42, "hi");
    let enc = Line::Envelope(e.clone()).encode();
    let text = String::from_utf8(enc.clone()).unwrap();
    assert!(text.contains(r#""type":"msg""#) && text.ends_with('\n'));
    assert_eq!(
        Line::decode(enc.trim_ascii_end()).unwrap(),
        Line::Envelope(e)
    );
    let a = Line::Ack(Ack {
        id: "01J".into(),
        seq: 42,
        status: AckStatus::OutOfScope,
    });
    let text = String::from_utf8(a.encode()).unwrap();
    assert!(text.contains(r#""type":"ack""#) && text.contains(r#""status":"out_of_scope""#));
    assert_eq!(Line::decode(text.trim().as_bytes()).unwrap(), a);
    let b = Line::Bye(Bye {
        code: CLOSE_REVOKED,
        reason: "revoked".into(),
    });
    assert_eq!(Line::decode(b.encode().trim_ascii_end()).unwrap(), b);
    assert!(Line::decode(b"{}").is_err());
}

#[test]
fn ulids_look_right() {
    let a = new_ulid();
    let b = new_ulid();
    assert_eq!(a.len(), 26);
    assert_ne!(a, b);
    assert!(a
        .bytes()
        .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()));
    assert!(!a.contains(['I', 'L', 'O', 'U']));
}

#[test]
fn store_round_trip_private() {
    let dir = tempfile::tempdir().unwrap();
    let td = TunnelDir::new(dir.path().join("tunnel"));
    td.ensure().unwrap();
    let path = peers_path(&td);
    assert!(PeerStore::load(&path).unwrap().peers.is_empty());
    PeerStore::update(&path, |s| {
        s.upsert(row("abcdef0123", "b", PeerMode::Control))?;
        s.upsert(row("123456789a", "c", PeerMode::ReadOnly))
    })
    .unwrap();
    let s = PeerStore::load(&path).unwrap();
    assert_eq!(s.find("b").unwrap().granted, PeerMode::Control);
    assert_eq!(s.find("abcdef").unwrap().name, "b");
    assert!(s.find("zzz").is_err());
    let mut s2 = s.clone();
    assert!(
        s2.upsert(row("ffff", "b", PeerMode::ReadOnly)).is_err(),
        "name taken"
    );
    assert!(s2.remove("abcdef0123").is_some());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""granted": "control""#), "{text}");
    assert!(!text.contains("revoked_by_peer"));
    assert_eq!(clean_peer_name(" Box-1 ").unwrap(), "box-1");
    assert!(clean_peer_name("a b").is_err() && clean_peer_name("").is_err());
    assert!(!valid_project("..") && !valid_project("a/b") && valid_project("api"));
    assert_eq!("read-only".parse::<PeerMode>().unwrap(), PeerMode::ReadOnly);
    assert!("full".parse::<PeerMode>().is_err());
}

#[test]
fn pair_uri_peer_flag() {
    let plain = "jonggrang://pair?v=1&ticket=jgt1abc&code=ABCD-EFGH&mode=control";
    let p = PeerUri::parse(plain).unwrap();
    assert!(!p.peer);
    let mut q = p.clone();
    q.peer = true;
    let text = q.to_uri();
    assert!(text.ends_with("&peer=1"), "{text}");
    assert_eq!(PeerUri::parse(&text).unwrap(), q);
    // A v=1 reader without the flag still parses it as a pairing URI.
    assert_eq!(PairUri::parse(&text).unwrap(), p.pair);
    assert!(!PeerUri::parse(&format!("{plain}&peer=0")).unwrap().peer);
    assert!(PeerUri::parse("jonggrang://pair?v=2&ticket=x&code=y&peer=1").is_err());
}

#[test]
fn access_rules() {
    let mut peers = PeerStore::default();
    peers
        .upsert(row("peerkey", "b", PeerMode::ReadOnly))
        .unwrap();
    let mut devices = Devices::default();
    devices.upsert(Device {
        id: "devkey".into(),
        name: "phone".into(),
        mode: crate::mode::Mode::Full,
        added: 0,
        expires: None,
    });
    assert_eq!(
        check_peer_alpn(&peers, &devices, "peerkey").unwrap().name,
        "b"
    );
    assert!(check_peer_alpn(&peers, &devices, "devkey")
        .unwrap_err()
        .contains("not a peer"));
    assert!(check_peer_alpn(&peers, &devices, "nobody").is_err());
    for k in [
        StreamKind::Term,
        StreamKind::Exec,
        StreamKind::Ssh,
        StreamKind::Candi,
        StreamKind::Fwd,
        StreamKind::Operator,
    ] {
        assert!(check_device_kind(&peers, "peerkey", k).is_err(), "{k}");
        assert!(check_device_kind(&peers, "devkey", k).is_ok(), "{k}");
    }
    assert!(check_device_kind(&peers, "peerkey", StreamKind::Pair).is_ok());
    let mut expired = row("old", "o", PeerMode::ReadOnly);
    expired.expires = Some(1);
    peers.upsert(expired).unwrap();
    assert!(check_peer_alpn(&peers, &devices, "old")
        .unwrap_err()
        .contains("expired"));
}

#[test]
fn one_link_per_pair_lower_id_wins() {
    let links = Links::default();
    // We are "b"; peer "a" has the lower id, so a's dial wins.
    let mine = links.register("a", "b", "b", "iroh").unwrap();
    let theirs = links.register("a", "a", "b", "iroh").unwrap();
    assert!(mine.close.borrow().is_some(), "our dial was replaced");
    assert!(
        links.register("a", "b", "b", "iroh").is_none(),
        "a's link stays"
    );
    assert_eq!(links.online("a"), Some("iroh"));
    // Revoke and mode change close at once.
    let mut store = PeerStore::default();
    store.upsert(row("a", "a", PeerMode::Control)).unwrap();
    let started: HashMap<String, Peer> =
        [("a".to_string(), row("a", "a", PeerMode::ReadOnly))].into();
    assert_eq!(links.enforce(&store, &started), ["a"]);
    assert_eq!(
        theirs.close.borrow().as_ref().unwrap().0,
        CLOSE_MODE_CHANGED
    );
    // Same mode and scope: the link stays.
    let same = links.register("a", "a", "b", "iroh").unwrap();
    let started: HashMap<String, Peer> =
        [("a".to_string(), row("a", "a", PeerMode::Control))].into();
    assert!(links.enforce(&store, &started).is_empty());
    assert!(same.close.borrow().is_none());
    // A narrowed project scope closes the live link too.
    let mut narrowed = row("a", "a", PeerMode::Control);
    narrowed.projects = vec!["web".into()];
    store.upsert(narrowed).unwrap();
    assert_eq!(links.enforce(&store, &started), ["a"]);
    let (code, why) = same.close.borrow().clone().unwrap();
    assert_eq!(code, CLOSE_MODE_CHANGED);
    assert!(why.contains("scope"));
    let r = links.register("a", "a", "b", "lite").unwrap();
    assert_eq!(links.enforce(&PeerStore::default(), &HashMap::new()), ["a"]);
    assert_eq!(r.close.borrow().as_ref().unwrap().0, CLOSE_REVOKED);
    assert_eq!(links.online("a"), None);
    let r = links.register("c", "c", "b", "iroh").unwrap();
    links.unregister("c", r.token);
    assert_eq!(links.online("c"), None);
}

#[test]
fn backoff_doubles_to_a_minute() {
    let mut b = Backoff::default();
    let d: Vec<u64> = (0..8).map(|_| b.next_delay().as_secs()).collect();
    assert_eq!(d, [1, 2, 4, 8, 16, 32, 60, 60]);
    b.reset();
    assert_eq!(b.next_delay().as_secs(), 1);
}

fn local_cfg() -> crate::Config {
    crate::Config {
        relay: crate::Relay::Disabled,
        accept: vec![StreamKind::Term],
        address_lookup: false,
        bind_addr: Some("127.0.0.1:0".parse().unwrap()),
        mdns: false,
    }
}

#[tokio::test]
async fn over_iroh_peer_key_in_device_key_out() {
    let ka = iroh::SecretKey::generate();
    let kb = iroh::SecretKey::generate();
    let kd = iroh::SecretKey::generate();
    let bind = |k: iroh::SecretKey| {
        crate::Tunnel::bind_alpns(k, local_cfg(), Default::default(), vec![PEER_ALPN.to_vec()])
    };
    let ta = bind(ka.clone()).await.unwrap();
    let tb = bind(kb.clone()).await.unwrap();
    let td = crate::Tunnel::bind(kd.clone(), local_cfg()).await.unwrap();
    let (ida, idb) = (ta.id().to_string(), tb.id().to_string());
    let mut peers_b = PeerStore::default();
    peers_b.upsert(row(&ida, "a", PeerMode::ReadOnly)).unwrap();
    let mut devices_b = Devices::default();
    devices_b.upsert(Device {
        id: td.id().to_string(),
        name: "phone".into(),
        mode: crate::mode::Mode::Full,
        added: 0,
        expires: None,
    });
    let a = Side::new(&ida, row(&idb, "b", PeerMode::ReadOnly));
    let b = Arc::new(Side::new(&idb, row(&ida, "a", PeerMode::ReadOnly)));
    a.outbox
        .push(&idb, msg("lead", "api", "over iroh"))
        .unwrap();

    // B's accept side, as the daemon will do it.
    let server = {
        let tb = tb.clone();
        let b = b.clone();
        tokio::spawn(async move {
            let mut ends = Vec::new();
            for _ in 0..2 {
                let conn = tb.endpoint().accept().await.unwrap().await.unwrap();
                let who = conn.remote_id().to_string();
                match check_peer_alpn(&peers_b, &devices_b, &who) {
                    Err(why) => {
                        conn.close(crate::daemon::CLOSE_REFUSED.into(), why.as_bytes());
                        ends.push(Err(why));
                    }
                    Ok(_) => {
                        let (send, recv) = accept_iroh(&conn).await.unwrap();
                        let (_c, r) = watch::channel(None);
                        let end = run_link(recv, send, b.ctx(r)).await;
                        ends.push(end.map(|e| format!("{e:?}")).map_err(|e| e.to_string()));
                    }
                }
            }
            ends
        })
    };

    // A device key is refused on the peer ALPN.
    let dev = td.endpoint().connect(tb.ticket().addr, PEER_ALPN).await;
    if let Ok(conn) = dev {
        let e = conn.closed().await.to_string();
        assert!(e.contains("not a peer"), "{e}");
    }

    let (conn, send, recv) = open_iroh(&ta, tb.ticket().addr).await.unwrap();
    let (ca, r) = watch::channel(None);
    let link_a = tokio::spawn(run_link(recv, send, a.ctx(r)));
    until("delivered over iroh", || {
        b.inbox.got.lock().unwrap().len() == 1
    })
    .await;
    until("acked over iroh", || a.outbox.unacked(&idb).is_empty()).await;
    ca.send(Some((CLOSE_REVOKED, "removed".into()))).unwrap();
    assert!(matches!(
        link_a.await.unwrap().unwrap(),
        LinkEnd::Closed(2, _)
    ));
    conn.close(CLOSE_REVOKED.into(), b"revoked");
    let ends = server.await.unwrap();
    assert!(
        ends[0].as_ref().unwrap_err().contains("not a peer"),
        "{ends:?}"
    );
    assert!(ends[1].as_ref().unwrap().contains("Revoked"), "{ends:?}");
    ta.close().await;
    tb.close().await;
    td.close().await;
}

#[tokio::test]
async fn peer_board_read_over_the_link_is_cut_to_scope() {
    let (a, b) = pair();
    // Offline: no link yet.
    assert_eq!(
        a.state.board("", Duration::from_secs(1)).await.unwrap_err(),
        "offline"
    );
    let (ca, ea, _cb, _eb) = link(&a, &b);
    until("link up", || a.state.link_has("board") == Some(true)).await;
    let all = a.state.board("", Duration::from_secs(5)).await.unwrap();
    let boards = all["boards"].as_array().unwrap();
    assert_eq!(boards.len(), 1);
    assert_eq!(boards[0]["project"], "api");
    assert_eq!(boards[0]["tasks"][0]["id"], "t1");
    let text = all.to_string();
    for hidden in ["worker-1", "secret", "src/**"] {
        assert!(!text.contains(hidden), "{hidden} leaked: {text}");
    }
    // A named project out of the scope b gives a.
    let e = a.state.board("other", Duration::from_secs(5)).await;
    assert_eq!(e.unwrap_err(), "out_of_scope");
    // Both ways at once, and boards do not disturb messages.
    a.outbox.push("host-b", msg("lead", "api", "hi")).unwrap();
    let back = b.state.board("api", Duration::from_secs(5)).await.unwrap();
    assert_eq!(back["project"], "api");
    until("msg delivered", || b.inbox.got.lock().unwrap().len() == 1).await;
    ca.send(Some((crate::daemon::CLOSE_DONE, "bye".into())))
        .unwrap();
    ea.await.unwrap().unwrap();
    until("link down", || a.state.link_has("board").is_none()).await;
}

#[tokio::test]
async fn peer_board_needs_the_feature_on_both_sides() {
    let (a, mut b) = pair();
    b.features = Some(vec!["msg".into(), "task".into()]);
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("link up", || a.state.link_has("msg") == Some(true)).await;
    let e = a.state.board("", Duration::from_secs(1)).await.unwrap_err();
    assert!(e.contains("upgrade"), "{e}");
}

#[test]
fn board_lines_round_trip() {
    let g = Line::BoardGet(BoardGet {
        id: "01J".into(),
        project: "api".into(),
    });
    let text = String::from_utf8(g.encode()).unwrap();
    assert!(text.contains(r#""type":"board_get""#), "{text}");
    assert_eq!(Line::decode(text.trim().as_bytes()).unwrap(), g);
    let r = Line::Board(BoardReply {
        id: "01J".into(),
        board: None,
        error: Some("out_of_scope".into()),
    });
    let text = String::from_utf8(r.encode()).unwrap();
    assert!(text.contains(r#""type":"board""#), "{text}");
    assert_eq!(Line::decode(text.trim().as_bytes()).unwrap(), r);
}

#[test]
fn big_boards_drop_finished_tasks_first() {
    let task = |i: usize, st: &str| serde_json::json!({"id": format!("t{i}"), "title": "x".repeat(2000), "status": st});
    let mut tasks: Vec<_> = (0..400).map(|i| task(i, "done")).collect();
    tasks.push(task(9999, "running"));
    let b = fit_board(serde_json::json!({"boards": [{"project": "api", "tasks": tasks}]})).unwrap();
    assert_eq!(b["boards"][0]["trimmed"], true);
    assert_eq!(b["boards"][0]["tasks"].as_array().unwrap().len(), 1);
    let small = fit_board(serde_json::json!({"tasks": [task(1, "done")]})).unwrap();
    assert!(small.get("trimmed").is_none());
}

#[tokio::test]
async fn the_hello_carries_the_grant() {
    let (mut a, b) = pair();
    a.other.granted = PeerMode::Control;
    a.other.projects = vec!["api".into(), "../etc".into()];
    let (ca, ea, _cb, _eb) = link(&a, &b);
    until("b hears a's grant", || !b.grants.lock().unwrap().is_empty()).await;
    assert_eq!(
        b.grants.lock().unwrap()[0],
        Grant {
            mode: PeerMode::Control,
            projects: vec!["api".into()],
            agents: false,
        },
        "bad project names are dropped"
    );
    until("a hears b's grant", || !a.grants.lock().unwrap().is_empty()).await;
    assert_eq!(a.grants.lock().unwrap()[0].mode, PeerMode::ReadOnly);
    ca.send(Some((CLOSE_MODE_CHANGED, "x".into()))).unwrap();
    ea.await.unwrap().unwrap();
}

#[tokio::test]
async fn an_older_hello_without_a_grant_still_links() {
    let (mut a, b) = pair();
    a.old_hello = true;
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    a.outbox.push("host-b", msg("x", "api", "hi")).unwrap();
    a.outbox.wake.notify_waiters();
    until("delivered", || b.inbox.got.lock().unwrap().len() == 1).await;
    assert!(b.grants.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_mode_envelope_updates_the_grant_not_the_inbox() {
    let (a, b) = pair();
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("hellos", || !b.grants.lock().unwrap().is_empty()).await;
    // Out of b's scope for a (project ""), read-only: still accepted.
    let g = Grant {
        mode: PeerMode::Control,
        projects: vec!["web".into()],
        agents: true,
    };
    a.outbox.push("host-b", g.envelope()).unwrap();
    a.outbox.wake.notify_waiters();
    until("the mode envelope", || b.grants.lock().unwrap().len() == 2).await;
    assert_eq!(b.grants.lock().unwrap()[1], g);
    assert!(b.inbox.got.lock().unwrap().is_empty());
    until("acked", || {
        statuses(&a.outbox) == vec!["delivered".to_string()]
    })
    .await;
}

#[test]
fn grant_matches_received() {
    let mut p = row("x", "x", PeerMode::ReadOnly);
    let mut g = Grant {
        mode: PeerMode::ReadOnly,
        projects: vec!["api".into()],
        agents: false,
    };
    assert!(!g.matches_received(&p), "unknown scope is not a match");
    p.received_projects = Some(vec!["api".into()]);
    assert!(g.matches_received(&p));
    p.received = PeerMode::Control;
    assert!(!g.matches_received(&p));
    let e = g.envelope();
    assert_eq!(e.kind, MODE_ENVELOPE);
    assert_eq!(serde_json::from_str::<Grant>(&e.body).unwrap(), g);
    // Agent sharing is part of the grant.
    g.agents = true;
    assert!(!g.matches_received(&p));
    g.apply_received(&mut p);
    assert!(p.received_agents && g.matches_received(&p));
    assert_eq!(p.received_projects, Some(vec!["api".to_string()]));
}

/// A grant from a build before agent sharing has no `agents` field: it
/// reads as not shared, and ours leaves it out while off, so an older
/// peer sees exactly the grant it knows.
#[test]
fn an_older_grant_means_agents_not_shared() {
    let old: Grant = serde_json::from_str(r#"{"mode":"control","projects":["api"]}"#).unwrap();
    assert!(!old.agents);
    let mut p = row("x", "x", PeerMode::ReadOnly);
    p.received_agents = true;
    old.apply_received(&mut p);
    assert!(!p.received_agents, "an older peer's grant turns it off");
    let off = serde_json::to_string(&Grant::of(&row("y", "y", PeerMode::ReadOnly))).unwrap();
    assert!(!off.contains("agents"), "{off}");
    let mut on = row("y", "y", PeerMode::ReadOnly);
    on.agents = true;
    assert!(serde_json::to_string(&Grant::of(&on))
        .unwrap()
        .contains(r#""agents":true"#));
    // An older peers.json row: not shared either way.
    let p: Peer = serde_json::from_str(
        r#"{"id":"x","name":"x","granted":"read-only","received":"read-only","added":0}"#,
    )
    .unwrap();
    assert!(!p.agents && !p.received_agents);
}

#[tokio::test]
async fn shared_agents_ride_the_board_and_the_hello() {
    let (a, mut b) = pair();
    b.other.agents = true; // b shares its agents with a
    let (_ca, _ea, _cb, _eb) = link(&a, &b);
    until("a hears b's grant", || !a.grants.lock().unwrap().is_empty()).await;
    assert!(a.grants.lock().unwrap()[0].agents);
    until("b hears a's grant", || !b.grants.lock().unwrap().is_empty()).await;
    assert!(!b.grants.lock().unwrap()[0].agents, "off by default");
    until("link up", || a.state.link_has("board") == Some(true)).await;
    let all = a.state.board("", Duration::from_secs(5)).await.unwrap();
    let board = &all["boards"][0];
    assert_eq!(board["agents_shared"], true);
    assert_eq!(
        board["agents"],
        serde_json::json!([{"name": "worker-1", "role": "worker", "status": "working", "task": "t1"}])
    );
    let text = all.to_string();
    for hidden in ["secret pane output", "secret", "src/**", "context"] {
        assert!(!text.contains(hidden), "{hidden} leaked: {text}");
    }
    // b does not see a's agents.
    let back = b.state.board("api", Duration::from_secs(5)).await.unwrap();
    assert!(back.get("agents").is_none(), "{back}");
}

#[test]
fn unique_names_and_rename() {
    let mut s = PeerStore::default();
    s.upsert(row("aaaaaa111", "lab", PeerMode::ReadOnly))
        .unwrap();
    s.upsert(row("bbbbbb222", "ci", PeerMode::ReadOnly))
        .unwrap();
    assert_eq!(s.unique_name("lab", "aaaaaa111"), "lab", "its own name");
    assert_eq!(s.unique_name("lab", "cccccc333"), "lab-cccccc");
    s.upsert(row("cccccc333", "lab-cccccc", PeerMode::ReadOnly))
        .unwrap();
    assert_eq!(s.unique_name("lab", "cccccc999"), "lab-cccccc2");

    let (p, old) = s.rename("lab", "Lab2").unwrap();
    assert_eq!((p.name.as_str(), old.as_str()), ("lab2", "lab"));
    assert_eq!(s.find("lab2").unwrap().id, "aaaaaa111");
    assert!(s.find("lab").is_err());
    let e = s.rename("lab2", "ci").unwrap_err().to_string();
    assert!(e.contains("already called"), "{e}");
    assert!(s.rename("lab2", "a/b").is_err());
    assert!(s.rename("nope", "x").is_err());
    // Renaming to its own name is fine.
    s.rename("ci", "ci").unwrap();
}

#[test]
fn remove_keeps_a_pending_revoke_until_settled_or_paired_again() {
    let mut s = PeerStore::default();
    let mut b = row("host-b", "b", PeerMode::ReadOnly);
    b.iroh = Some("jgt1x".into());
    b.lite = vec!["10.0.0.2:7000".into()];
    b.transport = Some("lite".into());
    s.upsert(b.clone()).unwrap();
    s.remove("host-b").unwrap();
    let r = s.pending_revokes().next().cloned().unwrap();
    assert_eq!(
        (r.iroh.as_deref(), r.lite.clone(), r.transport.as_deref()),
        (
            Some("jgt1x"),
            vec!["10.0.0.2:7000".to_string()],
            Some("lite")
        )
    );
    assert_eq!(r.revoke, Some(RevokeState::Pending));
    // Settled once; a wrong removal time or a second settle does nothing.
    assert!(!s.settle_revoke("host-b", r.at + 1, RevokeState::Acked));
    assert!(s.settle_revoke("host-b", r.at, RevokeState::Acked));
    assert!(!s.settle_revoke("host-b", r.at, RevokeState::GaveUp));
    assert_eq!(s.pending_revokes().count(), 0);
    assert!(s.was_removed("host-b"));

    // A fresh `peer add` cancels a pending revoke.
    s.upsert(b.clone()).unwrap();
    s.remove("host-b").unwrap();
    assert_eq!(s.pending_revokes().count(), 1);
    let at = s.removed[0].at;
    s.upsert(b.clone()).unwrap();
    assert_eq!(s.pending_revokes().count(), 0);
    assert!(!s.settle_revoke("host-b", at, RevokeState::Acked));

    // A peer that revoked us needs no revoke; old rows parse without one.
    let mut gone = row("host-c", "c", PeerMode::ReadOnly);
    gone.revoked_by_peer = true;
    s.upsert(gone).unwrap();
    s.remove("host-c").unwrap();
    assert_eq!(
        s.removed.iter().find(|r| r.id == "host-c").unwrap().revoke,
        None
    );
    let old: PeerStore =
        serde_json::from_str(r#"{"peers":[],"removed":[{"id":"x","name":"x","at":1}]}"#).unwrap();
    assert_eq!(old.pending_revokes().count(), 0);
}

/// A delivery dial: A sends hello + revoke bye; B runs its ordinary link,
/// applies the revoke (drops its queue, ends Revoked) and acks.
#[tokio::test]
async fn deliver_revoke_is_applied_and_acked_by_a_link() {
    let (_a, b) = pair();
    b.outbox
        .push("host-a", msg("lead", "api", "never"))
        .unwrap();
    let (x, y) = tokio::io::duplex(1 << 20);
    let (xr, xw) = tokio::io::split(x);
    let (yr, yw) = tokio::io::split(y);
    let (_cb, rb) = watch::channel(None);
    let eb = tokio::spawn(run_link(yr, yw, b.ctx(rb)));
    let sent = Arc::new(Mutex::new(false));
    let s2 = sent.clone();
    deliver_revoke(
        xr,
        xw,
        &Hello::local("host-a", "a"),
        "host-b",
        "revoked",
        move || *s2.lock().unwrap() = true,
    )
    .await
    .unwrap();
    assert!(*sent.lock().unwrap());
    assert_eq!(
        eb.await.unwrap().unwrap(),
        LinkEnd::Revoked("revoked".into())
    );
    assert!(b.outbox.unacked("host-a").is_empty());
    assert!(statuses(&b.outbox)
        .iter()
        .any(|s| s.contains("revoked by peer")));
}

#[tokio::test]
async fn deliver_revoke_needs_an_ack_or_a_clean_end() {
    async fn answer(reply: &'static [u8]) -> Result<()> {
        let (x, y) = tokio::io::duplex(1 << 16);
        let (xr, xw) = tokio::io::split(x);
        let (yr, mut yw) = tokio::io::split(y);
        let other = tokio::spawn(async move {
            let mut r = BufReader::new(yr);
            let mut hello = serde_json::to_vec(&Hello::local("host-b", "b")).unwrap();
            hello.push(b'\n');
            yw.write_all(&hello).await.unwrap();
            let mut line = String::new();
            r.read_line(&mut line).await.unwrap(); // A's hello
            line.clear();
            r.read_line(&mut line).await.unwrap(); // the revoke bye
            assert!(line.contains("\"bye\""), "{line}");
            yw.write_all(reply).await.unwrap();
            yw.shutdown().await.unwrap();
        });
        let out = deliver_revoke(
            xr,
            xw,
            &Hello::local("host-a", "a"),
            "host-b",
            "revoked",
            || {},
        )
        .await;
        other.await.unwrap();
        out
    }
    // Envelopes are read past; the ack is a done bye.
    answer(b"{\"type\":\"msg\",\"id\":\"1\",\"seq\":1,\"from\":\"x\",\"to\":\"y\",\"project\":\"\",\"at\":0,\"body\":\"\"}\n{\"type\":\"bye\",\"code\":0,\"reason\":\"revoke applied\"}\n")
        .await
        .unwrap();
    // An older build: a clean end.
    answer(b"").await.unwrap();
    // Any other bye is not an ack.
    let e = answer(b"{\"type\":\"bye\",\"code\":1,\"reason\":\"no\"}\n")
        .await
        .unwrap_err();
    assert!(format!("{e:#}").contains("no"), "{e:#}");
}

#[test]
fn backoff_with_bounds() {
    let mut b = Backoff::new(Duration::from_secs(30), Duration::from_secs(3600));
    let d: Vec<u64> = (0..9).map(|_| b.next_delay().as_secs()).collect();
    assert_eq!(d, [30, 60, 120, 240, 480, 960, 1920, 3600, 3600]);
    b.reset();
    assert_eq!(b.next_delay().as_secs(), 30);
}

/// The CLI (`peer scope`, `peer mode` …) and the daemon (pairing, mode
/// sync, revoke state) update `peers.json` at once: no update may lose
/// another's change, and none may fail on a vanished temp file.
#[test]
fn concurrent_store_updates_lose_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("tunnel").join("peers.json");
    let hs: Vec<_> = (0..8)
        .map(|t| {
            let path = path.clone();
            std::thread::spawn(move || {
                for i in 0..20 {
                    let id = format!("{t:02}{i:02}");
                    PeerStore::update(&path, |s| {
                        s.upsert(row(&id, &format!("p{id}"), PeerMode::ReadOnly))
                    })
                    .unwrap();
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(PeerStore::load(&path).unwrap().peers.len(), 160);
}
