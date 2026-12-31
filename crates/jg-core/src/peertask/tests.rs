use super::*;
use crate::peermsg::PeerRef;

fn peer(id: &str, name: &str) -> PeerRef {
    PeerRef {
        id: id.into(),
        name: name.into(),
        expires: None,
        revoked_by_peer: false,
        projects: vec![],
    }
}

fn new_task(id: &str) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: "users schema".into(),
        goal: "add /v2/users".into(),
        role: Role::Worker,
        paths: vec!["api/**".into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("true".into()),
        preview: None,
        reviews: None,
    }
}

/// Moves every queued envelope of `from` (to peer `to_peer`) into `to`,
/// as the peer link would, and acks it on `from`.
fn carry(from: &SqliteLedger, to_peer: &str, to: &SqliteLedger, from_id: &str, from_name: &str) {
    for r in from.peer_pending(to_peer).unwrap() {
        match r.kind.as_str() {
            "task_offer" => {
                to.peer_task_offered(from_id, from_name, &r.sender, &r.body)
                    .unwrap();
            }
            k => {
                to.peer_task_update(from_id, k, &r.body).unwrap();
            }
        }
        from.peer_settle(to_peer, &r.id, "delivered").unwrap();
    }
}

#[test]
fn offer_accept_done_brings_the_result_back() {
    let (db, da) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let b = SqliteLedger::open(db.path()).unwrap();
    let a = SqliteLedger::open(da.path()).unwrap();
    let pa = peer("host-a", "a");
    let pt = b
        .peer_task_offer(&pa, None, "web", "lead", &new_task("users-schema"))
        .unwrap();
    assert_eq!(pt.proxy_id(), "users-schema@a");
    let proxy = b.peer_task_get("users-schema@a").unwrap().unwrap();
    assert_eq!(proxy.as_task().status, TaskStatus::Queued);
    assert!(b
        .peer_task_offer(&pa, None, "web", "lead", &new_task("users-schema"))
        .is_err());

    carry(&b, "host-a", &a, "host-b", "b");
    let offer = a.peer_offer_find("b/users-schema").unwrap();
    assert_eq!(offer.status, "offered");
    assert_eq!(offer.offer.accept.as_deref(), Some("true"));
    assert!(
        a.get_task("users-schema").is_err(),
        "not on the board before acceptance"
    );

    let (_, task) = a.peer_task_accept("users-schema", "human").unwrap();
    assert_eq!(task.id, "users-schema");
    assert_eq!(task.status, TaskStatus::Queued);
    carry(&a, "host-b", &b, "host-a", "a");
    assert_eq!(
        b.peer_task_get("users-schema@a").unwrap().unwrap().status,
        "accepted"
    );

    // Done on A: the event and the result come back.
    a.write(|tx| {
        tx.execute(
            "UPDATE tasks SET status = 'done', note = 'abc123' WHERE id = 'users-schema'",
            [],
        )
        .ctx("t")
    })
    .unwrap();
    assert_eq!(a.peer_task_sync().unwrap(), 2);
    assert_eq!(a.peer_task_sync().unwrap(), 0, "sent once");
    carry(&a, "host-b", &b, "host-a", "a");
    let p = b.peer_task_get("users-schema@a").unwrap().unwrap();
    assert_eq!(p.status, "done");
    let t = p.as_task();
    assert_eq!(
        (t.status, t.note.as_deref()),
        (TaskStatus::Done, Some("abc123"))
    );
    let r = p.result.clone().unwrap();
    assert_eq!(
        (r.commit.as_deref(), r.gate.as_str()),
        (Some("abc123"), "passed")
    );
    assert!(p.summary().contains("commit abc123"), "{}", p.summary());
    assert!(b
        .peer_proxy_tasks()
        .unwrap()
        .iter()
        .any(|t| t.id == "users-schema@a"));
    assert!(
        b.get_task("users-schema@a").is_err(),
        "a proxy is not a local task"
    );
}

#[test]
fn refuse_revoke_and_rate_limit() {
    let (db, da) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let b = SqliteLedger::open(db.path()).unwrap();
    let a = SqliteLedger::open(da.path()).unwrap();
    let pa = peer("host-a", "a");
    b.peer_task_offer(&pa, None, "web", "lead", &new_task("x1"))
        .unwrap();
    b.peer_task_offer(&pa, None, "web", "lead", &new_task("x2"))
        .unwrap();
    carry(&b, "host-a", &a, "host-b", "b");
    a.peer_task_refuse("x1", "lead", "not ours").unwrap();
    assert!(
        a.peer_task_accept("x1", "lead").is_err(),
        "refused is final"
    );
    carry(&a, "host-b", &b, "host-a", "a");
    let p = b.peer_task_get("x1@a").unwrap().unwrap();
    assert_eq!(p.as_task().status, TaskStatus::Blocked);
    assert!(p.as_task().note.unwrap().contains("not ours"));

    // Revoke mid-task ends the proxy and the offer.
    a.peer_task_accept("x2", "lead").unwrap();
    assert_eq!(
        b.peer_tasks_revoke("host-a", "removed here").unwrap().len(),
        1
    );
    assert_eq!(b.peer_task_get("x2@a").unwrap().unwrap().status, "revoked");
    assert_eq!(
        a.peer_tasks_revoke("host-b", "revoked by peer")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        a.peer_task_sync().unwrap(),
        0,
        "a revoked offer is not synced"
    );

    // An ack refusal (read-only peer) ends the proxy.
    let pt = b
        .peer_task_offer(&pa, None, "web", "lead", &new_task("x3"))
        .unwrap();
    let row = b
        .peer_pending("host-a")
        .unwrap()
        .into_iter()
        .find(|r| r.kind == "task_offer" && r.body.contains("x3"))
        .unwrap();
    b.peer_settle("host-a", &row.id, "mode").unwrap();
    let p = b.peer_task_get(&pt.proxy_id()).unwrap().unwrap();
    assert_eq!((p.status.as_str(), p.reason.as_str()), ("refused", "mode"));

    for i in 4..=OFFERS_PER_HOUR {
        b.peer_task_offer(&pa, None, "web", "lead", &new_task(&format!("x{i}")))
            .unwrap();
    }
    let e = b
        .peer_task_offer(&pa, None, "web", "lead", &new_task("x99"))
        .unwrap_err();
    assert!(e.to_string().contains("rate limited"), "{e}");
}

#[test]
fn offer_paths_must_stay_inside_the_project() {
    for bad in [
        "/home/u/.ssh/**",
        "~/.ssh/id_ed25519",
        "~u/x",
        "../other/**",
        "src/../../etc/passwd",
        "./../x",
        "src//..//x",
        "C:/Windows/**",
        "src\\..\\x",
        "{src,/etc}/**",
        "{src,..}/x",
        "x{a,~/b}",
        ".git/hooks/**",
        "vendor/lib/.git/config",
        ".jonggrang/memory/**",
        "src/\nx",
    ] {
        assert!(unsafe_offer_path(bad).is_some(), "{bad:?} passed");
    }
    for good in [
        "src/**",
        "./api/**",
        "**/*.rs",
        "docs/a..b.md",
        ".github/workflows/ci.yml",
        ".gitignore",
        "{src,tests}/**",
        "a~b/c",
    ] {
        assert_eq!(unsafe_offer_path(good), None, "{good:?} refused");
    }

    // The offering side refuses to send one.
    let (db, da) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let b = SqliteLedger::open(db.path()).unwrap();
    let a = SqliteLedger::open(da.path()).unwrap();
    let pa = peer("host-a", "a");
    let mut t = new_task("evil");
    t.paths = vec!["src/**".into(), "/home/u/.ssh/**".into()];
    let e = b.peer_task_offer(&pa, None, "web", "lead", &t).unwrap_err();
    assert!(e.to_string().contains("relative"), "{e}");
    t.paths = vec!["src/**".into(), "{x,~/.ssh}/**".into()];
    let e = b.peer_task_offer(&pa, None, "web", "lead", &t).unwrap_err();
    assert!(e.to_string().contains("home directory"), "{e}");
    let e = b
        .peer_task_offer(&pa, None, "../web", "lead", &new_task("evil"))
        .unwrap_err();
    assert!(e.to_string().contains("project name"), "{e}");
    assert!(b.peer_pending("host-a").unwrap().is_empty());

    // A hostile (or patched) sender skips that check: the receiver refuses
    // the offer back, never lists it as waiting, and logs it.
    b.peer_task_offer(&pa, None, "web", "lead", &new_task("evil"))
        .unwrap();
    for r in b.peer_pending("host-a").unwrap() {
        let mut o: Offer = serde_json::from_str(&r.body).unwrap();
        o.paths = vec!["api/**".into(), "../../.ssh/**".into()];
        let pt = a
            .peer_task_offered(
                "host-b",
                "b",
                &r.sender,
                &serde_json::to_string(&o).unwrap(),
            )
            .unwrap();
        assert_eq!(pt.status, "refused");
        assert!(pt.reason.contains("../../.ssh/**"), "{}", pt.reason);
        b.peer_settle("host-a", &r.id, "delivered").unwrap();
    }
    assert!(a.peer_task_accept("b/evil", "human").is_err());
    assert!(a.get_task("evil").is_err());
    let logged: Vec<_> = a
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "peer.task_refused")
        .collect();
    assert_eq!(logged.len(), 1);
    assert!(logged[0].data["reason"]
        .as_str()
        .unwrap()
        .contains("climbs out"));
    carry(&a, "host-b", &b, "host-a", "a");
    let p = b.peer_task_get("evil@a").unwrap().unwrap();
    assert_eq!(p.status, "refused");
    assert!(p.as_task().note.unwrap().contains("inside the project"));

    // A path-like reply project is refused too (the reply goes to the
    // peer's only project).
    let body = serde_json::to_string(&Offer {
        id: "evil2".into(),
        title: "x".into(),
        paths: vec!["src/**".into()],
        from_project: "../../etc".into(),
        ..Offer::default()
    })
    .unwrap();
    let pt = a.peer_task_offered("host-b", "b", "lead", &body).unwrap();
    assert_eq!(pt.status, "refused");
    assert!(pt.reason.contains("from_project"), "{}", pt.reason);
    assert_eq!(pt.offer.from_project, "");
}

#[test]
fn offers_need_an_id_and_no_deps_and_auto_reads_the_config() {
    let d = tempfile::tempdir().unwrap();
    let b = SqliteLedger::open(d.path()).unwrap();
    let pa = peer("host-a", "a");
    let mut t = new_task("y");
    t.id = None;
    assert!(b.peer_task_offer(&pa, None, "web", "lead", &t).is_err());
    let mut t = new_task("y");
    t.deps = vec!["t1".into()];
    assert!(b.peer_task_offer(&pa, None, "web", "lead", &t).is_err());
    assert!(!auto_accept(d.path()));
    std::fs::write(d.path().join("jonggrang.yaml"), "peer_tasks: auto\n").unwrap();
    assert!(auto_accept(d.path()));
    assert_eq!(split_proxy("t1@a"), Some(("t1", "a")));
    assert_eq!(split_proxy("t1"), None);
}

#[test]
fn task_wait_on_a_proxy_wakes_when_the_peer_finishes() {
    let (db, da) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let b = SqliteLedger::open(db.path()).unwrap();
    let a = SqliteLedger::open(da.path()).unwrap();
    b.register_agent(AgentInfo {
        id: "w1".into(),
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
    let mut mine = new_task("mine");
    mine.accept = None;
    b.add_task(mine).unwrap();
    assert_eq!(b.next_task("w1").unwrap().unwrap().id, "mine");
    assert!(b.wait_task("w1", Some("ghost@a"), None, "").is_err());
    b.peer_task_offer(&peer("host-a", "a"), None, "web", "lead", &new_task("s"))
        .unwrap();
    let r = b
        .wait_task("w1", Some("s@a"), None, "needs the schema")
        .unwrap();
    assert!(matches!(r, WaitResult::Waiting { .. }), "{r:?}");
    let w = b.waits().unwrap().pop().unwrap();
    let proxies = || b.peer_proxy_tasks().unwrap();
    assert_eq!(crate::wait::wake_reason(&w, &proxies(), &[]), None);

    carry(&b, "host-a", &a, "host-b", "b");
    a.peer_task_accept("b/s", "lead").unwrap();
    a.write(|tx| {
        tx.execute(
            "UPDATE tasks SET status = 'done', note = 'beef' WHERE id = 's'",
            [],
        )
        .ctx("t")
    })
    .unwrap();
    a.peer_task_sync().unwrap();
    carry(&a, "host-b", &b, "host-a", "a");
    assert!(matches!(
        crate::wait::wake_reason(&w, &proxies(), &[]),
        Some(crate::wait::Wake::Done { .. })
    ));
}
