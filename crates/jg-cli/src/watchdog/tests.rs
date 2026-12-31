//! The detector on synthetic samples, and the recovery steps against a
//! ledger, a git checkout and a fake restarter.
use super::*;
use jg_proto::NewTask;
use std::cell::RefCell;

const MIN: i64 = 60;

fn cfg() -> Config {
    Config::default()
}

fn sample(at: i64, working: bool, tokens: u64, progress: &str) -> Sample {
    Sample {
        at,
        task: "t1".into(),
        working,
        tokens,
        progress: progress.into(),
    }
}

/// Feed samples one minute apart; return the reason at the last one.
fn run(samples: &[(bool, u64, &str)]) -> Option<Reason> {
    let mut t = Track::default();
    let mut now = 0;
    for (i, (w, tok, pr)) in samples.iter().enumerate() {
        now = i as i64 * MIN;
        t.observe(&sample(now, *w, *tok, pr));
    }
    detect(&cfg(), None, &t, now)
}

#[test]
fn context_at_the_threshold_is_stuck() {
    let t = Track::default();
    assert_eq!(detect(&cfg(), Some(0.89), &t, 0), None);
    assert_eq!(
        detect(&cfg(), Some(0.90), &t, 0),
        Some(Reason::Context(0.90))
    );
    assert_eq!(detect(&cfg(), None, &t, 0), None);
    let low = Config {
        context_handoff: 50,
        ..cfg()
    };
    assert!(detect(&low, Some(0.5), &t, 0).is_some());
}

#[test]
fn working_with_rising_tokens_and_no_progress_is_stuck_after_n_minutes() {
    // 16 samples: minutes 0..=15, tokens rising, same progress mark.
    let s: Vec<(bool, u64, &str)> = (0..16).map(|i| (true, 1000 + i * 100, "2:5")).collect();
    assert_eq!(run(&s), Some(Reason::Spinning(15)));
    // One minute short.
    assert_eq!(run(&s[..15]), None);
}

#[test]
fn progress_idle_or_flat_tokens_are_not_stuck() {
    // An edit at minute 10 starts a new stretch.
    let s: Vec<(bool, u64, &str)> = (0..16)
        .map(|i| (true, 1000 + i * 100, if i < 10 { "2:5" } else { "2:9" }))
        .collect();
    assert_eq!(run(&s), None);
    // Idle at minute 5: the stretch restarts there.
    let s: Vec<(bool, u64, &str)> = (0..16).map(|i| (i != 5, 1000 + i * 100, "2:5")).collect();
    assert_eq!(run(&s), None);
    // Working but no tokens used (waiting on a long command).
    let s: Vec<(bool, u64, &str)> = (0..20).map(|_| (true, 1000, "2:5")).collect();
    assert_eq!(run(&s), None);
}

#[test]
fn a_task_call_or_message_resets_the_stretch() {
    let mut t = Track::default();
    for i in 0..16 {
        t.observe(&sample(i * MIN, true, 1000 + i as u64 * 100, "1:1"));
        if i == 8 {
            t.progressed(i * MIN);
        }
    }
    assert_eq!(detect(&cfg(), None, &t, 15 * MIN), None);
    // The new stretch started at minute 8: stuck 15 minutes later.
    assert_eq!(detect(&cfg(), None, &t, 22 * MIN), None);
    assert_eq!(
        detect(&cfg(), None, &t, 23 * MIN),
        Some(Reason::Spinning(15))
    );
}

#[test]
fn the_same_failing_call_three_times_is_stuck() {
    let mut t = Track::default();
    t.observe(&sample(0, true, 1, "0:0"));
    t.failed("Bash: cargo test");
    t.failed("Bash: cargo test");
    assert_eq!(detect(&cfg(), None, &t, 0), None);
    t.failed("Bash: cargo test");
    assert_eq!(
        detect(&cfg(), None, &t, 0),
        Some(Reason::Repeating("Bash: cargo test".into(), 3))
    );
    // A different failing call starts over.
    t.failed("Read: x");
    assert_eq!(detect(&cfg(), None, &t, 0), None);
    // Progress between repeats clears the count.
    t.failed("Read: x");
    t.failed("Read: x");
    t.observe(&sample(MIN, true, 2, "1:7"));
    t.failed("Read: x");
    assert_eq!(detect(&cfg(), None, &t, MIN), None);
}

#[test]
fn reasons_read_plainly() {
    assert_eq!(Reason::Context(0.923).text(), "context 92%");
    assert_eq!(Reason::Spinning(15).text(), "no progress for 15m");
    assert_eq!(
        Reason::Repeating("Bash: make".into(), 3).text(),
        "same call failed 3x (Bash: make)"
    );
}

#[test]
fn config_checks_its_values() {
    assert!(cfg().validate("").is_ok());
    let bad = Config {
        stuck_minutes: 0,
        ..cfg()
    };
    let e = bad
        .validate("watchdog:\n  stuck_minutes: 0\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("line 2: watchdog.stuck_minutes"), "{e}");
    let bad = Config {
        context_handoff: 0,
        ..cfg()
    };
    assert!(bad.validate("").is_err());
    let c: Config = serde_yaml::from_str("stuck_minutes: 5").unwrap();
    assert_eq!(c.stuck_minutes, 5);
    assert!(c.enabled);
    assert_eq!(c.context_handoff, 90);
}

// ── recovery against a ledger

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
        status: "working".into(),
        context_used: None,
        last_seen: 0,
    }
}

struct World {
    d: tempfile::TempDir,
    p: Project,
}

/// A git checkout with lead a1 and worker-1 a2 holding t1 (`src/**`).
fn world() -> World {
    let d = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .args(args)
            .current_dir(d.path())
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(d.path().join("README"), "x\n").unwrap();
    git(&["add", "README"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "init",
    ]);
    let p = crate::project::open_unchecked(d.path()).unwrap();
    for a in [
        agent("a1", "lead", Role::Lead),
        agent("a2", "worker-1", Role::Worker),
    ] {
        p.ledger.register_agent(a).unwrap();
    }
    p.ledger
        .add_task(NewTask {
            id: Some("t1".into()),
            title: "t".into(),
            goal: "g".into(),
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
    p.ledger.next_task("a2").unwrap().expect("claimed");
    World { d, p }
}

fn agents(w: &World) -> Vec<AgentInfo> {
    w.p.ledger.list_agents().unwrap()
}

fn kinds(w: &World) -> Vec<String> {
    w.p.ledger
        .events_since(0)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .filter(|k| k.starts_with("agent.") && k != "agent.registered")
        .collect()
}

fn inbox(w: &World, id: &str) -> Vec<String> {
    w.p.inbox
        .unread(id)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

fn round(w: &World, eng: &mut Engine, f: &Fake, now: i64) {
    let live = HashMap::new();
    let mut st = std::mem::take(&mut eng.watchdog);
    super::round(&w.p, &agents(w), &live, eng, &mut st, f, &cfg(), now).unwrap();
    eng.watchdog = st;
}

#[test]
fn stuck_with_no_edits_requeues_the_task_and_restarts_the_agent() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    // Context at 97%: no grace time.
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.97))
        .unwrap();
    round(&w, &mut eng, &f, 1000);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
    let t = w.p.ledger.get_task("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued);
    assert_eq!(kinds(&w), ["agent.stuck", "agent.recovered"]);
    assert!(load(&w.p, "a2").is_none(), "board row cleared");
    let told = inbox(&w, "a1").join("\n");
    assert!(told.contains("back in the queue"), "{told}");
}

#[test]
fn stuck_with_edits_is_nudged_then_asked_to_hand_off_then_the_lead_is_told() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    std::fs::create_dir_all(w.d.path().join("src")).unwrap();
    std::fs::write(w.d.path().join("src/a.rs"), "edit\n").unwrap();
    assert!(has_edits(&w.p, &w.p.ledger.get_task("t1").unwrap()));
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.91))
        .unwrap();

    round(&w, &mut eng, &f, 1000);
    assert_eq!(load(&w.p, "a2").unwrap().stage, Stage::Nudged);
    assert_eq!(
        stuck_reasons(&w.p.ledger).get("a2").map(String::as_str),
        Some("context 91%")
    );
    let msg = inbox(&w, "a2").join("\n");
    assert!(msg.contains("you look stuck on t1 (context 91%)"), "{msg}");

    // Not yet due: nothing more.
    round(&w, &mut eng, &f, 1000 + 7 * MIN);
    assert_eq!(load(&w.p, "a2").unwrap().stage, Stage::Nudged);

    round(&w, &mut eng, &f, 1000 + 8 * MIN);
    assert_eq!(load(&w.p, "a2").unwrap().stage, Stage::HandoffAsked);
    assert!(inbox(&w, "a2").join("\n").contains("task_handoff"));

    round(&w, &mut eng, &f, 1000 + 16 * MIN);
    assert_eq!(load(&w.p, "a2").unwrap().stage, Stage::LeadTold);
    let told = inbox(&w, "a1").join("\n");
    assert!(told.contains("jonggrang agent restart worker-1"), "{told}");
    assert!(f.calls.borrow().is_empty(), "never restarted with edits");
    assert_eq!(
        w.p.ledger.get_task("t1").unwrap().status,
        TaskStatus::Claimed
    );

    // It hands off at 91%: restarted fresh at once, not just "recovered".
    w.p.ledger.handoff_task("a2", "half done", None).unwrap();
    round(&w, &mut eng, &f, 1000 + 17 * MIN);
    assert!(load(&w.p, "a2").is_none());
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
    assert_eq!(
        kinds(&w),
        ["agent.stuck", "agent.refreshed", "agent.recovered"]
    );
    let how =
        w.p.ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .rfind(|e| e.kind == "agent.recovered")
            .unwrap();
    assert_eq!(how.data["how"], "restarted fresh");
}

#[test]
fn a_handoff_restarts_the_giver_fresh_once_and_it_cannot_reclaim_before() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.97))
        .unwrap();
    w.p.ledger.handoff_task("a2", "too full", None).unwrap();
    // Before the board round: task_next refuses, the task stays queued.
    let err = w.p.ledger.next_task("a2").unwrap_err().to_string();
    assert!(err.contains("restart first"), "{err}");
    assert_eq!(
        w.p.ledger.get_task("t1").unwrap().status,
        TaskStatus::Queued
    );

    round(&w, &mut eng, &f, 1000);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
    assert_eq!(kinds(&w), ["agent.refreshed"]);
    assert!(w.p.ledger.fresh_mark("a2").unwrap().is_none());
    // The fake restart does not reset its context: not again this soon.
    round(&w, &mut eng, &f, 1000 + MIN);
    assert_eq!(f.calls.borrow().len(), 1);
    // A real restart registers it fresh (starting, no context): it claims.
    w.p.ledger
        .register_agent(AgentInfo {
            status: "starting".into(),
            ..agent("a2", "worker-1", Role::Worker)
        })
        .unwrap();
    assert_eq!(w.p.ledger.next_task("a2").unwrap().unwrap().id, "t1");
}

#[test]
fn an_idle_worker_at_the_limit_restarts_fresh_but_not_the_lead_or_a_light_one() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .set_status("t1", TaskStatus::Done, Some("done"))
        .unwrap();
    w.p.ledger
        .heartbeat("a1", Some("idle"), Some(0.99))
        .unwrap();
    w.p.ledger
        .heartbeat("a2", Some("idle"), Some(0.50))
        .unwrap();
    round(&w, &mut eng, &f, 1000);
    assert!(f.calls.borrow().is_empty(), "{:?}", f.calls.borrow());
    w.p.ledger
        .heartbeat("a2", Some("idle"), Some(0.93))
        .unwrap();
    round(&w, &mut eng, &f, 1000 + MIN);
    assert_eq!(f.calls.borrow().as_slice(), ["restart a2"]);
}

#[test]
fn watchdog_off_turns_the_claim_guard_off() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger.heartbeat("a2", None, Some(0.97)).unwrap();
    w.p.ledger.handoff_task("a2", "x", None).unwrap();
    let off = Config {
        enabled: false,
        ..cfg()
    };
    let mut st = std::mem::take(&mut eng.watchdog);
    super::round(
        &w.p,
        &agents(&w),
        &HashMap::new(),
        &mut eng,
        &mut st,
        &f,
        &off,
        1000,
    )
    .unwrap();
    assert_eq!(w.p.ledger.next_task("a2").unwrap().unwrap().id, "t1");
}

#[test]
fn turned_off_does_nothing() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.99))
        .unwrap();
    let off = Config {
        enabled: false,
        ..cfg()
    };
    let mut st = State::default();
    super::round(
        &w.p,
        &agents(&w),
        &HashMap::new(),
        &mut eng,
        &mut st,
        &f,
        &off,
        0,
    )
    .unwrap();
    assert!(f.calls.borrow().is_empty());
    assert!(kinds(&w).is_empty());
}

// ── checkpoint notes

#[test]
fn checkpoint_band_and_config() {
    let c = cfg();
    assert_eq!(c.context_checkpoint, 60);
    assert!(!should_checkpoint(&c, 0.59));
    assert!(should_checkpoint(&c, 0.60));
    assert!(should_checkpoint(&c, 0.89));
    assert!(!should_checkpoint(&c, 0.90), "the stuck steps take over");
    let off = Config {
        context_checkpoint: 0,
        ..cfg()
    };
    assert!(!should_checkpoint(&off, 0.75));
    assert!(off.validate("").is_ok());
    let bad = Config {
        context_checkpoint: 101,
        ..cfg()
    };
    let e = bad
        .validate("watchdog:\n  context_checkpoint: 101\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("line 2: watchdog.context_checkpoint"), "{e}");
    let c: Config = serde_yaml::from_str("context_checkpoint: 0").unwrap();
    assert_eq!(c.context_checkpoint, 0);
}

fn asked(w: &World) -> usize {
    w.p.ledger
        .events_since(0)
        .unwrap()
        .iter()
        .filter(|e| e.kind == jg_core::task::ASKED_EVENT)
        .count()
}

#[test]
fn checkpoint_is_asked_once_per_task_at_the_threshold() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.55))
        .unwrap();
    round(&w, &mut eng, &f, 1000);
    assert_eq!(asked(&w), 0);
    assert!(inbox(&w, "a2").is_empty());

    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.63))
        .unwrap();
    round(&w, &mut eng, &f, 1000 + MIN);
    let msg = inbox(&w, "a2").join("\n");
    assert!(
        msg.contains("context is at 63% on t1") && msg.contains("task_note"),
        "{msg}"
    );
    assert_eq!(asked(&w), 1);
    assert!(load(&w.p, "a2").is_none(), "a checkpoint is not stuck");

    // Once per task and agent, even as the context keeps rising.
    w.p.inbox
        .ack(
            &w.p.inbox
                .unread("a2")
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
        )
        .unwrap();
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.75))
        .unwrap();
    round(&w, &mut eng, &f, 1000 + 2 * MIN);
    assert_eq!(asked(&w), 1);
    assert!(inbox(&w, "a2").is_empty());
}

#[test]
fn checkpoint_off_or_watchdog_off_asks_nothing() {
    let w = world();
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
        .heartbeat("a2", Some("working"), Some(0.70))
        .unwrap();
    for c in [
        Config {
            context_checkpoint: 0,
            ..cfg()
        },
        Config {
            enabled: false,
            ..cfg()
        },
    ] {
        let mut st = State::default();
        super::round(
            &w.p,
            &agents(&w),
            &HashMap::new(),
            &mut eng,
            &mut st,
            &f,
            &c,
            1000,
        )
        .unwrap();
    }
    assert_eq!(asked(&w), 0);
    assert!(inbox(&w, "a2").is_empty());
}
