//! One orchestrator round, shared by `watch` (plain text) and `board` (TUI):
//! read live agent states from candi, reclaim tasks whose worker is gone,
//! deliver pending link messages to idle agents, nudge idle workers toward a
//! ready task and keep pane titles in step with the board.
use crate::link::deliver_pending;
use crate::project::Project;
use crate::style::now;
use jg_proto::*;
use jg_runtime::{is_ready_status, Candi, Readiness};
use serde_json::json;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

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

/// candi's view of each agent: its live status (only agents candi can tell
/// about; `gone` when its pane is closed) and whether its pane exists. The
/// board, `watch` and `link list` all use this, so they agree.
pub fn live_view(
    h: Option<&Candi>,
    agents: &[AgentInfo],
) -> (HashMap<String, String>, HashMap<String, PaneLive>) {
    let mut live: HashMap<String, String> = HashMap::new();
    let mut panes: HashMap<String, PaneLive> = HashMap::new();
    for a in agents {
        let state = match (h, a.pane_id.as_deref().filter(|s| !s.is_empty())) {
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
    (live, panes)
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

/// `meta` key holding an agent's undelivered kickoff:
/// `{"text": ..., "candi_name": ...}`. Set by `up` before the agent starts,
/// taken (atomically) by whoever delivers it: `up` itself or, if that
/// failed, the next board/watch round. So the kickoff reaches the agent
/// exactly once.
pub fn kickoff_key(agent: &str) -> String {
    format!("kickoff:{agent}")
}

/// Record a kickoff to deliver to `agent` (`candi_name`: the name to
/// re-assert in candi once it is ready).
pub fn set_kickoff(p: &Project, agent: &str, text: &str, candi_name: &str) -> Result<()> {
    p.ledger.set_meta(
        &kickoff_key(agent),
        &json!({"text": text, "candi_name": candi_name}).to_string(),
    )
}

/// Is a kickoff still waiting for `agent`?
pub fn kickoff_pending(p: &Project, agent: &str) -> bool {
    p.ledger
        .get_meta(&kickoff_key(agent))
        .ok()
        .flatten()
        .is_some()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Kickoff {
    /// Prompted now.
    Sent,
    /// Nothing pending (never set, or already delivered by someone else).
    NotPending,
    /// Not delivered; still pending. Carries the reason.
    Failed(String),
}

/// Deliver `a`'s pending kickoff to its pane. Everything goes by pane id:
/// candi may lose the agent's name. With `wait` zero this is one attempt
/// that needs [`Readiness::Ready`] now (board rounds); otherwise it waits up
/// to `wait`, retrying `agent_not_ready`/`agent_not_found` (`up`). After a
/// successful prompt the candi name is re-asserted (`agent.rename`, failure
/// ignored), `agent.kickoff` is emitted and the agent is marked working. A
/// failed prompt puts the kickoff back for the next round.
pub fn deliver_kickoff(p: &Project, h: &Candi, a: &AgentInfo, wait: Duration) -> Kickoff {
    let Some(pane) = a.pane_id.as_deref().filter(|s| !s.is_empty()) else {
        return Kickoff::Failed("no pane recorded".into());
    };
    if wait.is_zero() {
        match h.readiness(pane) {
            Ok(Readiness::Ready) => {}
            Ok(Readiness::Starting(st)) => return Kickoff::Failed(format!("agent is {st}")),
            Err(e) => return Kickoff::Failed(e.to_string()),
        }
    }
    let key = kickoff_key(&a.name);
    let raw = match p.ledger.take_meta(&key) {
        Ok(Some(raw)) => raw,
        Ok(None) => return Kickoff::NotPending,
        Err(e) => return Kickoff::Failed(e.to_string()),
    };
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    let text = v["text"].as_str().unwrap_or_default().to_string();
    let cname = v["candi_name"].as_str().unwrap_or(&a.name).to_string();
    if text.is_empty() {
        return Kickoff::NotPending;
    }
    let sent = if wait.is_zero() {
        h.prompt(pane, &text)
    } else {
        h.prompt_when_ready(pane, &text, wait, Duration::from_millis(500))
    };
    match sent {
        Ok(()) => {
            let _ = h.rename_agent(pane, &cname);
            let _ = p.ledger.heartbeat(&a.name, Some("working"), None);
            let _ = p.ledger.emit(
                "agent.kickoff",
                None,
                Some(&a.name),
                json!({"pane": pane, "candi_name": cname}),
            );
            Kickoff::Sent
        }
        Err(e) => {
            // Put it back; a concurrent `take` saw nothing, so this stays once.
            let _ = p.ledger.set_meta(&key, &raw);
            Kickoff::Failed(e.to_string())
        }
    }
}

/// What a nudge says.
pub const NUDGE_TEXT: &str = "There is a ready task for you: call task_next.";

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
    /// Last failure logged per key, so a retry every round logs once.
    failures: HashMap<String, String>,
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

    /// Log a failure unless the same one was just logged for `key`.
    fn note_failure(&mut self, key: &str, msg: String) {
        if self.failures.get(key) != Some(&msg) {
            self.failures.insert(key.to_string(), msg.clone());
            self.note(msg);
        }
    }

    pub fn tick(&mut self, p: &Project) -> anyhow::Result<Round> {
        let h = crate::link::candi_at(&p.root);
        let agents = p.ledger.list_agents()?;
        let (mut live, panes) = live_view(h.as_ref(), &agents);

        self.reclaim(p, &agents, &panes, &live)?;

        if let Some(h) = &h {
            let pending = self.kickoff(p, h, &agents, &mut live);
            let agents: Vec<AgentInfo> = agents
                .into_iter()
                .filter(|a| !pending.contains(&a.name))
                .collect();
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

    /// Deliver kickoffs `up` could not (agent not ready in time). Returns
    /// the agents whose kickoff is still pending: they get no link delivery
    /// or nudge before it, so the kickoff is the first thing they read.
    fn kickoff(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) -> HashSet<String> {
        let mut pending = HashSet::new();
        for a in agents.iter().filter(|a| a.status != "starting") {
            if !kickoff_pending(p, &a.name) {
                continue;
            }
            if !live.get(&a.name).is_some_and(|s| is_ready_status(s)) {
                pending.insert(a.name.clone());
                continue;
            }
            match deliver_kickoff(p, h, a, Duration::ZERO) {
                Kickoff::Sent => {
                    live.insert(a.name.clone(), "working".into());
                    self.note(format!("kickoff sent to {}", a.name));
                }
                Kickoff::NotPending => {}
                Kickoff::Failed(e) => {
                    pending.insert(a.name.clone());
                    self.note_failure(
                        &format!("kickoff:{}", a.name),
                        format!("kickoff to {} pending: {e}", a.name),
                    );
                }
            }
        }
        pending
    }

    fn deliver(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) {
        for a in agents.iter().filter(|a| a.status != "starting") {
            if !live.get(&a.name).is_some_and(|s| is_ready_status(s)) {
                continue;
            }
            match deliver_pending(h, p, &a.name) {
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
            if !live.get(&a.name).is_some_and(|s| is_ready_status(s)) {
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
            let key = (a.name.clone(), t.id.clone(), t.updated_at);
            if self.nudged.contains(&key) {
                continue;
            }
            let Some(pane) = a.pane_id.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            // By pane id (candi may lose the name). Only a prompt candi
            // accepted counts: a refused one (`agent_not_ready`, ...) is
            // tried again next round.
            match h.prompt(pane, NUDGE_TEXT) {
                Ok(()) => {
                    self.nudged.insert(key);
                    live.insert(a.name.clone(), "working".into());
                    let _ = p.ledger.emit(
                        "agent.nudged",
                        Some(&t.id),
                        Some(&a.name),
                        json!({"rev": t.updated_at}),
                    );
                    self.note(format!("nudged {} toward {}", a.name, t.id));
                }
                Err(e) => self.note_failure(
                    &format!("nudge:{}", a.name),
                    format!("nudge {} failed (retrying): {e}", a.name),
                ),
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

    fn ready_task(p: &Project) {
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
    }

    fn live_agent(p: &Project, status: &str) {
        let mut a = agent(now());
        a.pane_id = Some("w1:p1".into());
        a.status = status.into();
        p.ledger.register_agent(a).unwrap();
    }

    use crate::fakecandi::{agent_info, FakeCandi, Reply};
    use std::sync::{Arc, Mutex};

    /// A pane that answers `agent.get` from `status` and `agent.prompt` from
    /// the front of `prompts` (default ok).
    fn candi_with(
        dir: &std::path::Path,
        status: Arc<Mutex<Value>>,
        prompts: Arc<Mutex<Vec<Reply>>>,
    ) -> FakeCandi {
        FakeCandi::start(dir, move |method, _params| match method {
            "agent.get" => Ok(status.lock().unwrap().clone()),
            "agent.prompt" => {
                let mut q = prompts.lock().unwrap();
                if q.is_empty() {
                    Ok(json!({"type": "agent_prompted"}))
                } else {
                    q.remove(0)
                }
            }
            _ => Ok(json!({"type": "ok"})),
        })
    }

    use serde_json::Value;

    /// A refused nudge (`agent_not_ready`, as Pi right after start) is not
    /// recorded: the next round tries again, and only the accepted prompt
    /// emits `agent.nudged`. Pi's `done` counts as idle. By pane id.
    #[test]
    fn failed_nudge_is_retried_next_round() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        ready_task(&p);
        live_agent(&p, "idle");
        let status = Arc::new(Mutex::new(agent_info("w1:p1", "done", None, false)));
        let prompts = Arc::new(Mutex::new(vec![Err((
            "agent_not_ready",
            "agent w1:p1 is not an active named agent".to_string(),
        ))]));
        let c = candi_with(dir.path(), status.clone(), prompts);
        c.record_for(dir.path());
        let nudges = |p: &Project| {
            p.ledger
                .events_since(0)
                .unwrap()
                .into_iter()
                .filter(|e| e.kind == "agent.nudged")
                .count()
        };
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 1);
        assert_eq!(nudges(&p), 0, "a refused nudge must not count");
        assert!(e
            .log
            .iter()
            .any(|(_, l)| l.contains("nudge worker-1 failed")));
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1]["params"]["target"], "w1:p1");
        assert_eq!(sent[1]["params"]["text"], NUDGE_TEXT);
        assert_eq!(nudges(&p), 1);
        // Once accepted, never again for this task revision (also not from
        // a second board reading the events).
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 2);
    }

    /// `up` could not kick an agent off: the board delivers the pending
    /// kickoff once the pane is ready (even with the candi name lost),
    /// before any nudge, re-asserts the name, and never sends it twice.
    #[test]
    fn pending_kickoff_is_delivered_once_by_the_board() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        ready_task(&p);
        // `up` still starting it: the board leaves it alone.
        live_agent(&p, "starting");
        set_kickoff(&p, "worker-1", "You are worker-1 (kickoff)", "worker-1").unwrap();
        let status = Arc::new(Mutex::new(agent_info("w1:p1", "idle", None, false)));
        let prompts = Arc::new(Mutex::new(vec![]));
        let c = candi_with(dir.path(), status.clone(), prompts.clone());
        c.record_for(dir.path());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty());
        // `up` gave up (agent was still working on startup).
        p.ledger
            .heartbeat("worker-1", Some("working"), None)
            .unwrap();
        *status.lock().unwrap() = agent_info("w1:p1", "working", Some("worker-1"), true);
        e.tick(&p).unwrap();
        assert!(
            c.calls("agent.prompt").is_empty(),
            "busy: no kickoff, no nudge"
        );
        // Ready, refused once (race), then accepted; name lost on the way.
        *status.lock().unwrap() = agent_info("w1:p1", "idle", None, false);
        prompts.lock().unwrap().push(Err((
            "agent_not_ready",
            "agent w1:p1 is not an active named agent".to_string(),
        )));
        e.tick(&p).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 1);
        assert!(
            kickoff_pending(&p, "worker-1"),
            "refused kickoff stays pending"
        );
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1]["params"]["target"], "w1:p1");
        assert_eq!(sent[1]["params"]["text"], "You are worker-1 (kickoff)");
        assert!(!kickoff_pending(&p, "worker-1"));
        let renames = c.calls("agent.rename");
        assert_eq!(renames.len(), 1);
        assert_eq!(
            renames[0]["params"],
            json!({"target": "w1:p1", "name": "worker-1"})
        );
        // Next round: the nudge, never the kickoff again.
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        let texts: Vec<String> = c
            .calls("agent.prompt")
            .iter()
            .map(|r| r["params"]["text"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            texts.iter().filter(|t| t.contains("kickoff")).count(),
            2,
            "one refused + one delivered"
        );
        assert_eq!(texts.last().unwrap(), NUDGE_TEXT);
        let ev = p.ledger.events_since(0).unwrap();
        assert_eq!(ev.iter().filter(|e| e.kind == "agent.kickoff").count(), 1);
    }

    /// `link list` and the board share [`live_view`]: a closed pane is
    /// `gone`, a live one shows candi's status, not the ledger's.
    #[test]
    fn link_rows_use_board_liveness() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        live_agent(&p, "working");
        let mut lead = agent(now());
        lead.name = "lead".into();
        lead.role = Role::Lead;
        lead.pane_id = Some("w1:p9".into());
        lead.status = "working".into();
        p.ledger.register_agent(lead).unwrap();
        let c = FakeCandi::start(dir.path(), |method, params| match method {
            "pane.get" if params["pane_id"] == "w1:p1" => {
                Err(("pane_not_found", "pane w1:p1 not found".to_string()))
            }
            "agent.get" => Ok(agent_info("w1:p9", "idle", Some("lead"), true)),
            _ => Ok(json!({"type": "ok"})),
        });
        c.record_for(dir.path());
        let rows = crate::link::agent_rows(&p).unwrap();
        let st = |n: &str| {
            rows.iter().find(|r| r["name"] == n).unwrap()["status"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(st("worker-1"), "gone");
        assert_eq!(st("lead"), "idle");
    }
}
