//! `status` (the board) and `events`.
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use jg_proto::*;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::time::Duration;

pub mod interrupt;
pub mod panescan;
pub mod promptq;

/// Board order: active work first, then trouble, then the queue, then done.
fn paint_kind(kind: &str) -> String {
    match jg_hook::harness::get(kind).map(|s| s.color) {
        // The harness hues as theme roles, as the board TUI draws them.
        Some(jg_hook::harness::Color::Blue) => info(kind),
        Some(jg_hook::harness::Color::Magenta) => review(kind),
        Some(jg_hook::harness::Color::Cyan) => accent2(kind),
        Some(jg_hook::harness::Color::Green) => ok(kind),
        Some(jg_hook::harness::Color::Yellow) => warn(kind),
        None => kind.to_string(),
    }
}

fn rank(s: TaskStatus) -> u8 {
    match s {
        TaskStatus::Running => 0,
        TaskStatus::Claimed => 1,
        TaskStatus::Waiting => 2,
        TaskStatus::Approval => 3,
        TaskStatus::Review => 3,
        TaskStatus::Blocked => 4,
        TaskStatus::Queued => 5,
        TaskStatus::Done => 6,
        TaskStatus::Cancelled => 7,
    }
}

/// The board's task order: grouped by status (running, claimed, waiting,
/// approval and review, blocked, queued, done, cancelled), newest first
/// inside each group. `tasks` must come in the order they were added, as
/// `list_tasks` returns them.
pub fn sort_newest_first(tasks: &mut Vec<Task>) {
    let mut v: Vec<(usize, Task)> = std::mem::take(tasks).into_iter().enumerate().collect();
    v.sort_by_key(|(i, t)| (rank(t.status), std::cmp::Reverse(*i)));
    *tasks = v.into_iter().map(|(_, t)| t).collect();
}

pub struct Snapshot {
    pub tasks: Vec<Task>,
    /// Queued tasks `task_next` would hand out now: deps done and no lease
    /// overlap with another task.
    pub ready: HashSet<String>,
    /// Dep-ready tasks blocked by another task's lease: task → that task.
    pub waits_lease: HashMap<String, String>,
    pub agents: Vec<AgentInfo>,
    pub leases: Vec<Lease>,
    pub events: Vec<Event>,
    /// Current waits (`task_wait`), oldest first.
    pub waits: Vec<Wait>,
    /// Agent ids whose panes are on the background `hidden` tab.
    pub hidden: HashSet<String>,
    /// Model selection by agent id (agents started without one are absent).
    pub models: HashMap<String, jg_core::AgentModel>,
    /// Review lanes of each task awaiting approval (reviewers are ids).
    pub lanes: HashMap<String, Vec<LaneState>>,
    /// Tokens and cost by agent id, all tasks summed (absent: no data).
    pub usage: HashMap<String, Usage>,
    /// The session summary not yet dismissed: (path, headline).
    pub summary: Option<(String, String)>,
    /// Stuck agents by id: the watchdog's reason (see `crate::watchdog`).
    pub stuck: HashMap<String, String>,
    /// Tokens that count as 100 % context when an agent has no budget of
    /// its own in `budgets` ([`jg_hook::context_budget`]).
    pub context_budget: f32,
    /// Each Claude agent's own budget by id ([`jg_hook::agent_budget`]:
    /// its model's window unless `context_budget` is set).
    pub budgets: HashMap<String, f32>,
}

/// Each Claude agent's context budget (tokens) by id: the same
/// [`jg_hook::agent_budget`] the hook measured `context_used` against.
pub fn agent_budgets(
    root: &std::path::Path,
    agents: &[AgentInfo],
    models: &HashMap<String, jg_core::AgentModel>,
) -> HashMap<String, f32> {
    agents
        .iter()
        .filter(|a| a.kind == "claude")
        .map(|a| {
            let m = models.get(&a.id).and_then(|m| m.model.as_deref());
            (
                a.id.clone(),
                jg_hook::agent_budget(root, &a.id, m).tokens as f32,
            )
        })
        .collect()
}

/// Prompt tokens a Claude agent's `context_used` stands for (its fraction of
/// the budget). None for other harnesses: Pi reports a fraction of its own
/// window, not of the budget.
pub fn context_tokens(a: &AgentInfo, budget: f32) -> Option<u64> {
    let c = a.context_used?;
    (a.kind == "claude").then(|| (c.max(0.0) * budget).round() as u64)
}

/// `42k/200k` for a Claude agent, so the bar's percent can be checked.
pub fn context_label(a: &AgentInfo, budget: f32) -> Option<String> {
    context_tokens(a, budget).map(|t| {
        format!(
            "{}/{}",
            jg_hook::fmt_tokens(t),
            jg_hook::fmt_tokens(budget as u64)
        )
    })
}

/// The latest session summary, unless the board's `s` key dismissed it.
pub fn open_summary(l: &jg_core::SqliteLedger) -> Option<(String, String)> {
    use crate::automate::{SUMMARY_DISMISSED, SUMMARY_HEADLINE, SUMMARY_PATH};
    let path = l.get_meta(SUMMARY_PATH).ok().flatten()?;
    if l.get_meta(SUMMARY_DISMISSED).ok().flatten().as_deref() == Some(path.as_str()) {
        return None;
    }
    let head = l
        .get_meta(SUMMARY_HEADLINE)
        .ok()
        .flatten()
        .unwrap_or_default();
    Some((path, head))
}

/// Hide the board's session summary banner until the next summary.
pub fn dismiss_summary(l: &jg_core::SqliteLedger) -> anyhow::Result<()> {
    use crate::automate::{SUMMARY_DISMISSED, SUMMARY_PATH};
    if let Some(path) = l.get_meta(SUMMARY_PATH)? {
        l.set_meta(SUMMARY_DISMISSED, &path)?;
    }
    Ok(())
}

/// The board's usage cell: `1.2M $3.10`, `1.2M` without a cost, `—` when
/// the agent's harness reported nothing.
pub fn usage_cell(u: Option<&Usage>) -> String {
    match u {
        None => "—".into(),
        Some(u) => {
            let t = jg_hook::usage::fmt_tokens(u.tokens());
            match u.cost_usd {
                Some(_) => format!("{t} {}", jg_hook::usage::fmt_cost(u.cost_usd)),
                None => t,
            }
        }
    }
}

/// Usage rows summed per agent id.
pub fn usage_by_agent(rows: &[UsageRow]) -> HashMap<String, Usage> {
    let mut m: HashMap<String, Usage> = HashMap::new();
    for r in rows {
        let e = m.entry(r.agent.clone()).or_default();
        *e = e.add(&r.usage);
    }
    m
}

impl Snapshot {
    /// `a`'s context budget in tokens: its own, else the project's.
    pub fn budget_of(&self, a: &AgentInfo) -> f32 {
        self.budgets
            .get(&a.id)
            .copied()
            .unwrap_or(self.context_budget)
    }

    /// `pi gpt-5.5@high`, or the bare harness.
    pub fn kind_label(&self, a: &AgentInfo) -> String {
        match self.models.get(&a.id) {
            Some(m) => crate::team::kind_label(&a.kind, m),
            None => a.kind.clone(),
        }
    }

    /// `reviewer-2 [security]`: the name, with a reviewer's focus.
    pub fn shown_name(&self, a: &AgentInfo) -> String {
        crate::team::shown_name(&a.name, self.models.get(&a.id))
    }

    /// `code ✔ · security (checker, 2m) · perf …`: each lane of approval
    /// task `id`; empty when it has only the `code` lane (the plain
    /// one-reviewer flow) or none.
    pub fn lanes_text(&self, id: &str, ago: impl Fn(i64) -> String) -> String {
        let Some(ls) = self.lanes.get(id) else {
            return String::new();
        };
        if ls.iter().all(|l| l.lane == DEFAULT_LANE) {
            return String::new();
        }
        let name = |rid: &str| {
            self.agents
                .iter()
                .find(|a| a.id == rid)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| rid.to_string())
        };
        ls.iter()
            .map(|l| match (&l.reviewer, l.approved) {
                (_, true) => format!("{} ✔", l.lane),
                (Some(r), false) => format!("{} ({}, {})", l.lane, name(r), ago(l.since)),
                (None, false) => format!("{} …", l.lane),
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

impl Snapshot {
    pub fn wait_of(&self, task: &str) -> Option<&Wait> {
        self.waits.iter().find(|w| w.task_id == task)
    }
    /// What a waiting task waits on: `t2`, `` `src/x.rs` `` or both.
    pub fn wait_target(w: &Wait) -> String {
        [
            w.on_task.clone(),
            w.on_path.as_ref().map(|p| format!("`{p}`")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" + ")
    }
    /// A deadlock to show: the wait cycle that exists now, else the last
    /// `task.deadlock` among the events if it is recent (the engine breaks a
    /// cycle as soon as it sees it, so it is gone by the next frame).
    /// Returns (cycle text, task that was woken).
    pub fn deadlock(&self, now: i64) -> Option<(String, Option<String>)> {
        if let Some(c) = jg_core::wait::find_cycle(&self.waits, &self.leases) {
            return Some((jg_core::wait::cycle_text(&c), None));
        }
        let e = self
            .events
            .iter()
            .rev()
            .find(|e| e.kind == "task.deadlock")?;
        if now - e.at > DEADLOCK_SHOW_SECS {
            return None;
        }
        let c: Vec<String> = e.data["cycle"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Some((jg_core::wait::cycle_text(&c), e.task_id.clone()))
    }
}

/// How long a broken deadlock stays on the board.
pub const DEADLOCK_SHOW_SECS: i64 = 300;

/// Split dep-ready tasks the way `task_next` does: claimable ones, and the
/// ones another task's lease blocks (task → the task holding that lease).
/// A task's own lease rows do not block it (a handoff keeps them). A parked
/// lease (uncommitted work of a task in review or blocked) shows as
/// `<task> (parked)`.
pub fn claimable(ready: &[Task], leases: &[Lease]) -> (HashSet<String>, HashMap<String, String>) {
    let mut ok = HashSet::new();
    let mut blocked = HashMap::new();
    for t in ready {
        let holder = leases.iter().find(|l| {
            l.task_id != t.id && t.paths.iter().any(|g| jg_core::globs_overlap(g, &l.glob))
        });
        match holder {
            Some(l) if jg_core::is_parked(l) => {
                blocked.insert(t.id.clone(), format!("{} (parked)", l.task_id));
            }
            Some(l) => {
                blocked.insert(t.id.clone(), l.task_id.clone());
            }
            None => {
                ok.insert(t.id.clone());
            }
        }
    }
    (ok, blocked)
}

pub fn snapshot(p: &Project, n_events: usize) -> anyhow::Result<Snapshot> {
    let l = &p.ledger;
    // Parked files back at HEAD hold nothing any more (no git call when
    // nothing is parked).
    let _ = l.prune_parked();
    let mut tasks = l.list_tasks(None)?;
    sort_newest_first(&mut tasks);
    let (ready, waits_lease) = claimable(&l.ready_tasks()?, &l.leases()?);
    let events = recent_events(p, n_events)?;
    let agents = l.list_agents()?;
    // The ledger stores agent ids; a snapshot is for showing, so it carries
    // the agents' current names (agents themselves keep both).
    let names = AgentNames::from_agents(&agents);
    let shown = |id: &mut String| *id = names.name(id).to_string();
    for t in &mut tasks {
        if let Some(a) = t.assignee.as_mut() {
            shown(a);
        }
    }
    let mut leases = l.leases()?;
    for x in &mut leases {
        shown(&mut x.holder);
    }
    let mut events = events;
    for e in &mut events {
        if let Some(a) = e.agent.as_mut() {
            shown(a);
        }
    }
    let mut waits = l.waits()?;
    for w in &mut waits {
        shown(&mut w.agent);
    }
    let hidden = l
        .hidden_agents()
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let models = agents
        .iter()
        .filter_map(|a| {
            let m = l.agent_model(&a.id).ok()?;
            (!m.is_empty()).then(|| (a.id.clone(), m))
        })
        .collect();
    let mut lanes = HashMap::new();
    for t in tasks.iter().filter(|t| t.status == TaskStatus::Approval) {
        lanes.insert(t.id.clone(), l.review_lanes(&t.id).unwrap_or_default());
    }
    let usage = usage_by_agent(&l.usage_totals().unwrap_or_default());
    let summary = open_summary(l);
    let stuck = crate::watchdog::stuck_reasons(l);
    Ok(Snapshot {
        budgets: agent_budgets(&p.root, &agents, &models),
        context_budget: jg_hook::context_budget(&p.root),
        stuck,
        summary,
        usage,
        lanes,
        tasks,
        ready,
        waits_lease,
        agents,
        leases,
        events,
        waits,
        hidden,
        models,
    })
}

fn recent_events(p: &Project, n: usize) -> anyhow::Result<Vec<Event>> {
    let ev = p.ledger.events_since(0)?;
    Ok(ev[ev.len().saturating_sub(n)..].to_vec())
}

pub fn status(p: &Project, watch: bool, peers: bool, json: bool) -> anyhow::Result<i32> {
    // The local board, plus with `--peers` each peer's board (read over
    // the tunnel daemon) and what this side knows about it.
    let frame = |p: &Project| -> anyhow::Result<String> {
        let mut f = render(p, &snapshot(p, 8)?, None);
        if peers {
            let rows = crate::peer::board::collect_here(&p.ledger)?;
            f.push_str(&crate::peer::board::peers_text(&rows, now() as u64));
        }
        Ok(f)
    };
    if json {
        let s = snapshot(p, 8)?;
        let mut v = snapshot_json(p, &s);
        if peers {
            let rows = crate::peer::board::collect_here(&p.ledger)?;
            v["peers"] = crate::peer::board::peers_json(&rows);
        }
        print_json(&v);
        return Ok(0);
    }
    if !watch {
        print!("{}", frame(p)?);
        return Ok(0);
    }
    loop {
        let frame = frame(p)?;
        let mut o = std::io::stdout();
        let _ = write!(
            o,
            "\x1b[H\x1b[2J{frame}{}",
            muted("  watching · Ctrl-C to quit\n")
        );
        let _ = o.flush();
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Every task finished, done or cancelled (and there is at least one).
pub fn all_done(tasks: &[Task]) -> bool {
    !tasks.is_empty() && tasks.iter().all(|t| t.status.is_finished())
}

/// Finished tasks (done + cancelled) and the progress label, e.g.
/// "69/71 (2 cancelled)" or "3/5".
pub fn progress_text(tasks: &[Task]) -> (usize, String) {
    let finished = tasks.iter().filter(|t| t.status.is_finished()).count();
    let cancelled = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Cancelled)
        .count();
    let mut s = format!("{finished}/{}", tasks.len());
    if cancelled > 0 {
        s.push_str(&format!(" ({cancelled} cancelled)"));
    }
    (finished, s)
}

pub fn counts(tasks: &[Task]) -> HashMap<TaskStatus, usize> {
    let mut c = HashMap::new();
    for t in tasks {
        *c.entry(t.status).or_insert(0) += 1;
    }
    c
}

pub fn snapshot_json(p: &Project, s: &Snapshot) -> Value {
    let c = counts(&s.tasks);
    let counts: serde_json::Map<String, Value> = TaskStatus::ALL
        .iter()
        .map(|st| {
            (
                st.as_str().to_string(),
                json!(c.get(st).copied().unwrap_or(0)),
            )
        })
        .collect();
    let tasks: Vec<Value> = s
        .tasks
        .iter()
        .map(|t| {
            let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
            v["ready"] = json!(s.ready.contains(&t.id));
            if let Some(h) = s.waits_lease.get(&t.id) {
                v["waits_lease"] = json!(h);
            }
            if let Some(w) = s.wait_of(&t.id) {
                v["wait"] = json!(w);
            }
            v
        })
        .collect();
    json!({
        "project": p.name(),
        "root": p.root,
        "counts": counts,
        "tasks": tasks,
        "agents": s.agents.iter().map(|a| {
            let mut v = json!(a);
            if let Some(m) = s.models.get(&a.id) {
                v["model"] = json!(m.model);
                v["effort"] = json!(m.effort);
                v["profile"] = json!(m.profile);
            }
            v["usage"] = json!(s.usage.get(&a.id));
            let budget = s.budget_of(a);
            if let Some(t) = context_tokens(a, budget) {
                v["context_tokens"] = json!(t);
                v["context_budget"] = json!(budget as u64);
            }
            if let Some(w) = s.models.get(&a.id).and_then(|m| jg_hook::model_window(m.model.as_deref()?)) {
                v["context_window"] = json!(w);
            }
            v
        }).collect::<Vec<_>>(),
        "leases": s.leases,
        "events": s.events,
        "deadlock": s.deadlock(now()).map(|(c, woke)| json!({"cycle": c, "woke": woke})),
        "summary": s.summary.as_ref().map(|(path, head)| json!({"path": path, "headline": head})),
    })
}

/// The board as text. `live` overrides agent statuses (from candi).
pub fn render(p: &Project, s: &Snapshot, live: Option<&HashMap<String, String>>) -> String {
    let w = term_width().clamp(60, 160);
    let mut o = String::new();
    let c = counts(&s.tasks);
    let n = |st| c.get(&st).copied().unwrap_or(0);

    // ── header
    let active = n(TaskStatus::Running) + n(TaskStatus::Claimed);
    let trouble = n(TaskStatus::Review) + n(TaskStatus::Blocked);
    let mut parts = vec![format!("{} tasks", bold(&s.tasks.len().to_string()))];
    if n(TaskStatus::Done) > 0 {
        parts.push(ok(&format!("✔ {} done", n(TaskStatus::Done))));
    }
    if active > 0 {
        parts.push(info(&format!("● {active} active")));
    }
    if n(TaskStatus::Waiting) > 0 {
        parts.push(warn(&format!("◔ {} waiting", n(TaskStatus::Waiting))));
    }
    if trouble > 0 {
        parts.push(error(&format!("◆ {trouble} need attention")));
    }
    if n(TaskStatus::Queued) > 0 {
        parts.push(muted(&format!("○ {} queued", n(TaskStatus::Queued))));
    }
    if n(TaskStatus::Cancelled) > 0 {
        parts.push(muted(&format!("⊘ {} cancelled", n(TaskStatus::Cancelled))));
    }
    let progress = progress_line(&s.tasks);
    o.push('\n');
    o.push_str(&format!(
        " {} {}  {}\n",
        badge(" JONGGRANG "),
        bold(&p.name()),
        muted(&p.root.display().to_string())
    ));
    o.push_str(&format!(" {}  {}\n", progress, parts.join(&muted("  ·  "))));
    if let Some((c, woke)) = s.deadlock(now()) {
        let woke = woke.map(|t| format!(" · woke {t}")).unwrap_or_default();
        o.push_str(&format!(
            " {}\n",
            error(&bold(&format!("⚠ deadlock {c}{woke}")))
        ));
    }
    if let Some((path, head)) = &s.summary {
        o.push_str(&format!(
            " {}  {}\n",
            ok(&bold(&format!("✔ {head}"))),
            muted(&format!("summary: {path}"))
        ));
    }

    // ── tasks
    section(&mut o, "TASKS", w);
    if s.tasks.is_empty() {
        o.push_str(&format!(
            "   {}\n",
            muted("no tasks yet: jonggrang task import <plan.yaml>")
        ));
    }
    let status_of: HashMap<&str, TaskStatus> =
        s.tasks.iter().map(|t| (t.id.as_str(), t.status)).collect();
    let id_w = id_width(s.tasks.iter().map(|t| t.id.as_str()));
    let title_w = s
        .tasks
        .iter()
        .map(|t| t.title.chars().count())
        .max()
        .unwrap_or(10)
        .clamp(10, (w / 4).clamp(16, 36));
    let deps_w = s
        .tasks
        .iter()
        .map(|t| {
            if t.deps.is_empty() {
                0
            } else {
                2 + t.deps.join(" ").len()
            }
        })
        .max()
        .unwrap_or(0)
        .min(16);
    // "waits lease: tN" is wider than every status word.
    let state_w = s
        .tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Queued)
        .filter_map(|t| s.waits_lease.get(&t.id))
        .map(|h| "waits lease: ".len() + h.chars().count())
        .max()
        .unwrap_or(0)
        .max(8);
    for t in &s.tasks {
        let icon = status_color(t.status, status_icon(t.status));
        let held_by = s
            .waits_lease
            .get(&t.id)
            .filter(|_| t.status == TaskStatus::Queued);
        let state = if t.status == TaskStatus::Queued && s.ready.contains(&t.id) {
            accent("ready")
        } else if let Some(h) = held_by {
            warn(&format!("waits lease: {h}"))
        } else {
            status_color(t.status, t.status.as_str())
        };
        let who = match &t.assignee {
            Some(a) => accent2(a),
            None => muted("—"),
        };
        let deps = if t.deps.is_empty() {
            String::new()
        } else {
            let ds: Vec<String> = t
                .deps
                .iter()
                .map(|d| match status_of.get(d.as_str()) {
                    Some(TaskStatus::Done) => ok(d),
                    Some(st) if st.is_active() => info(d),
                    _ => muted(d),
                })
                .collect();
            format!("{} {}", muted("⤷"), ds.join(" "))
        };
        let fixed = 3 + id_w + 2 + title_w + 2 + 8 + 2 + 10 + 2 + deps_w + 2;
        let globs_w = w.saturating_sub(fixed).max(10);
        let globs = if t.status == TaskStatus::Done {
            t.note
                .as_deref()
                .filter(|n| !n.is_empty() && !n.contains('\n') && n.len() <= 12)
                .map(|c| muted(&format!("commit {c}")))
                .unwrap_or_default()
        } else {
            fit_list(&t.paths, globs_w)
        };
        o.push_str(&format!(
            "  {} {}  {}  {}  {}  {}  {}\n",
            icon,
            bold(&id_cell(&t.id, id_w)),
            pad(&trunc(&t.title, title_w), title_w),
            pad(&state, state_w),
            pad(&who, 10),
            pad(&deps, deps_w),
            globs
        ));
        if let Some(wt) = s.wait_of(&t.id).filter(|_| t.status == TaskStatus::Waiting) {
            let reason = if wt.reason.is_empty() {
                String::new()
            } else {
                format!(" ({})", wt.reason)
            };
            o.push_str(&format!(
                "  {}  {}\n",
                " ".repeat(id_w + 2),
                warn(&trunc(
                    &format!(
                        "⏳ waiting on {}{reason} · {}",
                        Snapshot::wait_target(wt),
                        ago(wt.since)
                    ),
                    w.saturating_sub(id_w + 6)
                ))
            ));
        }
        if t.status == TaskStatus::Approval {
            let lanes = s.lanes_text(&t.id, ago);
            if !lanes.is_empty() {
                o.push_str(&format!(
                    "  {}  {}\n",
                    " ".repeat(id_w + 2),
                    review(&trunc(&format!("◇ {lanes}"), w.saturating_sub(id_w + 6)))
                ));
            }
        }
        if matches!(t.status, TaskStatus::Review | TaskStatus::Blocked) {
            if let Some(note) = &t.note {
                let line = note.trim().lines().rev().find(|l| !l.trim().is_empty());
                if let Some(line) = line {
                    o.push_str(&format!(
                        "  {}  {}\n",
                        " ".repeat(id_w + 2),
                        error(&trunc(
                            &format!("↳ {}", line.trim()),
                            w.saturating_sub(id_w + 6)
                        ))
                    ));
                }
            }
        }
    }

    // ── agents
    section(&mut o, "AGENTS", w);
    if s.agents.is_empty() {
        o.push_str(&format!("   {}\n", muted("no agents: jonggrang up")));
    } else {
        let current: HashMap<&str, &str> = s
            .tasks
            .iter()
            .filter(|t| t.status.is_active())
            .filter_map(|t| t.assignee.as_deref().map(|a| (a, t.id.as_str())))
            .collect();
        let name_w = s
            .agents
            .iter()
            .map(|a| s.shown_name(a).chars().count())
            .max()
            .unwrap_or(4)
            .max(4);
        o.push_str(&format!(
            "   {}\n",
            muted(&format!(
                "{}  {:<6}  {:<8}  {:<8}  {:<5}  {:<16}  {:<12}  seen",
                pad("name", name_w),
                "kind",
                "role",
                "status",
                "task",
                "context",
                "usage"
            ))
        ));
        for a in &s.agents {
            let hidden = s.hidden.contains(&a.id);
            let st = if hidden {
                "hidden".into()
            } else {
                live.and_then(|m| m.get(&a.id))
                    .cloned()
                    .unwrap_or_else(|| a.status.clone())
            };
            let shown = s.shown_name(a);
            let name = if hidden { muted(&shown) } else { bold(&shown) };
            let kind = match s.models.get(&a.id).map(|m| m.label()) {
                Some(l) if !l.is_empty() => format!("{} {}", paint_kind(&a.kind), muted(&l)),
                _ => paint_kind(&a.kind),
            };
            let task = current
                .get(a.name.as_str())
                .map(|t| bold(t))
                .unwrap_or_else(|| muted("—"));
            let mark = if hidden { "\u{25cc} " } else { "  " };
            let stuck = s
                .stuck
                .get(&a.id)
                .map(|r| format!("  {}", error(&format!("stuck: {r}"))))
                .unwrap_or_default();
            o.push_str(&format!(
                " {mark}{}  {}  {}  {}  {}  {}  {}  {}{stuck}\n",
                pad(&name, name_w),
                pad(&kind, 6),
                pad(&muted(a.role.as_str()), 8),
                pad(&agent_status(&st), 8),
                pad(&task, 5),
                pad(
                    &match context_label(a, s.budget_of(a)) {
                        Some(l) => format!("{} {}", meter(a.context_used, 10), muted(&l)),
                        None => meter(a.context_used, 10),
                    },
                    26
                ),
                pad(&muted(&usage_cell(s.usage.get(&a.id))), 12),
                muted(&ago(a.last_seen))
            ));
        }
    }

    // ── leases
    if !s.leases.is_empty() {
        section(&mut o, "LEASES", w);
        // One line per task: holder, then its globs (wrapped).
        let mut by_task: Vec<(&str, &str, Vec<String>)> = Vec::new();
        for l in &s.leases {
            match by_task.iter_mut().find(|(t, _, _)| *t == l.task_id) {
                Some(e) => e.2.push(l.glob.clone()),
                None => by_task.push((&l.task_id, &l.holder, vec![l.glob.clone()])),
            }
        }
        let hw = by_task.iter().map(|b| b.1.len()).max().unwrap_or(0);
        let room = w.saturating_sub(3 + id_w + 2 + hw + 2 + 1).max(16);
        for (task, holder, globs) in &by_task {
            let mut lines: Vec<String> = vec![String::new()];
            for g in globs {
                let cur = lines.last_mut().expect("non-empty");
                if !cur.is_empty() && cur.chars().count() + 2 + g.chars().count() > room {
                    lines.push(g.clone());
                } else {
                    if !cur.is_empty() {
                        cur.push_str("  ");
                    }
                    cur.push_str(g);
                }
            }
            for (i, line) in lines.iter().enumerate() {
                let head = if i == 0 {
                    format!(
                        "{}  {}",
                        bold(&id_cell(task, id_w)),
                        accent2(&pad(holder, hw))
                    )
                } else {
                    " ".repeat(id_w + 2 + hw)
                };
                o.push_str(&format!("   {head}  {line}\n"));
            }
        }
    }

    // ── events
    if !s.events.is_empty() {
        section(&mut o, "RECENT", w);
        for e in &s.events {
            o.push_str(&format!("   {}\n", event_line(e, w.saturating_sub(4))));
        }
    }
    o.push('\n');
    o
}

/// As many items as fit in `w` columns, then `+N`.
fn fit_list(items: &[String], w: usize) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        let more = items.len() - i - 1;
        let suffix = if more > 0 {
            format!(" +{more}")
        } else {
            String::new()
        };
        let sep = if out.is_empty() { "" } else { "  " };
        if width(&out) + sep.len() + it.chars().count() + suffix.len() > w {
            let rest = items.len() - i;
            if out.is_empty() {
                return muted(&trunc(it, w));
            }
            return format!("{}{}", muted(&out), muted(&format!(" +{rest}")));
        }
        out.push_str(sep);
        out.push_str(it);
    }
    muted(&out)
}

fn section(o: &mut String, title: &str, w: usize) {
    let rule = "─".repeat(w.saturating_sub(title.len() + 5).min(100));
    o.push_str(&format!("\n {} {}\n", accent(&bold(title)), muted(&rule)));
}

/// The header's bar plus its one label, e.g. "████░░ 3/5 (1 cancelled)".
fn progress_line(tasks: &[Task]) -> String {
    let (finished, label) = progress_text(tasks);
    format!(
        "{} {}",
        progress_bar(finished, tasks.len().max(1), 20),
        muted(&label)
    )
}

/// Just the bar cells; the count label comes from `progress_text`.
fn progress_bar(done: usize, total: usize, cells: usize) -> String {
    let full = (done * cells + total / 2) / total;
    format!(
        "{}{}",
        if full >= cells {
            ok(&"█".repeat(full))
        } else {
            accent(&"█".repeat(full))
        },
        muted(&"░".repeat(cells - full.min(cells)))
    )
}

fn event_line(e: &Event, w: usize) -> String {
    let kind = if e.kind.ends_with(".done") || e.kind.ends_with(".delivered") {
        ok(&e.kind)
    } else if e.kind.contains("deadlock") {
        error(&e.kind)
    } else if e.kind.contains("waiting") || e.kind.contains("resumed") || e.kind.contains("woken") {
        warn(&e.kind)
    } else if e.kind.contains("blocked") || e.kind.contains("review") || e.kind.contains("fail") {
        error(&e.kind)
    } else if e.kind.starts_with("link.") {
        accent(&e.kind)
    } else if e.kind.contains("claimed") || e.kind.contains("running") {
        info(&e.kind)
    } else {
        e.kind.clone()
    };
    let detail = event_detail(&e.data);
    let who = [e.task_id.as_deref(), e.agent.as_deref()]
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let head = format!(
        "{}  {}  {}",
        muted(&format!("{:>4}", ago(e.at))),
        pad(&kind, 16),
        pad(&accent2(&who), 14)
    );
    let room = w.saturating_sub(width(&head) + 2);
    format!("{head}  {}", muted(&trunc(&detail, room)))
}

/// One line of an event's `data` for people. `data.delta` (the ledger's
/// state snapshot for watchers, see `jg_core::delta`) is machine data and
/// left out.
pub fn event_detail(d: &Value) -> String {
    let Value::Object(m) = d else {
        return String::new();
    };
    m.iter()
        .filter(|(k, v)| !v.is_null() && k.as_str() != jg_core::delta::KEY)
        .map(|(k, v)| {
            let s = match v {
                Value::String(s) => s.lines().next().unwrap_or("").to_string(),
                Value::Array(a) => a
                    .iter()
                    .map(|x| {
                        x.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| x.to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(","),
                other => other.to_string(),
            };
            if k == "to" {
                format!("→ {s}")
            } else {
                format!("{k}={s}")
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

/// `events`: NDJSON, optionally following.
pub fn events(p: &Project, since: i64, follow: bool) -> anyhow::Result<i32> {
    let mut last = since;
    let mut out = std::io::stdout();
    loop {
        for e in p.ledger.events_since(last)? {
            last = last.max(e.seq);
            if writeln!(out, "{}", serde_json::to_string(&e)?).is_err() {
                return Ok(0); // reader went away
            }
        }
        let _ = out.flush();
        if !follow {
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_detail_hides_the_delta() {
        let d = serde_json::json!({
            "gate": "passed",
            "delta": {"task": {"id": "t1", "paths": ["a/**"]}, "leases": []},
        });
        let s = event_detail(&d);
        assert_eq!(s, "gate=passed");
        assert!(!s.contains("delta="));
    }

    fn task(id: &str, status: TaskStatus) -> Task {
        Task {
            id: id.into(),
            title: format!("task {id}"),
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
            assignee: None,
            note: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn board_lists_tasks_newest_first_within_each_status() {
        use TaskStatus::*;
        // Insertion order, as list_tasks returns it.
        let mut tasks = vec![
            task("t1", Done),
            task("t2", Queued),
            task("t3", Running),
            task("t4", Done),
            task("t5", Queued),
            task("t6", Review),
            task("t7", Cancelled),
            task("t8", Running),
            task("t10", Queued),
        ];
        sort_newest_first(&mut tasks);
        let ids: Vec<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["t8", "t3", "t6", "t10", "t5", "t2", "t4", "t1", "t7"]);
    }

    #[test]
    fn snapshot_shows_the_newest_task_first() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        for id in ["a", "b", "c"] {
            p.ledger
                .add_task(jg_proto::NewTask {
                    id: Some(id.into()),
                    title: id.into(),
                    goal: id.into(),
                    role: Role::Worker,
                    paths: vec![],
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
        let s = snapshot(&p, 0).unwrap();
        let ids: Vec<&str> = s.tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
    }

    /// `jonggrang status --json`: each Claude agent's context budget is its
    /// own model's window, never the fixed 200k (252k on a 1M model read
    /// 1.26 of 200k before).
    #[test]
    fn status_json_context_budget_is_each_agents_window() {
        if std::env::var_os("JG_CONTEXT_WINDOW").is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        // A team file without context_budget: the budget is inferred.
        std::fs::write(dir.path().join("jonggrang.yaml"), "max_agents: 2\n").unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        for id in ["a1", "a2", "a3"] {
            p.ledger
                .register_agent(AgentInfo {
                    id: id.into(),
                    name: format!("w-{id}"),
                    aliases: vec![],
                    role: Role::Worker,
                    kind: "claude".into(),
                    pane_id: None,
                    status: "working".into(),
                    context_used: None,
                    last_seen: 0,
                })
                .unwrap();
        }
        // a1: no model given, but its prompt outgrew 200k (as the hook saw it).
        let st = jg_hook::ContextState {
            tokens: 252_000,
            peak: 252_000,
            model: Some("claude-opus-5-5".into()),
            reported: None,
            ..Default::default()
        };
        st.save(dir.path(), "a1");
        let b1 = st.budget_with(jg_hook::explicit_budget(dir.path()), None);
        p.ledger
            .heartbeat("a1", None, Some(b1.used(252_000)))
            .unwrap();
        // a2: started as opus[1m], 150k in: 15 %, not 75 %.
        p.ledger
            .set_agent_model(
                "a2",
                &jg_core::AgentModel {
                    model: Some("opus[1m]".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        p.ledger.heartbeat("a2", None, Some(0.15)).unwrap();
        // a3: nothing known: 200k.
        p.ledger.heartbeat("a3", None, Some(0.5)).unwrap();
        let s = snapshot(&p, 0).unwrap();
        let v = snapshot_json(&p, &s);
        let agent = |id: &str| {
            v["agents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == id)
                .unwrap()
                .clone()
        };
        let a1 = agent("a1");
        assert_eq!(a1["context_budget"], 1_000_000);
        assert_eq!(a1["context_tokens"], 252_000);
        assert!(a1["context_used"].as_f64().unwrap() <= 1.0, "{a1}");
        let a2 = agent("a2");
        assert_eq!(a2["context_budget"], 1_000_000);
        assert_eq!(a2["context_tokens"], 150_000);
        let a3 = agent("a3");
        assert_eq!(a3["context_budget"], 200_000);
        assert_eq!(a3["context_tokens"], 100_000);
        let a2 = s.agents.iter().find(|a| a.id == "a2").unwrap();
        assert_eq!(
            context_label(a2, s.budget_of(a2)).as_deref(),
            Some("150k/1M")
        );
    }

    /// `jonggrang status` header with cancelled tasks: the count appears
    /// once, with the cancelled note ("3/5 (2 cancelled)", not "3/5 3/5 …").
    #[test]
    fn progress_label_printed_once_with_cancelled() {
        let tasks = vec![
            task("t1", TaskStatus::Done),
            task("t2", TaskStatus::Cancelled),
            task("t3", TaskStatus::Cancelled),
            task("t4", TaskStatus::Running),
            task("t5", TaskStatus::Queued),
        ];
        let got = progress_line(&tasks);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/snapshots/status_progress_cancelled.txt");
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
            std::fs::write(&path, format!("{got}\n")).unwrap();
        }
        let want = std::fs::read_to_string(&path).unwrap();
        assert_eq!(format!("{got}\n"), want, "UPDATE_SNAPSHOTS=1 to accept");
        assert_eq!(got.matches("3/5").count(), 1, "{got}");
        assert!(got.ends_with(" 3/5 (2 cancelled)"), "{got}");
        assert_eq!(
            progress_line(&tasks[..1]),
            format!("{} 1/1", "█".repeat(20))
        );
    }

    #[test]
    fn claimable_splits_ready_tasks_by_lease_overlap() {
        let lease = |task: &str, glob: &str| Lease {
            glob: glob.into(),
            task_id: task.into(),
            holder: "worker-1".into(),
            acquired_at: 0,
        };
        let with = |id: &str, path: &str| {
            let mut t = task(id, TaskStatus::Queued);
            t.paths = vec![path.into()];
            t
        };
        let ready = [
            with("blocked", "crates/x/tests/cli.rs"),
            with("free", "docs/x.md"),
            // A handed-off task keeps its own lease rows: they do not block it.
            with("handed", "src/a.rs"),
        ];
        let leases = [
            lease("holder", "crates/x/tests/**"),
            lease("handed", "src/a.rs"),
        ];
        let (ok, waits) = claimable(&ready, &leases);
        assert!(ok.contains("free") && ok.contains("handed"), "{ok:?}");
        assert!(!ok.contains("blocked"));
        assert_eq!(waits.get("blocked").map(String::as_str), Some("holder"));
        assert_eq!(waits.len(), 1);
        // A parked file of a task in review blocks too, and says so.
        let mut parked = lease("inreview", "docs/x.md");
        parked.holder = jg_core::PARKED_HOLDER.into();
        let (ok, waits) = claimable(&ready, &[parked]);
        assert!(!ok.contains("free"));
        assert_eq!(
            waits.get("free").map(String::as_str),
            Some("inreview (parked)")
        );
    }
}
