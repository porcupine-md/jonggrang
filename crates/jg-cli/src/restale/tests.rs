//! Stale-binary restarts against a ledger, a fake installed binary and a
//! fake restarter (the real one shells out to `agent stop` + `restart`).
use super::*;
use jg_proto::{NewTask, TaskStatus};
use std::cell::RefCell;

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
}

impl Restarter for Fake {
    fn restart(&self, id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("restart {id}"));
        Ok(())
    }
    fn hide(&self, id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("hide {id}"));
        Ok(())
    }
}

impl Fake {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }
}

fn agent(id: &str, name: &str, role: Role) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: Some(format!("p{id}")),
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    }
}

struct World {
    _d: tempfile::TempDir,
    p: Project,
    exe: PathBuf,
    agents: Vec<AgentInfo>,
}

/// lead a1, worker-1 a2, worker-2 a3; every MCP server records `exe` (v1).
fn world(team: &str) -> World {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("jonggrang.yaml"), team).unwrap();
    let p = crate::project::open_unchecked(d.path()).unwrap();
    let exe = d.path().join("bin-jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let agents = vec![
        agent("a1", "lead", Role::Lead),
        agent("a2", "worker-1", Role::Worker),
        agent("a3", "worker-2", Role::Worker),
    ];
    for a in &agents {
        p.ledger.register_agent(a.clone()).unwrap();
        record_at(&p, &a.id, &exe);
    }
    World { _d: d, p, exe, agents }
}

/// A reinstall: a new file at the same path.
fn upgrade(w: &World, version: &str) {
    std::fs::remove_file(&w.exe).unwrap();
    std::fs::write(&w.exe, version).unwrap();
}

const TEAM: &str = "tabs:\n  - name: team\n    board: right\nagents:\n  - {name: lead, role: lead, harness: claude, tab: team}\n";

fn idle(ids: &[&str]) -> HashMap<String, String> {
    ids.iter().map(|i| (i.to_string(), "idle".to_string())).collect()
}

fn round(w: &World, live: &HashMap<String, String>, eng: &mut Engine, f: &Fake) {
    tick_with(&w.p, &w.agents, live, eng, f).unwrap();
}

fn inbox(w: &World, id: &str) -> Vec<String> {
    w.p.inbox.unread(id).unwrap().into_iter().map(|m| m.body).collect()
}

#[test]
fn an_idle_stale_agent_is_restarted_once_per_upgrade() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    let live = idle(&["a1", "a2", "a3"]);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty(), "nothing replaced yet");
    assert!(stale(&w.p, "a2").is_none());

    upgrade(&w, "v2-new");
    assert!(stale(&w.p, "a2").is_some());
    round(&w, &live, &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
    let told = inbox(&w, "a1");
    assert!(told.contains(&"worker-1 restarted on the new binary".to_string()), "{told:?}");
    // Its restarted server has not recorded the new binary yet: still
    // stale, but never restarted twice for one upgrade.
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty());
    // The new server records the new binary; the next upgrade restarts again.
    record_at(&w.p, "a2", &w.exe);
    assert!(stale(&w.p, "a2").is_none());
    upgrade(&w, "v3-newer");
    round(&w, &live, &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
}

#[test]
fn a_busy_agent_waits_until_its_task_is_out_of_its_hands() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .add_task(NewTask {
            id: Some("t1".into()),
            title: "t".into(),
            goal: "g".into(),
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
    w.p.ledger.next_task("a2").unwrap().expect("claimed");
    upgrade(&w, "v2-new");
    // worker-1 holds t1; worker-2 is mid-turn.
    let mut live = idle(&["a1", "a2"]);
    live.insert("a3".into(), "working".into());
    round(&w, &live, &mut eng, &f);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty());
    let notes: Vec<&String> = eng.log.iter().map(|(_, s)| s).collect();
    assert_eq!(
        notes.iter().filter(|s| s.contains("restart after its task t1")).count(),
        1,
        "noted once: {notes:?}"
    );
    // t1 goes to review, worker-2's turn ends: both restart.
    w.p.ledger.set_status("t1", TaskStatus::Review, Some("gate failed")).unwrap();
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
}

#[test]
fn the_lead_is_only_told_once() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    // Only the lead's server is old (the workers already run v2).
    upgrade(&w, "v2-new");
    record_at(&w.p, "a2", &w.exe);
    record_at(&w.p, "a3", &w.exe);
    let live = idle(&["a1", "a2", "a3"]);
    round(&w, &live, &mut eng, &f);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty(), "the lead is never restarted");
    let told = inbox(&w, "a1");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("/mcp"), "{told:?}");
}

#[test]
fn a_hidden_agent_goes_back_to_hidden() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger.hide_agent("a3", "team").unwrap();
    upgrade(&w, "v2-new");
    round(&w, &idle(&["a1", "a3"]), &mut eng, &f);
    assert_eq!(f.take(), ["restart a3", "hide a3"]);
}

#[test]
fn opt_out_restarts_and_tells_nobody() {
    let w = world(&format!("auto_restart_stale: false\n{TEAM}"));
    let (mut eng, f) = (Engine::new(false), Fake::default());
    upgrade(&w, "v2-new");
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert!(f.take().is_empty());
    assert!(inbox(&w, "a1").is_empty());
    let t = Team::load_or_default(w.p.root.as_path()).unwrap();
    assert!(!t.auto_restart_stale);
    // The default is left out of a written file.
    assert!(!serde_yaml::to_string(&Team::parse(TEAM).unwrap().compacted())
        .unwrap()
        .contains("auto_restart_stale"));
}
