use super::*;

fn m(model: Option<&str>, effort: Option<&str>) -> AgentModel {
    AgentModel {
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
        profile: None,
        focus: None,
    }
}

fn want(name: &str, role: Role, kind: &str, model: AgentModel) -> Want {
    Want {
        name: name.into(),
        role,
        kind: kind.into(),
        model,
    }
}

fn live(name: &str, role: Role, kind: &str, model: AgentModel) -> Live {
    Live {
        id: format!("id-{name}"),
        name: name.into(),
        role,
        kind: kind.into(),
        model,
        busy: false,
        gone: false,
        added: false,
    }
}

fn names(v: &[Change]) -> Vec<&str> {
    v.iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn team_apply_plan_restarts_a_changed_spec() {
    let wants = [want(
        "worker-1",
        Role::Worker,
        "claude",
        m(Some("opus"), Some("high")),
    )];
    let lives = [live("worker-1", Role::Worker, "claude", m(None, None))];
    let p = plan(&wants, &lives, 4, false);
    assert_eq!(names(&p.restart), ["worker-1"]);
    assert_eq!(p.restart[0].from.as_deref(), Some("claude"));
    assert_eq!(p.restart[0].to.as_deref(), Some("claude:opus@high"));
    assert_eq!(p.lines(), ["Restart: worker-1 claude → claude:opus@high"]);
    assert!(p.changes());
}

#[test]
fn team_apply_plan_matching_team_changes_nothing() {
    let wants = [
        want("lead", Role::Lead, "claude", m(Some("opus"), None)),
        want(
            "worker-1",
            Role::Worker,
            "pi",
            m(Some("openai/gpt-5.5"), Some("high")),
        ),
    ];
    let lives = [
        live("lead", Role::Lead, "claude", m(Some("opus"), None)),
        live(
            "worker-1",
            Role::Worker,
            "pi",
            m(Some("openai/gpt-5.5"), Some("high")),
        ),
    ];
    let p = plan(&wants, &lives, 4, false);
    assert!(!p.changes(), "{p:?}");
    assert!(p.lines()[0].starts_with("Nothing to change"));
}

#[test]
fn team_apply_plan_adds_missing_and_gone_agents() {
    let wants = [
        want("lead", Role::Lead, "claude", m(None, None)),
        want("reviewer", Role::Reviewer, "pi", m(None, None)),
        want("worker-1", Role::Worker, "claude", m(None, None)),
    ];
    let mut gone = live("worker-1", Role::Worker, "claude", m(None, None));
    gone.gone = true;
    let lives = [live("lead", Role::Lead, "claude", m(None, None)), gone];
    let p = plan(&wants, &lives, 4, false);
    assert_eq!(names(&p.add), ["reviewer", "worker-1"]);
    assert_eq!(p.add[0].id, None, "never ran: a new agent");
    assert_eq!(
        p.add[1].id.as_deref(),
        Some("id-worker-1"),
        "gone: restarted with its id"
    );
    assert_eq!(p.lines()[0], "Add: reviewer (pi)");
}

#[test]
fn team_apply_plan_stops_agents_no_longer_in_the_file() {
    let wants = [want("lead", Role::Lead, "claude", m(None, None))];
    let lives = [
        live("lead", Role::Lead, "claude", m(None, None)),
        live("worker-4", Role::Worker, "claude", m(None, None)),
        live("reviewer", Role::Reviewer, "claude", m(None, None)),
    ];
    let p = plan(&wants, &lives, 6, false);
    assert_eq!(names(&p.stop), ["reviewer", "worker-4"]);
    assert!(p.lines().contains(&"Stop: worker-4".to_string()));
}

#[test]
fn team_apply_keeps_autoscaled_workers_within_max_agents() {
    let wants = [
        want("lead", Role::Lead, "claude", m(None, None)),
        want("worker-1", Role::Worker, "claude", m(None, None)),
    ];
    let extra = |n: &str| {
        let mut l = live(n, Role::Worker, "pi", m(None, None));
        l.added = true;
        l
    };
    let lives = [
        live("lead", Role::Lead, "claude", m(None, None)),
        live("worker-1", Role::Worker, "claude", m(None, None)),
        extra("worker-2"),
        extra("worker-3"),
    ];
    // max 3: room for one extra, the next one stops.
    let p = plan(&wants, &lives, 3, false);
    assert_eq!(names(&p.keep), ["worker-2"]);
    assert!(p.keep[0].why.as_deref().unwrap().contains("max_agents 3"));
    assert_eq!(names(&p.stop), ["worker-3"]);
    // Plenty of room: both kept, nothing stopped.
    let p = plan(&wants, &lives, 8, false);
    assert_eq!(names(&p.keep), ["worker-2", "worker-3"]);
    assert!(p.stop.is_empty());
    assert!(p
        .lines()
        .iter()
        .any(|l| l.starts_with("Keep: worker-2 (extra worker")));
}

#[test]
fn team_apply_defers_busy_agents_unless_now() {
    let wants = [want("worker-2", Role::Worker, "pi", m(None, None))];
    let mut busy = live("worker-2", Role::Worker, "claude", m(None, None));
    busy.busy = true;
    let p = plan(&wants, std::slice::from_ref(&busy), 4, false);
    assert!(p.restart.is_empty());
    assert_eq!(names(&p.later), ["worker-2"]);
    assert_eq!(p.lines(), ["Later (busy): worker-2 claude → pi"]);
    assert!(p.changes());
    let p = plan(&wants, &[busy], 4, true);
    assert_eq!(names(&p.restart), ["worker-2"], "--now restarts it");
    assert!(p.later.is_empty());
}

#[test]
fn team_apply_never_restarts_the_lead() {
    let wants = [want(
        "lead",
        Role::Lead,
        "claude",
        m(Some("opus"), Some("max")),
    )];
    let lives = [live("lead", Role::Lead, "claude", m(None, None))];
    let p = plan(&wants, &lives, 4, true);
    assert!(p.restart.is_empty());
    assert_eq!(names(&p.lead), ["lead"]);
    assert!(!p.changes());
    assert!(p.lines()[0].contains("not restarted"), "{:?}", p.lines());
}

#[test]
fn team_apply_role_and_focus_changes_restart() {
    let mut sec = m(None, None);
    sec.focus = Some("security".into());
    let wants = [
        want("reviewer", Role::Reviewer, "claude", sec),
        want("helper", Role::Reviewer, "claude", m(None, None)),
    ];
    let mut code = m(None, None);
    code.focus = Some("code".into());
    let lives = [
        live("reviewer", Role::Reviewer, "claude", code),
        live("helper", Role::Worker, "claude", m(None, None)),
    ];
    let p = plan(&wants, &lives, 4, false);
    assert_eq!(names(&p.restart), ["reviewer", "helper"]);
    assert_eq!(p.restart[0].to.as_deref(), Some("claude [security]"));
    assert_eq!(p.restart[1].from.as_deref(), Some("worker claude"));
    assert_eq!(p.restart[1].to.as_deref(), Some("reviewer claude"));
    // The default lane unset or `code` is the same thing.
    let wants = [want("r", Role::Reviewer, "claude", m(None, None))];
    let mut c = m(None, None);
    c.focus = Some("code".into());
    assert!(!plan(&wants, &[live("r", Role::Reviewer, "claude", c)], 4, false).changes());
}

#[test]
fn team_apply_only_keeps_one_agent() {
    let wants = [
        want("worker-1", Role::Worker, "pi", m(None, None)),
        want("worker-2", Role::Worker, "pi", m(None, None)),
    ];
    let lives = [
        live("worker-1", Role::Worker, "claude", m(None, None)),
        live("worker-2", Role::Worker, "claude", m(None, None)),
        live("worker-9", Role::Worker, "claude", m(None, None)),
    ];
    let p = only(plan(&wants, &lives, 4, false), "id-worker-2");
    assert_eq!(names(&p.restart), ["worker-2"]);
    assert!(p.stop.is_empty());
}

#[test]
fn team_apply_wants_from_the_file() {
    let t = Team::parse(
        "agents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n  - name: reviewer\n    role: reviewer\n    harness: pi\n    tab: team\n    focus: code\n    effort: high\ntabs:\n  - name: team\n    board: right\n",
    )
    .unwrap();
    let w = wants_of(&t);
    assert_eq!(w.len(), 2);
    assert_eq!(w[1].role, Role::Reviewer);
    assert_eq!(w[1].model.focus, None, "the default lane is left unset");
    assert_eq!(w[1].model.effort.as_deref(), Some("high"));
}

#[test]
fn team_apply_deferred_change_waits_until_the_agent_is_idle() {
    let agent = |id: &str, status: &str, pane: Option<&str>| AgentInfo {
        id: id.into(),
        name: id.into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: pane.map(str::to_string),
        status: status.into(),
        context_used: None,
        last_seen: 0,
    };
    let agents = [
        agent("a1", "idle", Some("p1")),
        agent("a2", "idle", Some("p2")),
        agent("a3", "working", Some("p3")),
        agent("a4", "gone", None),
    ];
    let pending: Vec<String> = ["a1", "a2", "a3", "a4"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let live: std::collections::HashMap<String, String> =
        [("a1", "idle"), ("a2", "idle"), ("a3", "working")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
    // a2 still holds a task, a3 works, a4 is gone: only a1 is due.
    let due = crate::restale::due_config_changes(&pending, &agents, |id| id == "a2", &live);
    assert_eq!(due, ["a1"]);
}

#[test]
fn team_apply_pending_key_has_the_prefix() {
    assert!(pending_key("a7").starts_with(PENDING_PREFIX));
    assert_eq!(pending_key("a7").strip_prefix(PENDING_PREFIX), Some("a7"));
}

fn busy_extra() -> (Vec<Want>, Vec<Live>) {
    let wants = vec![want("lead", Role::Lead, "claude", m(None, None))];
    let mut w4 = live("worker-4", Role::Worker, "claude", m(None, None));
    w4.busy = true;
    (
        wants,
        vec![live("lead", Role::Lead, "claude", m(None, None)), w4],
    )
}

#[test]
fn team_apply_defers_stopping_a_busy_agent() {
    let (wants, lives) = busy_extra();
    let p = plan(&wants, &lives, 4, false);
    assert!(
        p.stop.is_empty(),
        "a busy agent is not stopped at once: {p:?}"
    );
    assert_eq!(names(&p.later), ["worker-4"]);
    assert!(p.later[0].stop);
    assert_eq!(p.lines(), ["Later (busy): worker-4 → stop"]);
    assert!(p.changes());
}

#[test]
fn team_apply_now_stops_a_busy_agent() {
    let (wants, lives) = busy_extra();
    let p = plan(&wants, &lives, 4, true);
    assert_eq!(names(&p.stop), ["worker-4"]);
    assert!(p.later.is_empty());
}

#[test]
fn team_apply_only_keeps_a_deferred_stop() {
    let (wants, mut lives) = busy_extra();
    lives.push(live("worker-5", Role::Worker, "claude", m(None, None)));
    // Once idle, the board re-plans with --only: the stop is there, alone.
    lives[1].busy = false;
    let p = only(plan(&wants, &lives, 4, false), "id-worker-4");
    assert_eq!(names(&p.stop), ["worker-4"]);
    let p = only(plan(&wants, &lives, 4, false), "worker-4");
    assert_eq!(names(&p.stop), ["worker-4"]);
}
