//! `Operator::events` on both paths against the spec host (tests/common):
//! long-poll (`events_wait`) when the server offers no push, and
//! `events/subscribe` + `notifications/jonggrang/events` when it does. Both
//! surface the server's `reset` as a synthetic event, keep a cursor and
//! resume from it.
#![cfg(unix)]

mod common;

use std::time::Duration;

use common::{spec_host_with, SpecHost};
use jg_tunnel::daemon::Answer;
use jg_tunnel::mode::Mode as HostMode;
use jonggrang_sdk::{
    Client, DeviceKey, EventFilter, EventStream, Operator, Relays, Session, EVENTS_NOTIFICATION,
};
use serde_json::{json, Value};

fn timeout<F: std::future::Future>(f: F) -> tokio::time::Timeout<F> {
    tokio::time::timeout(Duration::from_secs(20), f)
}

async fn operator(h: &SpecHost) -> (Session, Operator) {
    let mut offer =
        h.d.offer_pair(HostMode::Control, None, Duration::from_secs(60));
    let code = offer.code.clone();
    let approver = tokio::spawn(async move {
        let a = offer.requests.recv().await.unwrap();
        a.answer(Answer::Approve);
    });
    let c = Client::new(DeviceKey::generate())
        .with_relays(Relays::Disabled)
        .with_bind_addr("127.0.0.1:0".parse().unwrap())
        .with_client_name("events-test");
    let ticket = h.d.ticket().encode().parse().unwrap();
    let m = c.pair(&ticket, &code, "events device").await.unwrap();
    approver.await.unwrap();
    let session = c.connect(&m).await.unwrap();
    let op = timeout(session.operator()).await.unwrap().unwrap();
    (session, op)
}

async fn next(s: &mut EventStream) -> Value {
    timeout(s.next()).await.unwrap().unwrap().unwrap()
}

/// The script from now: two events (cursor c2), the reset (c3), then
/// task.claimed (c4).
async fn the_script(s: &mut EventStream) {
    let e = next(s).await;
    assert_eq!(e["kind"], "pane.agent_status_changed");
    assert_ne!(s.cursor().as_deref(), Some("c2"), "mid-page cursor");
    assert_eq!(next(s).await["kind"], "task.done");
    assert_eq!(s.cursor().as_deref(), Some("c2"));
    assert_eq!(next(s).await, json!({"kind": "reset", "cursor": "c3"}));
    assert_eq!(s.cursor().as_deref(), Some("c3"));
    let e = next(s).await;
    assert_eq!(
        (e["kind"].as_str(), e["task"].as_str()),
        (Some("task.claimed"), Some("t9"))
    );
    assert_eq!(s.cursor().as_deref(), Some("c4"));
}

fn calls_of(h: &SpecHost, tool: &str) -> Vec<Value> {
    h.calls()
        .into_iter()
        .filter(|c| c["tool"] == tool)
        .map(|c| c["arguments"].clone())
        .collect()
}

#[tokio::test]
async fn long_poll_surfaces_reset_and_resumes_from_a_cursor() {
    let h = spec_host_with(false, false).await;
    let (session, op) = operator(&h).await;
    assert!(!op.pushes_events());
    let p = op.with_project("app");
    let filter = EventFilter {
        projects: vec!["app".into(), "web".into()],
        kinds: vec!["task".into()],
        timeout: Some(1),
        ..EventFilter::default()
    };

    let mut s = p.events(filter.clone());
    assert!(!s.is_push());
    assert_eq!(s.cursor(), None);
    the_script(&mut s).await;
    drop(s);
    let polls = calls_of(&h, "events_wait");
    assert_eq!(
        polls[0],
        json!({"projects": ["app", "web"], "kinds": ["task"], "timeout": 1})
    );
    assert_eq!(polls[1]["cursor"], "c2");
    assert!(calls_of(&h, "events/subscribe").is_empty());

    // Resume after c3: only what came later.
    let mut s = p.events_from(EventFilter::default(), "c3");
    assert_eq!(s.cursor().as_deref(), Some("c3"));
    assert_eq!(next(&mut s).await["kind"], "task.claimed");
    assert_eq!(s.cursor().as_deref(), Some("c4"));
    drop(s);
    let last = calls_of(&h, "events_wait")
        .into_iter()
        .find(|a| a["cursor"] == "c3" && a.get("projects").is_none())
        .unwrap();
    assert_eq!(last["project"], "app", "the handle's project");

    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}

#[tokio::test]
async fn push_subscribes_routes_notifications_and_unsubscribes_on_drop() {
    let h = spec_host_with(false, true).await;
    let (session, op) = operator(&h).await;
    assert!(op.pushes_events());
    let mut notes = op.notifications();

    let mut s = op.events(EventFilter {
        kinds: vec!["task".into(), "pane".into()],
        timeout: Some(5),
        ..EventFilter::default()
    });
    assert!(s.is_push());
    the_script(&mut s).await;
    let subs = calls_of(&h, "events/subscribe");
    assert_eq!(subs.len(), 1);
    let sub = subs[0]["subscription"].as_str().unwrap().to_string();
    assert!(sub.starts_with("sdk-"), "{sub}");
    assert_eq!(subs[0]["kinds"], json!(["task", "pane"]));
    assert!(subs[0].get("timeout").is_none(), "{}", subs[0]);
    assert!(subs[0].get("cursor").is_none(), "{}", subs[0]);

    // Every notification is also broadcast.
    let n = timeout(notes.recv()).await.unwrap().unwrap();
    assert_eq!(n.method, EVENTS_NOTIFICATION);
    assert_eq!(n.params["subscription"], sub.as_str());
    assert_eq!(n.params["cursor"], "c2");

    drop(s);
    let unsub = timeout(async {
        loop {
            if let Some(a) = calls_of(&h, "events/unsubscribe").pop() {
                return a;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(unsub, json!({"subscription": sub}));
    assert!(calls_of(&h, "events_wait").is_empty(), "no long-poll");

    // Resume from a cursor, and from one the server forgot (reset).
    let mut s = op.events_from(EventFilter::default(), "c3");
    assert_eq!(next(&mut s).await["kind"], "task.claimed");
    assert_eq!(s.cursor().as_deref(), Some("c4"));
    let mut t = op.events_from(EventFilter::default(), "gone");
    assert_eq!(next(&mut t).await, json!({"kind": "reset", "cursor": "c3"}));
    assert_eq!(next(&mut t).await["kind"], "task.claimed");
    let subs = calls_of(&h, "events/subscribe");
    assert_eq!(subs[1]["cursor"], "c3");
    assert_eq!(subs[2]["cursor"], "gone");
    assert_ne!(subs[1]["subscription"], subs[2]["subscription"]);

    // A filter with `output` needs events_wait: it long-polls.
    let s = op.events(EventFilter {
        pane: Some("w1:p1".into()),
        output: Some("done".into()),
        ..EventFilter::default()
    });
    assert!(!s.is_push());

    op.close().await;
    session.close().await;
    h.d.shutdown().await;
}
