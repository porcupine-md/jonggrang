use super::*;
use jg_proto::{AgentInfo, Ledger, NewTask, Role};

fn setup() -> (tempfile::TempDir, SqliteLedger, String) {
    let d = tempfile::tempdir().unwrap();
    let l = SqliteLedger::open(d.path()).unwrap();
    l.register_agent(AgentInfo {
        id: "a1".into(),
        name: "worker-1".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
    let t = l
        .add_task(NewTask {
            id: None,
            title: "t".into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec!["src/**".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    (d, l, t.id)
}

#[test]
fn latest_note_wins_and_is_trimmed() {
    let (_d, l, id) = setup();
    assert_eq!(l.task_note(&id).unwrap(), None);
    l.add_task_note(&id, "a1", "first").unwrap();
    let n = l.add_task_note(&id, "a1", "  done: x\nleft: y  ").unwrap();
    assert_eq!(n.text, "done: x\nleft: y");
    let got = l.task_note(&id).unwrap().unwrap();
    assert_eq!(
        (got.by.as_str(), got.text.as_str()),
        ("a1", "done: x\nleft: y")
    );
}

#[test]
fn refuses_empty_secret_and_finished() {
    let (_d, l, id) = setup();
    assert!(l.add_task_note(&id, "a1", "  ").is_err());
    let secret = format!("key {}", "ghp_".to_string() + &"a".repeat(36));
    assert!(l.add_task_note(&id, "a1", &secret).is_err());
    assert!(l.add_task_note("nope", "a1", "x").is_err());
    l.set_status(&id, TaskStatus::Done, None).unwrap();
    let e = l.add_task_note(&id, "a1", "late").unwrap_err().to_string();
    assert!(e.contains("done"), "{e}");
}

#[test]
fn long_notes_are_cut() {
    let (_d, l, id) = setup();
    let n = l.add_task_note(&id, "a1", &"x".repeat(9000)).unwrap();
    assert_eq!(n.text.chars().count(), NOTE_MAX_CHARS + 1);
}

#[test]
fn checkpoint_is_asked_once_per_task_and_agent() {
    let (_d, l, id) = setup();
    assert!(l.ask_checkpoint(&id, "a1", 61).unwrap());
    assert!(!l.ask_checkpoint(&id, "a1", 70).unwrap());
    assert!(l.ask_checkpoint(&id, "a2", 65).unwrap());
    let asked = l
        .events_since(0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == ASKED_EVENT)
        .count();
    assert_eq!(asked, 2);
}
