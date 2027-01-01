//! Two sandboxed projects on two "servers", linked in process with
//! peer-core's `run_link` over an in-memory stream.
use super::*;
use jg_core::peermsg::PeerQueue;
use jg_proto::{AgentInfo, Role};
use jg_tunnel::peer::{run_link, Hello, LinkCtx, LinkEnd, PeerMode, PeerState};
use jg_tunnel::tokio;
use tokio::sync::watch;

/// A fake secret, built at run time so no secret shape sits in the source.
fn fake_secret() -> String {
    format!("aws_secret_access_key={}{}", "abcd", "EFGH1234")
}

fn agent(l: &SqliteLedger, name: &str, role: Role) {
    l.register_agent(AgentInfo {
        id: String::new(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
}

fn peer(id: &str, name: &str, projects: &[&str]) -> Peer {
    Peer {
        id: id.into(),
        name: name.into(),
        iroh: None,
        lite: vec![],
        transport: None,
        granted: PeerMode::ReadOnly,
        received: PeerMode::ReadOnly,
        projects: projects.iter().map(|p| p.to_string()).collect(),
        added: 0,
        expires: None,
        revoked_by_peer: false,
        received_projects: None,
        agents: false,
        received_agents: false,
    }
}

/// One server: a project `<tmp>/<project>` with a lead and worker-2, its
/// peer row for the other server and its ledger-backed io.
struct Server {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    host: String,
    other: Peer,
    io: Arc<LedgerPeerIo>,
    state: Arc<PeerState>,
}

impl Server {
    fn new(host: &str, project: &str, other: Peer) -> Server {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(project);
        std::fs::create_dir_all(&root).unwrap();
        let l = SqliteLedger::open(&root).unwrap();
        agent(&l, "lead", Role::Lead);
        agent(&l, "worker-2", Role::Worker);
        let r = root.clone();
        let io = LedgerPeerIo::new(Box::new(move || vec![r.clone()]));
        io.spawn_poller(Duration::from_millis(30));
        Server {
            _tmp: tmp,
            root,
            host: host.into(),
            other,
            io,
            state: PeerState::new(),
        }
    }

    fn ledger(&self) -> SqliteLedger {
        SqliteLedger::open(&self.root).unwrap()
    }

    fn inbox(&self) -> SqliteInbox {
        SqliteInbox::open(&self.root).unwrap()
    }

    /// Queues as `link_send` does.
    fn queue(&self, from: &str, to: &str, project: Option<&str>, body: &str) -> PeerOut {
        let p = PeerRef {
            id: self.other.id.clone(),
            name: self.other.name.clone(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        self.ledger()
            .peer_queue(&PeerQueue {
                peer: &p,
                sender: from,
                recipient: to,
                project,
                body,
            })
            .unwrap()
    }

    fn status(&self, id: &str) -> (String, String) {
        let r = self.ledger().peer_get(id).unwrap().unwrap();
        (r.status, r.reason)
    }

    fn ctx(&self, close: watch::Receiver<Option<(u32, String)>>) -> LinkCtx {
        LinkCtx {
            local: Hello::local(&self.host, "me"),
            peer: self.other.clone(),
            outbox: self.io.outbox(),
            inbox: self.io.inbox(),
            state: self.state.clone(),
            wake: self.io.wake(),
            close,
            log: None,
            on_grant: None,
        }
    }
}

/// A (`api`, host-a) and B (`web`, host-b), each scoping the other to
/// its one project.
fn servers() -> (Server, Server) {
    let a = Server::new("host-a", "api", peer("host-b", "b", &["api"]));
    let b = Server::new("host-b", "web", peer("host-a", "a", &["web"]));
    (a, b)
}

type Closer = watch::Sender<Option<(u32, String)>>;
type End = tokio::task::JoinHandle<anyhow::Result<LinkEnd>>;

fn link(a: &Server, b: &Server) -> (Closer, End, Closer, End) {
    let (x, y) = tokio::io::duplex(1 << 20);
    let (xr, xw) = tokio::io::split(x);
    let (yr, yw) = tokio::io::split(y);
    let (ca, ra) = watch::channel(None);
    let (cb, rb) = watch::channel(None);
    let ea = tokio::spawn(run_link(xr, xw, a.ctx(ra)));
    let eb = tokio::spawn(run_link(yr, yw, b.ctx(rb)));
    (ca, ea, cb, eb)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap()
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

fn unread(s: &Server, who: &str) -> Vec<(String, String)> {
    s.inbox()
        .unread(who)
        .unwrap()
        .into_iter()
        .map(|m| (m.from, m.body))
        .collect()
}

#[test]
fn deliver_and_reply_route_back() {
    let (a, b) = servers();
    rt().block_on(async {
        let (_ca, _ea, _cb, _eb) = link(&a, &b);
        // B's worker-2 writes lead@a (no project: A's only one in scope).
        let m = b.queue("worker-2", "lead", None, "need the /v2/users schema");
        until("delivered", || b.status(&m.id).0 == "delivered").await;
        assert_eq!(
            unread(&a, "lead"),
            [("worker-2@b".into(), "need the /v2/users schema".into())]
        );
        let ev: Vec<String> = b
            .ledger()
            .events_since(0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert!(ev.contains(&"peer.queued".to_string()), "{ev:?}");
        assert!(ev.contains(&"peer.delivered".to_string()), "{ev:?}");
        // A's lead replies to `worker-2@b`: the address it was shown.
        let (name, peer_name) = ("worker-2", "b");
        assert_eq!(a.other.name, peer_name);
        let r = a.queue("lead", name, Some("web"), "on it");
        until("reply delivered", || a.status(&r.id).0 == "delivered").await;
        assert_eq!(unread(&b, "worker-2"), [("lead@a".into(), "on it".into())]);
    });
}

#[test]
fn offline_queue_survives_restart_then_delivers() {
    let (a, b) = servers();
    let m1 = b.queue("worker-2", "lead", None, "first");
    let m2 = b.queue("worker-2", "*", Some("api"), "to all");
    assert_eq!(b.status(&m1.id).0, "queued");
    // The daemon numbers them (a dial attempt), then "restarts".
    let seqs: Vec<u64> = b.io.unacked("host-a").iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [1, 2]);
    assert_eq!(b.status(&m1.id).0, "sent");
    let r = b.root.clone();
    let fresh = LedgerPeerIo::new(Box::new(move || vec![r.clone()]));
    let again: Vec<(String, u64)> = fresh
        .unacked("host-a")
        .into_iter()
        .map(|e| (e.id, e.seq))
        .collect();
    assert_eq!(again, [(m1.id.clone(), 1), (m2.id.clone(), 2)]);
    // A third one after the restart continues the numbering.
    let m3 = b.queue("worker-2", "lead", None, "third");
    let last = fresh.unacked("host-a").last().cloned().unwrap();
    assert_eq!((last.id, last.seq), (m3.id.clone(), 3));
    rt().block_on(async {
        let (_ca, _ea, _cb, _eb) = link(&a, &b);
        until("all delivered", || {
            [&m1, &m2, &m3]
                .iter()
                .all(|m| b.status(&m.id).0 == "delivered")
        })
        .await;
    });
    let lead: Vec<String> = unread(&a, "lead").into_iter().map(|m| m.1).collect();
    assert_eq!(lead, ["first", "to all", "third"]);
    assert_eq!(
        unread(&a, "worker-2"),
        [("worker-2@b".into(), "to all".into())]
    );
    let c = b.ledger().peer_counts().unwrap();
    assert_eq!((c[0].queued, c[0].delivered, c[0].refused), (0, 3, 0));
}

#[test]
fn refusals_come_back_as_messages_from_jonggrang() {
    let (a, b) = servers();
    rt().block_on(async {
        let (_ca, _ea, _cb, _eb) = link(&a, &b);
        let ghost = b.queue("worker-2", "ghost", None, "hello?");
        let scope = b.queue("worker-2", "lead", Some("secret-project"), "let me in");
        until("refused", || {
            b.status(&ghost.id).0 == "refused" && b.status(&scope.id).0 == "refused"
        })
        .await;
        assert_eq!(b.status(&ghost.id).1, "unknown_agent");
        assert_eq!(b.status(&scope.id).1, "out_of_scope");
    });
    let back = unread(&b, "worker-2");
    assert_eq!(back.len(), 2, "{back:?}");
    assert!(back.iter().all(|(from, _)| from == "jonggrang"));
    assert!(back[0].1.contains("ghost@a") && back[0].1.contains("no such agent"));
    assert!(back[1].1.contains("not in the scope"), "{back:?}");
    assert!(unread(&a, "lead").is_empty());
}

#[test]
fn dropped_peer_refuses_its_queue() {
    let (_a, b) = servers();
    let m = b.queue("worker-2", "lead", None, "never sent");
    b.io.drop_peer("host-a", "peer removed");
    assert_eq!(b.status(&m.id), ("refused".into(), "peer removed".into()));
    let back = unread(&b, "worker-2");
    assert!(back[0].1.contains("peer removed"), "{back:?}");
    assert!(b.io.unacked("host-a").is_empty());
}

#[test]
fn deliver_dedupes_redacts_and_checks_project() {
    let (a, _b) = servers();
    let env = Envelope {
        id: "01TESTENVELOPE0000000000AA".into(),
        seq: 1,
        kind: "msg".into(),
        from: "worker-2@evil".into(),
        to: "lead".into(),
        project: "api".into(),
        at: 0,
        body: format!("creds: {}", fake_secret()),
    };
    let from_b = peer("host-b", "b", &["api"]);
    assert_eq!(a.io.deliver(&from_b, &env), AckStatus::Delivered);
    // The same envelope again (a resend after a lost ack, or a restart).
    assert_eq!(a.io.deliver(&from_b, &env), AckStatus::Delivered);
    let got = unread(&a, "lead");
    assert_eq!(got.len(), 1, "{got:?}");
    // The sender cannot pose as another server; the secret is gone.
    assert_eq!(got[0].0, "worker-2evil@b");
    assert!(got[0].1.contains("<REDACTED>") && !got[0].1.contains("abcdEFGH1234"));
    let other = Envelope {
        id: "01TESTENVELOPE0000000000AB".into(),
        project: "nope".into(),
        ..env.clone()
    };
    assert_eq!(a.io.deliver(&from_b, &other), AckStatus::OutOfScope);
    let big = Envelope {
        id: "01TESTENVELOPE0000000000AC".into(),
        body: "x".repeat(PEER_MAX_BODY + 1),
        ..env
    };
    assert_eq!(a.io.deliver(&from_b, &big), AckStatus::TooLarge);
}

#[test]
fn outgoing_body_is_redacted_and_capped() {
    let (_a, b) = servers();
    let m = b.queue("worker-2", "lead", None, &format!("key {}", fake_secret()));
    assert!(m.body.contains("<REDACTED>") && !m.body.contains("abcdEFGH1234"));
    let p = PeerRef {
        id: "host-a".into(),
        name: "a".into(),
        expires: None,
        revoked_by_peer: false,
        projects: vec![],
    };
    let err = b
        .ledger()
        .peer_queue(&PeerQueue {
            peer: &p,
            sender: "worker-2",
            recipient: "lead",
            project: None,
            body: &"x".repeat(PEER_MAX_BODY + 1),
        })
        .unwrap_err();
    assert!(err.to_string().contains("64 KiB"), "{err}");
}

/// A project root that leaves the served roots after its row was
/// numbered (seq 2) must not block later seqs: its row is refused back to
/// its sender, and A takes seq 3 on the next link, not held behind 2.
#[test]
fn a_dropped_root_does_not_leave_a_seq_gap() {
    let (a, mut b) = servers();
    let root2 = b._tmp.path().join("web2");
    std::fs::create_dir_all(&root2).unwrap();
    let l2 = SqliteLedger::open(&root2).unwrap();
    agent(&l2, "worker-2", Role::Worker);
    let roots = Arc::new(std::sync::Mutex::new(vec![b.root.clone(), root2.clone()]));
    let r = roots.clone();
    b.io = LedgerPeerIo::new(Box::new(move || r.lock().unwrap().clone()));
    b.io.spawn_poller(Duration::from_millis(30));
    rt().block_on(async {
        let (ca, ea, cb, eb) = link(&a, &b);
        let m1 = b.queue("worker-2", "lead", None, "one");
        until("m1 delivered", || b.status(&m1.id).0 == "delivered").await;
        ca.send(Some((jg_tunnel::daemon::CLOSE_DONE, "done".into())))
            .unwrap();
        let _ = ea.await;
        let _ = eb.await;
        drop(cb);

        // Offline: a row in web2 gets seq 2, one in web seq 3.
        let p = PeerRef {
            id: "host-a".into(),
            name: "a".into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let gone = l2
            .peer_queue(&PeerQueue {
                peer: &p,
                sender: "worker-2",
                recipient: "lead",
                project: None,
                body: "from web2",
            })
            .unwrap();
        assert_eq!(b.io.unacked("host-a").len(), 1);
        let m3 = b.queue("worker-2", "lead", None, "three");
        let seqs: Vec<u64> = b.io.unacked("host-a").iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [2, 3]);

        // web2 leaves the roots: its numbered row is refused.
        roots.lock().unwrap().retain(|x| *x != root2);
        let seqs: Vec<u64> = b.io.unacked("host-a").iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [3]);
        let r = l2.peer_get(&gone.id).unwrap().unwrap();
        assert_eq!(
            (r.status.as_str(), r.reason.as_str()),
            ("refused", PROJECT_GONE)
        );

        let (_ca, _ea, _cb, _eb) = link(&a, &b);
        until("m3 delivered", || b.status(&m3.id).0 == "delivered").await;
    });
    let got: Vec<String> = unread(&a, "lead").into_iter().map(|(_, b)| b).collect();
    assert_eq!(got, ["one", "three"]);
    let back = SqliteInbox::open(&root2)
        .unwrap()
        .unread("worker-2")
        .unwrap();
    assert!(
        back[0].body.contains("left the tunnel daemon"),
        "{:?}",
        back[0].body
    );
}

#[test]
fn undelivered_rows_expire_on_the_outbox_pass_and_the_sender_is_told() {
    let (_a, b) = servers();
    let m = b.queue("worker-2", "lead", None, "anyone there?");
    let later = Arc::new(std::sync::atomic::AtomicI64::new(m.at));
    let t = later.clone();
    let root = b.root.clone();
    let io = LedgerPeerIo::with_clock(
        Box::new(move || vec![root.clone()]),
        Box::new(move || t.load(std::sync::atomic::Ordering::Relaxed)),
    );
    // Within the limit: still waiting, numbered for the link.
    later.store(m.at + 7 * 86_400 - 1, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(io.unacked("host-a").len(), 1);
    // `0` in jonggrang.yaml: never expires.
    std::fs::write(
        b.root.join("jonggrang.yaml"),
        "peers:\n  outbox_expiry: 0\n",
    )
    .unwrap();
    later.store(m.at + 30 * 86_400, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(io.unacked("host-a").len(), 1);
    std::fs::remove_file(b.root.join("jonggrang.yaml")).unwrap();
    // The sweep on `unacked` is throttled: none within a minute of the last.
    later.store(
        m.at + 30 * 86_400 + 59,
        std::sync::atomic::Ordering::Relaxed,
    );
    assert_eq!(io.unacked("host-a").len(), 1, "throttled");
    later.store(
        m.at + 30 * 86_400 + 60,
        std::sync::atomic::Ordering::Relaxed,
    );
    assert!(io.unacked("host-a").is_empty(), "past 7d: dropped");
    assert_eq!(
        b.status(&m.id),
        ("expired".into(), "undelivered after 7d".into())
    );
    let back = unread(&b, "worker-2");
    assert_eq!(back.len(), 1, "{back:?}");
    assert_eq!(back[0].0, "jonggrang");
    assert!(
        back[0].1.contains(&m.id)
            && back[0].1.contains("lead@a")
            && back[0].1.contains("a was unreachable for 7d"),
        "{back:?}"
    );
    assert!(io.expire().is_empty(), "expired once");
    let c = b.ledger().peer_counts().unwrap();
    assert_eq!((c[0].queued, c[0].expired), (0, 1));
}
