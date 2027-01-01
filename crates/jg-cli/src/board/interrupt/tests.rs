use super::*;
use jg_core::agentstate::INTERRUPTED;
use jg_hook::harness::state::Signal;
use std::io::Write;

fn iso(t: i64) -> String {
    jg_core::memory::rfc3339(t)
}

fn setup(dir: &std::path::Path, harness: &str) -> (Project, PathBuf) {
    let p = crate::project::open_unchecked(dir).unwrap();
    p.ledger
        .register_agent(AgentInfo {
            id: "a2".into(),
            name: "worker-1".into(),
            aliases: vec![],
            role: Role::Worker,
            kind: harness.into(),
            pane_id: Some("w1:p2".into()),
            status: "idle".into(),
            context_used: None,
            last_seen: crate::style::now(),
        })
        .unwrap();
    let t = dir.join("session.jsonl");
    std::fs::write(&t, "").unwrap();
    p.ledger
        .record_agent_session(
            "a2",
            &AgentSession {
                harness: harness.into(),
                kind: "path".into(),
                value: t.display().to_string(),
                root: dir.display().to_string(),
            },
        )
        .unwrap();
    (p, t)
}

fn append(t: &std::path::Path, line: &str) {
    let mut f = std::fs::OpenOptions::new().append(true).open(t).unwrap();
    writeln!(f, "{line}").unwrap();
}

fn homes(dir: &std::path::Path) -> Homes {
    Homes {
        claude: dir.join("claude"),
        codex: dir.join("codex"),
    }
}

fn round(p: &Project, seen: &mut Seen, dir: &std::path::Path) -> Vec<String> {
    let agents = p.ledger.list_agents().unwrap();
    tick_with(p, &agents, seen, &homes(dir))
}

fn state(p: &Project) -> AgentStateRow {
    p.ledger.agent_state("a2").unwrap().unwrap()
}

fn claude_user(text: &str, at: i64) -> String {
    serde_json::json!({"type": "user", "timestamp": iso(at),
        "message": {"role": "user", "content": text}})
    .to_string()
}

#[test]
fn board_interrupt_claude_marker_makes_a_working_agent_idle() {
    let dir = tempfile::tempdir().unwrap();
    let (p, t) = setup(dir.path(), "claude");
    let mut seen = Seen::default();
    let now = crate::style::now();
    p.ledger
        .record_agent_signal("a2", &Signal::Working)
        .unwrap();
    append(&t, &claude_user("go", now));
    append(
        &t,
        &serde_json::json!({"type": "assistant", "timestamp": iso(now),
            "message": {"role": "assistant", "content": [{"type": "text", "text": "on it"}]}})
        .to_string(),
    );
    assert!(round(&p, &mut seen, dir.path()).is_empty());
    assert_eq!(state(&p).state, AgentState::Working);
    // esc: Claude Code writes the marker, fires no Stop hook.
    append(
        &t,
        &serde_json::json!({"type": "user", "timestamp": iso(now),
            "message": {"role": "user",
                        "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
        .to_string(),
    );
    append(&t, r#"{"type":"file-history-snapshot","snapshot":{}}"#);
    let log = round(&p, &mut seen, dir.path());
    assert_eq!(log, ["worker-1: turn interrupted, idle"]);
    let s = state(&p);
    assert_eq!(s.state, AgentState::Idle);
    assert_eq!(s.detail.text.as_deref(), Some(INTERRUPTED));
    // A new prompt (hook after the marker) works again; the old marker
    // does not end it.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    p.ledger
        .record_agent_signal("a2", &Signal::Working)
        .unwrap();
    assert!(round(&p, &mut seen, dir.path()).is_empty());
    assert_eq!(state(&p).state, AgentState::Working);
    // Its user entry lands: still working.
    append(&t, &claude_user("next", crate::style::now()));
    assert!(round(&p, &mut seen, dir.path()).is_empty());
    assert_eq!(state(&p).state, AgentState::Working);
}

#[test]
fn board_interrupt_without_a_marker_stays_working() {
    let dir = tempfile::tempdir().unwrap();
    let (p, t) = setup(dir.path(), "claude");
    let mut seen = Seen::default();
    let now = crate::style::now();
    p.ledger
        .record_agent_signal("a2", &Signal::Working)
        .unwrap();
    // The esc landed (agent_interrupt) but no marker was written: an
    // interrupted-looking text from the assistant is not one either.
    append(&t, &claude_user("go", now));
    append(
        &t,
        &serde_json::json!({"type": "assistant", "timestamp": iso(now),
            "message": {"role": "assistant",
                        "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
        .to_string(),
    );
    for _ in 0..3 {
        assert!(round(&p, &mut seen, dir.path()).is_empty());
    }
    assert_eq!(state(&p).state, AgentState::Working);
}

#[test]
fn board_interrupt_marker_per_harness() {
    let claude = format!(
        "{}\n{}\n{{\"type\":\"summary\"}}\n",
        claude_user("go", 100),
        claude_user("[Request interrupted by user for tool use]", 200)
    );
    assert_eq!(marker(Format::Claude, claude.as_bytes()), Some(200));
    // A partial trailing line (still being written) is skipped.
    let partial = format!("{claude}{{\"type\":\"user\",\"mess");
    assert_eq!(marker(Format::Claude, partial.as_bytes()), Some(200));
    let later = format!("{claude}{}\n", claude_user("again", 300));
    assert_eq!(marker(Format::Claude, later.as_bytes()), None);

    let codex = format!(
        "{}\n{}\n{}\n",
        r#"{"timestamp":"2027-01-01T10:00:00Z","type":"response_item","payload":{"type":"message","role":"user","content":[]}}"#,
        r#"{"timestamp":"2027-01-01T10:00:05.250Z","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}"#,
        r#"{"timestamp":"2027-01-01T10:00:06Z","type":"event_msg","payload":{"type":"token_count"}}"#,
    );
    let at = crate::report::parse_rfc3339("2027-01-01T10:00:05Z");
    assert_eq!(marker(Format::Codex, codex.as_bytes()), at);

    let pi = format!(
        "{}\n{}\n",
        r#"{"type":"message","timestamp":"2027-01-01T10:00:00Z","message":{"role":"user","content":"go"}}"#,
        r#"{"type":"message","message":{"role":"assistant","stopReason":"aborted","timestamp":1798797605000}}"#,
    );
    assert_eq!(marker(Format::Pi, pi.as_bytes()), Some(1_798_797_605));
    let done = pi.replace("aborted", "stop");
    assert_eq!(marker(Format::Pi, done.as_bytes()), None);
}
