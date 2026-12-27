//! Review flow in the orchestrator: while the team has a live reviewer, a
//! task whose gate passed waits in `approval` (see `jg_core::review`) until
//! every review lane it needs is approved. Each round, every idle reviewer
//! without a claim is prompted with one unclaimed (task, lane) of its focus
//! and how to see its change (`jonggrang diff tN`). A prompt candi accepted
//! is recorded as a `review.prompted` event, so several boards/watches (or a
//! restarted one) prompt once per task revision and reviewer idle period: a
//! reviewer that did review work, was restarted, or worked and stayed idle
//! past `REPROMPT_AFTER` without taking the review up is prompted again. The round also keeps the
//! ledger's copy of the team file's `review:` block current and finishes
//! tasks whose remaining lanes lost their last reviewer
//! (`SqliteLedger::review_settle`).
pub mod cli;

use crate::engine::{live_view, Engine};
use crate::project::Project;
use jg_proto::{
    is_live_reviewer, AgentInfo, Inbox, Ledger, ReviewClaim, ReviewConfig, Runtime, Task,
    TaskStatus, DEFAULT_LANE,
};
use jg_runtime::{is_ready_status, Candi};
use serde_json::json;
use std::collections::{HashMap, HashSet};

/// Review-flow state kept across rounds.
#[derive(Debug, Default)]
pub struct State {
    /// Per reviewer: the prompts of its current idle period, by any process.
    periods: HashMap<String, Period>,
    /// Last event seq read into `periods`.
    seen_seq: i64,
    /// The `review:` block last written to the ledger.
    synced: Option<ReviewConfig>,
}

/// One reviewer's idle period: what it was prompted with since it last did
/// review work (claimed, approved or rejected a lane, held a task) or was
/// (re)started. A (task, revision) in it is not prompted again, unless the
/// reviewer has worked since (`worked`, seen by this process) and the last
/// prompt is at least `REPROMPT_AFTER` old: the prompt was then lost
/// (delivered mid-turn, or to a session since replaced) or ignored.
#[derive(Debug, Default)]
struct Period {
    prompts: HashSet<(String, String, i64)>,
    /// Time of the newest prompt.
    last_at: i64,
    /// Seen not ready (working) after the newest prompt.
    worked: bool,
}

/// How long after a prompt a reviewer that worked and went idle again
/// without taking up the review is prompted again.
pub const REPROMPT_AFTER: i64 = 300;

/// Events after which a reviewer starts a new idle period: its review work,
/// or a new session in its pane.
const PERIOD_RESETS: &[&str] = &[
    "review.claimed",
    "review.approved",
    "agent.registered",
    "agent.restarted",
    "agent.started",
    "agent.stopped",
];

impl State {
    /// Reviewer `r` was prompted with task `t` at revision `rev`, at `at`.
    fn record_prompt(&mut self, r: &str, t: &str, rev: i64, at: i64) {
        let p = self.periods.entry(r.to_string()).or_default();
        p.prompts.insert((r.to_string(), t.to_string(), rev));
        if at >= p.last_at {
            p.last_at = at;
            p.worked = false;
        }
    }

    /// Reviewer `r` starts a new idle period.
    fn reset(&mut self, r: &str) {
        self.periods.remove(r);
    }

    /// Reviewer `r` was seen working (not ready in candi).
    fn saw_working(&mut self, r: &str) {
        if let Some(p) = self.periods.get_mut(r) {
            p.worked = true;
        }
    }

    /// Read one ledger event.
    fn read_event(&mut self, e: &jg_proto::Event) {
        if e.kind == "review.prompted" {
            if let (Some(a), Some(t)) = (&e.agent, &e.task_id) {
                let rev = e.data["rev"].as_i64().unwrap_or(0);
                self.record_prompt(a, t, rev, e.at);
            }
        } else if PERIOD_RESETS.contains(&e.kind.as_str()) {
            if let Some(a) = &e.agent {
                self.reset(a);
            }
        } else if e.kind == "task.rejected" {
            if let Some(r) = e.data["rejected_by"].as_str() {
                self.reset(r);
            }
        }
    }

    /// The (reviewer, task, revision) prompts that still hold at `now`.
    fn holding(&self, now: i64) -> HashSet<(String, String, i64)> {
        self.periods
            .values()
            .filter(|p| !(p.worked && now - p.last_at >= REPROMPT_AFTER))
            .flat_map(|p| p.prompts.iter().cloned())
            .collect()
    }
}

/// Write the team's `review:` block to the ledger (where the review flow
/// reads it) unless `last` says it is already there.
pub fn sync_config(
    p: &Project,
    cfg: &ReviewConfig,
    last: &mut Option<ReviewConfig>,
) -> anyhow::Result<()> {
    if last.as_ref() == Some(cfg) {
        return Ok(());
    }
    p.ledger.set_review_config(cfg)?;
    *last = Some(cfg.clone());
    Ok(())
}

/// What a reviewer of harness `kind` is told about lane `lane` of task `t`.
/// Tools are named as that harness calls them (`review_next`, Pi's
/// `jg_review_next`).
pub fn prompt_text(t: &Task, lane: &str, kind: &str) -> String {
    let tools = jg_hook::harness::tools_of(kind);
    if lane == jg_hook::review_guard::SECURITY_LANE {
        return format!(
            "Task {id} ({title}) passed its gate and awaits your security review. Call {next} to \
             claim it. {steps}",
            id = t.id,
            title = t.title,
            next = tools.hint_name("review_next"),
            steps = jg_hook::review_guard::security_steps(&t.id, kind),
        );
    }
    if lane == jg_core::review::E2E_LANE {
        return format!(
            "Task {id} ({title}) passed its gate and awaits your e2e review. Call {next} to \
             claim it, then run `jonggrang e2e review {id}` (it builds the task's commit, runs \
             the e2e scenarios covering its change and approves or rejects the e2e lane for \
             you; allow it up to 10 minutes). Never {approve} / {reject} yourself.",
            id = t.id,
            title = t.title,
            next = tools.hint_name("review_next"),
            approve = tools.hint_name("review_approve"),
            reject = tools.hint_name("review_reject"),
        );
    }
    let what = if lane == DEFAULT_LANE {
        "your review".to_string()
    } else {
        format!("your {lane} review")
    };
    format!(
        "Task {id} ({title}) passed its gate and awaits {what}. See its change: \
         `jonggrang diff {id}`. Call {next} to claim it, check the change against \
         the task's goal, then {approve} {{task: \"{id}\"}} or {reject} \
         {{task: \"{id}\", reason}}.",
        id = t.id,
        title = t.title,
        next = tools.hint_name("review_next"),
        approve = tools.hint_name("review_approve"),
        reject = tools.hint_name("review_reject"),
    )
}

/// This round's prompts: (reviewer id, task, lane). A reviewer gets one
/// when it is live, ready in candi (`live`), has a pane, holds no claim and
/// no task (`busy`); `open` lists the unclaimed (task, lane) pairs, oldest
/// task first, and a reviewer only gets a lane of its focus (`focus`, by
/// agent id; `code` when absent), one reviewer each. A pair already in
/// `prompted` (same reviewer, task and revision, in its current idle period)
/// is not repeated, and that reviewer gets nothing else this round.
pub fn plan<'a>(
    agents: &[AgentInfo],
    focus: &HashMap<String, String>,
    live: &HashMap<String, String>,
    open: &'a [(Task, String)],
    claims: &[ReviewClaim],
    busy: &HashSet<String>,
    prompted: &HashSet<(String, String, i64)>,
) -> Vec<(String, &'a Task, String)> {
    let mut taken = vec![false; open.len()];
    let mut out = Vec::new();
    for a in agents.iter().filter(|a| is_live_reviewer(a)) {
        if a.status == "starting"
            || a.pane_id.as_deref().is_none_or(str::is_empty)
            || !live.get(&a.id).is_some_and(|s| is_ready_status(s))
            || busy.contains(&a.id)
            || claims.iter().any(|c| c.reviewer == a.id)
        {
            continue;
        }
        let mine = focus.get(&a.id).map(String::as_str).unwrap_or(DEFAULT_LANE);
        let Some(i) = (0..open.len()).find(|&i| {
            !taken[i]
                && open[i].1 == mine
                && open[i].0.status == TaskStatus::Approval
                && !claims
                    .iter()
                    .any(|c| c.task_id == open[i].0.id && c.lane == open[i].1)
        }) else {
            continue;
        };
        taken[i] = true;
        let (t, lane) = &open[i];
        if prompted.contains(&(a.id.clone(), t.id.clone(), t.updated_at)) {
            continue;
        }
        out.push((a.id.clone(), t, lane.clone()));
    }
    out
}

/// How far back a (re)started board's first round tells assignees about
/// rejections it has not told yet.
pub const REJECT_LOOKBACK: i64 = 600;

/// Ledger meta key: the newest `task.rejected` event seq already told.
const REJECT_TOLD: &str = "reviewflow.rejected_told";

/// What the assignee of a rejected task is told. It may be a fresh session
/// (fresh_after_task) that never saw the task, so it says everything it
/// needs: the task, who rejected it and why, the commit to start from and
/// how to take the task back.
pub fn rejected_text(
    task: &str,
    title: &str,
    by: &str,
    lane: &str,
    reason: &str,
    commit: Option<&str>,
) -> String {
    let lane = if lane == DEFAULT_LANE || lane.is_empty() {
        String::new()
    } else {
        format!(" ({lane} lane)")
    };
    let work = match commit.filter(|c| !c.trim().is_empty()) {
        Some(c) => format!(
            "Your earlier work on it is commit {c}: see it with `jonggrang diff {task}` or \
             `git show {c}`."
        ),
        None => format!("See your earlier work with `jonggrang diff {task}`."),
    };
    format!(
        "[jonggrang] review: task {task} ({title}) was rejected by {by}{lane}. Reviewer's note: \
         {reason}\n{work} {task} is queued for you again: call task_next to take it back, fix \
         what the note asks on top of that commit, run the gate, then task_done."
    )
}

/// Send the assignee of a rejected task [`rejected_text`], once across
/// boards (compare-and-set on [`REJECT_TOLD`]).
fn tell_rejected(
    p: &Project,
    eng: &mut Engine,
    agents: &[AgentInfo],
    e: &jg_proto::Event,
) -> anyhow::Result<()> {
    let (Some(task), Some(to)) = (&e.task_id, &e.agent) else {
        return Ok(());
    };
    let old = p.ledger.get_meta(REJECT_TOLD)?;
    if old
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .is_some_and(|o| o >= e.seq)
        || !p
            .ledger
            .cas_meta(REJECT_TOLD, old.as_deref(), &e.seq.to_string())?
    {
        return Ok(());
    }
    let s = |k: &str| e.data[k].as_str().unwrap_or_default().to_string();
    let by_id = s("rejected_by");
    let by = agents
        .iter()
        .find(|a| a.id == by_id)
        .map_or_else(|| by_id.clone(), |a| a.name.clone());
    let by = if by.is_empty() {
        "a reviewer".into()
    } else {
        by
    };
    let title = p.ledger.get_task(task).map(|t| t.title).unwrap_or_default();
    let commit = e.data["commit"].as_str();
    let text = rejected_text(task, &title, &by, &s("lane"), &s("reason"), commit);
    p.inbox.send(crate::engine::JONGGRANG, to, &text)?;
    let name = agents
        .iter()
        .find(|a| a.id == *to || a.name == *to)
        .map_or(to.as_str(), |a| a.name.as_str());
    eng.note(format!("told {name} why {task} was rejected"));
    Ok(())
}

/// One review-flow round. `agents` is every registered agent.
pub fn tick(p: &Project, h: &Candi, agents: &[AgentInfo], eng: &mut Engine) -> anyhow::Result<()> {
    // A broken team file is the autoscale round's to report.
    if let Ok(team) = crate::team::Team::load_or_default(&p.root) {
        sync_config(p, &team.review, &mut eng.reviewflow.synced)?;
    }
    for t in p.ledger.review_settle()? {
        eng.note(format!("{} approved in every lane it still needs", t.id));
    }
    let first = eng.reviewflow.seen_seq == 0;
    let now = crate::style::now();
    for e in p.ledger.events_since(eng.reviewflow.seen_seq)? {
        eng.reviewflow.seen_seq = e.seq;
        eng.reviewflow.read_event(&e);
        if e.kind == "task.rejected" && !(first && now - e.at > REJECT_LOOKBACK) {
            tell_rejected(p, eng, agents, &e)?;
        }
    }
    if !agents.iter().any(is_live_reviewer) {
        return Ok(());
    }
    let approval = p.ledger.list_tasks(Some(TaskStatus::Approval))?;
    if approval.is_empty() {
        return Ok(());
    }
    let (live, _) = live_view(Some(h), agents);
    let claims = p.ledger.review_claims()?;
    let mut busy = HashSet::new();
    for a in agents.iter().filter(|a| is_live_reviewer(a)) {
        if p.ledger.current_task(&a.id)?.is_some() || claims.iter().any(|c| c.reviewer == a.id) {
            busy.insert(a.id.clone());
            eng.reviewflow.reset(&a.id);
        } else if live.get(&a.id).is_some_and(|s| !is_ready_status(s)) {
            eng.reviewflow.saw_working(&a.id);
        }
    }
    let mut open = Vec::new();
    for t in &approval {
        for l in p.ledger.review_lanes(&t.id)? {
            if l.reviewer.is_none() && !l.approved {
                open.push((t.clone(), l.lane));
            }
        }
    }
    let mut focus = HashMap::new();
    for a in agents.iter().filter(|a| is_live_reviewer(a)) {
        focus.insert(
            a.id.clone(),
            p.ledger.agent_model(&a.id)?.focus().to_string(),
        );
    }
    let holding = eng.reviewflow.holding(crate::style::now());
    let todo: Vec<(String, Task, String)> =
        plan(agents, &focus, &live, &open, &claims, &busy, &holding)
            .into_iter()
            .map(|(a, t, l)| (a, t.clone(), l))
            .collect();
    for (aid, t, lane) in todo {
        let Some(a) = agents.iter().find(|a| a.id == aid) else {
            continue;
        };
        let pane = a.pane_id.as_deref().unwrap_or_default();
        match h.prompt(pane, &prompt_text(&t, &lane, &a.kind)) {
            Ok(()) => {
                eng.reviewflow
                    .record_prompt(&aid, &t.id, t.updated_at, crate::style::now());
                let _ = p.ledger.emit(
                    "review.prompted",
                    Some(&t.id),
                    Some(&aid),
                    json!({"rev": t.updated_at, "lane": lane}),
                );
                if lane == DEFAULT_LANE {
                    eng.note(format!("asked {} to review {}", a.name, t.id));
                } else {
                    eng.note(format!("asked {} to review {} ({lane})", a.name, t.id));
                }
            }
            Err(e) => eng.note(format!("review prompt to {} failed: {e}", a.name)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::{agent_info, FakeCandi};
    use jg_proto::{NewTask, Role};

    fn agent(id: &str, role: Role, status: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: format!("{}-{id}", role.as_str()),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: Some(format!("w1:{id}")),
            status: status.into(),
            context_used: None,
            last_seen: crate::style::now(),
        }
    }

    fn approval_task(id: &str, at: i64) -> Task {
        Task {
            id: id.into(),
            title: format!("title {id}"),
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
            status: TaskStatus::Approval,
            assignee: Some("a1".into()),
            note: Some("abc123".into()),
            created_at: at,
            updated_at: at,
        }
    }

    fn idle(ids: &[&str]) -> HashMap<String, String> {
        ids.iter().map(|i| (i.to_string(), "idle".into())).collect()
    }

    fn ids(v: &[(String, &Task, String)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, t, _)| (a.clone(), t.id.clone()))
            .collect()
    }

    /// Each task's `code` lane, open.
    fn code(ts: &[Task]) -> Vec<(Task, String)> {
        ts.iter().map(|t| (t.clone(), "code".to_string())).collect()
    }

    #[test]
    fn plan_gives_each_reviewer_a_lane_of_its_focus() {
        let agents = [
            agent("a2", Role::Reviewer, "idle"),
            agent("a3", Role::Reviewer, "idle"),
        ];
        let t1 = approval_task("t1", 1);
        let open = vec![
            (t1.clone(), "code".to_string()),
            (t1, "security".to_string()),
        ];
        let focus = HashMap::from([("a2".to_string(), "security".to_string())]);
        let got = plan(
            &agents,
            &focus,
            &idle(&["a2", "a3"]),
            &open,
            &[],
            &HashSet::new(),
            &HashSet::new(),
        );
        let lanes: Vec<(String, String)> =
            got.iter().map(|(a, _, l)| (a.clone(), l.clone())).collect();
        assert_eq!(lanes, [pair("a2", "security"), pair("a3", "code")]);
        // Nothing of its focus: no prompt.
        let got = plan(
            &agents,
            &focus,
            &idle(&["a2", "a3"]),
            &open[..1],
            &[],
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(ids(&got), [pair("a3", "t1")]);
    }

    fn pair(a: &str, t: &str) -> (String, String) {
        (a.into(), t.into())
    }

    #[test]
    fn plan_pairs_idle_reviewers_with_unclaimed_tasks() {
        let agents = [
            agent("a1", Role::Worker, "idle"),
            agent("a2", Role::Reviewer, "idle"),
            agent("a3", Role::Reviewer, "idle"),
        ];
        let tasks = code(&[approval_task("t1", 1), approval_task("t2", 2)]);
        let got = plan(
            &agents,
            &HashMap::new(),
            &idle(&["a1", "a2", "a3"]),
            &tasks,
            &[],
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(ids(&got), [pair("a2", "t1"), pair("a3", "t2")]);
    }

    #[test]
    fn plan_skips_claimed_busy_working_and_already_prompted() {
        let agents = [
            agent("a2", Role::Reviewer, "idle"),
            agent("a3", Role::Reviewer, "idle"),
            agent("a4", Role::Reviewer, "idle"),
            agent("a5", Role::Reviewer, "gone"),
        ];
        let tasks = code(&[approval_task("t1", 1), approval_task("t2", 2)]);
        let claims = [ReviewClaim {
            task_id: "t1".into(),
            reviewer: "a2".into(),
            since: 0,
            lane: "code".into(),
        }];
        let mut live = idle(&["a2", "a4", "a5"]);
        live.insert("a3".into(), "working".into());
        let got = plan(
            &agents,
            &HashMap::new(),
            &live,
            &tasks,
            &claims,
            &HashSet::new(),
            &HashSet::new(),
        );
        // a2 holds t1, a3 is working, a5 is gone: t2 goes to a4.
        assert_eq!(ids(&got), [pair("a4", "t2")]);

        let prompted = HashSet::from([("a4".to_string(), "t2".to_string(), 2)]);
        let none = HashMap::new();
        let got = plan(
            &agents,
            &none,
            &live,
            &tasks,
            &claims,
            &HashSet::new(),
            &prompted,
        );
        assert!(got.is_empty(), "same revision is not prompted twice");

        let busy = HashSet::from(["a4".to_string()]);
        let got = plan(
            &agents,
            &none,
            &live,
            &tasks,
            &claims,
            &busy,
            &HashSet::new(),
        );
        assert!(got.is_empty(), "a reviewer with a task is not prompted");
    }

    #[test]
    fn prompt_names_the_diff_command() {
        let s = prompt_text(&approval_task("t7", 0), "code", "claude");
        assert!(s.contains("`jonggrang diff t7`"), "{s}");
        assert!(s.contains("review_approve"), "{s}");
        let s = prompt_text(&approval_task("t7", 0), "security", "claude");
        assert!(s.contains("awaits your security review"), "{s}");
        assert!(s.contains("`jonggrang security packet t7`"), "{s}");
        assert!(s.contains("`jonggrang security gate t7`"), "{s}");
        let s = prompt_text(&approval_task("t7", 0), "e2e", "claude");
        assert!(s.contains("awaits your e2e review"), "{s}");
        assert!(s.contains("`jonggrang e2e review t7`"), "{s}");
        let s = prompt_text(&approval_task("t7", 0), "perf", "claude");
        assert!(
            s.contains("awaits your perf review") && s.contains("jonggrang diff t7"),
            "{s}"
        );
    }

    /// Every harness's reviewer is told its own tool names.
    #[test]
    fn prompt_names_review_tools_per_harness() {
        for k in jg_hook::harness::KINDS {
            let s = prompt_text(&approval_task("t7", 0), "code", k);
            let tools = jg_hook::harness::tools_of(k);
            for name in ["review_next", "review_approve", "review_reject"] {
                assert!(s.contains(&tools.hint_name(name)), "{k}: {s}");
            }
        }
        assert!(prompt_text(&approval_task("t7", 0), "code", "pi").contains("jg_review_next"));
    }

    /// End to end against a real ledger and a fake candi: the idle reviewer
    /// is prompted once, and a second engine (another board) does not repeat it.
    #[test]
    fn tick_prompts_an_idle_reviewer_once() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger
            .register_agent(agent("a2", Role::Reviewer, "idle"))
            .unwrap();
        p.ledger
            .add_task(NewTask {
                id: Some("t1".into()),
                title: "x".into(),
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
            })
            .unwrap();
        p.ledger
            .set_status("t1", TaskStatus::Approval, Some("abc123"))
            .unwrap();
        let c = FakeCandi::start(dir.path(), |method, _| match method {
            "agent.get" => Ok(agent_info("w1:a2", "idle", None, false)),
            _ => Ok(json!({"type": "agent_prompted"})),
        });
        c.record_for(dir.path());
        let h = crate::link::candi_at(dir.path()).expect("fake candi reachable");
        let agents = p.ledger.list_agents().unwrap();

        let mut e = Engine::new(false);
        tick(&p, &h, &agents, &mut e).unwrap();
        let prompts = c.calls("agent.prompt");
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0]["params"]["target"], "w1:a2");
        let text = prompts[0]["params"]["text"].as_str().unwrap();
        assert!(text.contains("jonggrang diff t1"), "{text}");
        assert!(e.log.iter().any(|(_, l)| l.contains("review t1")));

        tick(&p, &h, &agents, &mut e).unwrap();
        let mut other = Engine::new(false);
        tick(&p, &h, &agents, &mut other).unwrap();
        assert_eq!(c.calls("agent.prompt").len(), 1, "prompted once in all");
    }

    /// The round copies the team's `review:` block into the ledger and
    /// prompts a security reviewer with the security lane only.
    #[test]
    fn tick_syncs_the_review_block_and_prompts_by_focus() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(crate::team::TEAM_FILE),
            "tabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n\
             review:\n  required: [code, security]\n",
        )
        .unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger
            .register_agent(agent("a3", Role::Reviewer, "idle"))
            .unwrap();
        p.ledger
            .set_agent_model(
                "a3",
                &jg_core::AgentModel {
                    focus: Some("security".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        p.ledger
            .add_task(NewTask {
                id: Some("t1".into()),
                title: "x".into(),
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
            })
            .unwrap();
        p.ledger
            .set_status("t1", TaskStatus::Approval, Some("abc123"))
            .unwrap();
        let c = FakeCandi::start(dir.path(), |method, _| match method {
            "agent.get" => Ok(agent_info("w1:a3", "idle", None, false)),
            _ => Ok(json!({"type": "agent_prompted"})),
        });
        c.record_for(dir.path());
        let h = crate::link::candi_at(dir.path()).expect("fake candi reachable");
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(
            p.ledger.review_config().unwrap().required,
            ["code", "security"]
        );
        let prompts = c.calls("agent.prompt");
        assert_eq!(prompts.len(), 1);
        let text = prompts[0]["params"]["text"].as_str().unwrap();
        assert!(text.contains("your security review"), "{text}");
        let ev = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .rfind(|e| e.kind == "review.prompted")
            .unwrap();
        assert_eq!(ev.data["lane"], "security");
    }

    /// A project with idle-or-working reviewer `a2` (status switchable
    /// through the returned handle) and tasks `ids` in approval, oldest first.
    fn review_setup(
        dir: &std::path::Path,
        ids: &[&str],
    ) -> (
        Project,
        FakeCandi,
        Candi,
        std::sync::Arc<std::sync::Mutex<&'static str>>,
    ) {
        let p = crate::project::open_unchecked(dir).unwrap();
        p.ledger
            .register_agent(agent("a2", Role::Reviewer, "idle"))
            .unwrap();
        for id in ids {
            p.ledger
                .add_task(NewTask {
                    id: Some(id.to_string()),
                    title: "x".into(),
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
                })
                .unwrap();
            p.ledger
                .set_status(id, TaskStatus::Approval, Some("abc123"))
                .unwrap();
        }
        let status = std::sync::Arc::new(std::sync::Mutex::new("idle"));
        let s = status.clone();
        let c = FakeCandi::start(dir, move |method, _| match method {
            "agent.get" => Ok(agent_info("w1:a2", &s.lock().unwrap(), None, false)),
            _ => Ok(json!({"type": "agent_prompted"})),
        });
        c.record_for(dir);
        let h = crate::link::candi_at(dir).expect("fake candi reachable");
        (p, c, h, status)
    }

    /// The tasks prompted so far, in order.
    fn prompted_tasks(c: &FakeCandi) -> Vec<String> {
        c.calls("agent.prompt")
            .iter()
            .map(|r| {
                let text = r["params"]["text"].as_str().unwrap();
                text.split_whitespace().nth(1).unwrap().to_string()
            })
            .collect()
    }

    /// A task that reaches approval while the reviewer works is offered as
    /// soon as it is idle.
    #[test]
    fn task_reaching_approval_while_reviewer_works_is_prompted_when_idle() {
        let dir = tempfile::tempdir().unwrap();
        let (p, c, h, status) = review_setup(dir.path(), &["t1"]);
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        *status.lock().unwrap() = "working";
        tick(&p, &h, &agents, &mut e).unwrap();
        assert!(prompted_tasks(&c).is_empty(), "not while working");
        *status.lock().unwrap() = "idle";
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1"]);
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1"], "once per idle period");
    }

    /// After reviewing A the idle reviewer is offered B, which waited in
    /// approval meanwhile, and B is not blocked by an earlier prompt for it.
    #[test]
    fn reviewer_done_with_a_is_prompted_for_waiting_b() {
        let dir = tempfile::tempdir().unwrap();
        let (p, c, h, status) = review_setup(dir.path(), &["t1", "t2"]);
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1"]);
        // An earlier board prompted a2 with t2 too (e.g. before t1 existed).
        let t2 = p.ledger.get_task("t2").unwrap();
        p.ledger
            .emit(
                "review.prompted",
                Some("t2"),
                Some("a2"),
                json!({"rev": t2.updated_at, "lane": "code"}),
            )
            .unwrap();
        *status.lock().unwrap() = "working";
        assert_eq!(p.ledger.review_next("a2").unwrap().unwrap().id, "t1");
        tick(&p, &h, &agents, &mut e).unwrap();
        p.ledger.review_approve("t1", "a2", None).unwrap();
        *status.lock().unwrap() = "idle";
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1", "t2"]);
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1", "t2"], "once per idle period");
    }

    /// A prompt to a session since replaced is lost: the restarted reviewer
    /// is prompted again, even by a board that did not see the restart.
    #[test]
    fn restarted_reviewer_is_prompted_again() {
        let dir = tempfile::tempdir().unwrap();
        let (p, c, h, _status) = review_setup(dir.path(), &["t1"]);
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1"]);
        p.ledger
            .emit("agent.restarted", None, Some("a2"), json!({}))
            .unwrap();
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1", "t1"]);
        let mut other = Engine::new(false);
        tick(&p, &h, &agents, &mut other).unwrap();
        assert_eq!(prompted_tasks(&c), ["t1", "t1"], "other board sees both");
    }

    /// A reviewer that worked after its prompt and is idle again without
    /// taking it up is prompted again, but only `REPROMPT_AFTER` later.
    #[test]
    fn prompt_holds_until_the_reviewer_worked_and_the_grace_passed() {
        let key = ("a2".to_string(), "t1".to_string(), 7);
        let mut s = State::default();
        s.record_prompt("a2", "t1", 7, 1000);
        assert!(
            s.holding(1000 + REPROMPT_AFTER * 10).contains(&key),
            "never worked"
        );
        s.saw_working("a2");
        assert!(
            s.holding(1000 + REPROMPT_AFTER - 1).contains(&key),
            "within grace"
        );
        assert!(
            !s.holding(1000 + REPROMPT_AFTER).contains(&key),
            "worked, grace over"
        );
        s.record_prompt("a2", "t1", 7, 1000 + REPROMPT_AFTER);
        assert!(
            s.holding(1000 + REPROMPT_AFTER * 3).contains(&key),
            "prompted again"
        );
    }

    /// A rejection tells the assignee (maybe a fresh session) everything it
    /// needs: task, reviewer, note, commit, how to take it back. Once, even
    /// with a second board.
    #[test]
    fn rejection_tells_the_assignee_once_with_the_commit() {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger
            .register_agent(agent("a1", Role::Worker, "idle"))
            .unwrap();
        p.ledger
            .register_agent(agent("a2", Role::Reviewer, "idle"))
            .unwrap();
        p.ledger
            .add_task(NewTask {
                id: Some("t1".into()),
                title: "add login".into(),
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
            })
            .unwrap();
        p.ledger
            .emit(
                "task.rejected",
                Some("t1"),
                Some("a1"),
                json!({"rejected_by": "a2", "lane": "code", "reason": "tests missing", "commit": "abc123"}),
            )
            .unwrap();
        let c = FakeCandi::start(dir.path(), |method, _| match method {
            "agent.get" => Ok(agent_info("w1:a2", "idle", None, false)),
            _ => Ok(json!({"type": "agent_prompted"})),
        });
        c.record_for(dir.path());
        let h = crate::link::candi_at(dir.path()).expect("fake candi reachable");
        let agents = p.ledger.list_agents().unwrap();
        tick(&p, &h, &agents, &mut Engine::new(false)).unwrap();
        tick(&p, &h, &agents, &mut Engine::new(false)).unwrap();
        let got: Vec<String> = p
            .inbox
            .unread("a1")
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect();
        assert_eq!(got.len(), 1, "{got:?}");
        for want in [
            "task t1 (add login)",
            "rejected by reviewer-a2",
            "tests missing",
            "commit abc123",
            "jonggrang diff t1",
            "task_next",
        ] {
            assert!(got[0].contains(want), "{want}: {}", got[0]);
        }
        assert!(!got[0].contains("code lane"), "{}", got[0]);
    }
}
