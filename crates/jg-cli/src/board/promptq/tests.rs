use super::*;
use crate::fakecandi::{agent_info, FakeCandi};
use jg_core::agentstate::StateDetail;
use serde_json::Value;
use std::sync::{Arc, Mutex};

fn setup(dir: &std::path::Path) -> Project {
    let p = crate::project::open_unchecked(dir).unwrap();
    for (id, name, pane) in [("a1", "lead", "w1:p1"), ("a2", "worker-1", "w1:p2")] {
        p.ledger
            .register_agent(AgentInfo {
                id: id.into(),
                name: name.into(),
                aliases: vec![],
                role: if id == "a1" { Role::Lead } else { Role::Worker },
                kind: "claude".into(),
                pane_id: Some(pane.into()),
                status: "idle".into(),
                context_used: None,
                last_seen: crate::style::now(),
            })
            .unwrap();
    }
    p
}

fn candi(dir: &std::path::Path, status: Arc<Mutex<Value>>) -> FakeCandi {
    FakeCandi::start(dir, move |method, _| match method {
        "agent.get" => Ok(status.lock().unwrap().clone()),
        "agent.prompt" => Ok(json!({"type": "agent_prompted"})),
        _ => Ok(json!({"type": "ok"})),
    })
}

fn round(p: &Project, c: &FakeCandi, live_status: &str) -> Vec<String> {
    let h = Candi::with_socket(c.socket.clone());
    let agents = p.ledger.list_agents().unwrap();
    let mut live: HashMap<String, String> = agents
        .iter()
        .map(|a| (a.id.clone(), live_status.to_string()))
        .collect();
    tick(p, &h, &agents, &mut live)
}

fn prompted(c: &FakeCandi) -> Vec<String> {
    c.calls("agent.prompt")
        .iter()
        .map(|v| v["params"]["text"].as_str().unwrap_or("").to_string())
        .collect()
}

#[test]
fn board_promptq_waits_for_idle_then_delivers_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let status = Arc::new(Mutex::new(agent_info("w1:p2", "working", None, true)));
    let c = candi(dir.path(), status.clone());
    p.ledger
        .set_agent_state("a2", AgentState::Working, StateDetail::default())
        .unwrap();
    p.ledger
        .prompt_enqueue("worker-1", "lead", "first", false)
        .unwrap();
    p.ledger
        .prompt_enqueue("worker-1", "lead", "second", false)
        .unwrap();
    round(&p, &c, "working");
    assert!(prompted(&c).is_empty(), "never typed mid-turn");

    p.ledger
        .set_agent_state("a2", AgentState::Idle, StateDetail::default())
        .unwrap();
    *status.lock().unwrap() = agent_info("w1:p2", "idle", None, true);
    let log = round(&p, &c, "idle");
    assert_eq!(prompted(&c), ["first"]);
    assert!(
        log.iter().any(|l| l.contains("delivered queued prompt")),
        "{log:?}"
    );
    // The idle is stale until the agent's state moves after the delivery.
    round(&p, &c, "idle");
    assert_eq!(prompted(&c), ["first"], "one prompt per turn");
    let ev: Vec<String> = p
        .ledger
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "agent.prompt")
        .map(|e| e.data["status"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ev, ["queued", "queued", "delivered"]);
    assert_eq!(p.ledger.prompt_list(Some("a2")).unwrap()[0].body, "second");
}

#[test]
fn board_promptq_delivers_to_a_blocked_agent() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let status = Arc::new(Mutex::new(agent_info("w1:p2", "idle", None, true)));
    let c = candi(dir.path(), status);
    p.ledger
        .set_agent_state("a2", AgentState::Blocked, StateDetail::default())
        .unwrap();
    p.ledger
        .prompt_enqueue("worker-1", "lead", "here is what you need", false)
        .unwrap();
    round(&p, &c, "idle");
    assert_eq!(
        prompted(&c),
        ["here is what you need"],
        "a blocked agent waits at its prompt"
    );
}

#[test]
fn board_promptq_send_now_interrupts_a_busy_agent() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let status = Arc::new(Mutex::new(agent_info("w1:p2", "working", None, true)));
    let c = candi(dir.path(), status);
    p.ledger
        .set_agent_state("a2", AgentState::Working, StateDetail::default())
        .unwrap();
    let q = p
        .ledger
        .prompt_enqueue("a2", "lead", "stop that", false)
        .unwrap();
    p.ledger.prompt_send_now(q.id, true).unwrap();
    round(&p, &c, "working");
    let keys = c.calls("pane.send_keys");
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0]["params"]["keys"], json!(["esc"]));
    let typed = c.calls("pane.send_input");
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0]["params"]["text"], "stop that");
    assert_eq!(
        p.ledger.prompt_get(q.id).unwrap().status,
        promptq::DELIVERED
    );
}

#[test]
fn board_promptq_answer_is_typed_into_a_question() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let status = Arc::new(Mutex::new(agent_info("w1:p2", "blocked", None, true)));
    let c = candi(dir.path(), status);
    p.ledger
        .set_agent_state("a2", AgentState::NeedsInput, StateDetail::text("Proceed?"))
        .unwrap();
    p.ledger
        .prompt_enqueue("a2", "lead", "not now", false)
        .unwrap();
    p.ledger.prompt_enqueue("a2", "lead", "yes", true).unwrap();
    round(&p, &c, "blocked");
    assert!(
        c.calls("pane.send_input").is_empty(),
        "the head is no answer"
    );
    let head = p.ledger.prompt_head("a2").unwrap().unwrap();
    p.ledger.prompt_cancel(head.id).unwrap();
    round(&p, &c, "blocked");
    let typed = c.calls("pane.send_input");
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0]["params"]["text"], "yes");
}

#[test]
fn board_promptq_drops_a_removed_agents_queue_and_tells_the_sender() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let status = Arc::new(Mutex::new(agent_info("w1:p2", "idle", None, true)));
    let c = candi(dir.path(), status);
    let q = p
        .ledger
        .prompt_enqueue("a2", "lead", "later", false)
        .unwrap();
    let mut gone = p.ledger.get_agent("a2").unwrap();
    gone.status = "gone".into();
    p.ledger.register_agent(gone).unwrap();
    p.ledger.forget_agent("a2").unwrap();
    let log = round(&p, &c, "idle");
    assert!(log.iter().any(|l| l.contains("dropped")), "{log:?}");
    assert_eq!(p.ledger.prompt_get(q.id).unwrap().status, promptq::DROPPED);
    let notes = p.inbox.unread("a1").unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].from, JONGGRANG);
    assert!(notes[0].body.contains("dropped"), "{}", notes[0].body);
    assert!(prompted(&c).is_empty());
}
