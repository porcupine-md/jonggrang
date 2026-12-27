//! Tests for `tools_review.rs`. Fixtures (`FakeLedger`, `FakeInbox`, `call`,
//! `ident`, …) come from `tests.rs`; [`ReviewLedger`] adds the review
//! methods on top of `FakeLedger`.
use crate::tests::*;
use jg_proto::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::Path;

/// Tool names `tools_review::defs()` lists, in order. `tests.rs` checks the full
/// `tools/list` against core tools followed by each module's `TOOLS`.
pub(crate) const TOOLS: &[&str] = &["review_next", "review_approve", "review_reject"];

#[test]
fn defs_match_tools() {
    let names: Vec<String> = crate::tools_review::defs()
        .iter()
        .map(|d| d["name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, TOOLS);
}

/// `FakeLedger` plus a minimal review flow (claims in memory).
struct ReviewLedger {
    inner: FakeLedger,
    claims: RefCell<Vec<ReviewClaim>>,
}

impl ReviewLedger {
    fn new(tasks: Vec<Task>) -> Self {
        ReviewLedger {
            inner: FakeLedger::with_tasks(tasks),
            claims: RefCell::new(vec![]),
        }
    }
    fn status(&self, id: &str) -> TaskStatus {
        self.inner.get_task(id).unwrap().status
    }
    fn check(&self, id: &str, reviewer: &str) -> Result<Task> {
        let t = self.inner.get_task(id)?;
        if t.status != TaskStatus::Approval {
            return Err(Error::Refused(format!(
                "task {id} is {}",
                t.status.as_str()
            )));
        }
        if let Some(c) = self.claims.borrow().iter().find(|c| c.task_id == id) {
            if c.reviewer != reviewer {
                return Err(Error::Refused(format!(
                    "task {id} is being reviewed by {}",
                    c.reviewer
                )));
            }
        }
        self.claims.borrow_mut().retain(|c| c.task_id != id);
        Ok(t)
    }
}

impl Ledger for ReviewLedger {
    fn review_claims(&self) -> Result<Vec<ReviewClaim>> {
        Ok(self.claims.borrow().clone())
    }
    fn review_next(&self, reviewer: &str) -> Result<Option<Task>> {
        if let Some(c) = self.claims.borrow().iter().find(|c| c.reviewer == reviewer) {
            return self.inner.get_task(&c.task_id).map(Some);
        }
        let claimed: Vec<String> = self
            .claims
            .borrow()
            .iter()
            .map(|c| c.task_id.clone())
            .collect();
        let pick = self
            .inner
            .list_tasks(Some(TaskStatus::Approval))?
            .into_iter()
            .find(|t| !claimed.contains(&t.id));
        if let Some(t) = &pick {
            self.claims.borrow_mut().push(ReviewClaim {
                task_id: t.id.clone(),
                reviewer: reviewer.into(),
                since: 0,
                lane: "code".into(),
            });
        }
        Ok(pick)
    }
    fn review_approve(&self, id: &str, reviewer: &str, _note: Option<&str>) -> Result<Task> {
        let t = self.check(id, reviewer)?;
        self.inner
            .set_status(id, TaskStatus::Done, t.note.as_deref())
    }
    fn review_reject(&self, id: &str, reviewer: &str, reason: &str) -> Result<Task> {
        self.check(id, reviewer)?;
        let note = format!("review rejected by {reviewer}: {reason}");
        // FakeLedger::set_status keeps the assignee, as the real reject does.
        self.inner.set_status(id, TaskStatus::Queued, Some(&note))
    }

    fn lead_approve(&self, id: &str, _by: &str, _note: Option<&str>) -> Result<Task> {
        let t = self.inner.get_task(id)?;
        if t.status != TaskStatus::Approval {
            return Err(Error::Refused(format!(
                "task {id} is {}",
                t.status.as_str()
            )));
        }
        self.claims.borrow_mut().retain(|c| c.task_id != id);
        self.inner
            .set_status(id, TaskStatus::Done, t.note.as_deref())
    }
    fn lead_reject(&self, id: &str, by: &str, reason: &str) -> Result<Task> {
        let t = self.inner.get_task(id)?;
        if t.status != TaskStatus::Approval {
            return Err(Error::Refused(format!(
                "task {id} is {}",
                t.status.as_str()
            )));
        }
        self.claims.borrow_mut().retain(|c| c.task_id != id);
        let note = format!("review rejected by {by}: {reason}");
        self.inner.set_status(id, TaskStatus::Queued, Some(&note))
    }

    // Everything else: the plain fake.
    fn root(&self) -> &Path {
        self.inner.root()
    }
    fn add_task(&self, t: NewTask) -> Result<Task> {
        self.inner.add_task(t)
    }
    fn get_task(&self, id: &str) -> Result<Task> {
        self.inner.get_task(id)
    }
    fn list_tasks(&self, s: Option<TaskStatus>) -> Result<Vec<Task>> {
        self.inner.list_tasks(s)
    }
    fn ready_tasks(&self) -> Result<Vec<Task>> {
        self.inner.ready_tasks()
    }
    fn current_task(&self, a: &str) -> Result<Option<Task>> {
        self.inner.current_task(a)
    }
    fn next_task(&self, a: &str) -> Result<Option<Task>> {
        self.inner.next_task(a)
    }
    fn mark_running(&self, id: &str) -> Result<Task> {
        self.inner.mark_running(id)
    }
    fn set_status(&self, id: &str, s: TaskStatus, n: Option<&str>) -> Result<Task> {
        self.inner.set_status(id, s, n)
    }
    fn finish(&self, id: &str, a: &str) -> Result<(Task, GateResult)> {
        self.inner.finish(id, a)
    }
    fn retry(&self, id: &str) -> Result<Task> {
        self.inner.retry(id)
    }
    fn leases(&self) -> Result<Vec<Lease>> {
        self.inner.leases()
    }
    fn check_path(&self, t: Option<&str>, p: &str) -> Result<LeaseCheck> {
        self.inner.check_path(t, p)
    }
    fn extend_lease(&self, t: &str, g: &str) -> Result<Lease> {
        self.inner.extend_lease(t, g)
    }
    fn record_base(&self, t: &str, p: &str, b: Option<String>) -> Result<()> {
        self.inner.record_base(t, p, b)
    }
    fn touched(&self, t: &str) -> Result<Vec<Touched>> {
        self.inner.touched(t)
    }
    fn register_agent(&self, i: AgentInfo) -> Result<()> {
        self.inner.register_agent(i)
    }
    fn get_agent(&self, n: &str) -> Result<AgentInfo> {
        self.inner.get_agent(n)
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        self.inner.list_agents()
    }
    fn heartbeat(&self, n: &str, s: Option<&str>, c: Option<f32>) -> Result<()> {
        self.inner.heartbeat(n, s, c)
    }
    fn emit(&self, k: &str, t: Option<&str>, a: Option<&str>, d: Value) -> Result<i64> {
        self.inner.emit(k, t, a, d)
    }
    fn events_since(&self, s: i64) -> Result<Vec<Event>> {
        self.inner.events_since(s)
    }
}

fn reviewer() -> Identity {
    ident(Some("rev-1"), Some(Role::Reviewer))
}

fn awaiting(id: &str) -> Task {
    let mut t = task(id, TaskStatus::Approval);
    t.assignee = Some("worker-1".into());
    t.note = Some("abc123".into());
    t
}

#[test]
fn workers_may_not_review() {
    let l = ReviewLedger::new(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    for (name, args) in [
        ("review_next", json!({})),
        ("review_approve", json!({"task": "t1"})),
        ("review_reject", json!({"task": "t1", "reason": "no"})),
    ] {
        for id in [worker(), ident(Some("w9"), None)] {
            let (text, err) = call(name, args.clone(), &id, &l, &i);
            assert!(err, "{name}: {text}");
            assert!(
                text.contains("only reviewers or the lead"),
                "{name}: {text}"
            );
        }
    }
    assert_eq!(l.status("t1"), TaskStatus::Approval);
    assert!(l.claims.borrow().is_empty());
}

fn lead() -> Identity {
    ident(Some("lead"), Some(Role::Lead))
}

#[test]
fn the_lead_reviews_whole_tasks() {
    let l = ReviewLedger::new(vec![awaiting("t1"), awaiting("t2")]);
    let i = FakeInbox::default();
    // next: the oldest task awaiting approval, nothing claimed.
    let (text, err) = call("review_next", json!({}), &lead(), &l, &i);
    assert!(!err, "{text}");
    assert!(
        text.contains("t1") && text.contains("not claimed"),
        "{text}"
    );
    assert!(l.claims.borrow().is_empty());
    // A lane is refused: the lead approves every lane at once.
    let (text, err) = call(
        "review_approve",
        json!({"task": "t1", "lane": "code"}),
        &lead(),
        &l,
        &i,
    );
    assert!(err, "{text}");
    assert!(text.contains("omit the lane"), "{text}");
    let (text, err) = call("review_approve", json!({"task": "t1"}), &lead(), &l, &i);
    assert!(!err, "{text}");
    assert!(
        text.contains("every lane") && text.contains("t1 is now done"),
        "{text}"
    );
    assert_eq!(l.status("t1"), TaskStatus::Done);
    let (text, err) = call(
        "review_reject",
        json!({"task": "t2", "reason": "redo"}),
        &lead(),
        &l,
        &i,
    );
    assert!(!err, "{text}");
    assert_eq!(l.status("t2"), TaskStatus::Queued);
    let msgs = i.msgs.borrow();
    assert_eq!(msgs.len(), 1);
    assert_eq!(
        (msgs[0].from.as_str(), msgs[0].to.as_str()),
        ("lead", "worker-1")
    );
}

#[test]
fn review_next_claims_and_shows_the_diff_command() {
    let l = ReviewLedger::new(vec![awaiting("t1"), awaiting("t2")]);
    let i = FakeInbox::default();
    let (text, err) = call("review_next", json!({}), &reviewer(), &l, &i);
    assert!(!err, "{text}");
    assert!(text.contains("Claimed review of task t1"), "{text}");
    assert!(text.contains("`jonggrang diff t1`"), "{text}");
    // Asking again returns the same claim, not a second task.
    let (text, _) = call("review_next", json!({}), &reviewer(), &l, &i);
    assert!(text.contains("task t1"), "{text}");
    assert_eq!(l.claims.borrow().len(), 1);
}

#[test]
fn review_next_with_nothing_to_review() {
    let l = ReviewLedger::new(vec![task("t1", TaskStatus::Done)]);
    let i = FakeInbox::default();
    let (text, err) = call("review_next", json!({}), &reviewer(), &l, &i);
    assert!(!err, "{text}");
    assert!(text.contains("No task is awaiting approval"), "{text}");
}

#[test]
fn approve_makes_the_task_done() {
    let l = ReviewLedger::new(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    let (text, err) = call(
        "review_approve",
        json!({"task": "t1", "note": "clean"}),
        &reviewer(),
        &l,
        &i,
    );
    assert!(!err, "{text}");
    assert!(text.contains("task t1 is now done"), "{text}");
    assert_eq!(l.status("t1"), TaskStatus::Done);
    assert!(i.msgs.borrow().is_empty(), "approval sends no message");
}

#[test]
fn reject_requeues_and_tells_the_assignee() {
    let l = ReviewLedger::new(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    let (text, err) = call(
        "review_reject",
        json!({"task": "t1", "reason": "tests miss the error path"}),
        &reviewer(),
        &l,
        &i,
    );
    assert!(!err, "{text}");
    assert!(text.contains("task t1 is queued again"), "{text}");
    let t = l.get_task("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued);
    assert_eq!(t.assignee.as_deref(), Some("worker-1"));
    assert!(t.note.unwrap().contains("tests miss the error path"));
    let msgs = i.msgs.borrow();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "worker-1");
    assert_eq!(msgs[0].from, "rev-1");
    assert!(
        msgs[0].body.contains("Review rejected task t1"),
        "{}",
        msgs[0].body
    );
    assert!(msgs[0].body.contains("tests miss the error path"));
}

#[test]
fn reject_needs_a_reason() {
    let l = ReviewLedger::new(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    let (text, err) = call("review_reject", json!({"task": "t1"}), &reviewer(), &l, &i);
    assert!(err, "{text}");
    assert!(text.contains("reason"), "{text}");
    assert_eq!(l.status("t1"), TaskStatus::Approval);
}

#[test]
fn another_reviewers_claim_is_refused() {
    let l = ReviewLedger::new(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    let other = ident(Some("rev-2"), Some(Role::Reviewer));
    call("review_next", json!({}), &other, &l, &i);
    let (text, err) = call("review_approve", json!({"task": "t1"}), &reviewer(), &l, &i);
    assert!(err, "{text}");
    assert!(text.contains("being reviewed by rev-2"), "{text}");
    assert_eq!(l.status("t1"), TaskStatus::Approval);
}

#[test]
fn without_review_support_the_tools_say_so() {
    let l = FakeLedger::with_tasks(vec![awaiting("t1")]);
    let i = FakeInbox::default();
    let (text, err) = call("review_next", json!({}), &reviewer(), &l, &i);
    assert!(err, "{text}");
    assert!(text.contains("review is not available"), "{text}");
}

/// Against a real ledger: two lanes (code, security), each reviewer works
/// its own; the tools name the lane and the task is done after both.
#[test]
fn lanes_against_a_real_ledger() {
    let d = tempfile::tempdir().unwrap();
    let l = jg_core::SqliteLedger::open(d.path()).unwrap();
    for (id, role) in [
        ("worker-1", Role::Worker),
        ("rev-1", Role::Reviewer),
        ("sec-1", Role::Reviewer),
    ] {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    l.set_agent_model(
        "sec-1",
        &jg_core::AgentModel {
            focus: Some("security".into()),
            ..Default::default()
        },
    )
    .unwrap();
    l.set_review_config(&ReviewConfig {
        required: vec!["code".into(), "security".into()],
        ..Default::default()
    })
    .unwrap();
    l.add_task(NewTask {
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
    l.next_task("worker-1").unwrap();
    assert_eq!(
        l.finish("t1", "worker-1").unwrap().0.status,
        TaskStatus::Approval
    );
    let i = FakeInbox::default();
    let sec = ident(Some("sec-1"), Some(Role::Reviewer));
    let (text, err) = call("review_next", json!({}), &sec, &l, &i);
    assert!(!err && text.contains("(lane security)"), "{text}");
    let (text, err) = call(
        "review_approve",
        json!({"task": "t1", "lane": "code"}),
        &sec,
        &l,
        &i,
    );
    assert!(err && text.contains("reviews lane security"), "{text}");
    let (text, err) = call("review_approve", json!({"task": "t1"}), &sec, &l, &i);
    assert!(!err, "{text}");
    assert!(
        text.contains("is now approval (waiting on lane code)"),
        "{text}"
    );
    let (text, err) = call("review_approve", json!({"task": "t1"}), &reviewer(), &l, &i);
    assert!(!err && text.contains("task t1 is now done"), "{text}");
}
