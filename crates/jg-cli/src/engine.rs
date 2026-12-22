//! One orchestrator round, shared by `watch` (plain text) and `board` (TUI):
//! read live agent states from candi, reclaim tasks whose worker is gone,
//! deliver pending link messages to idle agents, nudge idle workers toward a
//! ready task and keep pane titles in step with the board.
use crate::link::deliver_pending;
use crate::project::Project;
use crate::style::now;
use jg_proto::*;
use jg_runtime::Candi;
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};

/// A claimed/running task whose assignee has been silent this long (and is
/// not seen working in candi) goes back to the queue.
pub const STALE_SECS: i64 = 600;
/// Engine log lines kept for display.
const LOG_KEEP: usize = 30;

/// What candi says about an agent's pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneLive {
    /// `pane.get` answered.
    Alive,
    /// `pane.get` said `pane_not_found`.
    Gone,
    /// No pane recorded, or candi not reachable: cannot tell.
    Unknown,
}

/// Why `t` should go back to the queue, if it should: its assignee is not
/// registered, its pane is gone, or it has been silent for [`STALE_SECS`]
/// without candi seeing it work. `live` is candi's status for the agent.
pub fn reclaim_reason(
    t: &Task,
    agent: Option<&AgentInfo>,
    pane: PaneLive,
    live: Option<&str>,
    now: i64,
) -> Option<String> {
    if !t.status.is_active() {
        return None;
    }
    let name = t.assignee.as_deref()?;
    let Some(a) = agent else {
        return Some(format!("{name} is not registered"));
    };
    if pane == PaneLive::Gone {
        return Some(format!(
            "pane {} closed",
            a.pane_id.as_deref().unwrap_or("?")
        ));
    }
    let silent = now - a.last_seen;
    if silent > STALE_SECS && live != Some("working") {
        return Some(format!("silent for {}m", silent / 60));
    }
    None
}

/// Title for an agent's pane: `worker-1 · claude · t1 Todo store`.
pub fn pane_title(a: &AgentInfo, task: Option<&Task>) -> String {
    let mut s = format!("{} · {}", a.name, a.kind);
    if let Some(t) = task {
        s.push_str(&format!(" · {} {}", t.id, t.title));
    }
    crate::style::trunc(&s, 72)
}

pub const BOARD_TITLE: &str = "board";

/// Result of one round.
pub struct Round {
    /// candi's status per agent name (only agents candi knows).
    pub live: HashMap<String, String>,
    /// candi reachable this round.
    pub candi: bool,
}

#[derive(Default)]
pub struct Engine {
    /// (agent, task, task revision) already nudged, by any process: read
    /// from `agent.nudged` events, so several boards/watches (or a restarted
    /// one) nudge once. A retried task has a new revision and is offered again.
    nudged: HashSet<(String, String, i64)>,
    /// Last event seq read into `nudged`.
    seen_seq: i64,
    /// Last title set per pane.
    titles: HashMap<String, String>,
    /// (unix time, action) newest last.
    pub log: VecDeque<(i64, String)>,
    /// When true, also print each action as an NDJSON line (watch --json).
    pub json: bool,
}

impl Engine {
    pub fn new(json: bool) -> Self {
        Engine {
            json,
            ..Default::default()
        }
    }

    pub fn note(&mut self, s: String) {
        if self.json {
            println!("{}", json!({"at": now(), "action": s}));
        }
        self.log.push_back((now(), s));
        while self.log.len() > LOG_KEEP {
            self.log.pop_front();
        }
    }

    pub fn tick(&mut self, p: &Project) -> anyhow::Result<Round> {
        let h = crate::link::candi_at(&p.root);
        let agents = p.ledger.list_agents()?;
        let mut live: HashMap<String, String> = HashMap::new();
        let mut panes: HashMap<String, PaneLive> = HashMap::new();
        for a in &agents {
            let state = match (&h, a.pane_id.as_deref().filter(|s| !s.is_empty())) {
                (Some(h), Some(pane)) => match h.pane_exists(pane) {
                    Ok(true) => {
                        if let Ok(st) = h.agent_status(pane) {
                            live.insert(a.name.clone(), st);
                        }
                        PaneLive::Alive
                    }
                    Ok(false) => {
                        live.insert(a.name.clone(), "gone".into());
                        PaneLive::Gone
                    }
                    Err(_) => PaneLive::Unknown,
                },
                _ => PaneLive::Unknown,
            };
            panes.insert(a.name.clone(), state);
        }

        self.reclaim(p, &agents, &panes, &live)?;

        if let Some(h) = &h {
            self.deliver(p, h, &agents, &mut live);
            self.nudge(p, h, &agents, &mut live)?;
            self.titles(p, h, &agents, &panes);
        }
        Ok(Round {
            live,
            candi: h.is_some(),
        })
    }

    fn reclaim(
        &mut self,
        p: &Project,
        agents: &[AgentInfo],
        panes: &HashMap<String, PaneLive>,
        live: &HashMap<String, String>,
    ) -> anyhow::Result<()> {
        let t_now = now();
        for t in p.ledger.list_tasks(None)? {
            let Some(name) = t.assignee.clone() else {
                continue;
            };
            let agent = agents.iter().find(|a| a.name == name);
            let pane = panes.get(&name).copied().unwrap_or(PaneLive::Unknown);
            let Some(why) =
                reclaim_reason(&t, agent, pane, live.get(&name).map(String::as_str), t_now)
            else {
                continue;
            };
            let note = format!("assignee {name} gone");
            match p.ledger.set_status(&t.id, TaskStatus::Queued, Some(&note)) {
                Ok(_) => {
                    let _ = p.ledger.emit(
                        "task.reclaimed",
                        Some(&t.id),
                        Some(&name),
                        json!({"reason": why, "from": t.status.as_str()}),
                    );
                    self.note(format!("reclaimed {} from {name} ({why})", t.id));
                }
                Err(e) => self.note(format!("reclaim {} failed: {e}", t.id)),
            }
        }
        Ok(())
    }

    fn deliver(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) {
        for a in agents.iter().filter(|a| a.status != "starting") {
            if live.get(&a.name).map(String::as_str) != Some("idle") {
                continue;
            }
            match deliver_pending(h, &p.ledger, &p.inbox, &a.name) {
                Ok(true) => {
                    live.insert(a.name.clone(), "working".into());
                    self.note(format!("delivered messages to {}", a.name));
                }
                Ok(false) => {}
                Err(e) => self.note(format!("delivery to {} failed: {e}", a.name)),
            }
        }
    }

    fn nudge(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) -> anyhow::Result<()> {
        for e in p.ledger.events_since(self.seen_seq)? {
            self.seen_seq = e.seq;
            if e.kind == "agent.nudged" {
                if let (Some(a), Some(t)) = (e.agent, e.task_id) {
                    let rev = e.data["rev"].as_i64().unwrap_or(0);
                    self.nudged.insert((a, t, rev));
                }
            }
        }
        let ready = p.ledger.ready_tasks()?;
        let leases = p.ledger.leases()?;
        let mut offered: HashSet<String> = HashSet::new();
        // "starting": `up` has not sent the kickoff yet.
        for a in agents
            .iter()
            .filter(|a| a.role != Role::Lead && a.status != "starting")
        {
            if live.get(&a.name).map(String::as_str) != Some("idle") {
                continue;
            }
            if p.ledger.current_task(&a.name)?.is_some() {
                continue;
            }
            let rest: Vec<Task> = ready
                .iter()
                .filter(|t| !offered.contains(&t.id))
                .cloned()
                .collect();
            let Some(t) = candidate(a, &rest, &leases) else {
                continue;
            };
            offered.insert(t.id.clone());
            if !self
                .nudged
                .insert((a.name.clone(), t.id.clone(), t.updated_at))
            {
                continue;
            }
            let Some(pane) = a.pane_id.as_deref() else {
                continue;
            };
            match h.prompt(pane, "There is a ready task for you: call task_next.") {
                Ok(()) => {
                    live.insert(a.name.clone(), "working".into());
                    let _ = p.ledger.emit(
                        "agent.nudged",
                        Some(&t.id),
                        Some(&a.name),
                        json!({"rev": t.updated_at}),
                    );
                    self.note(format!("nudged {} toward {}", a.name, t.id));
                }
                Err(e) => self.note(format!("nudge {} failed: {e}", a.name)),
            }
        }
        Ok(())
    }

    /// Set each live agent pane's title (and the board's) when it changed.
    fn titles(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        panes: &HashMap<String, PaneLive>,
    ) {
        let mut want: Vec<(String, String)> = Vec::new();
        for a in agents {
            if panes.get(&a.name) != Some(&PaneLive::Alive) {
                continue;
            }
            let Some(pane) = a.pane_id.clone() else {
                continue;
            };
            let task = p.ledger.current_task(&a.name).ok().flatten();
            want.push((pane, pane_title(a, task.as_ref())));
        }
        if let Some(b) = crate::link::board_pane(&p.root) {
            want.push((b, BOARD_TITLE.to_string()));
        }
        for (pane, title) in want {
            if self.titles.get(&pane) == Some(&title) {
                continue;
            }
            if h.set_title(&pane, &title).is_ok() {
                self.titles.insert(pane, title);
            }
        }
    }
}

/// The ready task `info` would get from `next_task`, without claiming it.
pub fn candidate<'a>(info: &AgentInfo, ready: &'a [Task], leases: &[Lease]) -> Option<&'a Task> {
    ready.iter().find(|t| {
        t.role == info.role
            && t.agent.as_deref().is_none_or(|k| k == info.kind)
            && !t
                .paths
                .iter()
                .any(|g| leases.iter().any(|l| jg_core::globs_overlap(g, &l.glob)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(status: TaskStatus, assignee: Option<&str>) -> Task {
        Task {
            id: "t1".into(),
            title: "Todo store".into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![],
            deps: vec![],
            agent: None,
            graph: None,
            accept: None,
            preview: None,
            status,
            assignee: assignee.map(str::to_string),
            note: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn agent(last_seen: i64) -> AgentInfo {
        AgentInfo {
            name: "worker-1".into(),
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: Some("w1-p2".into()),
            status: "working".into(),
            context_used: None,
            last_seen,
        }
    }

    #[test]
    fn reclaim_decision() {
        let now = 10_000;
        let fresh = agent(now - 30);
        let stale = agent(now - STALE_SECS - 60);
        let running = task(TaskStatus::Running, Some("worker-1"));
        let claimed = task(TaskStatus::Claimed, Some("worker-1"));
        use PaneLive::*;
        // Healthy: nothing to do.
        assert_eq!(
            reclaim_reason(&running, Some(&fresh), Alive, Some("idle"), now),
            None
        );
        assert_eq!(
            reclaim_reason(&running, Some(&fresh), Unknown, None, now),
            None
        );
        // Pane closed: reclaim, even if recently seen.
        assert_eq!(
            reclaim_reason(&running, Some(&fresh), Gone, None, now).as_deref(),
            Some("pane w1-p2 closed")
        );
        assert!(reclaim_reason(&claimed, Some(&fresh), Gone, None, now).is_some());
        // Silent > 10 min: reclaim unless candi sees it working.
        assert_eq!(
            reclaim_reason(&claimed, Some(&stale), Alive, Some("idle"), now).as_deref(),
            Some("silent for 11m")
        );
        assert!(reclaim_reason(&claimed, Some(&stale), Unknown, None, now).is_some());
        assert_eq!(
            reclaim_reason(&running, Some(&stale), Alive, Some("working"), now),
            None
        );
        // Exactly at the limit: not yet.
        let edge = agent(now - STALE_SECS);
        assert_eq!(
            reclaim_reason(&running, Some(&edge), Alive, None, now),
            None
        );
        // Unregistered assignee.
        assert!(reclaim_reason(&running, None, Unknown, None, now).is_some());
        // Only claimed/running tasks with an assignee.
        for st in [
            TaskStatus::Queued,
            TaskStatus::Review,
            TaskStatus::Blocked,
            TaskStatus::Done,
        ] {
            assert_eq!(
                reclaim_reason(&task(st, Some("worker-1")), Some(&stale), Gone, None, now),
                None
            );
        }
        assert_eq!(
            reclaim_reason(&task(TaskStatus::Running, None), None, Gone, None, now),
            None
        );
    }

    #[test]
    fn titles() {
        let a = agent(0);
        assert_eq!(pane_title(&a, None), "worker-1 · claude");
        let t = task(TaskStatus::Running, Some("worker-1"));
        assert_eq!(
            pane_title(&a, Some(&t)),
            "worker-1 · claude · t1 Todo store"
        );
    }

    #[test]
    fn reclaim_moves_task_back_to_queue_with_event() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger
            .add_task(NewTask {
                id: Some("t1".into()),
                title: "x".into(),
                goal: String::new(),
                role: Role::Worker,
                paths: vec!["src/**".into()],
                deps: vec![],
                agent: None,
                graph: None,
                accept: None,
                preview: None,
            })
            .unwrap();
        let mut a = agent(now() - STALE_SECS - 5);
        a.pane_id = None;
        p.ledger.register_agent(a.clone()).unwrap();
        assert_eq!(p.ledger.next_task("worker-1").unwrap().unwrap().id, "t1");
        let mut e = Engine::new(false);
        let agents = vec![a];
        let panes = HashMap::from([("worker-1".to_string(), PaneLive::Unknown)]);
        e.reclaim(&p, &agents, &panes, &HashMap::new()).unwrap();
        let t = p.ledger.get_task("t1").unwrap();
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.assignee, None);
        assert_eq!(t.note.as_deref(), Some("assignee worker-1 gone"));
        assert!(p.ledger.leases().unwrap().is_empty());
        let ev = p.ledger.events_since(0).unwrap();
        let r = ev.iter().find(|e| e.kind == "task.reclaimed").unwrap();
        assert_eq!(r.task_id.as_deref(), Some("t1"));
        assert_eq!(r.agent.as_deref(), Some("worker-1"));
        assert!(e
            .log
            .back()
            .unwrap()
            .1
            .starts_with("reclaimed t1 from worker-1"));
    }
}
