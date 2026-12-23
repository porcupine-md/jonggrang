//! Review flow in the orchestrator: while the team has a live reviewer, a
//! task whose gate passed waits in `approval` (see `jg_core::review`) until
//! every review lane it needs is approved. Each round, every idle reviewer
//! without a claim is prompted with one unclaimed (task, lane) of its focus
//! and how to see its change (`jonggrang diff tN`). A prompt candi accepted
//! is recorded as a `review.prompted` event, so several boards/watches (or a
//! restarted one) prompt once per task revision. The round also keeps the
//! ledger's copy of the team file's `review:` block current and finishes
//! tasks whose remaining lanes lost their last reviewer
//! (`SqliteLedger::review_settle`).
use crate::engine::{live_view, Engine};
use crate::project::Project;
use jg_proto::{
    is_live_reviewer, AgentInfo, Ledger, ReviewClaim, ReviewConfig, Runtime, Task, TaskStatus,
    DEFAULT_LANE,
};
use jg_runtime::{is_ready_status, Candi};
use serde_json::json;
use std::collections::{HashMap, HashSet};

/// Review-flow state kept across rounds.
#[derive(Debug, Default)]
pub struct State {
    /// (reviewer, task, task revision) already prompted, by any process.
    prompted: HashSet<(String, String, i64)>,
    /// Last event seq read into `prompted`.
    seen_seq: i64,
    /// The `review:` block last written to the ledger.
    synced: Option<ReviewConfig>,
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
/// `prompted` (same reviewer, task and revision) is not repeated, and that
/// reviewer gets nothing else this round.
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

/// One review-flow round. `agents` is every registered agent.
pub fn tick(p: &Project, h: &Candi, agents: &[AgentInfo], eng: &mut Engine) -> anyhow::Result<()> {
    // A broken team file is the autoscale round's to report.
    if let Ok(team) = crate::team::Team::load_or_default(&p.root) {
        sync_config(p, &team.review, &mut eng.reviewflow.synced)?;
    }
    for t in p.ledger.review_settle()? {
        eng.note(format!("{} approved in every lane it still needs", t.id));
    }
    if !agents.iter().any(is_live_reviewer) {
        return Ok(());
    }
    for e in p.ledger.events_since(eng.reviewflow.seen_seq)? {
        eng.reviewflow.seen_seq = e.seq;
        if e.kind == "review.prompted" {
            if let (Some(a), Some(t)) = (e.agent, e.task_id) {
                let rev = e.data["rev"].as_i64().unwrap_or(0);
                eng.reviewflow.prompted.insert((a, t, rev));
            }
        }
    }
    let approval = p.ledger.list_tasks(Some(TaskStatus::Approval))?;
    if approval.is_empty() {
        return Ok(());
    }
    let mut open = Vec::new();
    for t in &approval {
        for l in p.ledger.review_lanes(&t.id)? {
            if l.reviewer.is_none() && !l.approved {
                open.push((t.clone(), l.lane));
            }
        }
    }
    let claims = p.ledger.review_claims()?;
    let mut busy = HashSet::new();
    let mut focus = HashMap::new();
    for a in agents.iter().filter(|a| is_live_reviewer(a)) {
        if p.ledger.current_task(&a.id)?.is_some() {
            busy.insert(a.id.clone());
        }
        focus.insert(a.id.clone(), p.ledger.agent_model(&a.id)?.focus().to_string());
    }
    let (live, _) = live_view(Some(h), agents);
    let todo: Vec<(String, Task, String)> = plan(
        agents,
        &focus,
        &live,
        &open,
        &claims,
        &busy,
        &eng.reviewflow.prompted,
    )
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
                    .prompted
                    .insert((aid.clone(), t.id.clone(), t.updated_at));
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
        v.iter().map(|(a, t, _)| (a.clone(), t.id.clone())).collect()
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
        let open = vec![(t1.clone(), "code".to_string()), (t1, "security".to_string())];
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
        let got = plan(&agents, &none, &live, &tasks, &claims, &HashSet::new(), &prompted);
        assert!(got.is_empty(), "same revision is not prompted twice");

        let busy = HashSet::from(["a4".to_string()]);
        let got = plan(&agents, &none, &live, &tasks, &claims, &busy, &HashSet::new());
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
        assert!(s.contains("awaits your perf review") && s.contains("jonggrang diff t7"), "{s}");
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
        assert_eq!(p.ledger.review_config().unwrap().required, ["code", "security"]);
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
}
