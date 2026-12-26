//! fresh-after-task against a ledger and a fake restarter.
use super::*;
use jg_proto::{NewTask, TaskStatus};
use std::cell::RefCell;

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
}

impl Restarter for Fake {
    fn restart(&self, id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("restart {id}"));
        Ok(())
    }
    fn hide(&self, id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("hide {id}"));
        Ok(())
    }
}

fn agent(id: &str, name: &str, role: Role) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: Some(format!("p{id}")),
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    }
}

const ON: Cfg = Cfg {
    after_task: true,
    min: 20,
    reviews: 0,
};

/// Lead a1, worker-1 a2, reviewer-1 a3; tasks t1, t2 queued.
fn world() -> (tempfile::TempDir, Project) {
    let d = tempfile::tempdir().unwrap();
    let p = crate::project::open_unchecked(d.path()).unwrap();
    for a in [
        agent("a1", "lead", Role::Lead),
        agent("a2", "worker-1", Role::Worker),
        agent("a3", "reviewer-1", Role::Reviewer),
    ] {
        p.ledger.register_agent(a).unwrap();
    }
    for id in ["t1", "t2"] {
        p.ledger
            .add_task(NewTask {
                id: Some(id.into()),
                title: id.into(),
                goal: "g".into(),
                role: Role::Worker,
                paths: vec![format!("{id}/**")],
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
    (d, p)
}

/// `who` claims t1 and finishes it (event `kind`).
fn accept(p: &Project, who: &str, kind: &str) {
    let t = p.ledger.next_task(who).unwrap().expect("claimed");
    p.ledger.set_status(&t.id, TaskStatus::Done, None).unwrap();
    p.ledger
        .emit(kind, Some(&t.id), Some(who), json!({}))
        .unwrap();
}

fn context(p: &Project, id: &str, c: f32) {
    p.ledger.heartbeat(id, None, Some(c)).unwrap();
}

struct Board {
    eng: Engine,
    st: State,
}

impl Board {
    fn new() -> Board {
        Board {
            eng: Engine::new(false),
            st: State::default(),
        }
    }

    /// One round; `live` is candi's status per agent id.
    fn round(&mut self, p: &Project, f: &Fake, cfg: Cfg, live: &[(&str, &str)]) -> Vec<String> {
        let agents = p.ledger.list_agents().unwrap();
        let mut live: HashMap<String, String> = live
            .iter()
            .map(|(a, s)| (a.to_string(), s.to_string()))
            .collect();
        let now = crate::style::now();
        round(
            p,
            &agents,
            &mut live,
            &mut self.eng,
            &mut self.st,
            f,
            cfg,
            now,
        )
        .unwrap();
        let mut out = live
            .into_iter()
            .filter(|(_, s)| s == "starting")
            .map(|(a, _)| a)
            .collect::<Vec<_>>();
        out.sort();
        out
    }
}

fn refreshed(p: &Project) -> usize {
    p.ledger
        .events_since(0)
        .unwrap()
        .iter()
        .filter(|e| e.kind == "agent.refreshed")
        .count()
}

#[test]
fn an_idle_worker_is_restarted_once_after_an_accepted_task() {
    let (_d, p) = world();
    let (f, mut b) = (Fake::default(), Board::new());
    accept(&p, "a2", "task.done");
    context(&p, "a2", 0.5);
    // Still in its turn: wait.
    assert!(b.round(&p, &f, ON, &[("a2", "working")]).is_empty());
    assert!(f.calls.borrow().is_empty());
    // Idle: restarted, and marked starting so this round's nudge skips it.
    assert_eq!(b.round(&p, &f, ON, &[("a2", "idle")]), ["a2"]);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
    assert_eq!(refreshed(&p), 1);
    // Once.
    b.round(&p, &f, ON, &[("a2", "idle")]);
    assert_eq!(f.calls.borrow().len(), 1);
}

#[test]
fn approval_counts_as_accepted_and_hidden_agents_stay_hidden() {
    let (_d, p) = world();
    let (f, mut b) = (Fake::default(), Board::new());
    p.ledger.hide_agent("a2", "team").unwrap();
    accept(&p, "a2", "task.approval");
    b.round(&p, &f, ON, &[("a2", "done")]);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2", "hide a2"]);
}

#[test]
fn a_worker_that_took_the_next_task_or_has_little_context_keeps_its_session() {
    let (_d, p) = world();
    let (f, mut b) = (Fake::default(), Board::new());
    accept(&p, "a2", "task.done");
    // It claimed t2 in the same session before going idle.
    p.ledger.next_task("a2").unwrap().expect("t2");
    b.round(&p, &f, ON, &[("a2", "idle")]);
    b.round(&p, &f, ON, &[("a2", "idle")]);
    assert!(f.calls.borrow().is_empty(), "holds a task: never restarted");

    let (_d, p) = world();
    let mut b = Board::new();
    accept(&p, "a2", "task.done");
    context(&p, "a2", 0.12);
    b.round(&p, &f, ON, &[("a2", "idle")]);
    assert!(f.calls.borrow().is_empty(), "context under 20%");
    let log: Vec<&String> = b.eng.log.iter().map(|(_, s)| s).collect();
    assert!(
        log.iter().any(|s| s.contains("keeps its session")),
        "{log:?}"
    );
}

#[test]
fn lead_and_turned_off_are_never_restarted() {
    let (_d, p) = world();
    let (f, mut b) = (Fake::default(), Board::new());
    p.ledger
        .emit("task.done", Some("t1"), Some("a1"), json!({}))
        .unwrap();
    b.round(&p, &f, ON, &[("a1", "idle")]);
    assert!(f.calls.borrow().is_empty());

    let (_d, p) = world();
    let mut b = Board::new();
    accept(&p, "a2", "task.done");
    let off = Cfg {
        after_task: false,
        ..ON
    };
    b.round(&p, &f, off, &[("a2", "idle")]);
    assert!(f.calls.borrow().is_empty());
}

#[test]
fn two_boards_restart_once() {
    let (_d, p) = world();
    let f = Fake::default();
    let (mut b1, mut b2) = (Board::new(), Board::new());
    accept(&p, "a2", "task.done");
    b1.round(&p, &f, ON, &[("a2", "idle")]);
    b2.round(&p, &f, ON, &[("a2", "idle")]);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
}

#[test]
fn reviewer_restarts_after_n_reviews_when_free() {
    let (_d, p) = world();
    let (f, mut b) = (Fake::default(), Board::new());
    let cfg = Cfg { reviews: 2, ..ON };
    let review = |kind: &str| {
        let data = if kind == "task.rejected" {
            json!({"rejected_by": "a3"})
        } else {
            json!({})
        };
        let who = (kind == "review.approved").then_some("a3");
        p.ledger.emit(kind, Some("t1"), who, data).unwrap();
    };
    review("review.approved");
    b.round(&p, &f, cfg, &[("a3", "idle")]);
    assert!(f.calls.borrow().is_empty(), "one review is not enough");
    review("task.rejected");
    b.round(&p, &f, cfg, &[("a3", "working")]);
    assert!(f.calls.borrow().is_empty(), "busy");
    b.round(&p, &f, cfg, &[("a3", "idle")]);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a3"]);

    // Off by default: reviews never restart a reviewer.
    let (_d, p) = world();
    let mut b = Board::new();
    p.ledger
        .emit("review.approved", Some("t1"), Some("a3"), json!({}))
        .unwrap();
    b.round(&p, &f, ON, &[("a3", "idle")]);
    assert_eq!(f.calls.borrow().len(), 1);
}
