//! One orchestrator round, shared by `watch` (plain text) and `board` (TUI):
//! read live agent states from candi, reclaim tasks whose worker is gone,
//! wake waiting tasks whose wait ended (and break wait deadlocks), tell the
//! lead what changed, deliver pending link messages to idle agents, nudge
//! idle workers toward a ready task and keep pane titles in step with the
//! board.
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

pub use jg_runtime::PaneLive;

/// Why `t` should go back to the queue, if it should: its assignee is not
/// registered, its pane is gone, or it has been silent for [`STALE_SECS`]
/// without candi seeing it work (not while `waiting`: a waiting agent is
/// silent by design). `live` is candi's status for the agent.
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
    if silent > STALE_SECS && live != Some("working") && t.status != TaskStatus::Waiting {
        return Some(format!("silent for {}m", silent / 60));
    }
    None
}

/// candi's view of each agent (see [`jg_runtime::live_view`]). The board,
/// `watch`, `link list` and the MCP `link_list` tool all use it, so they agree.
pub fn live_view(
    h: Option<&Candi>,
    agents: &[AgentInfo],
) -> (HashMap<String, String>, HashMap<String, PaneLive>) {
    jg_runtime::live_view(h.map(|h| h as &dyn jg_runtime::PaneProbe), agents)
}

/// Title for an agent's pane: `worker-1 · claude · t1 Todo store`.
pub fn pane_title(a: &AgentInfo, task: Option<&Task>) -> String {
    let mut s = format!("{} · {}", a.name, a.kind);
    if let Some(t) = task {
        let wait = if t.status == TaskStatus::Waiting {
            " ◔"
        } else {
            ""
        };
        s.push_str(&format!(" · {}{wait} {}", t.id, t.title));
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
        &json!({"text": text, "candi_name": candi_name, "at": now()}).to_string(),
    )
}

/// A kickoff waiting this long while candi still says the agent is starting
/// (`launch_pending`, but its pane idle at the prompt) is typed into the
/// pane instead; one delivered this long ago to an agent that has not acted
/// since is sent once more.
pub const KICKOFF_STUCK_SECS: i64 = 60;

/// `meta` key holding the kickoff last delivered to an agent, until the
/// agent acts on it: `{"text", "candi_name", "at", "resent"}`.
fn kickoff_sent_key(agent: &str) -> String {
    format!("kickoff.sent:{agent}")
}

/// Seconds since `agent`'s pending kickoff was recorded (None: none
/// pending, or recorded by an older build without a time).
fn kickoff_age(p: &Project, agent: &str) -> Option<i64> {
    let raw = p.ledger.get_meta(&kickoff_key(agent)).ok().flatten()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(now() - v["at"].as_i64()?)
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
    send_kickoff(p, h, a, wait, false)
}

/// [`deliver_kickoff`]; `force` types the text into the pane (`pane.send_input`)
/// without asking candi whether the agent is ready: for a pane candi keeps
/// at `launch_pending` while the agent already waits at its prompt.
fn send_kickoff(p: &Project, h: &Candi, a: &AgentInfo, wait: Duration, force: bool) -> Kickoff {
    let Some(pane) = a.pane_id.as_deref().filter(|s| !s.is_empty()) else {
        return Kickoff::Failed("no pane recorded".into());
    };
    if wait.is_zero() && !force {
        match h.readiness(pane) {
            Ok(Readiness::Ready) => {}
            Ok(Readiness::Starting(st)) => return Kickoff::Failed(format!("agent is {st}")),
            Err(e) => return Kickoff::Failed(e.to_string()),
        }
    }
    let key = kickoff_key(&a.id);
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
    let sent = if force {
        h.run_in_pane(pane, &text)
    } else if wait.is_zero() {
        h.prompt(pane, &text)
    } else {
        h.prompt_when_ready(pane, &text, wait, Duration::from_millis(500))
    };
    match sent {
        Ok(()) => {
            let _ = h.rename_agent(pane, &cname);
            let _ = p.ledger.heartbeat(&a.id, Some("working"), None);
            // Kept until the agent acts on it (see `Engine::resend_kickoffs`).
            let _ = p.ledger.set_meta(
                &kickoff_sent_key(&a.id),
                &json!({"text": text, "candi_name": cname, "at": now(), "resent": false})
                    .to_string(),
            );
            let mut data = json!({"pane": pane, "candi_name": cname});
            if force {
                data["forced"] = json!(true);
            }
            let _ = p.ledger.emit("agent.kickoff", None, Some(&a.id), data);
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

/// How long a nudge holds its task for the nudged agent. Without the hold,
/// the next round offered the same still-queued task to a second idle
/// agent, and one of the two found nothing in `task_next`.
pub const NUDGE_HOLD_SECS: i64 = 120;

/// Is `task` held for another agent by a recent nudge? `offer` is the
/// task's newest nudge (agent, unix time). The hold ends after
/// [`NUDGE_HOLD_SECS`], or early once that agent is no longer free to claim
/// it (`free` false: it is gone or took another task).
pub fn held_for_other(
    offer: Option<&(String, i64)>,
    agent: &str,
    now: i64,
    free: impl Fn(&str) -> bool,
) -> bool {
    offer.is_some_and(|(other, at)| other != agent && now - at < NUDGE_HOLD_SECS && free(other))
}

/// Result of one round.
pub struct Round {
    /// candi's status per agent name (only agents candi knows).
    pub live: HashMap<String, String>,
    /// candi reachable this round.
    pub candi: bool,
}

#[derive(Default)]
pub struct Engine {
    /// agent → the tasks (id, revision) it could claim when it was last
    /// nudged, by any process: read from `agent.nudged` events, so several
    /// boards/watches (or a restarted one) nudge once. An agent is nudged
    /// again only when that set changes (a new or retried task, a freed
    /// lease), never twice for the same set.
    nudged: HashMap<String, Vec<(String, i64)>>,
    /// task → (agent, unix time) of its newest nudge, from the same events.
    /// A nudge holds the task for that agent for [`NUDGE_HOLD_SECS`].
    offers: HashMap<String, (String, i64)>,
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
    /// State kept across rounds by `autoscale::tick`.
    #[allow(dead_code)] // read once the `autoscale` feature fills it in
    pub autoscale: crate::autoscale::State,
    /// State kept across rounds by `reviewflow::tick`.
    #[allow(dead_code)] // read once the `reviewflow` feature fills it in
    pub reviewflow: crate::reviewflow::State,
    /// State kept across rounds by `automate::tick`.
    #[allow(dead_code)] // read once the `automations` feature fills it in
    pub automate: crate::automate::State,
    /// State kept across rounds by `restale::tick`.
    pub restale: crate::restale::State,
    /// State kept across rounds by `ci::tick` (CI reactions, docs/ci.md).
    pub ci: crate::ci::State,
    /// State kept across rounds by `notify::tick`.
    pub notify: crate::notify::State,
    /// State kept across rounds by `watchdog::tick`.
    pub watchdog: crate::watchdog::State,
    /// State kept across rounds by `watchdog::fresh::tick`.
    pub fresh: crate::watchdog::fresh::State,
    /// State of the automatic target-dir prune (`clean::auto_tick`).
    pub disk: crate::clean::AutoState,
    /// The sidebar team summary this process last published while the
    /// board is hidden (`placement::board::publish_summary`).
    board_summary: Option<String>,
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
        self.heal_leases(p);
        self.wake(p, &agents)?;
        self.notify_lead(p, &agents)?;
        for line in crate::github::sync(p) {
            self.note(line);
        }

        if let Some(h) = &h {
            let pending = self.kickoff(p, h, &agents, &mut live);
            self.resend_kickoffs(p, h, &agents, &mut live);
            let settled: Vec<AgentInfo> = agents
                .iter()
                .filter(|a| !pending.contains(&a.id))
                .cloned()
                .collect();
            self.deliver_wakes(p, h, &settled, &mut live);
            self.deliver(p, h, &settled, &mut live);
            // Queued prompts (agent_prompt to a busy agent), once it is idle.
            for l in crate::board::promptq::tick(p, h, &settled, &mut live) {
                self.note(l);
            }
            // Pane scan: the options a prompt shows, startup dialogs.
            let read = |pane: &str| h.read(pane, crate::board::panescan::READ_LINES).ok();
            for l in crate::board::panescan::tick(p, &read, &agents, &live) {
                self.note(l);
            }
            // Before the nudges: a worker whose task was just accepted gets
            // a fresh session instead of a nudge (fresh_after_task).
            if let Err(e) = crate::watchdog::fresh::tick(p, &settled, &mut live, self) {
                self.note_failure("fresh", format!("fresh_after_task: {e:#}"));
            }
            self.nudge(p, h, &settled, &mut live)?;
            self.titles(p, h, &settled, &panes);
            // Feature rounds: every registered agent (kickoff-pending ones
            // included), after this round's deliveries and nudges.
            crate::reviewflow::tick(p, h, &agents, self)?;
            crate::autoscale::tick(p, h, &agents, self)?;
            crate::automate::tick(p, h, &agents, self)?;
            crate::restale::tick(p, &agents, &live, self)?;
            if let Err(e) = crate::placement::board::publish_summary(p, h, &mut self.board_summary)
            {
                self.note_failure("board-summary", format!("sidebar team summary: {e}"));
            }
        }
        // Gone workers with no task are forgotten after prune_gone_after.
        if let Err(e) = crate::agentcmd::prune_tick(p, &agents, self) {
            self.note_failure("prune", format!("prune_gone_after: {e:#}"));
        }
        // CI reactions: polls gh in a background thread, at most every 30s.
        for n in crate::ci::tick(p, &mut self.ci) {
            self.note(n);
        }
        // Without candi too: it reads the ledger, and live status falls
        // back to each agent's last heartbeat.
        crate::watchdog::tick(p, &agents, &live, self)?;
        self.disk_prune(p);
        if let Err(e) = crate::notify::tick(p, h.as_ref(), &agents, &live, &mut self.notify) {
            self.note_failure("notify", format!("notify: {e}"));
        }
        Ok(Round {
            live,
            candi: h.is_some(),
        })
    }

    /// Prune the cargo target dir when the disk is filling (watchdog
    /// `disk_prune_percent`, docs/guards.md "Disk"): log and record what
    /// a finished prune freed.
    fn disk_prune(&mut self, p: &Project) {
        let cfg = crate::team::Team::load_or_default(&p.root)
            .map(|t| t.watchdog)
            .unwrap_or_default();
        let target = crate::clean::target_dir(&p.root, None);
        let step = crate::clean::auto_tick(
            &p.root,
            &target,
            cfg.disk_prune_percent,
            &cfg.disk_prune_older_than,
            &mut self.disk,
            crate::clean::disk_used_percent,
        );
        if let crate::clean::AutoStep::Done(o) = step {
            self.note(o.line());
            let _ = p.ledger.emit("disk.pruned", None, None, json!(o));
        }
    }

    /// Self-heal: a queued task holds no lease (no live claim holds it), so
    /// release any it still has, such as a handoff left by an older
    /// jonggrang, and log each one.
    fn heal_leases(&mut self, p: &Project) {
        match p.ledger.heal_queued_leases() {
            Ok(freed) => {
                for (task, glob, holder) in freed {
                    self.note(format!(
                        "released stale lease `{glob}` of queued task {task} (held by {holder})"
                    ));
                }
            }
            Err(e) => self.note_failure("heal-leases", format!("lease self-heal failed: {e}")),
        }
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
            let agent = agents.iter().find(|a| a.id == name);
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
                    self.note(format!(
                        "reclaimed {} from {} ({why})",
                        t.id,
                        agent.map(|a| a.name.as_str()).unwrap_or(name.as_str())
                    ));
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
            if !kickoff_pending(p, &a.id) {
                // Delivered elsewhere (by `up` or another board): retire our notice.
                if self.failures.remove(&format!("kickoff:{}", a.id)).is_some() {
                    self.note(format!("kickoff to {} delivered", a.name));
                }
                continue;
            }
            if !live.get(&a.id).is_some_and(|s| is_ready_status(s)) {
                pending.insert(a.id.clone());
                continue;
            }
            // candi still says "starting" (launch_pending) long after the
            // agent reached its prompt: type the kickoff into the pane.
            let stuck = kickoff_age(p, &a.id).is_some_and(|age| age >= KICKOFF_STUCK_SECS)
                && h.launch_stuck(a.pane_id.as_deref().unwrap_or(""));
            match send_kickoff(p, h, a, Duration::ZERO, stuck) {
                Kickoff::Sent => {
                    self.failures.remove(&format!("kickoff:{}", a.id));
                    live.insert(a.id.clone(), "working".into());
                    self.note(if stuck {
                        format!("kickoff typed into {}'s pane (still starting after {KICKOFF_STUCK_SECS}s)", a.name)
                    } else {
                        format!("kickoff sent to {}", a.name)
                    });
                }
                Kickoff::NotPending => {
                    if self.failures.remove(&format!("kickoff:{}", a.id)).is_some() {
                        self.note(format!("kickoff to {} delivered", a.name));
                    }
                }
                Kickoff::Failed(e) => {
                    pending.insert(a.id.clone());
                    self.note_failure(
                        &format!("kickoff:{}", a.id),
                        format!("kickoff to {} pending: {e}", a.id),
                    );
                }
            }
        }
        pending
    }

    /// A kickoff was delivered, but the agent has not acted since (no hook
    /// heartbeat after it, no task) and its pane sits idle: the text was
    /// lost (typed while the agent was still drawing its prompt). Send it
    /// once more, after [`KICKOFF_STUCK_SECS`]. The record is dropped as
    /// soon as the agent acts, or after the one re-send.
    fn resend_kickoffs(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) {
        for a in agents {
            let key = kickoff_sent_key(&a.id);
            let Ok(Some(raw)) = p.ledger.get_meta(&key) else {
                continue;
            };
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
            let at = v["at"].as_i64().unwrap_or(0);
            let acted = a.last_seen > at
                || a.status == "gone"
                || p.ledger.current_task(&a.id).ok().flatten().is_some();
            if acted || v["resent"] == true {
                if acted {
                    let _ = p.ledger.take_meta(&key);
                }
                continue;
            }
            if now() - at < KICKOFF_STUCK_SECS
                || !live.get(&a.id).is_some_and(|s| is_ready_status(s))
            {
                continue;
            }
            let Some(pane) = a.pane_id.as_deref().filter(|x| !x.is_empty()) else {
                continue;
            };
            let text = v["text"].as_str().unwrap_or_default();
            if text.is_empty() {
                let _ = p.ledger.take_meta(&key);
                continue;
            }
            let sent = match h.readiness(pane) {
                Ok(Readiness::Ready) => h.prompt(pane, text).map_err(|e| e.to_string()),
                // Typed only into a pending launch idle at its prompt; a
                // dialog, a busy agent or a bare shell waits for next round.
                _ if h.launch_stuck(pane) => h.run_in_pane(pane, text).map_err(|e| e.to_string()),
                _ => continue,
            };
            match sent {
                Ok(()) => {
                    let mut v = v.clone();
                    v["resent"] = json!(true);
                    let _ = p.ledger.set_meta(&key, &v.to_string());
                    live.insert(a.id.clone(), "working".into());
                    let _ = p.ledger.emit(
                        "agent.kickoff",
                        None,
                        Some(&a.id),
                        json!({"pane": pane, "candi_name": v["candi_name"], "resent": true}),
                    );
                    self.note(format!(
                        "kickoff re-sent to {} (idle, no action for {KICKOFF_STUCK_SECS}s)",
                        a.name
                    ));
                }
                Err(e) => self.note_failure(
                    &format!("kickoff-resend:{}", a.id),
                    format!("kickoff re-send to {} failed: {e}", a.name),
                ),
            }
        }
    }

    fn deliver(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) {
        for a in agents.iter().filter(|a| a.status != "starting") {
            if !live.get(&a.id).is_some_and(|s| is_ready_status(s)) {
                continue;
            }
            match deliver_pending(h, p, &a.id) {
                Ok(true) => {
                    live.insert(a.id.clone(), "working".into());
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
                    self.offers.insert(t.clone(), (a.clone(), e.at));
                    // Older events carry only the offered task.
                    let set = e.data["ready"]
                        .as_array()
                        .map(|v| v.iter().filter_map(ready_entry).collect())
                        .unwrap_or_else(|| vec![(t, rev)]);
                    self.nudged.insert(a, set);
                }
            }
        }
        // An agent is free to claim a held task while it is not gone and has
        // no task of its own.
        let free = |id: &str| {
            agents.iter().any(|a| a.id == id && a.status != "gone")
                && p.ledger.current_task(id).ok().flatten().is_none()
        };
        let mut offered: HashSet<String> = HashSet::new();
        // Workers and reviewers, whether or not the team has a lead (a
        // `lead: none` team, or a branch team another lead drives with
        // `--root`): nobody else would tell them a task is ready.
        // "starting": `up` has not sent the kickoff yet; "gone": stopped.
        for a in agents
            .iter()
            .filter(|a| a.role != Role::Lead && a.status != "starting" && a.status != "gone")
        {
            if !live.get(&a.id).is_some_and(|s| is_ready_status(s)) {
                continue;
            }
            if p.ledger.current_task(&a.id)?.is_some() {
                continue;
            }
            // Read per agent, not per round: an agent may claim a task (or
            // a lease may change) while this round prompts the others, and
            // the nudge must match what task_next would give right now:
            // the same predicate (jg_core::taskpick).
            let at = now();
            // Tasks offered to someone else (this round, or held by a recent
            // nudge) are about to be claimed: their paths count as leased,
            // or the claim would block what this agent was nudged toward.
            let promised: Vec<Task> = p
                .ledger
                .ready_tasks()?
                .into_iter()
                .filter(|t| {
                    offered.contains(&t.id)
                        || held_for_other(self.offers.get(&t.id), &a.id, at, free)
                })
                .collect();
            let rest = nudge_offer(p.ledger.claimable_for(&a.id)?, &promised);
            let Some(t) = rest.first() else {
                continue;
            };
            offered.insert(t.id.clone());
            let set = ready_set(&rest);
            if self.nudged.get(&a.id) == Some(&set) {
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
                    let ready: Vec<serde_json::Value> =
                        set.iter().map(|(id, rev)| json!([id, rev])).collect();
                    self.nudged.insert(a.id.clone(), set);
                    self.offers.insert(t.id.clone(), (a.id.clone(), now()));
                    live.insert(a.id.clone(), "working".into());
                    let _ = p.ledger.emit(
                        "agent.nudged",
                        Some(&t.id),
                        Some(&a.id),
                        json!({"rev": t.updated_at, "ready": ready}),
                    );
                    self.note(format!("nudged {} toward {}", a.name, t.id));
                }
                Err(e) => self.note_failure(
                    &format!("nudge:{}", a.id),
                    format!("nudge {} failed (retrying): {e}", a.id),
                ),
            }
        }
        Ok(())
    }

    /// Waiting tasks: break a wait cycle (wake its most recent waiter with
    /// the cycle explained, `task.deadlock`), then wake every task whose
    /// wait ended (`task.resumed`). The wake-up prompt is stored with the
    /// resume, atomically ([`jg_core::SqliteLedger::resume_with`]), and sent
    /// by [`Engine::deliver_wakes`]; of several boards only the one that
    /// resumed the task owns it.
    fn wake(&mut self, p: &Project, agents: &[AgentInfo]) -> anyhow::Result<()> {
        let waits = p.ledger.waits()?;
        if waits.is_empty() {
            return Ok(());
        }
        let mut tasks = p.ledger.list_tasks(None)?;
        // Proxies of tasks delegated to peers (`task_wait {on: "id@peer"}`).
        tasks.extend(p.ledger.peer_proxy_tasks().unwrap_or_default());
        let leases = p.ledger.leases()?;
        let kind = |name: &str| {
            agents
                .iter()
                .find(|a| a.id == name)
                .map(|a| a.kind.clone())
                .unwrap_or_default()
        };
        let mut woken: HashSet<String> = HashSet::new();
        if let Some(cycle) = jg_core::wait::find_cycle(&waits, &leases) {
            // The most recent waiter closed the cycle: it proceeds differently.
            let w = waits
                .iter()
                .filter(|w| cycle.contains(&w.task_id))
                .max_by_key(|w| (w.since, w.task_id.clone()))
                .cloned();
            if let Some(w) = w {
                let ctext = jg_core::wait::cycle_text(&cycle);
                let text = deadlock_text(&w, &cycle, &waits, &kind(&w.agent));
                let why = format!("deadlock {ctext}");
                if self.resume_with_wake(p, &w, &why, &text) {
                    let _ = p.ledger.emit(
                        "task.deadlock",
                        Some(&w.task_id),
                        Some(&w.agent),
                        json!({"cycle": cycle, "woke": w.task_id}),
                    );
                    self.note(format!("deadlock {ctext}: woke {}", w.task_id));
                    woken.insert(w.task_id.clone());
                }
            }
        }
        for w in &waits {
            if woken.contains(&w.task_id) {
                continue;
            }
            let Some(wake) = jg_core::wait::wake_reason(w, &tasks, &leases) else {
                continue;
            };
            let text = wake_text(p, w, &wake, &tasks, &kind(&w.agent));
            let why = wake_why(&wake);
            if self.resume_with_wake(p, w, &why, &text) {
                self.note(format!("woke {} ({why})", w.task_id));
            }
        }
        Ok(())
    }

    /// Resume `w`'s task and store its wake-up prompt. False when another
    /// process got there first (or the task changed).
    fn resume_with_wake(&mut self, p: &Project, w: &Wait, why: &str, text: &str) -> bool {
        let v = json!({"task": w.task_id, "text": text}).to_string();
        match p
            .ledger
            .resume_with(&w.task_id, why, Some((&wake_key(&w.agent), &v)))
        {
            Ok(_) => true,
            Err(Error::Refused(_)) => false,
            Err(e) => {
                self.note_failure(
                    &format!("wake:{}", w.task_id),
                    format!("wake {} failed: {e}", w.task_id),
                );
                false
            }
        }
    }

    /// Send stored wake-up prompts to idle agents, by pane id. Only a prompt
    /// candi accepted counts (`agent.woken`); a refused one stays stored and
    /// is tried next round. A wake for a task that is no longer the agent's
    /// current task is dropped.
    fn deliver_wakes(
        &mut self,
        p: &Project,
        h: &Candi,
        agents: &[AgentInfo],
        live: &mut HashMap<String, String>,
    ) {
        let Ok(keys) = p.ledger.meta_keys(WAKE_PREFIX) else {
            return;
        };
        for key in keys {
            let name = &key[WAKE_PREFIX.len()..];
            let Some(a) = agents.iter().find(|a| a.id == name) else {
                continue;
            };
            if a.status == "starting" || !live.get(&a.id).is_some_and(|s| is_ready_status(s)) {
                continue;
            }
            let Some(pane) = a.pane_id.as_deref().filter(|s| !s.is_empty()) else {
                continue;
            };
            let raw = match p.ledger.take_meta(&key) {
                Ok(Some(raw)) => raw,
                _ => continue,
            };
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
            let task = v["task"].as_str().unwrap_or_default().to_string();
            let text = v["text"].as_str().unwrap_or_default().to_string();
            let current = p.ledger.current_task(&a.id).ok().flatten();
            if text.is_empty() || current.as_ref().map(|t| t.id.as_str()) != Some(task.as_str()) {
                continue; // stale: the task moved on
            }
            match h.prompt(pane, &text) {
                Ok(()) => {
                    live.insert(a.id.clone(), "working".into());
                    let _ = p
                        .ledger
                        .emit("agent.woken", Some(&task), Some(&a.id), json!({}));
                    self.note(format!("woke {} for {task}", a.name));
                }
                Err(e) => {
                    let _ = p.ledger.set_meta(&key, &raw);
                    self.note_failure(
                        &format!("wakeup:{}", a.id),
                        format!("wake-up of {} failed (retrying): {e}", a.id),
                    );
                }
            }
        }
    }

    /// One link message per round to the lead (role lead) listing what
    /// happened to tasks since the last round: done, blocked, review,
    /// waiting, resumed, reclaimed, deadlock. The cursor (`meta`
    /// [`LEAD_CURSOR`]) is advanced by compare-and-set, so of several
    /// boards exactly one sends each batch. The first round only sets the
    /// cursor (no backlog).
    fn notify_lead(&mut self, p: &Project, agents: &[AgentInfo]) -> anyhow::Result<()> {
        let cur = p.ledger.get_meta(LEAD_CURSOR)?;
        let from: i64 = cur.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0);
        let events = p.ledger.events_since(from)?;
        let Some(last) = events.last().map(|e| e.seq) else {
            if cur.is_none() {
                p.ledger.cas_meta(LEAD_CURSOR, None, "0")?;
            }
            return Ok(());
        };
        if !p
            .ledger
            .cas_meta(LEAD_CURSOR, cur.as_deref(), &last.to_string())?
            || cur.is_none()
        {
            return Ok(());
        }
        let lines: Vec<String> = events.iter().filter_map(lead_line).collect();
        if lines.is_empty() {
            return Ok(());
        }
        let Some(lead) = agents.iter().find(|a| a.role == Role::Lead) else {
            return Ok(());
        };
        let mut body = String::from("[jonggrang] board update:\n");
        for l in lines.iter().take(LEAD_MAX_LINES) {
            body.push_str(&format!("- {l}\n"));
        }
        if lines.len() > LEAD_MAX_LINES {
            body.push_str(&format!(
                "- … {} more (jonggrang status)\n",
                lines.len() - LEAD_MAX_LINES
            ));
        }
        let msg = p.inbox.send(JONGGRANG, &lead.id, body.trim_end())?;
        let _ = p.ledger.emit(
            "link.sent",
            None,
            Some(JONGGRANG),
            json!({"to": lead.id, "message_id": msg.id}),
        );
        self.note(format!(
            "told {} about {} change(s)",
            lead.name,
            lines.len()
        ));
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
            if panes.get(&a.id) != Some(&PaneLive::Alive) {
                continue;
            }
            let Some(pane) = a.pane_id.clone() else {
                continue;
            };
            let task = p.ledger.current_task(&a.id).ok().flatten();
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

/// Sender name of the orchestrator's own link messages.
pub const JONGGRANG: &str = "jonggrang";
/// `meta` key: last event seq already reported to the lead.
pub const LEAD_CURSOR: &str = "lead_notify_seq";
/// Most lines in one lead update.
const LEAD_MAX_LINES: usize = 12;
/// `meta` key prefix of stored wake-up prompts: `wake:<agent>` =
/// `{"task": ..., "text": ...}`.
pub const WAKE_PREFIX: &str = "wake:";

pub fn wake_key(agent: &str) -> String {
    format!("{WAKE_PREFIX}{agent}")
}

/// A tool name as `kind` calls it (Pi tools are `jg_`-prefixed).
fn tool(kind: &str, name: &str) -> String {
    if kind == "pi" {
        format!("jg_{name}")
    } else {
        name.to_string()
    }
}

/// `task.resumed` reason.
fn wake_why(w: &jg_core::wait::Wake) -> String {
    use jg_core::wait::Wake::*;
    match w {
        Done { task, .. } => format!("{task} is done"),
        PathFree { path } => format!("{path} is free"),
        Stopped { task, status, .. } => format!("{task} is {}", status.as_str()),
        Reclaimed { task } => format!("{task} was reclaimed"),
    }
}

fn first_line(s: &str, max: usize) -> String {
    crate::style::trunc(s.trim().lines().next().unwrap_or("").trim(), max)
}

/// The `▶ resume` prompt for a task whose wait ended.
pub fn wake_text(
    p: &Project,
    w: &Wait,
    wake: &jg_core::wait::Wake,
    tasks: &[Task],
    kind: &str,
) -> String {
    use jg_core::wait::Wake::*;
    let me = &w.task_id;
    let decide = format!(
        "Decide: work around it within your leases, ask the lead ({}), wait again later ({}), or {} with a reason.",
        tool(kind, "link_send"),
        tool(kind, "task_wait"),
        tool(kind, "task_block")
    );
    match wake {
        Done { task, commit } => {
            let mut s = format!("▶ resume {me}: {task} is done");
            if let Some(c) = commit {
                s.push_str(&format!(" (commit {})", first_line(c, 40)));
            }
            s.push('.');
            if let Some(t) = tasks.iter().find(|t| &t.id == task) {
                let what = if t.goal.trim().is_empty() {
                    &t.title
                } else {
                    &t.goal
                };
                s.push_str(&format!(" {task}: {}", first_line(what, 160)));
            }
            if let Ok(Some(pt)) = p.ledger.peer_task_get(task) {
                s.push('\n');
                s.push_str(&pt.summary());
            }
            let nodes: Vec<String> = p
                .ledger
                .memory_graph()
                .map(|g| {
                    g.nodes
                        .values()
                        .filter(|n| n.by.task.as_deref() == Some(task.as_str()))
                        .take(5)
                        .map(|n| format!("[{}] {}: {}", n.kind, n.title, first_line(&n.body, 100)))
                        .collect()
                })
                .unwrap_or_default();
            if !nodes.is_empty() {
                s.push_str(&format!("\nMemory from {task}:"));
                for n in nodes {
                    s.push_str(&format!("\n- {n}"));
                }
            }
            let files: Vec<String> = p
                .ledger
                .touched(task)
                .unwrap_or_default()
                .into_iter()
                .map(|t| t.path)
                .filter(|f| !f.starts_with(".jonggrang/"))
                .collect();
            if !files.is_empty() {
                let more = files.len().saturating_sub(10);
                let mut list = files.into_iter().take(10).collect::<Vec<_>>().join(", ");
                if more > 0 {
                    list.push_str(&format!(" +{more}"));
                }
                s.push_str(&format!("\nFiles {task} touched: {list}"));
            }
            if let Some(path) = &w.on_path {
                s.push_str(&format!("\n`{path}` is free now as well."));
            }
            s.push_str(&format!("\nContinue your task {me}."));
            s
        }
        PathFree { path } => format!(
            "▶ resume {me}: `{path}` is free now (no other task leases it). Continue your task {me}; editing it adds it to your lease."
        ),
        Stopped { task, status, note } => {
            let note = note
                .as_deref()
                .map(|n| {
                    let l = n.trim().lines().last().unwrap_or("").trim();
                    format!(" ({})", crate::style::trunc(l, 120))
                })
                .unwrap_or_default();
            format!(
                "▶ resume {me}: {task} is {}{note}; it will not be done soon. {decide}",
                status.as_str()
            )
        }
        Reclaimed { task } => format!(
            "▶ resume {me}: {task} went back to the queue (its worker is gone), so it is not being worked on now. {decide}"
        ),
    }
}

/// The `▶ resume` prompt for the waiter chosen to break a wait cycle.
pub fn deadlock_text(w: &Wait, cycle: &[TaskId], waits: &[Wait], kind: &str) -> String {
    let who: Vec<String> = cycle
        .windows(2)
        .map(|p| {
            let how = waits
                .iter()
                .find(|x| x.task_id == p[0])
                .map(|x| match (&x.on_task, &x.on_path) {
                    (Some(t), _) if *t == p[1] => format!("waits on {t}"),
                    (_, Some(path)) => format!("waits on `{path}` ({} holds it)", p[1]),
                    _ => format!("waits on {}", p[1]),
                })
                .unwrap_or_else(|| format!("waits on {}", p[1]));
            format!("{} {how}", p[0])
        })
        .collect();
    format!(
        "▶ resume {me}: deadlock {}: {}. Nobody in this cycle can finish, so your wait was cancelled. Proceed differently: do what you need within your own leases, agree a split with the others ({}), or {} with a reason. Do not wait on the same thing again.",
        jg_core::wait::cycle_text(cycle),
        who.join("; "),
        tool(kind, "link_send"),
        tool(kind, "task_block"),
        me = w.task_id,
    )
}

/// One lead-update line for an event, if the lead should hear about it.
pub fn lead_line(e: &Event) -> Option<String> {
    let t = e.task_id.as_deref().unwrap_or("?");
    let who = e.agent.as_deref().unwrap_or("?");
    let s = |k: &str| e.data[k].as_str().map(|v| first_line(v, 100));
    Some(match e.kind.as_str() {
        "task.done" => match s("commit") {
            Some(c) => format!("✔ {t} done ({who}, commit {c})"),
            None => format!("✔ {t} done ({who})"),
        },
        "task.blocked" => format!(
            "■ {t} blocked ({who}): {}",
            s("note").unwrap_or_else(|| "no reason".into())
        ),
        "task.review" => format!("✖ {t} review ({who}): gate failed"),
        "task.cancelled" => format!(
            "⊘ {t} cancelled ({})",
            s("reason").unwrap_or_else(|| "no reason".into())
        ),
        "task.waiting" => {
            let on = [s("on"), s("path").map(|p| format!("`{p}`"))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" + ");
            match s("reason").filter(|r| !r.is_empty()) {
                Some(r) => format!("◔ {t} waiting on {on} ({who}: {r})"),
                None => format!("◔ {t} waiting on {on} ({who})"),
            }
        }
        "task.resumed" => format!(
            "▶ {t} resumed ({})",
            s("why").unwrap_or_else(|| who.to_string())
        ),
        "task.reclaimed" => format!(
            "↺ {t} reclaimed from {who} ({})",
            s("reason").unwrap_or_default()
        ),
        "task.deadlock" => {
            let c: Vec<String> = e.data["cycle"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            format!(
                "⚠ deadlock {}: woke {t} to proceed differently",
                jg_core::wait::cycle_text(&c)
            )
        }
        // Review flow: a passed gate waits for a reviewer; a rejection goes back.
        "task.approval" => match s("commit") {
            Some(c) => format!("◇ {t} awaits review ({who}, commit {c})"),
            None => format!("◇ {t} awaits review ({who})"),
        },
        "task.rejected" => format!(
            "✖ {t} rejected by {}: back to {who} ({})",
            s("rejected_by").unwrap_or_else(|| "reviewer".into()),
            s("reason").unwrap_or_else(|| "no reason".into())
        ),
        // Split and handoff reshape the plan the lead made.
        "task.split" => {
            let n = e.data["added"].as_array().map(|a| a.len()).unwrap_or(0);
            format!("⑂ {t} split by {who}: {n} new task(s)")
        }
        "task.handed" => match s("to") {
            Some(to) => format!("⇄ {t} handed off by {who} to {to}"),
            None => format!("⇄ {t} handed off by {who}: back in the queue"),
        },
        // Lease negotiation: the lead arbitrates when a holder says no.
        "lease.requested" => format!(
            "⇄ lease request #{}: {who} ({t}) asks task {} for `{}`",
            e.data["request"],
            s("to_task").unwrap_or_else(|| "?".into()),
            s("path").unwrap_or_else(|| "?".into())
        ),
        "lease.released" => {
            let g: Vec<&str> = e.data["globs"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                .unwrap_or_default();
            format!("✂ {who} ({t}) released {}", g.join(", "))
        }
        "agent.forgotten" => format!("− {who} forgotten"),
        // Compact mode changes what the human sees of the team.
        "compact.on" => {
            let n = e.data["hid"].as_array().map(|a| a.len()).unwrap_or(0);
            match s("board_tab") {
                Some(b) => format!("▭ compact on (hid {n} agents, board → tab {b})"),
                None => format!("▭ compact on (hid {n} agents)"),
            }
        }
        "compact.off" => "▭ compact off".to_string(),
        _ => return None,
    })
}

/// What a nudge may offer an agent: the tasks it may claim
/// (`claimable_for`, best first), minus the ones `promised` to others and
/// those whose paths overlap a promised task's (its claim will lease them).
pub fn nudge_offer(claimable: Vec<Task>, promised: &[Task]) -> Vec<Task> {
    claimable
        .into_iter()
        .filter(|t| {
            !promised.iter().any(|o| {
                o.id == t.id
                    || o.paths
                        .iter()
                        .any(|g| t.paths.iter().any(|h| jg_core::globs_overlap(g, h)))
            })
        })
        .collect()
}

/// The (id, revision) set a nudge is deduplicated by, sorted.
pub fn ready_set(tasks: &[Task]) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> = tasks.iter().map(|t| (t.id.clone(), t.updated_at)).collect();
    v.sort();
    v
}

fn ready_entry(v: &serde_json::Value) -> Option<(String, i64)> {
    Some((v.get(0)?.as_str()?.to_string(), v.get(1)?.as_i64()?))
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
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
            status,
            assignee: assignee.map(str::to_string),
            note: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn agent(last_seen: i64) -> AgentInfo {
        AgentInfo {
            id: "worker-1".into(),
            name: "worker-1".into(),
            aliases: vec![],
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

    /// The lead hears about the review flow, splits, handoffs and lease
    /// negotiation, one line each, in the board-update style.
    #[test]
    fn lead_lines_for_review_split_handoff_and_leases() {
        let ev = |kind: &str, task: Option<&str>, agent: Option<&str>, data: Value| Event {
            seq: 0,
            at: 0,
            kind: kind.into(),
            task_id: task.map(str::to_string),
            agent: agent.map(str::to_string),
            data,
        };
        let line = |e: &Event| lead_line(e).unwrap();
        assert_eq!(
            line(&ev(
                "task.approval",
                Some("t3"),
                Some("worker-1"),
                json!({"commit": "4f2a9c1"})
            )),
            "◇ t3 awaits review (worker-1, commit 4f2a9c1)"
        );
        assert_eq!(
            line(&ev(
                "task.rejected",
                Some("t3"),
                Some("worker-1"),
                json!({"rejected_by": "reviewer-1", "reason": "tests missing\nmore"})
            )),
            "✖ t3 rejected by reviewer-1: back to worker-1 (tests missing)"
        );
        assert_eq!(
            line(&ev(
                "task.split",
                Some("t3"),
                Some("worker-1"),
                json!({"added": [{"id": "t9"}, {"id": "t10"}]})
            )),
            "⑂ t3 split by worker-1: 2 new task(s)"
        );
        assert_eq!(
            line(&ev(
                "task.handed",
                Some("t3"),
                Some("worker-1"),
                json!({"to": null, "note": "…"})
            )),
            "⇄ t3 handed off by worker-1: back in the queue"
        );
        assert_eq!(
            line(&ev(
                "task.handed",
                Some("t3"),
                Some("worker-1"),
                json!({"to": "worker-2"})
            )),
            "⇄ t3 handed off by worker-1 to worker-2"
        );
        assert_eq!(
            line(&ev(
                "task.cancelled",
                Some("t3"),
                Some("lead"),
                json!({"reason": "replaced by t9", "from": "blocked"})
            )),
            "⊘ t3 cancelled (replaced by t9)"
        );
        assert_eq!(
            line(&ev(
                "lease.requested",
                Some("t3"),
                Some("worker-1"),
                json!({"request": 7, "path": "src/api.rs", "to_task": "t4", "glob": "src/**"})
            )),
            "⇄ lease request #7: worker-1 (t3) asks task t4 for `src/api.rs`"
        );
        assert_eq!(
            line(&ev(
                "lease.released",
                Some("t4"),
                Some("worker-2"),
                json!({"globs": ["src/api.rs", "src/b.rs"]})
            )),
            "✂ worker-2 (t4) released src/api.rs, src/b.rs"
        );
        assert_eq!(
            line(&ev("agent.forgotten", None, Some("worker-3"), json!({}))),
            "− worker-3 forgotten"
        );
        assert_eq!(
            line(&ev(
                "compact.on",
                None,
                None,
                json!({"hid": ["worker-1", "worker-2"], "board_tab": "board"})
            )),
            "▭ compact on (hid 2 agents, board → tab board)"
        );
        assert_eq!(
            line(&ev("compact.off", None, None, json!({"shown": []}))),
            "▭ compact off"
        );
        assert!(lead_line(&ev("review.claimed", Some("t3"), Some("r1"), json!({}))).is_none());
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
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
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
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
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

    /// candi's `agent.get` for pane w1:p1 running Claude as
    /// `jonggrang2-worker-1` (the project-prefixed name `agent add` binds
    /// when another project's worker-1 lives in the same session).
    fn claude_pane(status: &str, pending: bool, interactive: bool) -> Value {
        let mut v = agent_info("w1:p1", status, Some("jonggrang2-worker-1"), interactive);
        v["agent"]["launch_pending"] = json!(pending);
        v
    }

    fn kickoff_events(p: &Project) -> Vec<Value> {
        p.ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent.kickoff")
            .map(|e| e.data)
            .collect()
    }

    /// `agent add`: registered "starting" with a kickoff recorded; the
    /// session-start hook marks it idle; candi keeps the launch pending a
    /// moment, then the board sends the kickoff and the agent claims.
    /// Two teams in two workspaces of one candi session, each with its own
    /// `worker-1` and a pending kickoff: each board kicks off and nudges only
    /// its own workspace's pane (by pane id, never by the shared name).
    #[test]
    fn two_teams_kick_off_only_their_own_worker_1() {
        let dir = tempfile::tempdir().unwrap();
        let status = Arc::new(Mutex::new(claude_pane("idle", false, true)));
        let c = candi_with(dir.path(), status, Arc::new(Mutex::new(vec![])));
        let team = |ws: &str| {
            let d = tempfile::tempdir().unwrap();
            let p = crate::project::open_unchecked(d.path()).unwrap();
            c.record_for(d.path());
            ready_task(&p);
            let mut a = agent(now());
            a.pane_id = Some(format!("{ws}:p1"));
            a.status = "starting".into();
            p.ledger.register_agent(a).unwrap();
            p.ledger.set_agent_workspace("worker-1", ws).unwrap();
            set_kickoff(&p, "worker-1", &format!("kickoff {ws}"), "worker-1").unwrap();
            // The hook's session start.
            p.ledger.heartbeat("worker-1", Some("idle"), None).unwrap();
            (d, p)
        };
        let (_da, a) = team("w1");
        let (_db, b) = team("w2");
        let targets = || -> Vec<String> {
            c.requests
                .lock()
                .unwrap()
                .iter()
                .filter_map(|r| r["params"]["target"].as_str().map(str::to_string))
                .collect()
        };
        let mut e = Engine::new(false);
        e.tick(&a).unwrap();
        e.tick(&a).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent[0]["params"]["text"], "kickoff w1", "{sent:?}");
        let seen = sent.len();
        assert!(
            targets().iter().all(|t| t.starts_with("w1:")),
            "{:?}",
            targets()
        );
        assert!(
            kickoff_pending(&b, "worker-1"),
            "team B's kickoff untouched"
        );

        let mut e = Engine::new(false);
        e.tick(&b).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent[seen]["params"]["target"], "w2:p1");
        assert_eq!(sent[seen]["params"]["text"], "kickoff w2");
    }

    #[test]
    fn added_agent_gets_its_kickoff_then_claims() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        ready_task(&p);
        live_agent(&p, "starting");
        set_kickoff(
            &p,
            "worker-1",
            "You are worker-1 (kickoff)",
            "jonggrang2-worker-1",
        )
        .unwrap();
        let status = Arc::new(Mutex::new(claude_pane("idle", true, false)));
        let c = candi_with(dir.path(), status.clone(), Arc::new(Mutex::new(vec![])));
        c.record_for(dir.path());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        // The hook's session start; candi still settling the launch.
        p.ledger.heartbeat("worker-1", Some("idle"), None).unwrap();
        e.tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty(), "launch pending: wait");
        assert!(kickoff_pending(&p, "worker-1"));
        *status.lock().unwrap() = claude_pane("idle", false, true);
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["params"]["target"], "w1:p1");
        assert_eq!(sent[0]["params"]["text"], "You are worker-1 (kickoff)");
        assert_eq!(kickoff_events(&p).len(), 1);
        // The agent acts on it: claims the task, and nothing is re-sent.
        p.ledger.next_task("worker-1").unwrap().expect("claims t1");
        p.ledger
            .heartbeat("worker-1", Some("working"), None)
            .unwrap();
        e.tick(&p).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 1);
        assert!(p
            .ledger
            .get_meta(&kickoff_sent_key("worker-1"))
            .unwrap()
            .is_none());
    }

    /// candi kept the launch pending while Claude already sat at its
    /// prompt: after a minute the board types the kickoff into the pane.
    #[test]
    fn a_launch_stuck_pending_gets_the_kickoff_typed_into_its_pane() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        live_agent(&p, "idle");
        p.ledger
            .set_meta(
                &kickoff_key("worker-1"),
                &json!({"text": "kick", "candi_name": "jonggrang2-worker-1", "at": now() - 30})
                    .to_string(),
            )
            .unwrap();
        let status = Arc::new(Mutex::new(claude_pane("idle", true, false)));
        let c = candi_with(dir.path(), status, Arc::new(Mutex::new(vec![])));
        c.record_for(dir.path());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert!(c.calls("pane.send_input").is_empty(), "not a minute yet");
        assert!(c.calls("agent.prompt").is_empty());
        p.ledger
            .set_meta(
                &kickoff_key("worker-1"),
                &json!({"text": "kick", "candi_name": "jonggrang2-worker-1", "at": now() - 90})
                    .to_string(),
            )
            .unwrap();
        e.tick(&p).unwrap();
        let typed = c.calls("pane.send_input");
        assert_eq!(typed.len(), 1);
        assert_eq!(
            typed[0]["params"],
            json!({"pane_id": "w1:p1", "text": "kick", "keys": ["Enter"]})
        );
        assert!(!kickoff_pending(&p, "worker-1"));
        assert_eq!(kickoff_events(&p)[0]["forced"], true);
    }

    /// Never typed blindly: a 90 s old kickoff waits while the pane shows a
    /// dialog (`blocked`), a busy agent, or a bare shell (no detected agent,
    /// where the text would run as a command). Same for the re-send.
    #[test]
    fn a_kickoff_is_never_typed_into_a_dialog_a_busy_agent_or_a_shell() {
        let mut shell = claude_pane("idle", true, false);
        shell["agent"].as_object_mut().unwrap().remove("agent");
        for pane in [
            claude_pane("blocked", true, false),
            claude_pane("working", true, false),
            shell,
        ] {
            let dir = tempfile::tempdir().unwrap();
            let p = crate::project::open_unchecked(dir.path()).unwrap();
            let mut a = agent(now() - 200);
            a.pane_id = Some("w1:p1".into());
            a.status = "idle".into();
            p.ledger.register_agent(a).unwrap();
            let old = json!({"text": "kick `jonggrang skill`", "candi_name": "worker-1",
                             "at": now() - 90, "resent": false})
            .to_string();
            p.ledger.set_meta(&kickoff_key("worker-1"), &old).unwrap();
            p.ledger
                .set_meta(&kickoff_sent_key("worker-1"), &old)
                .unwrap();
            let c = candi_with(
                dir.path(),
                Arc::new(Mutex::new(pane.clone())),
                Arc::new(Mutex::new(vec![])),
            );
            c.record_for(dir.path());
            let mut e = Engine::new(false);
            e.tick(&p).unwrap();
            e.tick(&p).unwrap();
            assert!(c.calls("pane.send_input").is_empty(), "{pane}");
            assert!(c.calls("agent.prompt").is_empty(), "{pane}");
            assert!(kickoff_pending(&p, "worker-1"), "kept for a later round");
        }
    }

    /// A kickoff delivered while the agent was still drawing its prompt is
    /// lost: no hook ever fires. After a minute idle it is sent once more,
    /// and only once.
    #[test]
    fn an_ignored_kickoff_is_sent_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        let mut a = agent(now() - 200);
        a.pane_id = Some("w1:p1".into());
        a.status = "working".into();
        p.ledger.register_agent(a).unwrap();
        p.ledger
            .set_meta(
                &kickoff_sent_key("worker-1"),
                &json!({"text": "kick", "candi_name": "worker-1", "at": now() - 120, "resent": false})
                    .to_string(),
            )
            .unwrap();
        let status = Arc::new(Mutex::new(claude_pane("idle", false, true)));
        let c = candi_with(dir.path(), status, Arc::new(Mutex::new(vec![])));
        c.record_for(dir.path());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 1, "once");
        assert_eq!(sent[0]["params"]["text"], "kick");
        assert_eq!(kickoff_events(&p)[0]["resent"], true);
        // It acts: the record goes.
        p.ledger
            .heartbeat("worker-1", Some("working"), None)
            .unwrap();
        e.tick(&p).unwrap();
        assert!(p
            .ledger
            .get_meta(&kickoff_sent_key("worker-1"))
            .unwrap()
            .is_none());
    }

    /// `link list` and the board share [`live_view`]: a closed pane is
    /// `gone`, a live one shows candi's status, not the ledger's.
    #[test]
    fn link_rows_use_board_liveness() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        live_agent(&p, "working");
        let mut lead = agent(now());
        lead.id = "lead".into();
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

    // ───────────── task_wait: wake, lead updates, deadlock ─────────────

    fn add(p: &Project, id: &str, paths: &[&str]) {
        p.ledger
            .add_task(NewTask {
                id: Some(id.into()),
                title: format!("title {id}"),
                goal: format!("goal of {id}"),
                role: Role::Worker,
                paths: paths.iter().map(|s| s.to_string()).collect(),
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
            })
            .unwrap();
    }

    fn reg(p: &Project, name: &str, role: Role, pane: &str) {
        p.ledger
            .register_agent(AgentInfo {
                id: name.into(),
                name: name.into(),
                aliases: vec![],
                role,
                kind: "claude".into(),
                pane_id: Some(pane.into()),
                status: "idle".into(),
                context_used: None,
                last_seen: now(),
            })
            .unwrap();
    }

    /// Every pane idle; `agent.prompt` answered from the front of `prompts`.
    fn idle_candi(dir: &std::path::Path, prompts: Arc<Mutex<Vec<Reply>>>) -> FakeCandi {
        let c = FakeCandi::start(dir, move |method, params| match method {
            "agent.get" => Ok(agent_info(
                params["target"].as_str().unwrap_or("?"),
                "idle",
                None,
                true,
            )),
            "agent.prompt" => {
                let mut q = prompts.lock().unwrap();
                if q.is_empty() {
                    Ok(json!({"type": "agent_prompted"}))
                } else {
                    q.remove(0)
                }
            }
            _ => Ok(json!({"type": "ok"})),
        });
        c.record_for(dir);
        c
    }

    fn prompts_to(c: &FakeCandi, pane: &str) -> Vec<String> {
        c.calls("agent.prompt")
            .iter()
            .filter(|r| r["params"]["target"] == pane)
            .map(|r| r["params"]["text"].as_str().unwrap().to_string())
            .collect()
    }

    fn count(p: &Project, kind: &str) -> usize {
        p.ledger
            .events_since(0)
            .unwrap()
            .iter()
            .filter(|e| e.kind == kind)
            .count()
    }

    /// t3 waits on t2; t2 is finished; the round resumes t3 and prompts its
    /// pane with t2's result (commit, goal, memory, files). A refused prompt
    /// stays stored and is sent next round, once.
    #[test]
    fn waiting_task_is_woken_with_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        add(&p, "t2", &["src/b/**"]);
        add(&p, "t3", &["src/c/**"]);
        reg(&p, "worker-1", Role::Worker, "w1:p1");
        reg(&p, "worker-2", Role::Worker, "w1:p2");
        assert_eq!(p.ledger.next_task("worker-1").unwrap().unwrap().id, "t2");
        assert_eq!(p.ledger.next_task("worker-2").unwrap().unwrap().id, "t3");
        p.ledger
            .wait_task("worker-2", Some("t2"), None, "needs the API")
            .unwrap();
        let prompts = Arc::new(Mutex::new(vec![]));
        let c = idle_candi(dir.path(), prompts.clone());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert!(
            c.calls("agent.prompt").is_empty(),
            "nobody to wake or nudge"
        );
        assert_eq!(p.ledger.get_task("t3").unwrap().status, TaskStatus::Waiting);
        // t2 records a learning, touches a file and finishes.
        p.ledger
            .mem_add(
                &MemBy {
                    agent: Some("worker-1".into()),
                    task: Some("t2".into()),
                    branch: None,
                },
                &[Learning {
                    kind: "gotcha".into(),
                    title: "API returns 201".into(),
                    body: "POST answers 201 with the new id.".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        p.ledger.record_base("t2", "src/b/api.rs", None).unwrap();
        p.ledger.finish("t2", "worker-1").unwrap();
        prompts.lock().unwrap().push(Err((
            "agent_not_ready",
            "agent w1:p2 is not ready".to_string(),
        )));
        e.tick(&p).unwrap();
        assert_eq!(p.ledger.get_task("t3").unwrap().status, TaskStatus::Running);
        assert_eq!(count(&p, "task.resumed"), 1);
        assert_eq!(prompts_to(&c, "w1:p2").len(), 1, "tried once, refused");
        assert_eq!(count(&p, "agent.woken"), 0);
        assert!(e
            .log
            .iter()
            .any(|(_, l)| l.contains("wake-up of worker-2 failed")));
        e.tick(&p).unwrap();
        let sent = prompts_to(&c, "w1:p2");
        assert_eq!(sent.len(), 2);
        let text = &sent[1];
        for want in [
            "▶ resume t3: t2 is done.",
            "t2: goal of t2",
            "Memory from t2:",
            "[gotcha] API returns 201: POST answers 201 with the new id.",
            "Files t2 touched: src/b/api.rs",
            "Continue your task t3.",
        ] {
            assert!(text.contains(want), "missing {want:?} in:\n{text}");
        }
        assert!(!text.contains(".jonggrang/memory"), "{text}");
        assert_eq!(count(&p, "agent.woken"), 1);
        // Never again, from this board or another.
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(prompts_to(&c, "w1:p2").len(), 2);
    }

    /// A path wait wakes once no other task leases the path; bad news about
    /// the awaited task (blocked) wakes too, with the note.
    #[test]
    fn path_free_and_blocked_target_wake() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        add(&p, "t1", &["src/a/**"]);
        add(&p, "t2", &["src/b/**"]);
        add(&p, "t3", &["src/c/**"]);
        reg(&p, "w1", Role::Worker, "w1:p1");
        reg(&p, "w2", Role::Worker, "w1:p2");
        reg(&p, "w3", Role::Worker, "w1:p3");
        for w in ["w1", "w2", "w3"] {
            p.ledger.next_task(w).unwrap().unwrap();
        }
        p.ledger
            .wait_task("w2", None, Some("src/a/lib.rs"), "")
            .unwrap();
        p.ledger.wait_task("w3", Some("t1"), None, "").unwrap();
        let c = idle_candi(dir.path(), Arc::new(Mutex::new(vec![])));
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        p.ledger
            .set_status("t1", TaskStatus::Blocked, Some("needs a key"))
            .unwrap();
        e.tick(&p).unwrap();
        let to2 = prompts_to(&c, "w1:p2");
        assert_eq!(to2.len(), 1);
        assert!(
            to2[0].starts_with("▶ resume t2: `src/a/lib.rs` is free now"),
            "{}",
            to2[0]
        );
        let to3 = prompts_to(&c, "w1:p3");
        assert_eq!(to3.len(), 1);
        assert!(
            to3[0].contains("▶ resume t3: t1 is blocked (needs a key)")
                && to3[0].contains("task_block"),
            "{}",
            to3[0]
        );
        assert!(p.ledger.waits().unwrap().is_empty());
    }

    /// Changes reach the lead as one `jonggrang` message per round, never
    /// twice (also not from a second board); the first round sends no
    /// backlog.
    #[test]
    fn lead_gets_one_batched_update_per_round() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        add(&p, "t1", &["src/a/**"]);
        add(&p, "t2", &["src/b/**"]);
        add(&p, "t3", &["src/c/**"]);
        reg(&p, "lead", Role::Lead, "w1:p9");
        reg(&p, "w1", Role::Worker, "w1:p1");
        reg(&p, "w2", Role::Worker, "w1:p2");
        reg(&p, "w3", Role::Worker, "w1:p3");
        p.ledger.next_task("w1").unwrap();
        p.ledger.finish("t1", "w1").unwrap(); // backlog: not reported
        let c = idle_candi(dir.path(), Arc::new(Mutex::new(vec![])));
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        let from_jg = |p: &Project| {
            p.inbox
                .history("lead", 100)
                .unwrap()
                .into_iter()
                .filter(|m| m.from == JONGGRANG)
                .collect::<Vec<_>>()
        };
        assert!(from_jg(&p).is_empty());
        p.ledger.next_task("w2").unwrap();
        p.ledger.next_task("w3").unwrap();
        p.ledger
            .wait_task("w3", Some("t2"), None, "needs b")
            .unwrap();
        p.ledger.finish("t2", "w2").unwrap();
        e.tick(&p).unwrap();
        let msgs = from_jg(&p);
        assert_eq!(msgs.len(), 1, "{msgs:?}");
        let b = &msgs[0].body;
        assert!(b.starts_with("[jonggrang] board update:"), "{b}");
        assert!(b.contains("- ◔ t3 waiting on t2 (w3: needs b)"), "{b}");
        assert!(b.contains("- ✔ t2 done (w2)"), "{b}");
        // The resume happened in the same round (wake runs first).
        assert!(b.contains("- ▶ t3 resumed (t2 is done)"), "{b}");
        assert!(!b.contains("t1"), "backlog must not be reported: {b}");
        // The lead is idle: the batch is prompted in the same round.
        assert!(prompts_to(&c, "w1:p9")
            .iter()
            .any(|t| t.contains("board update")));
        // Quiet rounds send nothing, from this board or another.
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(from_jg(&p).len(), 1);
        p.ledger
            .set_status("t3", TaskStatus::Blocked, Some("no key"))
            .unwrap();
        Engine::new(false).tick(&p).unwrap();
        e.tick(&p).unwrap();
        let msgs = from_jg(&p);
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        assert_eq!(
            msgs[1].body,
            "[jonggrang] board update:\n- ■ t3 blocked (w3): no key"
        );
    }

    /// A cycle that forms anyway (t3 waits on a path; the waiting t4 picks
    /// that path up) is flagged: `task.deadlock`, the most recent waiter is
    /// woken with the cycle explained, and the lead hears about it.
    #[test]
    fn deadlock_is_flagged_and_broken() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        add(&p, "t3", &["src/c/**"]);
        add(&p, "t4", &["src/d/**"]);
        add(&p, "t5", &["src/p/**"]);
        reg(&p, "lead", Role::Lead, "w1:p9");
        reg(&p, "w3", Role::Worker, "w1:p3");
        reg(&p, "w4", Role::Worker, "w1:p4");
        reg(&p, "w5", Role::Worker, "w1:p5");
        for w in ["w3", "w4", "w5"] {
            p.ledger.next_task(w).unwrap().unwrap();
        }
        let c = idle_candi(dir.path(), Arc::new(Mutex::new(vec![])));
        let mut e = Engine::new(false);
        e.tick(&p).unwrap(); // lead cursor
        p.ledger
            .wait_task("w3", None, Some("src/p/x.rs"), "")
            .unwrap();
        p.ledger.wait_task("w4", Some("t3"), None, "").unwrap();
        // t5 is blocked (releases src/p/**) and t4 takes the path over.
        p.ledger
            .set_status("t5", TaskStatus::Blocked, Some("x"))
            .unwrap();
        p.ledger.extend_lease("t4", "src/p/**").unwrap();
        e.tick(&p).unwrap();
        let ev: Vec<Event> = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "task.deadlock")
            .collect();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].task_id.as_deref(), Some("t4"));
        assert_eq!(ev[0].data["cycle"], json!(["t3", "t4", "t3"]));
        assert_eq!(p.ledger.get_task("t4").unwrap().status, TaskStatus::Running);
        assert_eq!(p.ledger.get_task("t3").unwrap().status, TaskStatus::Waiting);
        let to4 = prompts_to(&c, "w1:p4");
        assert_eq!(to4.len(), 1);
        assert!(
            to4[0].contains("▶ resume t4: deadlock t3 → t4 → t3")
                && to4[0].contains("t3 waits on `src/p/x.rs` (t4 holds it)")
                && to4[0].contains("t4 waits on t3"),
            "{}",
            to4[0]
        );
        let lead: Vec<Message> = p.inbox.history("lead", 100).unwrap();
        assert!(lead
            .iter()
            .any(|m| m.body.contains("⚠ deadlock t3 → t4 → t3: woke t4")));
        // Broken: nothing more next round.
        e.tick(&p).unwrap();
        assert_eq!(count(&p, "task.deadlock"), 1);
    }

    /// A waiting agent is silent by design: never reclaimed for silence,
    /// still reclaimed when its pane is gone.
    #[test]
    fn waiting_is_not_stale() {
        let now = 10_000;
        let stale = agent(now - STALE_SECS - 60);
        let w = task(TaskStatus::Waiting, Some("worker-1"));
        assert_eq!(
            reclaim_reason(&w, Some(&stale), PaneLive::Alive, Some("idle"), now),
            None
        );
        assert!(reclaim_reason(&w, Some(&stale), PaneLive::Gone, None, now).is_some());
    }

    #[test]
    fn nudge_hold_decision() {
        let now = 10_000;
        let offer = ("worker-1".to_string(), now - 10);
        let free = |_: &str| true;
        let busy = |_: &str| false;
        // Held for worker-1: worker-2 is not offered it.
        assert!(held_for_other(Some(&offer), "worker-2", now, free));
        // Never held against the nudged agent itself, nor without a nudge.
        assert!(!held_for_other(Some(&offer), "worker-1", now, free));
        assert!(!held_for_other(None, "worker-2", now, free));
        // worker-1 took another task or is gone: the hold ends early.
        assert!(!held_for_other(Some(&offer), "worker-2", now, busy));
        // The hold ends after NUDGE_HOLD_SECS.
        let old = ("worker-1".to_string(), now - NUDGE_HOLD_SECS);
        assert!(!held_for_other(Some(&old), "worker-2", now, free));
    }

    fn live_named(p: &Project, id: &str, pane: &str) {
        let mut a = agent(now());
        a.id = id.into();
        a.name = id.into();
        a.pane_id = Some(pane.into());
        a.status = "idle".into();
        p.ledger.register_agent(a).unwrap();
    }

    fn worker_task(p: &Project, id: &str, path: &str) {
        p.ledger
            .add_task(NewTask {
                id: Some(id.into()),
                title: "x".into(),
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
            })
            .unwrap();
    }

    /// The reported bug: one ready task, two idle workers. Round one nudged
    /// worker-1; round two (or another board) nudged worker-2 toward the
    /// same still-queued task, and one of them found nothing in task_next.
    #[test]
    fn one_ready_task_is_nudged_to_one_idle_worker() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "src/**");
        live_named(&p, "worker-1", "w1:p1");
        live_named(&p, "worker-2", "w1:p2");
        // agent.get answers for the pane it is asked about, from `status`.
        let status: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(
            [("w1:p1", "idle"), ("w1:p2", "idle")]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
        ));
        let st = status.clone();
        let c = FakeCandi::start(dir.path(), move |method, params| match method {
            "agent.get" => {
                let pane = params["target"].as_str().unwrap_or("w1:p1");
                let s = st.lock().unwrap().get(pane).cloned().unwrap_or_default();
                Ok(agent_info(pane, &s, None, false))
            }
            "agent.prompt" => Ok(json!({"type": "agent_prompted"})),
            _ => Ok(json!({"type": "ok"})),
        });
        c.record_for(dir.path());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 1, "{sent:?}");
        // The nudged agent reads the prompt: its pane works for a while
        // before it calls task_next. The task is still queued meanwhile.
        let who = sent[0]["params"]["target"].as_str().unwrap().to_string();
        status.lock().unwrap().insert(who.clone(), "working".into());
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 1, "t1 offered to a second worker: {sent:?}");
        let nudged = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "agent.nudged")
            .count();
        assert_eq!(nudged, 1);
        // The nudged worker claims it; a new task goes to the other one.
        let (first, second) = if who == "w1:p1" {
            ("worker-1", "w1:p2")
        } else {
            ("worker-2", "w1:p1")
        };
        assert_eq!(p.ledger.next_task(first).unwrap().unwrap().id, "t1");
        worker_task(&p, "t2", "docs/**");
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert_eq!(sent[1]["params"]["target"], second);
    }

    /// A dep-ready task whose paths overlap another task's lease is not
    /// claimable, so no worker is nudged toward it.
    #[test]
    fn a_lease_blocked_task_is_not_nudged() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "crates/jg-cli/tests/**");
        let mut holder = agent(now());
        holder.id = "worker-9".into();
        holder.name = "worker-9".into();
        holder.pane_id = None;
        p.ledger.register_agent(holder).unwrap();
        assert_eq!(p.ledger.next_task("worker-9").unwrap().unwrap().id, "t1");
        worker_task(&p, "t2", "crates/jg-cli/tests/cli.rs");
        live_named(&p, "worker-1", "w1:p1");
        let status = Arc::new(Mutex::new(agent_info("w1:p1", "idle", None, false)));
        let c = candi_with(dir.path(), status, Arc::new(Mutex::new(vec![])));
        c.record_for(dir.path());
        Engine::new(false).tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty());
        assert!(p.ledger.next_task("worker-1").unwrap().is_none());
    }

    /// A FakeCandi whose `agent.get` answers per pane from `status`.
    fn per_pane_candi(
        dir: &std::path::Path,
        status: Arc<Mutex<HashMap<String, String>>>,
    ) -> FakeCandi {
        let c = FakeCandi::start(dir, move |method, params| match method {
            "agent.get" => {
                let pane = params["target"].as_str().unwrap_or("w1:p1");
                let s = status
                    .lock()
                    .unwrap()
                    .get(pane)
                    .cloned()
                    .unwrap_or_default();
                Ok(agent_info(pane, &s, None, false))
            }
            "agent.prompt" => Ok(json!({"type": "agent_prompted"})),
            _ => Ok(json!({"type": "ok"})),
        });
        c.record_for(dir);
        c
    }

    fn panes(list: &[(&str, &str)]) -> Arc<Mutex<HashMap<String, String>>> {
        Arc::new(Mutex::new(
            list.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        ))
    }

    /// A team with no lead (`lead: none`, or a branch team another lead
    /// drives with `--root`): when a dep finishes and its dependent becomes
    /// ready, the board nudges the idle worker, once. A worker holding a
    /// task, or a stopped one, is never nudged.
    #[test]
    fn no_lead_team_nudges_an_idle_worker_once_when_a_task_becomes_ready() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "src/**");
        p.ledger
            .add_task(NewTask {
                id: Some("t2".into()),
                title: "x".into(),
                goal: String::new(),
                role: Role::Worker,
                paths: vec!["docs/**".into()],
                deps: vec!["t1".into()],
                agent: None,
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
            })
            .unwrap();
        live_named(&p, "worker-1", "w1:p1");
        live_named(&p, "worker-2", "w1:p2");
        live_named(&p, "worker-3", "w1:p3");
        p.ledger.heartbeat("worker-3", Some("gone"), None).unwrap();
        assert!(p
            .ledger
            .list_agents()
            .unwrap()
            .iter()
            .all(|a| a.role != Role::Lead));
        assert_eq!(p.ledger.next_task("worker-1").unwrap().unwrap().id, "t1");
        // worker-1 sits at its prompt holding t1; worker-3's pane still
        // answers idle although it was stopped.
        let status = panes(&[("w1:p1", "idle"), ("w1:p2", "idle"), ("w1:p3", "idle")]);
        let c = per_pane_candi(dir.path(), status.clone());
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty(), "t2 waits for t1");

        // t1 is done: t2 is ready. worker-1 is still busy finishing.
        p.ledger.set_status("t1", TaskStatus::Done, None).unwrap();
        status
            .lock()
            .unwrap()
            .insert("w1:p1".into(), "working".into());
        e.tick(&p).unwrap();
        let sent = c.calls("agent.prompt");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["params"]["target"], "w1:p2");
        assert_eq!(sent[0]["params"]["text"], NUDGE_TEXT);

        // worker-2 ignores it and stays idle: one nudge per worker per
        // ready task, also from another board.
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 1);
        assert!(
            prompts_to(&c, "w1:p3").is_empty(),
            "a stopped worker is never nudged"
        );
        assert_eq!(p.ledger.next_task("worker-2").unwrap().unwrap().id, "t2");
    }

    /// A task handed off (or sent back from review) to a worker that has
    /// since stopped is free for anyone in task_next, so the board offers it
    /// to an idle worker instead of leaving it ready forever. While the
    /// reserved worker is still on the team, nobody else is nudged.
    #[test]
    fn a_task_reserved_for_a_gone_worker_is_nudged_to_another() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "src/**");
        for id in ["worker-8", "worker-9"] {
            let mut a = agent(now());
            a.id = id.into();
            a.name = id.into();
            a.pane_id = None;
            p.ledger.register_agent(a).unwrap();
        }
        assert_eq!(p.ledger.next_task("worker-8").unwrap().unwrap().id, "t1");
        p.ledger
            .handoff_task("worker-8", "over to you", Some("worker-9"))
            .unwrap();
        live_named(&p, "worker-1", "w1:p1");
        let c = per_pane_candi(dir.path(), panes(&[("w1:p1", "idle")]));
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty(), "t1 is worker-9's");
        assert!(p.ledger.next_task("worker-1").unwrap().is_none());

        p.ledger.heartbeat("worker-9", Some("gone"), None).unwrap();
        e.tick(&p).unwrap();
        assert_eq!(prompts_to(&c, "w1:p1"), vec![NUDGE_TEXT.to_string()]);
        assert_eq!(p.ledger.next_task("worker-1").unwrap().unwrap().id, "t1");
    }

    fn nudges_to(p: &Project, agent: &str) -> usize {
        p.ledger
            .events_since(0)
            .unwrap()
            .iter()
            .filter(|e| e.kind == "agent.nudged" && e.agent.as_deref() == Some(agent))
            .count()
    }

    /// The reported bug: the only ready task waits on a lease another task
    /// holds, so task_next has nothing; the board must not nudge. Once the
    /// lease is freed it nudges once, and not again while the set of
    /// claimable tasks stays the same (also from another board).
    #[test]
    fn board_nudge_waits_for_a_freed_lease_then_nudges_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "src/**");
        let mut holder = agent(now());
        holder.id = "worker-9".into();
        holder.name = "worker-9".into();
        holder.pane_id = None;
        p.ledger.register_agent(holder).unwrap();
        assert_eq!(p.ledger.next_task("worker-9").unwrap().unwrap().id, "t1");
        worker_task(&p, "t2", "src/a.rs");
        live_named(&p, "worker-1", "w1:p1");
        let c = per_pane_candi(dir.path(), panes(&[("w1:p1", "idle")]));
        let mut e = Engine::new(false);
        e.tick(&p).unwrap();
        e.tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty(), "t2 waits on t1's lease");
        assert!(p.ledger.next_task("worker-1").unwrap().is_none());

        p.ledger.set_status("t1", TaskStatus::Done, None).unwrap();
        e.tick(&p).unwrap();
        assert_eq!(prompts_to(&c, "w1:p1"), vec![NUDGE_TEXT.to_string()]);
        // worker-1 stays idle without claiming: no second nudge for the
        // same ready set, from this board or a fresh one.
        e.tick(&p).unwrap();
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(nudges_to(&p, "worker-1"), 1);
        // The set changes (a new task): one more nudge.
        worker_task(&p, "t3", "docs/**");
        e.tick(&p).unwrap();
        assert_eq!(nudges_to(&p, "worker-1"), 2);
        assert_eq!(p.ledger.next_task("worker-1").unwrap().unwrap().id, "t2");
    }

    /// Tasks for another role or agent kind are never nudged toward: task_next
    /// would not give them to this worker.
    #[test]
    fn board_nudge_skips_role_and_kind_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        for (id, role, kind) in [
            ("pi-only", Role::Worker, Some("pi")),
            ("review", Role::Reviewer, None),
        ] {
            p.ledger
                .add_task(NewTask {
                    id: Some(id.into()),
                    title: "x".into(),
                    goal: String::new(),
                    role,
                    paths: vec![format!("{id}/**")],
                    deps: vec![],
                    agent: kind.map(str::to_string),
                    profile: None,
                    graph: None,
                    accept: None,
                    preview: None,
                    reviews: None,
                })
                .unwrap();
        }
        live_named(&p, "worker-1", "w1:p1");
        let c = per_pane_candi(dir.path(), panes(&[("w1:p1", "idle")]));
        Engine::new(false).tick(&p).unwrap();
        assert!(c.calls("agent.prompt").is_empty());
        assert!(p.ledger.next_task("worker-1").unwrap().is_none());
    }

    /// Two ready tasks with overlapping paths, two idle workers: the first
    /// worker's nudge promises t1, whose claim will lease src/**, so the
    /// other worker is not nudged toward t2 (it would find it blocked).
    #[test]
    fn board_nudge_counts_a_promised_task_as_leased() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        worker_task(&p, "t1", "src/**");
        worker_task(&p, "t2", "src/a.rs");
        live_named(&p, "worker-1", "w1:p1");
        live_named(&p, "worker-2", "w1:p2");
        let c = per_pane_candi(dir.path(), panes(&[("w1:p1", "idle"), ("w1:p2", "idle")]));
        Engine::new(false).tick(&p).unwrap();
        assert_eq!(
            c.calls("agent.prompt").len(),
            1,
            "{:?}",
            c.calls("agent.prompt")
        );
    }
}
