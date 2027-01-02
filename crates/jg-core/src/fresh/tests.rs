//! The restart-fresh guard against a real ledger.
use super::*;
use jg_proto::{Ledger, NewTask};

fn agent(id: &str, name: &str, role: Role, status: &str) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: None,
        status: status.into(),
        context_used: None,
        last_seen: 0,
    }
}

fn task(id: &str, path: &str) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: id.into(),
        goal: String::new(),
        role: Role::Worker,
        paths: vec![path.into()],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    }
}

/// w1 (a1) holds t1; w2 (a2) is registered but gone unless `two_free`.
fn setup(two_free: bool) -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    l.register_agent(agent("a1", "w1", Role::Worker, "idle"))
        .unwrap();
    let st = if two_free { "idle" } else { "gone" };
    l.register_agent(agent("a2", "w2", Role::Worker, st))
        .unwrap();
    l.add_task(task("t1", "src/**")).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    (d, l)
}

fn refused(l: &SqliteLedger, who: &str) -> String {
    match l.next_task(who) {
        Err(Error::Refused(m)) => m,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn after_a_handoff_the_giver_cannot_claim_until_restarted_fresh() {
    let (_d, l) = setup(false);
    l.heartbeat("w1", Some("working"), Some(0.95)).unwrap();
    l.handoff_task("w1", "half done", None).unwrap();
    assert!(l
        .fresh_mark("a1")
        .unwrap()
        .unwrap()
        .contains("handed off t1"));
    let m = refused(&l, "w1");
    assert!(
        m.starts_with("restart first: w1 handed off t1 at 95% context"),
        "{m}"
    );
    assert!(m.contains("jonggrang agent restart w1"), "{m}");
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Queued);

    // A fresh launch registers with status `starting` and no context.
    l.register_agent(agent("a1", "w1", Role::Worker, "starting"))
        .unwrap();
    assert!(l.fresh_mark("a1").unwrap().is_none());
    // No one else is free: the fresh session may take its old task back.
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
}

#[test]
fn context_at_the_limit_refuses_a_claim_without_a_handoff() {
    let (_d, l) = setup(false);
    l.add_task(task("t2", "docs/**")).unwrap();
    l.register_agent(agent("a3", "w3", Role::Worker, "idle"))
        .unwrap();
    l.heartbeat("w3", None, Some(0.92)).unwrap();
    let m = refused(&l, "w3");
    assert!(m.contains("context is at 92% (limit 90%)"), "{m}");
    // The limit follows the watchdog's setting.
    l.set_context_limit(95).unwrap();
    assert_eq!(l.next_task("w3").unwrap().unwrap().id, "t2");
}

#[test]
fn limit_zero_turns_the_guard_off() {
    let (_d, l) = setup(false);
    l.set_context_limit(0).unwrap();
    l.heartbeat("w1", None, Some(0.99)).unwrap();
    l.handoff_task("w1", "x", None).unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
}

#[test]
fn a_handed_off_task_goes_to_another_free_agent_first() {
    let (_d, l) = setup(true);
    l.add_task(task("t2", "docs/**")).unwrap();
    l.handoff_task("w1", "over", None).unwrap();
    // w1 restarts fresh; w2 is free too, so w1 is given t2, not t1.
    l.register_agent(agent("a1", "w1", Role::Worker, "starting"))
        .unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t2");
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    // The record is spent once claimed.
    assert!(l.get_meta(&handed_key("t1")).unwrap().is_none());
}

#[test]
fn a_busy_or_too_full_other_agent_does_not_hold_the_task_back() {
    let (_d, l) = setup(true);
    l.heartbeat("w2", None, Some(0.97)).unwrap();
    l.handoff_task("w1", "over", None).unwrap();
    l.register_agent(agent("a1", "w1", Role::Worker, "starting"))
        .unwrap();
    // w2 is too full to claim: w1's fresh session takes t1 back.
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
}

#[test]
fn a_named_recipient_needs_no_preference_record() {
    let (_d, l) = setup(true);
    l.handoff_task("w1", "yours", Some("w2")).unwrap();
    assert!(l.get_meta(&handed_key("t1")).unwrap().is_none());
    assert!(l.fresh_mark("a1").unwrap().is_some());
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
}

fn held(l: &SqliteLedger, t: &str) -> Vec<String> {
    l.leases()
        .unwrap()
        .into_iter()
        .filter(|x| x.task_id == t && !crate::leases_park::is_parked(x))
        .map(|x| x.holder)
        .collect()
}

/// Put a stale held lease back on queued t1, as an older jonggrang's
/// handoff left it.
fn stale_lease(l: &SqliteLedger, holder: &str) {
    l.write(|tx| {
        tx.execute(
            "INSERT INTO leases (task_id, glob, holder, acquired_at) VALUES ('t1', 'src/**', ?1, 0)",
            [holder],
        )
        .ctx("stale")?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn handoff_releases_every_lease_of_the_task() {
    let (_d, l) = setup(true);
    assert_eq!(held(&l, "t1"), vec!["a1"]);
    l.handoff_task("w1", "over", None).unwrap();
    assert!(held(&l, "t1").is_empty(), "a queued task holds no lease");
    // Named recipient: no lease either, only the reservation.
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    assert_eq!(held(&l, "t1"), vec!["a2"]);
    l.register_agent(agent("a3", "w3", Role::Worker, "idle"))
        .unwrap();
    l.handoff_task("w2", "yours", Some("w3")).unwrap();
    assert!(held(&l, "t1").is_empty());
    assert_eq!(l.next_task("w3").unwrap().unwrap().id, "t1");
    assert_eq!(held(&l, "t1"), vec!["a3"]);
}

#[test]
fn a_queued_task_with_its_own_stale_leases_is_claimable() {
    let (_d, l) = setup(true);
    l.handoff_task("w1", "over", None).unwrap();
    stale_lease(&l, "a1");
    assert_eq!(l.claimable_for("w2").unwrap()[0].id, "t1");
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    assert_eq!(held(&l, "t1"), vec!["a2"]);
}

#[test]
fn a_restarted_agent_reclaims_its_task_when_nothing_else_is_there() {
    // w2 is idle and "free" but does not take it (busy elsewhere, another
    // profile…): the giver's fresh session must not be left with nothing.
    let (_d, l) = setup(true);
    l.heartbeat("w1", Some("working"), Some(0.95)).unwrap();
    l.handoff_task("w1", "over", None).unwrap();
    l.register_agent(agent("a1", "w1", Role::Worker, "starting"))
        .unwrap();
    assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
    assert_eq!(held(&l, "t1"), vec!["a1"]);
}

#[test]
fn every_requeue_releases_held_leases() {
    let (_d, l) = setup(true);
    // Agent stop / forget / gone go through set_status(Queued).
    l.set_status("t1", TaskStatus::Queued, Some("assignee w1 gone"))
        .unwrap();
    assert!(held(&l, "t1").is_empty());
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
}

#[test]
fn retry_repairs_a_queued_task_with_stale_leases() {
    let (_d, l) = setup(true);
    l.handoff_task("w1", "over", None).unwrap();
    // Nothing to repair: still refused, with a reason.
    match l.retry("t1") {
        Err(Error::Refused(m)) => assert!(m.contains("holds no leases"), "{m}"),
        o => panic!("{o:?}"),
    }
    stale_lease(&l, "a1");
    let t = l.retry("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued);
    assert!(held(&l, "t1").is_empty());
    let ev = l.events_since(0).unwrap();
    assert!(ev.iter().any(|e| e.kind == "lease.healed"
        && e.data["why"] == "task retry"
        && e.data["leases"][0]["holder"] == "a1"));
}

#[test]
fn heal_releases_leases_of_queued_tasks_only() {
    let (_d, l) = setup(true);
    l.add_task(task("t2", "docs/**")).unwrap();
    assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t2");
    l.handoff_task("w1", "over", None).unwrap();
    stale_lease(&l, "a1");
    let freed = l.heal_queued_leases().unwrap();
    assert_eq!(freed, vec![("t1".into(), "src/**".into(), "a1".into())]);
    assert!(held(&l, "t1").is_empty());
    assert_eq!(held(&l, "t2"), vec!["a2"], "a claimed task keeps its lease");
    assert!(l.heal_queued_leases().unwrap().is_empty());
}
