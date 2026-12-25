//! Autoscale: add or stop workers to match the ready queue, once per
//! orchestrator round, from the team file's `autoscale:` block (see
//! [`crate::team::Autoscale`]).
//!
//! [`tick`] (from `Engine::tick`, after this round's nudges, candi
//! reachable) builds a [`Worker`] view per worker (ledger, candi, current
//! task), keeps each one's idle-since time in [`State`], asks the pure
//! [`decide`] what to do and applies it through an [`Actor`]: the
//! `jonggrang agent add|stop --json` CLI, the path the lead's agent_add /
//! agent_stop tools use too, run as a child process so nothing it prints
//! reaches the board's stdout. Each change is one engine log line and one
//! line to the lead.
//!
//! At most [`MAX_ADDS_PER_ROUND`] workers are added per round (`agent add`
//! waits for the new pane's shell), and a worker still `starting` counts as
//! supply, so a long queue is filled over a few rounds without overshooting.
use crate::engine::{self, Engine, JONGGRANG};
use crate::project::Project;
use crate::style::now;
use crate::team::{Autoscale, Team};
use anyhow::{bail, Context};
use jg_proto::{AgentInfo, Inbox, Lease, Ledger, Role, Task};
use jg_runtime::{is_ready_status, Candi, PaneLive};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Most workers added in one round.
pub const MAX_ADDS_PER_ROUND: usize = 1;

/// Autoscale state kept across rounds.
#[derive(Debug, Default)]
pub struct State {
    /// First round (unix time) each idle worker was seen idle; dropped
    /// when it is not idle any more.
    idle_since: HashMap<String, i64>,
    /// The lead was already told that work waits at `max_agents` (once per
    /// stretch).
    full_noted: bool,
    /// The team file error last logged, so it is logged once.
    config_err: Option<String>,
}

/// A worker as [`decide`] sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worker {
    pub id: String,
    pub name: String,
    /// Harness: claude | pi.
    pub kind: String,
    /// The jonggrang.yaml profile it was started with, if any.
    pub profile: Option<String>,
    /// Registered but not kicked off yet (`up` / `agent add` is still
    /// starting it): it will take work soon, and is never stopped.
    pub starting: bool,
    /// candi says idle/done, its pane is alive and it holds no task.
    pub idle: bool,
    /// Holds a task (claimed, running or waiting).
    pub has_task: bool,
    /// Parked in the hidden tab: never stopped.
    pub hidden: bool,
    /// Counts toward `max_agents` the way `agent add` counts (not gone, a
    /// pane recorded).
    pub live: bool,
    /// When this idle stretch began (from [`State`]).
    pub idle_since: Option<i64>,
}

/// What one round should do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// Harnesses or profile names (`autoscale.harnesses` entries, a task's
    /// `agent` or `profile`) of the workers to add, in order: one per ready
    /// task that no idle or starting worker will take, as far as
    /// `max_agents` allows.
    pub add: Vec<String>,
    /// Ids of the workers to stop.
    pub stop: Vec<String>,
    /// Ready worker tasks, even ones a current lease blocks for now.
    pub ready: usize,
    /// Of those, how many can run in parallel now: paths disjoint from each
    /// other and from the leases held.
    pub demand: usize,
    /// Idle workers when the round began.
    pub idle: usize,
    /// Workers the queue needs, before `max_agents`.
    pub need: usize,
    /// Work waits but the team is at `max_agents`.
    pub at_max: bool,
}

/// The decision for one round, pure. `room` is how many agents `agent add`
/// would still take (`max_agents` less the live ones), `ready` the queue,
/// `leases` what is held now, `now` the unix time.
///
/// Demand is the ready worker tasks whose paths are disjoint from each other
/// and from the leases, in queue order. Each is taken by an idle or starting
/// worker that can (role, and the task's harness when it names one); every
/// other one needs a worker: the task's harness, else the one in
/// `harnesses` with the fewest live workers (a tie goes to the next in turn
/// after the last pick, so a fresh team alternates). Workers are stopped only
/// when no worker task is ready at all: idle for `idle_secs`, never hidden,
/// never a task holder, never below `min_workers` (longest idle first).
pub fn decide(
    cfg: &Autoscale,
    room: usize,
    ready: &[Task],
    leases: &[Lease],
    workers: &[Worker],
    now: i64,
) -> Decision {
    let mut d = Decision::default();
    if !cfg.enabled || cfg.harnesses.is_empty() {
        return d;
    }
    let tasks: Vec<&Task> = ready.iter().filter(|t| t.role == Role::Worker).collect();
    d.ready = tasks.len();
    d.idle = workers.iter().filter(|w| w.idle).count();
    // A worker fills the slot of its profile, else of its harness.
    let slot = |w: &Worker| w.profile.clone().unwrap_or_else(|| w.kind.clone());
    let live = |s: &str| workers.iter().filter(|w| w.live && slot(w) == s).count();
    let len = cfg.harnesses.len();
    let mut added: HashMap<String, usize> = HashMap::new();
    // Position in `harnesses` of the last pick: on a tie, the next in turn wins.
    let mut last: Option<usize> = None;
    let mut taken: Vec<String> = leases.iter().map(|l| l.glob.clone()).collect();
    let mut free: Vec<usize> = workers
        .iter()
        .enumerate()
        .filter(|(_, w)| w.idle || w.starting)
        .map(|(i, _)| i)
        .collect();
    for t in &tasks {
        if t.paths
            .iter()
            .any(|g| taken.iter().any(|l| jg_core::globs_overlap(g, l)))
        {
            continue;
        }
        d.demand += 1;
        let want = t.agent.as_deref().filter(|k| !k.is_empty());
        let want_profile = t.profile.as_deref().filter(|k| !k.is_empty());
        if let Some(i) = free.iter().position(|&i| {
            want.is_none_or(|k| workers[i].kind == k)
                && want_profile.is_none_or(|p| workers[i].profile.as_deref() == Some(p))
        }) {
            free.remove(i);
        } else {
            let h = want_profile
                .or(want)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    let next = last.map(|l| (l + 1) % len);
                    let (pos, h) = cfg
                        .harnesses
                        .iter()
                        .enumerate()
                        .min_by_key(|(pos, h)| {
                            (
                                live(h) + added.get(*h).unwrap_or(&0),
                                usize::from(Some(*pos) != next),
                                *pos,
                            )
                        })
                        .expect("harnesses is not empty");
                    last = Some(pos);
                    h.clone()
                });
            *added.entry(h.clone()).or_default() += 1;
            d.add.push(h);
        }
        taken.extend(t.paths.iter().cloned());
    }
    d.need = d.add.len();
    d.at_max = d.need > room;
    d.add.truncate(room);
    if tasks.is_empty() {
        let live_workers = workers.iter().filter(|w| w.live).count();
        let mut candidates: Vec<&Worker> = workers
            .iter()
            .filter(|w| {
                w.idle
                    && w.live
                    && !w.has_task
                    && !w.hidden
                    && !w.starting
                    && w.idle_since.is_some_and(|s| now - s >= cfg.idle_secs)
            })
            .collect();
        candidates.sort_by_key(|w| w.idle_since.unwrap_or(i64::MAX));
        for w in candidates {
            if live_workers - d.stop.len() <= cfg.min_workers {
                break;
            }
            d.stop.push(w.id.clone());
        }
    }
    d
}

/// A worker `Actor::add` brought in.
pub struct Added {
    pub name: String,
    /// A gone worker of that harness was restarted (`reuse_gone`), not a new one.
    pub reused: bool,
}

/// What applies a [`Decision`]: the `jonggrang agent add|stop` CLI.
pub trait Actor {
    /// Add a worker with this harness, or this profile when `profile`
    /// (`agent add` first reuses a gone one).
    fn add(&self, harness: &str, profile: bool) -> anyhow::Result<Added>;
    /// Stop the agent `id`.
    fn stop(&self, id: &str) -> anyhow::Result<()>;
}

/// The `jonggrang` binary this process is (`$JONGGRANG_BIN` overrides),
/// run with `--json` so the result comes back on captured stdout.
struct Cli {
    exe: PathBuf,
    root: PathBuf,
}

impl Cli {
    fn new(root: &Path) -> Self {
        let exe = std::env::var_os("JONGGRANG_BIN")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| PathBuf::from("jonggrang"));
        Cli {
            exe,
            root: root.to_path_buf(),
        }
    }

    fn run(&self, args: &[&str]) -> anyhow::Result<Value> {
        let out = Command::new(&self.exe)
            .arg("--root")
            .arg(&self.root)
            .arg("--json")
            .args(args)
            .output()
            .with_context(|| format!("run {}", self.exe.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !out.status.success() {
            bail!("{}", if stderr.is_empty() { stdout } else { stderr });
        }
        Ok(serde_json::from_str(&stdout).unwrap_or(Value::Null))
    }
}

impl Actor for Cli {
    fn add(&self, harness: &str, profile: bool) -> anyhow::Result<Added> {
        let flag = if profile { "--profile" } else { "--harness" };
        let v = self.run(&["agent", "add", flag, harness])?;
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        Ok(Added {
            name: s("name"),
            reused: v["reused"] == true,
        })
    }

    fn stop(&self, id: &str) -> anyhow::Result<()> {
        self.run(&["agent", "stop", id]).map(|_| ())
    }
}

/// One autoscale round. `agents` is every registered agent.
pub fn tick(p: &Project, h: &Candi, agents: &[AgentInfo], eng: &mut Engine) -> anyhow::Result<()> {
    tick_with(p, h, agents, eng, &Cli::new(&p.root))
}

/// [`tick`] with the [`Actor`] given (tests use a fake).
pub fn tick_with(
    p: &Project,
    h: &Candi,
    agents: &[AgentInfo],
    eng: &mut Engine,
    actor: &dyn Actor,
) -> anyhow::Result<()> {
    // A broken team file must not fail the board's round: log it once.
    let team = match Team::load_or_default(&p.root) {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("autoscale: team file: {e:#}");
            if eng.autoscale.config_err.as_deref() != Some(msg.as_str()) {
                eng.autoscale.config_err = Some(msg.clone());
                eng.note(msg);
            }
            return Ok(());
        }
    };
    eng.autoscale.config_err = None;
    if !team.autoscale.enabled {
        eng.autoscale = State::default();
        return Ok(());
    }
    let (live, panes) = engine::live_view(Some(h), agents);
    let hidden: HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut ws = worker_views(p, agents, &live, &panes, &hidden)?;
    let t_now = now();
    track_idle(&mut eng.autoscale, &mut ws, t_now);
    // The room `agent add` sees: it counts every agent not gone with a pane.
    let live_all = agents
        .iter()
        .filter(|a| a.status != "gone" && a.pane_id.is_some())
        .count();
    let room = team.max_agents.saturating_sub(live_all);
    let ready = p.ledger.ready_tasks()?;
    let leases = p.ledger.leases()?;
    let d = decide(&team.autoscale, room, &ready, &leases, &ws, t_now);
    apply(p, &team, agents, &d, &ws, actor, eng);
    Ok(())
}

/// Every worker (role worker), as this round sees it.
fn worker_views(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    panes: &HashMap<String, PaneLive>,
    hidden: &HashSet<String>,
) -> anyhow::Result<Vec<Worker>> {
    let mut out = Vec::new();
    for a in agents.iter().filter(|a| a.role == Role::Worker) {
        let pane = panes.get(&a.id).copied().unwrap_or(PaneLive::Unknown);
        let gone = a.status == "gone"
            || live.get(&a.id).map(String::as_str) == Some("gone")
            || pane == PaneLive::Gone;
        let starting = !gone && a.status == "starting";
        let has_task = p.ledger.current_task(&a.id)?.is_some();
        out.push(Worker {
            id: a.id.clone(),
            name: a.name.clone(),
            kind: a.kind.clone(),
            profile: p.ledger.agent_model(&a.id)?.profile,
            starting,
            idle: !gone
                && pane == PaneLive::Alive
                && !starting
                && !has_task
                && live.get(&a.id).is_some_and(|s| is_ready_status(s)),
            has_task,
            hidden: hidden.contains(&a.id),
            live: a.status != "gone" && a.pane_id.is_some(),
            idle_since: None,
        });
    }
    Ok(out)
}

/// Note when each idle worker's stretch began; forget the others.
fn track_idle(state: &mut State, ws: &mut [Worker], now: i64) {
    let idle: HashSet<&str> = ws
        .iter()
        .filter(|w| w.idle)
        .map(|w| w.id.as_str())
        .collect();
    state.idle_since.retain(|id, _| idle.contains(id.as_str()));
    for w in ws.iter_mut().filter(|w| w.idle) {
        w.idle_since = Some(*state.idle_since.entry(w.id.clone()).or_insert(now));
    }
}

/// Do what `d` says through `actor`; log each change and tell the lead.
fn apply(
    p: &Project,
    team: &Team,
    agents: &[AgentInfo],
    d: &Decision,
    ws: &[Worker],
    actor: &dyn Actor,
    eng: &mut Engine,
) {
    let mut lines: Vec<String> = Vec::new();
    let who = |id: &str| ws.iter().find(|w| w.id == id);
    for harness in d.add.iter().take(MAX_ADDS_PER_ROUND) {
        let line = match actor.add(harness, team.is_profile(harness)) {
            Ok(Added { name, reused, .. }) => format!(
                "{} {name} ({harness}): {} ready task(s), {} can run now, {} idle",
                if reused { "reused gone" } else { "added" },
                d.ready,
                d.demand,
                d.idle
            ),
            Err(e) => format!(
                "adding a {harness} worker failed: {}",
                first_line(&e.to_string())
            ),
        };
        eng.note(format!("autoscale: {line}"));
        lines.push(line);
    }
    for id in &d.stop {
        let mins = who(id)
            .and_then(|w| w.idle_since)
            .map(|s| (now() - s) / 60)
            .unwrap_or(0);
        let name = who(id).map(|w| w.name.as_str()).unwrap_or(id);
        let line = match actor.stop(id) {
            Ok(()) => format!("stopped {name} (idle {mins}m, no ready task)"),
            Err(e) => format!("stopping {name} failed: {}", first_line(&e.to_string())),
        };
        eng.note(format!("autoscale: {line}"));
        lines.push(line);
    }
    if d.at_max {
        if !eng.autoscale.full_noted {
            eng.autoscale.full_noted = true;
            let line = format!(
                "{} ready task(s) need a worker but the team is at max_agents",
                d.need - d.add.len()
            );
            eng.note(format!("autoscale: {line}"));
            lines.push(line);
        }
    } else {
        eng.autoscale.full_noted = false;
    }
    if !lines.is_empty() {
        tell_lead(p, agents, &lines, eng);
    }
}

/// One link message per round to the lead, one line per change (as the
/// board's task updates do).
fn tell_lead(p: &Project, agents: &[AgentInfo], lines: &[String], eng: &mut Engine) {
    let Some(lead) = agents.iter().find(|a| a.role == Role::Lead) else {
        return;
    };
    let body = format!(
        "[jonggrang] autoscale:\n{}",
        lines
            .iter()
            .map(|l| format!("- {l}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    match p.inbox.send(JONGGRANG, &lead.id, &body) {
        Ok(msg) => {
            let _ = p.ledger.emit(
                "link.sent",
                None,
                Some(JONGGRANG),
                json!({"to": lead.id, "message_id": msg.id}),
            );
            eng.note(format!(
                "autoscale: told {} {} change(s)",
                lead.name,
                lines.len()
            ));
        }
        Err(e) => eng.note(format!("autoscale: telling {} failed: {e}", lead.name)),
    }
}

fn first_line(s: &str) -> String {
    crate::style::trunc(s.trim().lines().next().unwrap_or("").trim(), 160)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::{agent_info, FakeCandi};
    use jg_proto::{NewTask, TaskStatus};

    fn cfg() -> Autoscale {
        Autoscale {
            enabled: true,
            min_workers: 1,
            harnesses: vec!["claude".into(), "pi".into()],
            idle_secs: 300,
        }
    }

    fn task(id: &str, paths: &[&str], agent: Option<&str>) -> Task {
        Task {
            id: id.into(),
            title: id.into(),
            goal: String::new(),
            role: Role::Worker,
            paths: paths.iter().map(|s| s.to_string()).collect(),
            deps: vec![],
            agent: agent.map(str::to_string),
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
            status: TaskStatus::Queued,
            assignee: None,
            note: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn worker(id: &str, kind: &str) -> Worker {
        Worker {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            profile: None,
            starting: false,
            idle: false,
            has_task: false,
            hidden: false,
            live: true,
            idle_since: None,
        }
    }

    fn lease(glob: &str) -> Lease {
        Lease {
            glob: glob.into(),
            task_id: "t9".into(),
            holder: "worker-9".into(),
            acquired_at: 0,
        }
    }

    fn harnesses(d: &Decision) -> Vec<&str> {
        d.add.iter().map(String::as_str).collect()
    }

    #[test]
    fn off_means_nothing() {
        let mut c = cfg();
        c.enabled = false;
        let mut w = worker("w", "claude");
        w.idle = true;
        w.idle_since = Some(0);
        let d = decide(&c, 6, &[task("t1", &["a/**"], None)], &[], &[w], 10_000);
        assert_eq!(d, Decision::default());
    }

    #[test]
    fn demand_is_disjoint_tasks_and_idle_workers_are_supply() {
        let c = cfg();
        let ready = [
            task("t1", &["src/a.rs"], None),
            task("t2", &["src/a.rs", "b/**"], None),
            task("t3", &["c/**"], None),
        ];
        // Nothing held: t1 and t3 can run in parallel (t2 overlaps t1).
        let d = decide(&c, 6, &ready, &[], &[], 0);
        assert_eq!((d.ready, d.demand, d.idle), (3, 2, 0));
        assert_eq!(harnesses(&d), ["claude", "pi"], "balanced over the mix");
        // An idle claude worker takes one: a pi worker for the other.
        let mut w = worker("worker-1", "claude");
        w.idle = true;
        let d = decide(&c, 6, &ready, &[], &[w], 0);
        assert_eq!((d.demand, d.idle), (2, 1));
        assert_eq!(harnesses(&d), ["pi"]);
        // Busy, or holding a task: no supply.
        let mut w = worker("worker-1", "claude");
        w.has_task = true;
        let d = decide(&c, 6, &[task("t1", &["a/**"], None)], &[], &[w], 0);
        assert_eq!(harnesses(&d), ["pi"]);
        // Still starting: supply (it will take work soon), so one task fewer.
        let mut w = worker("worker-1", "claude");
        w.starting = true;
        let d = decide(
            &c,
            6,
            &[task("t1", &["a/**"], None), task("t3", &["c/**"], None)],
            &[],
            &[w],
            0,
        );
        assert_eq!((d.demand, d.idle), (2, 0));
        assert_eq!(harnesses(&d), ["pi"]);
        // Tasks with no paths never block each other.
        let d = decide(
            &c,
            6,
            &[task("t1", &[], None), task("t2", &[], None)],
            &[lease("src/**")],
            &[],
            0,
        );
        assert_eq!(d.demand, 2);
    }

    #[test]
    fn a_tasks_harness_wins_and_the_rest_balance() {
        let c = cfg();
        let d = decide(
            &c,
            6,
            &[
                task("t1", &["a/**"], Some("pi")),
                task("t2", &["b/**"], None),
            ],
            &[],
            &[],
            0,
        );
        assert_eq!(harnesses(&d), ["pi", "claude"]);
        // Only pi workers live: claude, then back to pi (next in turn).
        let busy = worker("worker-1", "pi");
        let d = decide(
            &c,
            6,
            &[
                task("t1", &["a/**"], None),
                task("t2", &["b/**"], None),
                task("t3", &["c/**"], None),
            ],
            &[],
            &[busy],
            0,
        );
        assert_eq!(harnesses(&d), ["claude", "pi", "claude"]);
        // Many claude workers live: balance wins over turn.
        let live: Vec<Worker> = (1..=3)
            .map(|i| worker(&format!("w{i}"), "claude"))
            .collect();
        let d = decide(
            &c,
            6,
            &[task("t1", &["a/**"], None), task("t2", &["b/**"], None)],
            &[],
            &live,
            0,
        );
        assert_eq!(harnesses(&d), ["pi", "pi"]);
        // A task naming a harness outside the mix still gets it (the lead asked).
        let mut c1 = cfg();
        c1.harnesses = vec!["claude".into()];
        let d = decide(&c1, 6, &[task("t1", &["a/**"], Some("pi"))], &[], &[], 0);
        assert_eq!(harnesses(&d), ["pi"]);
        // An idle worker of another harness cannot take it; one of it can.
        let mut claude = worker("w1", "claude");
        claude.idle = true;
        let mut pi = worker("w2", "pi");
        pi.idle = true;
        let t = [task("t1", &["a/**"], Some("pi"))];
        assert_eq!(harnesses(&decide(&c, 6, &t, &[], &[claude], 0)), ["pi"]);
        assert!(decide(&c, 6, &t, &[], &[pi], 0).add.is_empty());
    }

    /// `harnesses` may name profiles; a worker fills its profile's slot, a
    /// task's profile asks for a worker of it.
    #[test]
    fn profiles_are_slots_and_route_tasks() {
        let mut c = cfg();
        c.harnesses = vec!["deep".into(), "claude".into()];
        let t = [task("t1", &["a/**"], None), task("t2", &["b/**"], None)];
        let d = decide(&c, 6, &t, &[], &[], 0);
        assert_eq!(harnesses(&d), ["deep", "claude"]);
        // A live deep worker counts for `deep`, not for its harness.
        let mut deep = worker("w1", "pi");
        deep.profile = Some("deep".into());
        let d = decide(&c, 6, &t[..1], &[], std::slice::from_ref(&deep), 0);
        assert_eq!(harnesses(&d), ["claude"]);
        // A task with a profile: only an idle worker of it takes it.
        let mut pt = task("t3", &["c/**"], None);
        pt.profile = Some("deep".into());
        let mut idle_claude = worker("w2", "claude");
        idle_claude.idle = true;
        let d = decide(
            &c,
            6,
            std::slice::from_ref(&pt),
            &[],
            &[idle_claude.clone()],
            0,
        );
        assert_eq!(harnesses(&d), ["deep"]);
        deep.idle = true;
        let d = decide(
            &c,
            6,
            std::slice::from_ref(&pt),
            &[],
            &[idle_claude, deep],
            0,
        );
        assert!(d.add.is_empty());
    }

    #[test]
    fn leases_block_and_room_caps() {
        let c = cfg();
        let ready = [
            task("t1", &["src/a.rs"], None),
            task("t2", &["src/**"], None),
            task("t3", &["c/**"], None),
        ];
        // A lease on src/a.rs blocks t1 and t2; only t3 runs now.
        let d = decide(&c, 6, &ready, &[lease("src/a.rs")], &[], 0);
        assert_eq!((d.ready, d.demand), (3, 1));
        assert_eq!(harnesses(&d), ["claude"]);
        assert!(!d.at_max);
        // Room for one: add one, and the lead hears the queue is not served.
        let two = [task("t1", &["a/**"], None), task("t2", &["b/**"], None)];
        let d = decide(&c, 1, &two, &[], &[], 0);
        assert_eq!(harnesses(&d), ["claude"]);
        assert_eq!((d.need, d.at_max), (2, true));
        // Full team: nothing to add.
        let d = decide(&c, 0, &two, &[], &[], 0);
        assert!(d.add.is_empty() && d.at_max);
    }

    #[test]
    fn stops_only_when_nothing_is_ready_and_idle_long_enough() {
        let c = cfg();
        let t0 = 10_000;
        let mut stale = worker("w-stale", "claude");
        stale.idle = true;
        stale.idle_since = Some(t0 - c.idle_secs);
        let mut fresh = worker("w-fresh", "claude");
        fresh.idle = true;
        fresh.idle_since = Some(t0 - c.idle_secs + 1);
        let mut holder = worker("w-holder", "claude");
        holder.has_task = true;
        holder.idle_since = Some(t0 - 9999);
        let mut hidden = worker("w-hidden", "claude");
        hidden.idle = true;
        hidden.hidden = true;
        hidden.idle_since = Some(t0 - 9999);
        let mut starting = worker("w-starting", "claude");
        starting.starting = true;
        starting.idle_since = Some(0);
        let mut gone = worker("w-gone", "claude");
        gone.live = false;
        gone.idle = true;
        gone.idle_since = Some(0);
        let ws = vec![stale, fresh, holder, hidden, starting, gone];
        // A ready worker task: nobody stopped.
        let d = decide(&c, 6, &[task("t1", &["a/**"], None)], &[], &ws, t0);
        assert!(d.stop.is_empty());
        // Only a reviewer task ready: as good as empty for workers.
        let mut r = task("r1", &[], None);
        r.role = Role::Reviewer;
        let d = decide(&c, 6, &[r], &[], &ws, t0);
        assert_eq!(d.stop, ["w-stale"]);
        // Two stale (longest idle first), down to the floor.
        let mut c0 = cfg();
        c0.min_workers = 0;
        let mut stale2 = worker("w-stale2", "pi");
        stale2.idle = true;
        stale2.idle_since = Some(t0 - c.idle_secs - 100);
        let mut ws2 = ws.clone();
        ws2.push(stale2);
        assert_eq!(
            decide(&c0, 6, &[], &[], &ws2, t0).stop,
            ["w-stale2", "w-stale"]
        );
        let mut c5 = cfg();
        c5.min_workers = 5;
        assert_eq!(decide(&c5, 6, &[], &[], &ws2, t0).stop, ["w-stale2"]);
    }

    // ───────────── the round: ledger, candi, actor, lead ─────────────

    const ON: &str = "max_agents: 4\ntabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\nautoscale:\n  enabled: true\n  min_workers: 0\n  harnesses: [pi]\n  idle_secs: 300\n";
    const OFF: &str = "max_agents: 4\ntabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";

    /// A project with the team file `yaml`, a lead (pane w1:p9) and a candi
    /// whose panes all exist and report `status`.
    fn project(dir: &Path, yaml: &str, status: &'static str) -> (Project, FakeCandi) {
        std::fs::write(dir.join("jonggrang.yaml"), yaml).unwrap();
        let p = crate::project::open_unchecked(dir).unwrap();
        reg(&p, "lead", Role::Lead, "w1:p9", "idle");
        let c = FakeCandi::start(dir, move |m, params| match m {
            "agent.get" => Ok(agent_info(
                params["target"].as_str().unwrap_or(""),
                status,
                None,
                true,
            )),
            _ => Ok(json!({"type": "ok"})),
        });
        c.record_for(dir);
        (p, c)
    }

    fn reg(p: &Project, name: &str, role: Role, pane: &str, status: &str) {
        p.ledger
            .register_agent(AgentInfo {
                id: name.into(),
                name: name.into(),
                aliases: vec![],
                role,
                kind: "claude".into(),
                pane_id: Some(pane.into()),
                status: status.into(),
                context_used: None,
                last_seen: now(),
            })
            .unwrap();
    }

    fn add_task(p: &Project, id: &str, paths: &[&str]) {
        p.ledger
            .add_task(NewTask {
                id: Some(id.into()),
                title: id.into(),
                goal: String::new(),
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

    /// Records what was asked of the actor.
    /// `.1`: answer as `agent add` does when it restarted a gone worker.
    #[derive(Default)]
    struct FakeActor(std::sync::Arc<std::sync::Mutex<Vec<String>>>, bool);

    impl Actor for FakeActor {
        fn add(&self, harness: &str, profile: bool) -> anyhow::Result<Added> {
            let what = if profile { "profile " } else { "" };
            self.0.lock().unwrap().push(format!("add {what}{harness}"));
            Ok(Added {
                name: "worker-9".into(),
                reused: self.1,
            })
        }
        fn stop(&self, id: &str) -> anyhow::Result<()> {
            self.0.lock().unwrap().push(format!("stop {id}"));
            Ok(())
        }
    }

    fn acts(a: &FakeActor) -> Vec<String> {
        a.0.lock().unwrap().clone()
    }

    fn lead_mail(p: &Project) -> Vec<String> {
        p.inbox
            .unread("lead")
            .unwrap()
            .iter()
            .map(|m| m.body.clone())
            .collect()
    }

    #[test]
    fn a_profile_slot_is_added_with_agent_add_profile() {
        let dir = tempfile::tempdir().unwrap();
        let yaml = ON.replace("harnesses: [pi]", "harnesses: [deep]")
            + "profiles:\n  deep: {harness: pi, effort: high}\n";
        let (p, _) = project(dir.path(), &yaml, "idle");
        add_task(&p, "t1", &["a/**"]);
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor::default();
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor), ["add profile deep"]);
    }

    #[test]
    fn a_round_adds_one_worker_and_tells_the_lead() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = project(dir.path(), ON, "idle");
        add_task(&p, "t1", &["a/**"]);
        add_task(&p, "t2", &["b/**"]);
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor::default();
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor), ["add pi"], "one per round");
        let mail = lead_mail(&p);
        assert_eq!(mail.len(), 1);
        assert!(
            mail[0].contains("[jonggrang] autoscale:\n- added worker-9 (pi): 2 ready task(s), 2 can run now, 0 idle"),
            "{}",
            mail[0]
        );
        assert!(e
            .log
            .iter()
            .any(|(_, l)| l
                == "autoscale: added worker-9 (pi): 2 ready task(s), 2 can run now, 0 idle"));
        let sent = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .find(|ev| ev.kind == "link.sent")
            .unwrap();
        assert_eq!(sent.data["to"], "lead");
        // `agent add` registered the worker: starting, so supply. One more.
        reg(&p, "worker-9", Role::Worker, "w1:p2", "starting");
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor), ["add pi", "add pi"]);
        // Both tasks spoken for: a round with nothing to do says nothing.
        reg(&p, "worker-10", Role::Worker, "w1:p3", "starting");
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor).len(), 2);
        assert_eq!(lead_mail(&p).len(), 2);
    }

    #[test]
    fn a_round_stops_an_idle_worker_once_the_queue_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = project(dir.path(), ON, "idle");
        reg(&p, "worker-1", Role::Worker, "w1:p1", "idle");
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor::default();
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert!(acts(&actor).is_empty(), "idle, but only just");
        // Ten minutes into that idle stretch (the clock is the engine's).
        e.autoscale
            .idle_since
            .insert("worker-1".into(), now() - 600);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor), ["stop worker-1"]);
        let mail = lead_mail(&p);
        assert_eq!(mail.len(), 1);
        assert!(
            mail[0].contains("- stopped worker-1 (idle 10m, no ready task)"),
            "{}",
            mail[0]
        );
        // min_workers 1 of 1 live: nobody else to stop.
        assert!(decide(
            &cfg(),
            4,
            &[],
            &[],
            &[{
                let mut w = worker("worker-1", "claude");
                w.idle = true;
                w.idle_since = Some(0);
                w
            }],
            10_000
        )
        .stop
        .is_empty());
    }

    #[test]
    fn a_round_without_the_block_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (p, c) = project(dir.path(), OFF, "idle");
        reg(&p, "worker-1", Role::Worker, "w1:p1", "idle");
        add_task(&p, "t1", &["a/**"]);
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor::default();
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert!(acts(&actor).is_empty());
        assert!(c.calls("agent.get").is_empty(), "not even probed");
        assert!(lead_mail(&p).is_empty());
        assert!(e.log.is_empty());
    }

    #[test]
    fn a_broken_team_file_is_logged_once_and_does_not_fail_the_round() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = project(dir.path(), ON, "idle");
        add_task(&p, "t1", &["a/**"]);
        std::fs::write(
            dir.path().join("jonggrang.yaml"),
            "max_agents: 0\ntabs: []\n",
        )
        .unwrap();
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor::default();
        let mut e = Engine::new(false);
        for _ in 0..2 {
            tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        }
        assert!(acts(&actor).is_empty());
        let notes: Vec<String> = e
            .log
            .iter()
            .map(|(_, l)| l.clone())
            .filter(|l| l.starts_with("autoscale: team file:"))
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("tabs: at least one tab"), "{}", notes[0]);
        assert!(lead_mail(&p).is_empty());
    }

    #[test]
    fn a_reused_gone_worker_is_reported_as_reused() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = project(dir.path(), ON, "idle");
        add_task(&p, "t1", &["a/**"]);
        let h = crate::link::candi_at(&p.root).unwrap();
        let actor = FakeActor(Default::default(), true);
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &actor).unwrap();
        assert_eq!(acts(&actor), ["add pi"]);
        let mail = lead_mail(&p);
        assert!(
            mail[0].contains("- reused gone worker-9 (pi): 1 ready task(s)"),
            "{}",
            mail[0]
        );
    }

    #[test]
    fn actor_failures_are_reported_not_raised() {
        struct Fails;
        impl Actor for Fails {
            fn add(&self, _: &str, _: bool) -> anyhow::Result<Added> {
                bail!("team is at max_agents (4); stop an idle agent or raise max_agents\nmore")
            }
            fn stop(&self, _: &str) -> anyhow::Result<()> {
                bail!("candi is not reachable")
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = project(dir.path(), ON, "idle");
        add_task(&p, "t1", &["a/**"]);
        let h = crate::link::candi_at(&p.root).unwrap();
        let mut e = Engine::new(false);
        tick_with(&p, &h, &p.ledger.list_agents().unwrap(), &mut e, &Fails).unwrap();
        let mail = lead_mail(&p);
        assert_eq!(
            mail[0],
            "[jonggrang] autoscale:\n- adding a pi worker failed: team is at max_agents (4); stop an idle agent or raise max_agents"
        );
    }
}
