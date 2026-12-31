//! Phase 2 delegation end to end on one machine: two tunnel daemons in this
//! process (relays off, lite on 127.0.0.1, sandbox dirs), each wired to a
//! sandboxed project ledger through `jg_link::peer::LedgerPeerIo` as
//! `tunnel up` wires it. Beta delegates tasks to alpha's board (alpha gave
//! beta mode control on `api`); alpha answers with `peer accept|refuse` (the
//! functions behind them) or `peer_tasks: auto`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use jg_core::peermsg::PeerRef;
use jg_core::peertask::PeerTask;
use jg_core::SqliteLedger;
use jg_link::peer::LedgerPeerIo;
use jg_link::SqliteInbox;
use jg_proto::{AgentInfo, Inbox as _, Ledger as _, NewTask, Role, TaskStatus};
use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig, Decision, Offered, PeerIo, PeerJoin};
use jg_tunnel::peer::{peers_path, PeerMode, PeerStore};
use jg_tunnel::store::TunnelDir;
use jg_tunnel::tokio;
use jg_tunnel::Relay;

use super::{accept, offers, refuse};

struct Server {
    d: Daemon,
    root: PathBuf,
    tunnel: TunnelDir,
    _io: Arc<LedgerPeerIo>,
}

fn git(root: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// A server under `base/<host>`: a git project `<project>` with a lead and
/// worker-2, and a daemon wired like `tunnel up` (poller every 100 ms).
async fn server(base: &Path, host: &str, project: &str) -> Server {
    let home = base.join(host);
    let root = home.join(project);
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.invalid"]);
    git(&root, &["config", "user.name", "t"]);
    git(&root, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let root = root.canonicalize().unwrap();
    let l = SqliteLedger::open(&root).unwrap();
    for (name, role) in [("lead", Role::Lead), ("worker-2", Role::Worker)] {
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
    let r = root.clone();
    let io = LedgerPeerIo::new(Box::new(move || vec![r.clone()]));
    io.spawn_poller(Duration::from_millis(100));
    let tunnel = TunnelDir::new(home.join("tunnel"));
    tunnel.ensure().unwrap();
    let mut cfg = DaemonConfig::new(tunnel.clone());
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
    // The control socket, as `tunnel up` serves it (`status --peers`).
    let listener = jg_tunnel::ctl::bind(&tunnel.ctl_socket()).unwrap();
    let d = Daemon::start(cfg).await.unwrap();
    tokio::spawn(jg_tunnel::ctl::serve(d.clone(), listener));
    Server {
        d,
        root,
        tunnel,
        _io: io,
    }
}

impl Server {
    fn ledger(&self) -> SqliteLedger {
        SqliteLedger::open(&self.root).unwrap()
    }

    /// `task_add {board: "@<peer>"}` as the lead here.
    fn delegate(&self, peer_id: &str, peer_name: &str, id: &str) -> PeerTask {
        let p = PeerRef {
            id: peer_id.into(),
            name: peer_name.into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let me = self.root.file_name().unwrap().to_str().unwrap().to_string();
        self.ledger()
            .peer_task_offer(&p, Some(other(&me)), &me, "lead", &new_task(id))
            .unwrap()
    }

    fn proxy(&self, id: &str) -> PeerTask {
        self.ledger().peer_task_get(id).unwrap().unwrap()
    }

    fn unread(&self, who: &str) -> Vec<String> {
        SqliteInbox::open(&self.root)
            .unwrap()
            .unread(who)
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect()
    }
}

fn other(project: &str) -> &'static str {
    if project == "web" {
        "api"
    } else {
        "web"
    }
}

fn new_task(id: &str) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: format!("do {id}"),
        goal: "add the schema".into(),
        role: Role::Worker,
        paths: vec!["schema/**".into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("true".into()),
        preview: None,
        reviews: None,
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    // 30 s: these run beside the whole suite on loaded machines.
    for _ in 0..600 {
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
async fn peer_tasks_offer_accept_refuse_auto_and_revoke_across_two_servers() {
    let t = tempfile::tempdir().unwrap();
    let a = server(t.path(), "alpha", "api").await;
    let b = server(t.path(), "beta", "web").await;

    // Alpha invites beta with control on `api`; beta grants alpha only
    // read-only on `web`.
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

    // A read-only peer's offer is refused by beta's tunnel: the proxy ends.
    a.delegate(&bid, "b", "nope");
    until("read-only offer refused", || {
        a.proxy("nope@b").status == "refused"
    })
    .await;
    assert_eq!(a.proxy("nope@b").as_task().status, TaskStatus::Blocked);
    assert!(b.ledger().peer_tasks(Some("in")).unwrap().is_empty());

    // Beta offers; alpha's lead is told, with the gate; nothing on the
    // board until it is accepted.
    b.delegate(&aid, "a", "users-schema");
    until("offer on alpha", || {
        offers(&a.root, false).unwrap().len() == 1
    })
    .await;
    assert!(a.ledger().get_task("users-schema").is_err());
    // The lead's message is sent after the offer row is stored.
    until("alpha's lead told of the offer", || {
        a.unread("lead")
            .iter()
            .any(|m| m.contains("b/users-schema") && m.contains("`true`"))
    })
    .await;

    let (_, task) = accept(&a.root, "b/users-schema", "user").unwrap();
    assert_eq!(task.id, "users-schema");
    until("proxy accepted", || {
        b.proxy("users-schema@a").status == "accepted"
    })
    .await;

    // Alpha's worker does it: claim, write, gate, commit.
    let l = a.ledger();
    let claimed = l.next_task("worker-2").unwrap().unwrap();
    assert_eq!(claimed.id, "users-schema");
    std::fs::create_dir_all(a.root.join("schema")).unwrap();
    std::fs::write(a.root.join("schema/users.json"), "{}").unwrap();
    l.record_base("users-schema", "schema/users.json", None)
        .unwrap();
    let (done, gate) = l.finish("users-schema", "worker-2").unwrap();
    assert!(gate.passed, "{gate:?}");
    assert_eq!(done.status, TaskStatus::Done);

    // The peer sends `task_event` (status done) and `task_result` as two
    // envelopes: the proxy can read `done` before its result lands.
    until("result on beta", || {
        let p = b.proxy("users-schema@a");
        p.status == "done" && p.result.is_some()
    })
    .await;
    let p = b.proxy("users-schema@a");
    let r = p.result.clone().unwrap();
    assert_eq!(r.gate, "passed");
    assert!(r.commit.is_some(), "{r:?}");
    assert!(r.files.contains(&"schema/users.json".to_string()), "{r:?}");
    assert!(r.message.contains("users-schema"), "{r:?}");
    assert_eq!(p.as_task().status, TaskStatus::Done);
    until("beta's lead told", || {
        b.unread("lead")
            .iter()
            .any(|m| m.contains("users-schema@a") && m.contains("done"))
    })
    .await;

    // Refused: the proxy ends with the reason.
    b.delegate(&aid, "a", "drop-db");
    until("second offer", || {
        offers(&a.root, false)
            .unwrap()
            .iter()
            .any(|o| o.task_id == "drop-db")
    })
    .await;
    refuse(&a.root, "drop-db", "user", "not on this server").unwrap();
    until("proxy refused", || b.proxy("drop-db@a").status == "refused").await;
    assert_eq!(b.proxy("drop-db@a").reason, "not on this server");
    assert!(a.ledger().get_task("drop-db").is_err());

    // `peer_tasks: auto`: accepted without asking.
    std::fs::write(a.root.join("jonggrang.yaml"), "peer_tasks: auto\n").unwrap();
    b.delegate(&aid, "a", "auto-one");
    until("auto accepted", || {
        b.proxy("auto-one@a").status == "accepted"
    })
    .await;
    assert_eq!(
        a.ledger().get_task("auto-one").unwrap().status,
        TaskStatus::Queued
    );

    // Revoked mid-task: beta removes alpha; the running proxy ends.
    PeerStore::update(&peers_path(&b.tunnel), |s| {
        s.remove(&aid);
        Ok(())
    })
    .unwrap();
    b.d.reload_peers().unwrap();
    until("proxy revoked", || {
        b.proxy("auto-one@a").status == "revoked"
    })
    .await;
    assert_eq!(b.proxy("auto-one@a").as_task().status, TaskStatus::Blocked);

    a.d.shutdown().await;
    b.d.shutdown().await;
}

/// `status --peers` across two servers: beta reads alpha's board over the
/// link through its daemon's control socket, cut to the scope alpha gives
/// it (`api`: tasks, approvals; no agents, no assignees); its proxy tasks
/// to alpha show under alpha; a stopped alpha shows offline, last seen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_status_board_across_two_servers() {
    let t = tempfile::tempdir().unwrap();
    let a = server(t.path(), "alpha", "api").await;
    let b = server(t.path(), "beta", "web").await;
    let addr = a.d.lite_addrs()[0];
    let mut o = a.d.offer_peer_pair(
        PeerMode::ReadOnly,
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
    let aid = a.d.id().to_string();

    let l = a.ledger();
    l.add_task(new_task("api-schema")).unwrap();
    let claimed = l.next_task("worker-2").unwrap().unwrap();
    assert_eq!(claimed.id, "api-schema");
    l.add_task(new_task("api-routes")).unwrap();
    // A delegation from beta (refused: alpha gave beta read-only).
    b.delegate(&aid, "a", "nope");

    let read = |tunnel: TunnelDir, root: PathBuf| {
        tokio::task::spawn_blocking(move || {
            crate::peer::board::collect(&tunnel, &SqliteLedger::open(&root).unwrap()).unwrap()
        })
    };
    let mut rows = vec![];
    for _ in 0..100 {
        rows = read(b.tunnel.clone(), b.root.clone()).await.unwrap();
        if rows.first().is_some_and(|r| !r.boards.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let pa = &rows[0];
    assert_eq!(pa.name, "a");
    assert_eq!(pa.online.as_deref(), Some("lite"));
    assert_eq!(pa.boards.len(), 1, "{pa:?}");
    let board = &pa.boards[0];
    assert_eq!(board["project"], "api");
    let ids: Vec<&str> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["id"].as_str())
        .collect();
    assert!(
        ids.contains(&"api-schema") && ids.contains(&"api-routes"),
        "{ids:?}"
    );
    let text = board.to_string();
    for hidden in ["worker-2", "schema/**", "add the schema", "lead"] {
        assert!(!text.contains(hidden), "{hidden} leaked: {text}");
    }
    until("proxy refused", || b.proxy("nope@a").status == "refused").await;
    let rows = read(b.tunnel.clone(), b.root.clone()).await.unwrap();
    assert_eq!(rows[0].proxies[0].task_id, "nope");
    let out = crate::peer::board::peers_text(&rows, jg_tunnel::store::now());
    assert!(out.contains("@a  online/lite"), "{out}");
    assert!(out.contains("api-schema"), "{out}");
    assert!(out.contains("nope@a"), "{out}");

    // Alpha's board does not reach beyond the scope it gave: beta's `web`
    // is not alpha's to show, and alpha sees beta's `web` only.
    let back =
        a.d.peer_board(b.d.id().to_string().as_str(), "api", Duration::from_secs(5))
            .await;
    assert_eq!(back.unwrap_err(), "out_of_scope");

    // Alpha stops: offline, last seen, a message queued for it.
    a.d.shutdown().await;
    SqliteInbox::open(&b.root)
        .unwrap()
        .send("lead", "lead@a", "still there?")
        .ok();
    let mut rows = vec![];
    for _ in 0..100 {
        rows = read(b.tunnel.clone(), b.root.clone()).await.unwrap();
        if rows[0].online.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(rows[0].online.is_none(), "{:?}", rows[0]);
    assert!(rows[0].boards.is_empty());
    let out = crate::peer::board::peers_text(&rows, jg_tunnel::store::now());
    assert!(out.contains("offline, last seen"), "{out}");
    b.d.shutdown().await;
}
