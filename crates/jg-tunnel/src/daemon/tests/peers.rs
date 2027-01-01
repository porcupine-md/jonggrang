//! Two in-process daemons paired as peers, over iroh (local, no relay)
//! and over lite: pairing, a link, send/ack, revoke, and who may open what.

use super::*;
use crate::peer::{Envelope, MemOutbox, Outbox, PeerMode, PeerStore};

struct PeerHost {
    h: Host,
    outbox: Arc<MemOutbox>,
    inbox: Arc<MemInbox>,
}

async fn peer_host(name: &str, lite: bool) -> PeerHost {
    let (io, outbox, inbox) = PeerIo::memory();
    let name = name.to_string();
    let h = host_with(Duration::from_secs(10), move |c| {
        c.peer_io = io;
        c.peer_name = name;
        if lite {
            c.lite = vec!["127.0.0.1:0".parse().unwrap()];
        }
    })
    .await;
    PeerHost { h, outbox, inbox }
}

fn store(p: &PeerHost) -> PeerStore {
    PeerStore::load(&crate::peer::peers_path(&p.h.dir)).unwrap()
}

/// A's user approves the first peer request.
fn invite(a: &PeerHost) -> (String, tokio::task::JoinHandle<Option<(String, bool)>>) {
    let mut o = a.h.d.offer_peer_pair(
        PeerMode::Control,
        vec!["api".into()],
        None,
        Duration::from_secs(60),
    );
    let code = o.code.clone();
    let task = tokio::spawn(async move {
        let a = o.requests.recv().await?;
        let got = (a.name.clone(), a.peer);
        a.answer(Answer::Approve);
        Some(got)
    });
    (code, task)
}

fn join(code: &str, transport: Option<&str>, peer_lite: Vec<String>) -> PeerJoin {
    PeerJoin {
        code: code.into(),
        name_there: "bee".into(),
        name_here: "ay".into(),
        transport: transport.map(str::to_string),
        peer_lite,
        ..Default::default()
    }
}

async fn grant(o: Offered) -> std::result::Result<Decision, String> {
    assert_eq!(o.mode, PeerMode::Control);
    assert_eq!(o.name, "alpha");
    Ok(Decision {
        granted: PeerMode::ReadOnly,
        projects: vec!["web".into()],
    })
}

fn msg(to: &str, body: &str) -> Envelope {
    Envelope {
        id: String::new(),
        seq: 0,
        kind: "msg".into(),
        from: "worker-2".into(),
        to: to.into(),
        project: "api".into(),
        at: 0,
        body: body.into(),
    }
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

fn check_rows(a: &PeerHost, b: &PeerHost) {
    let (aid, bid) = (a.h.d.id().to_string(), b.h.d.id().to_string());
    let on_a = store(a);
    let row = on_a.get(&bid).expect("A saved B");
    assert_eq!(row.name, "bee");
    assert_eq!(
        (row.granted, row.received),
        (PeerMode::Control, PeerMode::ReadOnly)
    );
    assert_eq!(row.projects, vec!["api".to_string()]);
    let on_b = store(b);
    let row = on_b.get(&aid).expect("B saved A");
    assert_eq!(row.name, "ay");
    assert_eq!(
        (row.granted, row.received),
        (PeerMode::ReadOnly, PeerMode::Control)
    );
    assert_eq!(row.projects, vec!["web".to_string()]);
    assert!(events(&a.h, "pair")
        .iter()
        .any(|e| e.kind.as_deref() == Some("peer")));
}

/// B sends A a message, A acks it; then A removes B and B learns it.
async fn send_ack_revoke(a: &PeerHost, b: &PeerHost, transport: &str) {
    let (aid, bid) = (a.h.d.id().to_string(), b.h.d.id().to_string());
    let env =
        b.h.d
            .peer_send(&aid, msg("lead", "hello over the peer link"))
            .unwrap();
    assert_eq!(env.seq, 1);
    until("A delivers the message", || {
        !a.inbox.got.lock().unwrap().is_empty()
    })
    .await;
    until("B gets the ack", || b.outbox.unacked(&aid).is_empty()).await;
    let got = a.inbox.got.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].0, bid);
    assert_eq!(got[0].1.body, "hello over the peer link");
    assert!(b
        .outbox
        .log
        .lock()
        .unwrap()
        .iter()
        .any(|(_, id, st)| *id == env.id && st == "delivered"));
    assert_eq!(a.h.d.peer_online(&bid), Some(transport));
    assert_eq!(b.h.d.peer_online(&aid), Some(transport));
    assert!(events(&a.h, "msg_in").len() == 1);
    assert!(events(&b.h, "msg_out").len() == 1);

    // A removes B: the live link closes with a revoke, B stops dialing.
    PeerStore::update(&crate::peer::peers_path(&a.h.dir), |s| {
        s.remove(&bid);
        Ok(())
    })
    .unwrap();
    a.h.d.reload_peers().unwrap();
    until("B sees the revoke", || {
        store(b).get(&aid).is_some_and(|p| p.revoked_by_peer)
    })
    .await;
    until("both links down", || {
        a.h.d.peer_online(&bid).is_none() && b.h.d.peer_online(&aid).is_none()
    })
    .await;
    assert!(events(&a.h, "revoke")
        .iter()
        .any(|e| e.device.as_deref() == Some(bid.as_str())));
    assert!(b.h.d.peer_send(&aid, msg("lead", "again")).is_err());
}

/// A removes B while no link is up (B offline); B dials later and must
/// learn it was revoked (not a plain refusal): it marks A revoked by
/// peer, drops its queue, logs it and stops dialing.
async fn offline_revoke(a: &PeerHost, b: &PeerHost) {
    let (aid, bid) = (a.h.d.id().to_string(), b.h.d.id().to_string());
    assert!(a.h.d.peer_online(&bid).is_none());
    PeerStore::update(&crate::peer::peers_path(&a.h.dir), |s| {
        s.remove(&bid);
        Ok(())
    })
    .unwrap();
    a.h.d.reload_peers().unwrap();
    assert!(store(a).was_removed(&bid));

    let env =
        b.h.d
            .peer_send(&aid, msg("lead", "after the revoke"))
            .unwrap();
    until("B learns it was revoked", || {
        store(b).get(&aid).is_some_and(|p| p.revoked_by_peer)
    })
    .await;
    until("B drops its queue", || b.outbox.unacked(&aid).is_empty()).await;
    assert!(b
        .outbox
        .log
        .lock()
        .unwrap()
        .iter()
        .any(|(_, id, st)| *id == env.id && st.contains("revoked by peer")));
    assert!(events(&b.h, "revoke")
        .iter()
        .any(|e| e.device.as_deref() == Some(aid.as_str())));
    assert!(a.inbox.got.lock().unwrap().is_empty());
    assert!(b.h.d.peer_send(&aid, msg("lead", "again")).is_err());
    // No more dials: A logs no further refusal of B's key.
    let refused = events(&a.h, "refuse").len();
    b.h.d.tick_peers();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(events(&a.h, "refuse").len(), refused);

    // Pairing the key again forgets the removal.
    let mut s = store(a);
    s.upsert(
        store(b)
            .get(&aid)
            .cloned()
            .map(|mut p| {
                p.id = bid.clone();
                p
            })
            .unwrap(),
    )
    .unwrap();
    assert!(!s.was_removed(&bid));
}

#[tokio::test]
async fn offline_revoke_is_learned_over_iroh() {
    let a = peer_host("alpha", false).await;
    let b = peer_host("beta", false).await;
    let (code, approver) = invite(&a);
    b.h.d
        .pair_peer_iroh(
            a.h.d.ticket().addr,
            &join(&code, Some("iroh"), vec![]),
            grant,
        )
        .await
        .unwrap();
    approver.await.unwrap();
    offline_revoke(&a, &b).await;
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn offline_revoke_is_learned_over_lite() {
    let a = peer_host("alpha", true).await;
    let b = peer_host("beta", true).await;
    let addr = a.h.d.lite_addrs()[0];
    let (code, approver) = invite(&a);
    b.h.d
        .pair_peer_lite(
            addr,
            a.h.d.id(),
            &join(&code, Some("lite"), vec![addr.to_string()]),
            grant,
        )
        .await
        .unwrap();
    approver.await.unwrap();
    offline_revoke(&a, &b).await;
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

/// B's user declines over iroh: A must log (and `peer invite` print)
/// "declined", not "no answer" (B lingers until A read the decline).
#[tokio::test]
async fn a_decline_over_iroh_reaches_the_inviter() {
    let a = peer_host("alpha", false).await;
    let b = peer_host("beta", false).await;
    let (code, approver) = invite(&a);
    let err =
        b.h.d
            .pair_peer_iroh(
                a.h.d.ticket().addr,
                &join(&code, Some("iroh"), vec![]),
                |_o| async { Err::<Decision, String>("not today".into()) },
            )
            .await
            .unwrap_err();
    assert!(format!("{err:#}").contains("declined"), "{err:#}");
    approver.await.unwrap();
    let bid = b.h.d.id().to_string();
    until("A logs the decline", || {
        events(&a.h, "refuse").iter().any(|e| {
            e.device.as_deref() == Some(bid.as_str())
                && e.reason.as_deref().unwrap_or("").contains("declined")
        })
    })
    .await;
    assert!(!events(&a.h, "refuse").iter().any(|e| e
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("no answer")));
    assert!(store(&a).get(&bid).is_none());
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn peers_pair_link_and_revoke_over_iroh() {
    let a = peer_host("alpha", false).await;
    let b = peer_host("beta", false).await;
    let (code, approver) = invite(&a);
    let p =
        b.h.d
            .pair_peer_iroh(
                a.h.d.ticket().addr,
                &join(&code, Some("iroh"), vec![]),
                grant,
            )
            .await
            .unwrap();
    assert_eq!(p.id, a.h.d.id().to_string());
    assert_eq!(approver.await.unwrap(), Some(("bee".to_string(), true)));
    check_rows(&a, &b);

    // A peer key may not open device streams (term, exec, …) on A.
    let bt = &b.h.d.inner.tunnel;
    for kind in [StreamKind::Exec, StreamKind::Term] {
        let conn = bt
            .endpoint()
            .connect(a.h.d.ticket().addr, kind.alpn())
            .await
            .unwrap();
        let _ = conn.closed().await;
    }
    let refusals = events(&a.h, "refuse");
    for kind in ["exec", "term"] {
        assert!(
            refusals.iter().any(|e| e.kind.as_deref() == Some(kind)
                && e.reason
                    .as_deref()
                    .unwrap_or("")
                    .contains("a peer may not open")),
            "{kind}: {refusals:?}"
        );
    }

    send_ack_revoke(&a, &b, "iroh").await;
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn peers_pair_link_and_revoke_over_lite() {
    let a = peer_host("alpha", true).await;
    let b = peer_host("beta", true).await;
    let addr = a.h.d.lite_addrs()[0];
    let (code, approver) = invite(&a);
    let p =
        b.h.d
            .pair_peer_lite(
                addr,
                a.h.d.id(),
                &join(&code, Some("lite"), vec![addr.to_string()]),
                grant,
            )
            .await
            .unwrap();
    assert_eq!(p.lite.first(), Some(&addr.to_string()));
    assert_eq!(approver.await.unwrap(), Some(("bee".to_string(), true)));
    check_rows(&a, &b);
    send_ack_revoke(&a, &b, "lite").await;
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn a_device_key_cannot_open_the_peer_stream() {
    let a = peer_host("alpha", true).await;
    let seed = [42u8; 32];
    let key = SecretKey::from_bytes(&seed);
    let mut devices = Devices::load(&a.h.dir.devices()).unwrap();
    devices.upsert(Device {
        id: key.public().to_string(),
        name: "laptop".into(),
        mode: Mode::Full,
        added: now(),
        expires: None,
    });
    devices.save(&a.h.dir.devices()).unwrap();
    a.h.d.reload().unwrap();

    // Over iroh: the connection is closed with the refusal.
    let c = Tunnel::bind(
        key,
        Config {
            relay: Relay::Disabled,
            accept: vec![],
            address_lookup: false,
            mdns: false,
            bind_addr: Some("127.0.0.1:0".parse().unwrap()),
        },
    )
    .await
    .unwrap();
    let conn = c
        .endpoint()
        .connect(a.h.d.ticket().addr, PEER_ALPN)
        .await
        .unwrap();
    let why = conn.closed().await.to_string();
    assert!(why.contains("not a peer"), "{why}");

    // Over lite: the handshake is refused.
    let addr = a.h.d.lite_addrs()[0];
    let err = crate::lite::dial_stream(addr, &seed, a.h.d.id().as_bytes(), PEER_ALPN)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("not a peer"), "{err:#}");
    let refusals = events(&a.h, "refuse");
    assert!(refusals.len() >= 2, "{refusals:?}");

    // A device offer's code does not pair a peer.
    let o =
        a.h.d
            .offer_pair(Mode::Control, None, Duration::from_secs(60));
    let b = peer_host("beta", false).await;
    let err =
        b.h.d
            .pair_peer_iroh(a.h.d.ticket().addr, &join(&o.code, None, vec![]), grant)
            .await
            .unwrap_err();
    assert!(format!("{err:#}").contains("wrong or expired"), "{err:#}");
    assert!(store(&a).peers.is_empty() && store(&b).peers.is_empty());
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn a_mode_or_scope_change_reaches_the_other_side() {
    let a = peer_host("alpha", false).await;
    let b = peer_host("beta", false).await;
    let (code, approver) = invite(&a);
    b.h.d
        .pair_peer_iroh(
            a.h.d.ticket().addr,
            &join(&code, Some("iroh"), vec![]),
            grant,
        )
        .await
        .unwrap();
    approver.await.unwrap();
    let (aid, bid) = (a.h.d.id().to_string(), b.h.d.id().to_string());
    // The pairing told each side the scope it got there.
    assert_eq!(
        store(&a).get(&bid).unwrap().received_projects,
        Some(vec!["web".to_string()])
    );
    assert_eq!(
        store(&b).get(&aid).unwrap().received_projects,
        Some(vec!["api".to_string()])
    );

    // B raises A to control on web and docs: A learns it, with no message queued.
    PeerStore::update(&crate::peer::peers_path(&b.h.dir), |s| {
        let p = s.get_mut(&aid).unwrap();
        p.granted = PeerMode::Control;
        p.projects = vec!["web".into(), "docs".into()];
        Ok(())
    })
    .unwrap();
    b.h.d.reload_peers().unwrap();
    until("A sees control", || {
        let r = store(&a).get(&bid).cloned().unwrap();
        r.received == PeerMode::Control
            && r.received_projects == Some(vec!["web".to_string(), "docs".to_string()])
    })
    .await;
    until("B's mode envelope is acked", || {
        b.outbox.unacked(&aid).is_empty()
    })
    .await;
    assert!(events(&a.h, "mode_changed").iter().any(|e| e
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("control on web,docs (was read-only on web)")));
    assert!(a.inbox.got.lock().unwrap().is_empty(), "not a message");

    // And back down to read-only.
    PeerStore::update(&crate::peer::peers_path(&b.h.dir), |s| {
        s.get_mut(&aid).unwrap().granted = PeerMode::ReadOnly;
        Ok(())
    })
    .unwrap();
    b.h.d.reload_peers().unwrap();
    until("A sees read-only", || {
        store(&a).get(&bid).unwrap().received == PeerMode::ReadOnly
    })
    .await;

    // Agent sharing: off by default; B turns it on (`peer scope --agents
    // on`) and A learns it the same way, then off again.
    assert!(!store(&a).get(&bid).unwrap().received_agents);
    for on in [true, false] {
        PeerStore::update(&crate::peer::peers_path(&b.h.dir), |s| {
            s.get_mut(&aid).unwrap().agents = on;
            Ok(())
        })
        .unwrap();
        b.h.d.reload_peers().unwrap();
        until("A sees the agent sharing", || {
            store(&a).get(&bid).unwrap().received_agents == on
        })
        .await;
    }
    assert!(events(&a.h, "mode_changed").iter().any(|e| e
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("read-only on web,docs, agents shared (was read-only on web,docs)")));
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

#[tokio::test]
async fn invite_as_names_us_there_unless_the_adder_names_us() {
    let a = peer_host("alpha", false).await;
    let b = peer_host("beta", false).await;
    let mut o = a.h.d.offer_peer_pair_as(
        PeerMode::Control,
        vec!["api".into()],
        None,
        Duration::from_secs(60),
        Some("staging".into()),
    );
    let code = o.code.clone();
    let approver = tokio::spawn(async move {
        let a = o.requests.recv().await.unwrap();
        a.answer(Answer::Approve);
    });
    let mut j = join(&code, Some("iroh"), vec![]);
    j.name_here = String::new();
    let p =
        b.h.d
            .pair_peer_iroh(a.h.d.ticket().addr, &j, |o: Offered| async move {
                assert_eq!(o.name, "staging");
                Ok(Decision {
                    granted: PeerMode::ReadOnly,
                    projects: vec![],
                })
            })
            .await
            .unwrap();
    approver.await.unwrap();
    assert_eq!(p.name, "staging", "B names A as A asked");
    assert_eq!(
        store(&a).get(&b.h.d.id().to_string()).unwrap().name,
        "bee",
        "A names B as B asked (name_there)"
    );
    a.h.d.shutdown().await;
    b.h.d.shutdown().await;
}

/// A revoke that is never acked within the retry window is given up
/// (logged once); the removal itself stays (a later dial is still told).
#[tokio::test]
async fn an_unacked_revoke_is_given_up_after_the_window() {
    let (io, _, _) = PeerIo::memory();
    let h = host_with(Duration::from_secs(10), move |c| {
        c.peer_io = io;
        c.revoke_retry.window = Duration::ZERO;
    })
    .await;
    let path = crate::peer::peers_path(&h.dir);
    let gone = crate::peer::Peer {
        id: iroh::SecretKey::generate().public().to_string(),
        name: "gone".into(),
        iroh: None,
        lite: vec!["127.0.0.1:9".into()],
        transport: Some("lite".into()),
        granted: PeerMode::ReadOnly,
        received: PeerMode::ReadOnly,
        projects: vec![],
        added: 0,
        expires: None,
        revoked_by_peer: false,
        received_projects: None,
        agents: false,
        received_agents: false,
    };
    let id = gone.id.clone();
    PeerStore::update(&path, |s| {
        s.upsert(gone)?;
        s.remove(&id);
        Ok(())
    })
    .unwrap();
    h.d.reload_peers().unwrap();
    h.d.revoke_due();
    let s = PeerStore::load(&path).unwrap();
    assert_eq!(s.removed[0].revoke, Some(crate::peer::RevokeState::GaveUp));
    assert!(s.was_removed(&id));
    h.d.revoke_due();
    let gave_up = events(&h, "revoke_gave_up");
    assert_eq!(gave_up.len(), 1);
    assert_eq!(gave_up[0].device.as_deref(), Some(id.as_str()));
    assert!(events(&h, "revoke_sent").is_empty());
}
