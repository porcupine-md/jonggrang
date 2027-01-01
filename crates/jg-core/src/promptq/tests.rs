use super::*;
use crate::agentstate::StateDetail;

fn setup() -> (tempfile::TempDir, SqliteLedger) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    for (id, name) in [("a1", "w1"), ("a2", "w2")] {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    (d, l)
}

fn bodies(l: &SqliteLedger, agent: &str) -> Vec<String> {
    l.prompt_list(Some(agent))
        .unwrap()
        .into_iter()
        .map(|p| p.body)
        .collect()
}

fn statuses(l: &SqliteLedger) -> Vec<String> {
    l.events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == EVENT)
        .map(|e| e.data["status"].as_str().unwrap_or("").to_string())
        .collect()
}

/// Deliver like the board does: claim the head, then mark it delivered.
fn deliver_head(l: &SqliteLedger, agent: &str) -> Option<String> {
    let h = l.prompt_head(agent).unwrap()?;
    assert!(l.prompt_claim(h.id).unwrap());
    l.prompt_delivered(h.id, "test").unwrap();
    Some(h.body)
}

#[test]
fn promptq_is_fifo_per_agent_with_positions() {
    let (_d, l) = setup();
    let a = l.prompt_enqueue("w1", "lead", "one", false).unwrap();
    let b = l.prompt_enqueue("a1", "lead", "two", false).unwrap();
    let c = l.prompt_enqueue("w2", "lead", "other", false).unwrap();
    assert_eq!((a.agent.as_str(), a.position), ("a1", 1));
    assert_eq!(b.position, 2);
    assert_eq!(c.position, 1);
    assert_eq!(bodies(&l, "w1"), ["one", "two"]);
    let all = l.prompt_list(None).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(deliver_head(&l, "a1").as_deref(), Some("one"));
    assert_eq!(l.prompt_get(b.id).unwrap().position, 1);
    assert_eq!(deliver_head(&l, "a1").as_deref(), Some("two"));
    assert_eq!(deliver_head(&l, "a1"), None);
    assert_eq!(l.prompt_get(a.id).unwrap().status, DELIVERED);
    assert!(l.prompt_last_delivered("a1").unwrap().is_some());
    assert_eq!(l.prompt_last_delivered("a2").unwrap(), None);
    assert!(l.prompt_enqueue("nobody", "lead", "x", false).is_err());
    assert!(l.prompt_enqueue("w1", "lead", "  ", false).is_err());
}

#[test]
fn promptq_cancel_removes_from_queue_and_only_while_queued() {
    let (_d, l) = setup();
    let a = l.prompt_enqueue("w1", "lead", "one", false).unwrap();
    let b = l.prompt_enqueue("w1", "lead", "two", false).unwrap();
    let c = l.prompt_cancel(a.id).unwrap();
    assert_eq!(c.status, CANCELLED);
    assert_eq!(bodies(&l, "w1"), ["two"]);
    assert!(l.prompt_cancel(a.id).is_err(), "cancelled twice");
    assert!(l.prompt_claim(b.id).unwrap());
    assert!(l.prompt_cancel(b.id).is_err(), "delivery started");
    assert!(l.prompt_cancel(999).is_err());
    assert_eq!(statuses(&l), ["queued", "queued", "cancelled"]);
}

#[test]
fn promptq_send_now_jumps_the_queue_and_is_due_when_busy() {
    let (_d, l) = setup();
    l.prompt_enqueue("w1", "lead", "one", false).unwrap();
    l.prompt_enqueue("w1", "lead", "two", false).unwrap();
    let c = l.prompt_enqueue("w1", "lead", "urgent", false).unwrap();
    let n = l.prompt_send_now(c.id, true).unwrap();
    assert!(n.now && n.interrupt);
    assert_eq!(n.position, 1);
    assert_eq!(bodies(&l, "w1"), ["urgent", "one", "two"]);
    let working = l
        .set_agent_state("w1", AgentState::Working, StateDetail::default())
        .unwrap()
        .unwrap();
    let head = l.prompt_head("a1").unwrap().unwrap();
    assert!(due(&head, Some(&working), false, None, now()));
    assert_eq!(deliver_head(&l, "a1").as_deref(), Some("urgent"));
    // The rest stays FIFO and waits for idle.
    let head = l.prompt_head("a1").unwrap().unwrap();
    assert_eq!(head.body, "one");
    assert!(!due(&head, Some(&working), true, None, now()));
    assert!(l.prompt_send_now(c.id, false).is_err(), "already delivered");
}

fn st(state: AgentState, since: i64) -> AgentStateRow {
    AgentStateRow {
        agent: "a1".into(),
        state,
        since,
        detail: StateDetail::default(),
    }
}

#[test]
fn promptq_due_follows_agent_state() {
    let (_d, l) = setup();
    l.prompt_enqueue("w1", "lead", "plain", false).unwrap();
    let plain = l.prompt_head("a1").unwrap().unwrap();
    let mut answer = plain.clone();
    answer.answer = true;
    let t = 1_000;
    use AgentState::*;
    assert!(due(&plain, Some(&st(Idle, t)), true, None, t));
    assert!(
        !due(&plain, Some(&st(Idle, t)), false, None, t),
        "pane not ready"
    );
    assert!(!due(&plain, Some(&st(Working, t)), true, None, t));
    assert!(!due(&plain, Some(&st(NeedsInput, t)), true, None, t));
    assert!(due(&answer, Some(&st(NeedsInput, t)), false, None, t));
    assert!(
        due(&plain, Some(&st(Blocked, t)), true, None, t),
        "blocked waits at its prompt"
    );
    assert!(!due(&plain, Some(&st(Blocked, t)), false, None, t));
    assert!(
        !due(&plain, Some(&st(Blocked, t - 10)), true, Some(t), t + 1),
        "stale blocked"
    );
    assert!(!due(&plain, Some(&st(Failed, t)), true, None, t));
    // No state reported yet: the terminal decides.
    assert!(due(&plain, None, true, None, t));
    assert!(!due(&plain, None, false, None, t));
    // Right after a delivery the old idle is stale ...
    assert!(!due(&plain, Some(&st(Idle, t - 10)), true, Some(t), t + 1));
    // ... until the state moved after it, or the settle time passed.
    assert!(due(&plain, Some(&st(Idle, t + 2)), true, Some(t), t + 2));
    assert!(due(
        &plain,
        Some(&st(Idle, t - 10)),
        true,
        Some(t),
        t + SETTLE_SECS
    ));
}

#[test]
fn promptq_one_delivery_across_board_restarts() {
    let (d, l) = setup();
    let a = l.prompt_enqueue("w1", "lead", "once", false).unwrap();
    let b = l.prompt_enqueue("w1", "lead", "next", false).unwrap();
    assert!(l.prompt_claim(a.id).unwrap());
    assert!(!l.prompt_claim(a.id).unwrap(), "claimed twice");
    // The board dies mid-type: a new board (new ledger handle) recovers.
    drop(l);
    let l = SqliteLedger::open(d.path()).unwrap();
    assert_eq!(l.prompt_head("a1").unwrap().unwrap().id, b.id);
    let rec = l.prompt_recover(0).unwrap();
    assert_eq!(rec.len(), 1);
    assert_eq!(rec[0].status, DELIVERED);
    assert!(rec[0].note.is_some());
    assert!(l.prompt_recover(0).unwrap().is_empty());
    assert!(!l.prompt_claim(a.id).unwrap());
    // A claim younger than the grace period is left alone (a live board).
    assert!(l.prompt_claim(b.id).unwrap());
    assert!(l.prompt_recover(60).unwrap().is_empty());
    // A failed type puts it back in its place.
    l.prompt_release(b.id, "pane gone").unwrap();
    assert_eq!(l.prompt_head("a1").unwrap().unwrap().id, b.id);
    assert_eq!(statuses(&l), ["queued", "queued", "delivered"]);
}

#[test]
fn promptq_dropped_when_the_agent_is_removed() {
    let (_d, l) = setup();
    let a = l.prompt_enqueue("w1", "lead", "bye", false).unwrap();
    l.prompt_enqueue("w2", "lead", "stays", false).unwrap();
    assert!(l.prompt_drop_removed().unwrap().is_empty());
    let mut gone = l.get_agent("a1").unwrap();
    gone.status = "gone".into();
    l.register_agent(gone).unwrap();
    l.forget_agent("a1").unwrap();
    let dropped = l.prompt_drop_removed().unwrap();
    assert_eq!(dropped.len(), 1);
    assert_eq!((dropped[0].id, dropped[0].sender.as_str()), (a.id, "lead"));
    assert_eq!(dropped[0].status, DROPPED);
    assert!(l.prompt_list(Some("a1")).unwrap().is_empty());
    assert_eq!(bodies(&l, "w2"), ["stays"]);
    assert!(l.prompt_drop_removed().unwrap().is_empty());
}

#[test]
fn promptq_events_redact_bodies_but_delivery_keeps_them() {
    let (_d, l) = setup();
    let secret = ["postgres:", "//u:", "hunter2pw", "@db/x"].concat();
    let body = format!("use {secret} please");
    l.prompt_enqueue("w1", "lead", &body, false).unwrap();
    let ev = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .find(|e| e.kind == EVENT)
        .unwrap();
    let shown = ev.data["body"].as_str().unwrap();
    assert!(!shown.contains("hunter2pw"), "{shown}");
    assert_eq!(ev.agent.as_deref(), Some("a1"));
    assert_eq!(ev.data["position"], 1);
    assert_eq!(l.prompt_head("a1").unwrap().unwrap().body, body);
    let long = "x".repeat(EVENT_BODY_MAX_CHARS * 2);
    assert_eq!(preview(&long).chars().count(), EVENT_BODY_MAX_CHARS + 1);
}
