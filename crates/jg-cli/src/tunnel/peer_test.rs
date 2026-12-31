//! `name@peer` messages end to end on one machine: two tunnel daemons in
//! this process (relays off, lite on 127.0.0.1), each wired to sandboxed
//! project ledgers through `jg_link::peer::LedgerPeerIo` as `tunnel up`
//! wires it. A row queued in A's ledger (as `link_send` queues it) leaves
//! without a `peer_send` call: the poller and the daemon tick dial B.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use jg_core::peermsg::{PeerQueue, PeerRef};
use jg_core::SqliteLedger;
use jg_link::peer::LedgerPeerIo;
use jg_link::SqliteInbox;
use jg_proto::{AgentInfo, Inbox as _, Ledger as _, Role};
use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig, Decision, Offered, PeerIo, PeerJoin};
use jg_tunnel::peer::PeerMode;
use jg_tunnel::store::TunnelDir;
use jg_tunnel::tokio;
use jg_tunnel::Relay;

struct Server {
    d: Daemon,
    root: PathBuf,
    _io: Arc<LedgerPeerIo>,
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

/// A server under `base/<host>`: a project `<project>` with a lead and
/// worker-2, its recent projects list naming it, and a daemon wired like
/// `tunnel up` (roots from that list, poller every 100 ms here).
async fn server(base: &Path, host: &str, project: &str) -> Server {
    let home = base.join(host);
    let root = home.join(project);
    std::fs::create_dir_all(&root).unwrap();
    let l = SqliteLedger::open(&root).unwrap();
    agent(&l, "lead", Role::Lead);
    agent(&l, "worker-2", Role::Worker);
    let list = home.join("projects.json");
    crate::projects::record_in(&list, &root, None, 1).unwrap();
    let io = LedgerPeerIo::new(Box::new(move || super::peer_roots_in(&list)));
    io.spawn_poller(Duration::from_millis(100));
    let mut cfg = DaemonConfig::new(TunnelDir::new(home.join("tunnel")));
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    cfg.peer_name = host.into();
    cfg.peer_io = PeerIo {
        outbox: io.outbox(),
        inbox: io.inbox(),
        wake: io.wake(),
    };
    let d = Daemon::start(cfg).await.unwrap();
    Server {
        d,
        root: root.canonicalize().unwrap(),
        _io: io,
    }
}

impl Server {
    fn ledger(&self) -> SqliteLedger {
        SqliteLedger::open(&self.root).unwrap()
    }

    /// Queues as `link_send` to `to@<name>` does (`peer` is its id).
    fn queue(
        &self,
        (peer, name): (&str, &str),
        from: &str,
        to: &str,
        project: &str,
        body: &str,
    ) -> String {
        let p = PeerRef {
            id: peer.into(),
            name: name.into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        self.ledger()
            .peer_queue(&PeerQueue {
                peer: &p,
                sender: from,
                recipient: to,
                project: Some(project),
                body,
            })
            .unwrap()
            .id
    }

    fn status(&self, id: &str) -> String {
        self.ledger().peer_get(id).unwrap().unwrap().status
    }

    fn unread(&self, who: &str) -> Vec<(String, String)> {
        SqliteInbox::open(&self.root)
            .unwrap()
            .unread(who)
            .unwrap()
            .into_iter()
            .map(|m| (m.from, m.body))
            .collect()
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..300 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn grant(_: Offered) -> std::result::Result<Decision, String> {
    Ok(Decision {
        granted: PeerMode::ReadOnly,
        projects: vec!["web".into()],
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_messages_flow_through_tunnel_daemons_wired_to_the_ledgers() {
    let t = tempfile::tempdir().unwrap();
    let a = server(t.path(), "alpha", "api").await;
    let b = server(t.path(), "beta", "web").await;

    // A invites B as a peer (B may write to `api`); B grants `web`.
    let addr = a.d.lite_addrs()[0];
    let mut o = a.d.offer_peer_pair(
        PeerMode::Control,
        vec!["api".into()],
        None,
        Duration::from_secs(60),
    );
    let code = o.code.clone();
    let approver = tokio::spawn(async move {
        if let Some(r) = o.requests.recv().await {
            r.answer(Answer::Approve);
        }
    });
    let join = PeerJoin {
        code,
        name_there: "b".into(),
        name_here: "a".into(),
        transport: Some("lite".into()),
        lite: vec![b.d.lite_addrs()[0].to_string()],
        peer_lite: vec![addr.to_string()],
        ..Default::default()
    };
    b.d.pair_peer_lite(addr, a.d.id(), &join, grant)
        .await
        .unwrap();
    approver.await.unwrap();
    let (aid, bid) = (a.d.id().to_string(), b.d.id().to_string());

    // A's lead writes worker-2@b: queued in the ledger, then delivered.
    let m = a.queue(
        (&bid, "b"),
        "lead",
        "worker-2",
        "web",
        "need the /v2/users schema",
    );
    until("A delivers to B", || a.status(&m) == "delivered").await;
    assert_eq!(
        b.unread("worker-2"),
        [("lead@a".into(), "need the /v2/users schema".into())]
    );
    assert!(a
        .ledger()
        .events_since(0)
        .unwrap()
        .iter()
        .any(|e| e.kind == "peer.delivered"));

    // B's worker-2 replies to lead@a.
    let r = b.queue((&aid, "a"), "worker-2", "lead", "api", "on it");
    until("B's reply delivered", || b.status(&r) == "delivered").await;
    assert_eq!(a.unread("lead"), [("worker-2@b".into(), "on it".into())]);

    // An unknown agent on B: the refusal comes back on A from `jonggrang`,
    // written in the same transaction that marks the row refused, so it is
    // there as soon as the status is. `unread` does not mark read: B's
    // earlier reply is still listed first.
    let x = a.queue((&bid, "b"), "lead", "nobody", "web", "hello?");
    until("refused", || a.status(&x) == "refused").await;
    assert_eq!(
        a.unread("lead"),
        [
            ("worker-2@b".into(), "on it".into()),
            (
                "jonggrang".into(),
                format!("message {x} to nobody@b/web was refused: no such agent there")
            ),
        ]
    );

    a.d.shutdown().await;
    b.d.shutdown().await;
}
