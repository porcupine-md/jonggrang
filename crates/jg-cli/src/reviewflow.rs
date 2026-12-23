//! Review flow in the orchestrator: while the team has a live reviewer, a
//! task whose gate passed waits in `approval` (see `jg_core::review`). Each
//! round, every idle reviewer without a claim is prompted with one unclaimed
//! task and how to see its change (`jonggrang diff tN`). A prompt candi
//! accepted is recorded as a `review.prompted` event, so several
//! boards/watches (or a restarted one) prompt once per task revision.
use crate::engine::{live_view, Engine};
use crate::project::Project;
use jg_proto::{is_live_reviewer, AgentInfo, Ledger, ReviewClaim, Runtime, Task, TaskStatus};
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
}

/// What a reviewer of harness `kind` is told about task `t`. Tools are
/// named as that harness calls them (`review_next`, Pi's `jg_review_next`).
pub fn prompt_text(t: &Task, kind: &str) -> String {
    let tools = jg_hook::harness::tools_of(kind);
    format!(
        "Task {id} ({title}) passed its gate and awaits your review. See its change: \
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

/// This round's prompts: (reviewer id, task) pairs. A reviewer gets one
/// when it is live, ready in candi (`live`), has a pane, holds no claim and
/// no task (`busy`); tasks are the unclaimed `approval` ones, oldest first,
/// one reviewer each. A pair already in `prompted` (same revision) is not
/// repeated, and that reviewer gets nothing else this round.
pub fn plan<'a>(
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    approval: &'a [Task],
    claims: &[ReviewClaim],
    busy: &HashSet<String>,
    prompted: &HashSet<(String, String, i64)>,
) -> Vec<(String, &'a Task)> {
    let mut open = approval
        .iter()
        .filter(|t| t.status == TaskStatus::Approval)
        .filter(|t| !claims.iter().any(|c| c.task_id == t.id));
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
        let Some(t) = open.next() else { break };
        if prompted.contains(&(a.id.clone(), t.id.clone(), t.updated_at)) {
            continue;
        }
        out.push((a.id.clone(), t));
    }
    out
}

/// One review-flow round. `agents` is every registered agent.
pub fn tick(p: &Project, h: &Candi, agents: &[AgentInfo], eng: &mut Engine) -> anyhow::Result<()> {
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
    let claims = p.ledger.review_claims()?;
    let mut busy = HashSet::new();
    for a in agents.iter().filter(|a| is_live_reviewer(a)) {
        if p.ledger.current_task(&a.id)?.is_some() {
            busy.insert(a.id.clone());
        }
    }
    let (live, _) = live_view(Some(h), agents);
    let todo: Vec<(String, Task)> = plan(
        agents,
        &live,
        &approval,
        &claims,
        &busy,
        &eng.reviewflow.prompted,
    )
    .into_iter()
    .map(|(a, t)| (a, t.clone()))
    .collect();
    for (aid, t) in todo {
        let Some(a) = agents.iter().find(|a| a.id == aid) else {
            continue;
        };
        let pane = a.pane_id.as_deref().unwrap_or_default();
        match h.prompt(pane, &prompt_text(&t, &a.kind)) {
            Ok(()) => {
                eng.reviewflow
                    .prompted
                    .insert((aid.clone(), t.id.clone(), t.updated_at));
                let _ = p.ledger.emit(
                    "review.prompted",
                    Some(&t.id),
                    Some(&aid),
                    json!({"rev": t.updated_at}),
                );
                eng.note(format!("asked {} to review {}", a.name, t.id));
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

    fn ids(v: &[(String, &Task)]) -> Vec<(String, String)> {
        v.iter().map(|(a, t)| (a.clone(), t.id.clone())).collect()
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
        let tasks = [approval_task("t1", 1), approval_task("t2", 2)];
        let got = plan(
            &agents,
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
        let tasks = [approval_task("t1", 1), approval_task("t2", 2)];
        let claims = [ReviewClaim {
            task_id: "t1".into(),
            reviewer: "a2".into(),
            since: 0,
        }];
        let mut live = idle(&["a2", "a4", "a5"]);
        live.insert("a3".into(), "working".into());
        let got = plan(
            &agents,
            &live,
            &tasks,
            &claims,
            &HashSet::new(),
            &HashSet::new(),
        );
        // a2 holds t1, a3 is working, a5 is gone: t2 goes to a4.
        assert_eq!(ids(&got), [pair("a4", "t2")]);

        let prompted = HashSet::from([("a4".to_string(), "t2".to_string(), 2)]);
        let got = plan(&agents, &live, &tasks, &claims, &HashSet::new(), &prompted);
        assert!(got.is_empty(), "same revision is not prompted twice");

        let busy = HashSet::from(["a4".to_string()]);
        let got = plan(&agents, &live, &tasks, &claims, &busy, &HashSet::new());
        assert!(got.is_empty(), "a reviewer with a task is not prompted");
    }

    #[test]
    fn prompt_names_the_diff_command() {
        let s = prompt_text(&approval_task("t7", 0), "claude");
        assert!(s.contains("`jonggrang diff t7`"), "{s}");
        assert!(s.contains("review_approve"), "{s}");
    }

    /// Every harness's reviewer is told its own tool names.
    #[test]
    fn prompt_names_review_tools_per_harness() {
        for k in jg_hook::harness::KINDS {
            let s = prompt_text(&approval_task("t7", 0), k);
            let tools = jg_hook::harness::tools_of(k);
            for name in ["review_next", "review_approve", "review_reject"] {
                assert!(s.contains(&tools.hint_name(name)), "{k}: {s}");
            }
        }
        assert!(prompt_text(&approval_task("t7", 0), "pi").contains("jg_review_next"));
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
}
