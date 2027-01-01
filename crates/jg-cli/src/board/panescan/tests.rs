use super::*;
use jg_hook::harness::state::{from_notification, PromptKind, Signal};
use serde_json::json;
use std::sync::Mutex;

/// Claude Code's Bash permission prompt (synthetic, same layout): 4 rows.
const BASH_PROMPT: &str = "\
────────────────────────────────────────────────────────────────────────────
 Bash command

   cargo clean -p jg-cli
   Remove build artifacts

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and don't ask again for cargo clean commands in /home/me/code/app
   3. Yes, and switch to auto mode
   4. No, and tell Claude what to do differently (esc)

 Esc to cancel · Tab to add additional instructions
";

/// Claude Code's trust-folder dialog at startup (synthetic, same layout).
const TRUST_PROMPT: &str = "\
╭──────────────────────────────────────────────────────────────────────────╮
│ Do you trust the files in this folder?                                   │
│                                                                          │
│ /home/me/code/app                                                        │
│                                                                          │
│ ❯ 1. Yes, proceed                                                        │
│   2. No, exit                                                            │
╰──────────────────────────────────────────────────────────────────────────╯
   Enter to confirm · Esc to exit
";

const IDLE_SCREEN: &str = "\
╭──────────────────────────────────────────────────────────────────────────╮
│ >                                                                        │
╰──────────────────────────────────────────────────────────────────────────╯
  ? for shortcuts
";

fn setup(dir: &std::path::Path) -> Project {
    let p = crate::project::open_unchecked(dir).unwrap();
    p.ledger
        .register_agent(AgentInfo {
            id: "a2".into(),
            name: "worker-1".into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: Some("w1:p2".into()),
            status: "idle".into(),
            context_used: None,
            last_seen: crate::style::now(),
        })
        .unwrap();
    p
}

fn round(p: &Project, screen: &Mutex<String>, live: &str) -> Vec<String> {
    let agents = p.ledger.list_agents().unwrap();
    let live: HashMap<String, String> = agents
        .iter()
        .map(|a| (a.id.clone(), live.to_string()))
        .collect();
    let read = |_: &str| Some(screen.lock().unwrap().clone());
    tick(p, &read, &agents, &live)
}

fn state(p: &Project) -> AgentStateRow {
    p.ledger.agent_state("a2").unwrap().unwrap()
}

#[test]
fn panescan_permission_prompt_gets_the_four_rows_and_the_tool() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    // The hook path: PreToolUse names the call, then the notification.
    p.ledger
        .record_agent_signal("a2", &Signal::Working)
        .unwrap();
    p.ledger
        .record_pending_tool("a2", "Bash", Some("cargo clean -p jg-cli"))
        .unwrap();
    let sig = from_notification(
        "claude",
        &json!({"message": "Claude needs your permission to use Bash",
                "notification_type": "permission_prompt"}),
    )
    .unwrap();
    assert!(matches!(
        sig,
        Signal::Prompt {
            kind: PromptKind::Permission,
            ..
        }
    ));
    p.ledger.record_agent_signal("a2", &sig).unwrap();
    let s = state(&p);
    assert_eq!(s.state, AgentState::NeedsInput);
    assert_eq!(s.detail.kind.as_deref(), Some("permission"));
    assert_eq!(s.detail.tool.as_deref(), Some("Bash"));
    assert_eq!(s.detail.target.as_deref(), Some("cargo clean -p jg-cli"));
    assert_eq!(s.detail.options_source.as_deref(), Some("fallback"));
    assert_eq!(s.detail.answer_keys, ["1", "2", "3"]);

    // The board reads the pane: four rows, source pane.
    let screen = Mutex::new(BASH_PROMPT.to_string());
    round(&p, &screen, "blocked");
    let s = state(&p);
    assert_eq!(s.detail.options_source.as_deref(), Some("pane"));
    assert_eq!(s.detail.answer_keys, ["1", "2", "3", "4"]);
    assert_eq!(s.detail.options[3].key, "4");
    assert_eq!(
        s.detail.options[3].label,
        "No, and tell Claude what to do differently (esc)"
    );
    assert_eq!(s.detail.options[2].label, "Yes, and switch to auto mode");
    assert_eq!(s.detail.tool.as_deref(), Some("Bash"), "tool kept");

    // The same notification again keeps the pane's options.
    p.ledger.record_agent_signal("a2", &sig).unwrap();
    assert_eq!(state(&p).detail.answer_keys, ["1", "2", "3", "4"]);

    // A second round with the same screen changes nothing.
    let before = p.ledger.events_since(0).unwrap().len();
    round(&p, &screen, "blocked");
    assert_eq!(p.ledger.events_since(0).unwrap().len(), before);
}

#[test]
fn panescan_trust_dialog_is_needs_input_until_it_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    let screen = Mutex::new(TRUST_PROMPT.to_string());
    let log = round(&p, &screen, "unknown");
    assert!(log.iter().any(|l| l.contains("trust dialog")), "{log:?}");
    let s = state(&p);
    assert_eq!(s.state, AgentState::NeedsInput);
    assert_eq!(s.detail.kind.as_deref(), Some("trust_folder"));
    assert_eq!(s.detail.dialog.as_deref(), Some("trust"));
    assert_eq!(
        s.detail.text.as_deref(),
        Some("Do you trust the files in this folder?")
    );
    assert_eq!(s.detail.answer_keys, ["1", "2"]);
    assert_eq!(s.detail.options[0].label, "Yes, proceed");
    assert_eq!(s.detail.options_source.as_deref(), Some("pane"));

    // Answered: the harness's idle screen. Back to idle.
    *screen.lock().unwrap() = IDLE_SCREEN.to_string();
    round(&p, &screen, "idle");
    let s = state(&p);
    assert_eq!(s.state, AgentState::Idle);
    assert_eq!(s.detail, StateDetail::default());
}

#[test]
fn panescan_fresh_hook_state_wins_over_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let p = setup(dir.path());
    p.ledger
        .record_agent_signal("a2", &Signal::Working)
        .unwrap();
    // A working agent's terminal is not scanned at all.
    let screen = Mutex::new(TRUST_PROMPT.to_string());
    round(&p, &screen, "working");
    assert_eq!(state(&p).state, AgentState::Working);
    // Scanned (terminal idle), but the hook reported just now.
    round(&p, &screen, "idle");
    assert_eq!(state(&p).state, AgentState::Working);
    // An idle agent with the plain prompt: nothing to do.
    p.ledger
        .record_agent_signal("a2", &Signal::Stopped { message: None })
        .unwrap();
    *screen.lock().unwrap() = IDLE_SCREEN.to_string();
    round(&p, &screen, "idle");
    assert_eq!(state(&p).state, AgentState::Idle);
}

#[test]
fn panescan_should_scan_rules() {
    let a = |status: &str, pane: Option<&str>| AgentInfo {
        id: "a2".into(),
        name: "w".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: pane.map(str::to_string),
        status: status.into(),
        context_used: None,
        last_seen: 0,
    };
    let row = |st| AgentStateRow {
        agent: "a2".into(),
        state: st,
        since: 0,
        detail: StateDetail::default(),
    };
    assert!(should_scan(&a("idle", Some("p")), None, None));
    assert!(!should_scan(&a("gone", Some("p")), None, None));
    assert!(!should_scan(&a("idle", None), None, None));
    let w = row(AgentState::Working);
    assert!(!should_scan(
        &a("idle", Some("p")),
        Some(&w),
        Some("working")
    ));
    assert!(should_scan(
        &a("idle", Some("p")),
        Some(&w),
        Some("blocked")
    ));
    let n = row(AgentState::NeedsInput);
    assert!(should_scan(
        &a("idle", Some("p")),
        Some(&n),
        Some("working")
    ));
}
