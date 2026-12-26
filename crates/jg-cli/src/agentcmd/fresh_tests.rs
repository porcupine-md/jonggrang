//! fresh-reuses-slot: `agent add --fresh` takes a gone worker's name, a
//! too-full gone worker restarts fresh, the board prunes gone workers.
use super::*;

fn agent(id: &str, name: &str, role: Role, status: &str) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: (status != "gone").then(|| format!("p{id}")),
        status: status.into(),
        context_used: None,
        last_seen: 0,
    }
}

#[test]
fn fresh_slot_takes_the_lowest_gone_name_of_that_role_and_harness() {
    let mut pi = agent("a5", "worker-1", Role::Worker, "gone");
    pi.kind = "pi".into();
    let agents = vec![
        agent("a2", "worker-7", Role::Worker, "gone"),
        agent("a3", "worker-3", Role::Worker, "gone"),
        agent("a4", "worker-2", Role::Worker, "idle"), // running: never
        pi,                                            // other harness
        agent("a6", "reviewer-1", Role::Reviewer, "gone"), // other role
        agent("a7", "worker-4", Role::Worker, "gone"),
    ];
    let none = |_: &str| false;
    let got = fresh_slot(&agents, Role::Worker, "claude", none, none).unwrap();
    assert_eq!(got.name, "worker-3");
    // One holding a task, or one the team file names, is never taken.
    let got = fresh_slot(&agents, Role::Worker, "claude", |id| id == "a3", none).unwrap();
    assert_eq!(got.name, "worker-4");
    let got = fresh_slot(&agents, Role::Worker, "claude", none, |n| n == "worker-3").unwrap();
    assert_eq!(got.name, "worker-4");
    assert!(fresh_slot(&agents, Role::Worker, "codex", none, none).is_none());
    let got = fresh_slot(&agents, Role::Reviewer, "claude", none, none).unwrap();
    assert_eq!(got.name, "reviewer-1");
}

#[test]
fn too_full_is_only_a_worker_above_the_threshold() {
    let mut w = agent("a2", "worker-1", Role::Worker, "gone");
    assert_eq!(too_full(&w, 70), None, "unknown context");
    w.context_used = Some(0.7);
    assert_eq!(too_full(&w, 70), None, "at the threshold");
    w.context_used = Some(0.83);
    assert_eq!(too_full(&w, 70), Some(83));
    assert_eq!(too_full(&w, 100), None, "100 = never");
    let mut r = w.clone();
    r.role = Role::Reviewer;
    assert_eq!(too_full(&r, 70), None);
    r.role = Role::Lead;
    assert_eq!(too_full(&r, 70), None);
}

#[test]
fn fresh_note_keeps_the_earlier_note() {
    let n = fresh_note("worker-2", 91, Some("half of the parser is done"));
    assert!(n.contains("worker-2") && n.contains("91%"), "{n}");
    assert!(n.contains("jonggrang diff"), "{n}");
    assert!(
        n.ends_with("Earlier note: half of the parser is done"),
        "{n}"
    );
    assert!(!fresh_note("w", 80, Some("  ")).contains("Earlier"));
}

#[test]
fn prune_due_is_gone_workers_without_a_task_past_the_limit() {
    let now = 10_000;
    let mut old = agent("a2", "worker-1", Role::Worker, "gone");
    old.last_seen = now - 31 * 60;
    let mut recent = agent("a3", "worker-2", Role::Worker, "gone");
    recent.last_seen = now - 10 * 60;
    let mut holder = agent("a4", "worker-3", Role::Worker, "gone");
    holder.last_seen = 0;
    let mut live = agent("a5", "worker-4", Role::Worker, "idle");
    live.last_seen = 0;
    let mut rev = agent("a6", "reviewer-1", Role::Reviewer, "gone");
    rev.last_seen = 0;
    let mut lead = agent("a1", "lead", Role::Lead, "gone");
    lead.last_seen = 0;
    let agents = vec![old, recent, holder, live, rev, lead];
    let task = |id: &str| id == "a4";
    assert_eq!(prune_due(&agents, task, now, 30), vec!["a2".to_string()]);
    assert!(prune_due(&agents, task, now, 0).is_empty(), "0 = never");
}

#[test]
fn a_too_full_restart_notes_the_task_and_tells_the_lead() {
    let dir = tempfile::tempdir().unwrap();
    let p = crate::project::open_unchecked(dir.path()).unwrap();
    p.ledger
        .register_agent(agent("a1", "lead", Role::Lead, "idle"))
        .unwrap();
    let mut w = agent("a2", "worker-1", Role::Worker, "idle");
    p.ledger.register_agent(w.clone()).unwrap();
    p.ledger
        .add_task(NewTask {
            id: Some("parse".into()),
            title: "parse".into(),
            goal: "parse it".into(),
            role: Role::Worker,
            paths: vec!["src/parse/**".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    p.ledger.next_task("a2").unwrap().expect("claimed");
    p.ledger.add_task_note("parse", "a2", "lexer done").unwrap();

    // Under the threshold: nothing happens.
    w.context_used = Some(0.5);
    assert_eq!(restart_fresh_if_full(&p, &w), None);
    assert!(p.inbox.unread("a1").unwrap().is_empty());

    w.context_used = Some(0.9);
    assert_eq!(restart_fresh_if_full(&p, &w), Some(90));
    let note = p.ledger.task_note("parse").unwrap().unwrap().text;
    assert!(
        note.contains("90%") && note.ends_with("lexer done"),
        "{note}"
    );
    // The task stays its own.
    assert_eq!(
        p.ledger.current_task("a2").unwrap().map(|t| t.id),
        Some("parse".into())
    );
    let mail = p.inbox.unread("a1").unwrap();
    assert_eq!(mail.len(), 1);
    assert!(
        mail[0].body.contains("worker-1") && mail[0].body.contains("task parse"),
        "{}",
        mail[0].body
    );
    // No broadcast: other workers' task_done is not held up.
    assert!(p.inbox.unread("a2").unwrap().is_empty());
}

#[test]
fn prune_tick_forgets_quietly_and_frees_the_name() {
    let dir = tempfile::tempdir().unwrap();
    let p = crate::project::open_unchecked(dir.path()).unwrap();
    p.ledger
        .register_agent(agent("a1", "lead", Role::Lead, "idle"))
        .unwrap();
    let mut g = agent("a2", "worker-1", Role::Worker, "gone");
    g.last_seen = 1; // long ago (register_agent keeps a non-zero last_seen)
    p.ledger.register_agent(g).unwrap();
    let agents = p.ledger.list_agents().unwrap();
    let mut eng = crate::engine::Engine::new(false);
    prune_tick(&p, &agents, &mut eng).unwrap();
    assert!(p.ledger.resolve_agent("worker-1").unwrap().is_none());
    assert!(p.inbox.unread("a1").unwrap().is_empty());
}
