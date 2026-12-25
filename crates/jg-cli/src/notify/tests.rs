//! Event-to-notification mapping, dedupe, grouping, config merge and
//! channel choice, against a temp ledger and a fake notifier.
use super::*;
use jg_proto::{NewTask, Role};
use std::cell::RefCell;

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
}

impl Notifier for Fake {
    fn toast(&self, title: &str, body: &str, sound: &str) -> anyhow::Result<()> {
        self.calls
            .borrow_mut()
            .push(format!("toast[{sound}] {title} | {body}"));
        Ok(())
    }
    fn os(&self, title: &str, body: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("os {title} | {body}"));
        Ok(())
    }
}

fn ev(kind: &str, task: Option<&str>, agent: Option<&str>, data: Value) -> Event {
    Event {
        seq: 1,
        at: 0,
        kind: kind.into(),
        task_id: task.map(Into::into),
        agent: agent.map(Into::into),
        data,
    }
}

fn no_title(_: &str) -> Option<String> {
    None
}

fn same(id: &str) -> String {
    id.to_string()
}

const NONE: Names = Names {
    title_of: &no_title,
    name_of: &same,
};

fn all_on() -> Settings {
    Config::default().settings()
}

#[test]
fn events_map_to_short_notes() {
    let t = |id: &str| (id == "t1").then(|| "Todo store".to_string());
    let names = Names {
        title_of: &t,
        name_of: &|id: &str| {
            if id == "a5" {
                "reviewer-1".into()
            } else {
                id.into()
            }
        },
    };
    let n = from_event(
        &ev(
            "task.review",
            Some("t1"),
            Some("a2"),
            json!({"gate": "failed"}),
        ),
        "app",
        &names,
    )
    .unwrap();
    assert_eq!(n.kinds, vec![Kind::GateFailed]);
    assert_eq!(n.title, "jonggrang · app: gate failed: t1");
    assert_eq!(n.body, "Todo store");
    assert_eq!(n.sound(), "request");

    let n = from_event(
        &ev(
            "task.rejected",
            Some("t2"),
            Some("a2"),
            json!({"rejected_by": "a5", "reason": "missing test\nsecond line"}),
        ),
        "app",
        &NONE,
    )
    .unwrap();
    assert_eq!(n.title, "jonggrang · app: rejected: t2");
    assert_eq!(n.body, "a5: missing test");

    let n = from_event(
        &ev(
            "ci.failed",
            None,
            None,
            json!({"workflow": "ci", "branch": "main", "run": 42}),
        ),
        "app",
        &NONE,
    )
    .unwrap();
    assert_eq!(n.title, "jonggrang · app: CI failed: ci");
    assert_eq!(n.body, "main run 42");

    let n = from_event(
        &ev(
            "agent.stuck",
            Some("t3"),
            Some("a4"),
            json!({"reason": "context 92%", "kind": "context"}),
        ),
        "app",
        &NONE,
    )
    .unwrap();
    assert_eq!(n.kinds, vec![Kind::Stuck]);
    assert_eq!(n.body, "t3: context 92%");

    assert!(from_event(
        &ev("task.done", Some("t1"), Some("a2"), json!({})),
        "app",
        &NONE
    )
    .is_none());
}

#[test]
fn user_caused_events_are_quiet() {
    let e = ev(
        "task.rejected",
        Some("t2"),
        Some("a2"),
        json!({"rejected_by": "human", "reason": "no"}),
    );
    assert!(from_event(&e, "app", &NONE).is_none());
    let e = ev("task.review", Some("t2"), Some("human"), json!({}));
    assert!(from_event(&e, "app", &NONE).is_none());
}

#[test]
fn secrets_and_control_characters_are_removed() {
    let tok = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let e = ev(
        "task.rejected",
        Some("t2"),
        Some("a2"),
        json!({"rejected_by": "a5", "reason": format!("leaked {tok} \x1b[31mred")}),
    );
    let n = from_event(&e, "app", &NONE).unwrap();
    assert!(!n.body.contains(&tok), "{}", n.body);
    assert!(!n.body.contains('\x1b'));
    let long = "x".repeat(500);
    assert!(clean(&long, BODY_MAX).chars().count() <= BODY_MAX);
}

#[test]
fn dedupe_once_per_kind_and_subject() {
    let mut d = Dedupe::default();
    assert!(d.first(Kind::GateFailed, "t1"));
    assert!(!d.first(Kind::GateFailed, "t1"));
    assert!(d.first(Kind::Rejected, "t1"));
    assert!(d.first(Kind::GateFailed, "t2"));
}

#[test]
fn bursts_group_into_one() {
    let mut b = Batcher::default();
    b.push(Note::new("app", Kind::GateFailed, "t1", "x"));
    let first = b.due(100, "app").unwrap();
    assert_eq!(first.title, "jonggrang · app: gate failed: t1");
    b.push(Note::new("app", Kind::GateFailed, "t2", "y"));
    b.push(Note::new("app", Kind::Rejected, "t3", "z"));
    assert!(b.due(105, "app").is_none(), "held inside the window");
    assert_eq!(b.pending(), 2);
    let g = b.due(100 + GROUP_SECS, "app").unwrap();
    assert_eq!(g.title, "jonggrang · app: 2 events");
    assert_eq!(g.body, "gate failed t2, rejected t3");
    assert_eq!(g.kinds, vec![Kind::GateFailed, Kind::Rejected]);
    assert!(b.due(200, "app").is_none());
}

#[test]
fn grouped_sound_is_done_only_when_all_good_news() {
    let g = group(
        vec![
            Note::new("app", Kind::AllDone, "", "3 task(s) done"),
            Note::new("app", Kind::GateFailed, "t1", ""),
        ],
        "app",
    );
    assert_eq!(g.sound(), "request");
    assert_eq!(Note::new("app", Kind::AllDone, "", "").sound(), "done");
}

#[test]
fn send_honours_channel_switches() {
    let f = Fake::default();
    let n = Note::new("app", Kind::AllDone, "", "2 task(s) done");
    send(&n, &all_on(), &f);
    assert_eq!(
        *f.calls.borrow(),
        vec![
            "toast[done] jonggrang · app: all tasks done | 2 task(s) done".to_string(),
            "os jonggrang · app: all tasks done | 2 task(s) done".to_string(),
        ]
    );
    let f = Fake::default();
    let mut s = all_on();
    s.sound = false;
    s.os = false;
    send(&n, &s, &f);
    assert_eq!(f.calls.borrow().len(), 1);
    assert!(f.calls.borrow()[0].starts_with("toast[none]"));
}

#[test]
fn config_defaults_on_and_project_overrides_field_by_field() {
    let s = all_on();
    assert!(s.enabled && s.os && s.toast && s.sound);
    assert_eq!(s.events.len(), ALL_KINDS.len());

    let global: Config =
        serde_yaml::from_str("{sound: false, events: [all_done, gate_failed]}").unwrap();
    let project: Config = serde_yaml::from_str("{events: [rejected]}").unwrap();
    let s = global.merge(&project).settings();
    assert!(!s.sound);
    assert!(s.wants(Kind::Rejected));
    assert!(!s.wants(Kind::GateFailed));

    let off: Config = serde_yaml::from_str("{enabled: false}").unwrap();
    assert!(!off.settings().wants(Kind::AllDone));
    assert!(serde_yaml::from_str::<Config>("{bogus: 1}").is_err());
    assert!(serde_yaml::from_str::<Config>("{events: [nope]}").is_err());
}

#[test]
fn read_block_from_team_file() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("jonggrang.yaml");
    std::fs::write(&f, "max_agents: 4\nnotify:\n  os: false\n").unwrap();
    let c = read_block(&f).unwrap().unwrap();
    assert_eq!(c.os, Some(false));
    std::fs::write(&f, "max_agents: 4\n").unwrap();
    assert!(read_block(&f).unwrap().is_none());
    assert!(read_block(&d.path().join("missing.yaml"))
        .unwrap()
        .is_none());
}

#[test]
fn channel_choice_per_os() {
    let have = |names: &'static [&'static str]| {
        move |c: &str| {
            names
                .contains(&c)
                .then(|| PathBuf::from(format!("/bin/{c}")))
        }
    };
    let mac_both = have(&["terminal-notifier", "osascript"]);
    assert_eq!(pick_channel("macos", &mac_both).name(), "terminal-notifier");
    let mac = have(&["osascript"]);
    assert_eq!(
        pick_channel("macos", &mac),
        Channel::Osascript("/bin/osascript".into())
    );
    let linux = have(&["notify-send"]);
    assert_eq!(
        pick_channel("linux", &linux),
        Channel::NotifySend("/bin/notify-send".into())
    );
    let none = have(&[]);
    assert_eq!(pick_channel("linux", &none), Channel::Osc);
    assert_eq!(pick_channel("macos", &none), Channel::Osc);
    assert_eq!(pick_channel("windows", &linux), Channel::Osc);
}

#[test]
fn commands_quote_safely() {
    let c = Channel::Osascript("/usr/bin/osascript".into()).command("a \"t\"", "b\\c");
    assert_eq!(
        c[2],
        "display notification \"b\\\\c\" with title \"a \\\"t\\\"\""
    );
    let c = Channel::NotifySend("/usr/bin/notify-send".into()).command("T", "B");
    assert_eq!(
        c,
        vec!["/usr/bin/notify-send", "--app-name=jonggrang", "T", "B"]
    );
    let o = osc_bytes("T;x", "B");
    assert_eq!(o, "\x1b]777;notify;Tx;B\x1b\\\x1b]9;Tx: B\x1b\\");
}

fn new_task(id: &str) -> NewTask {
    NewTask {
        id: Some(id.into()),
        title: format!("title of {id}"),
        goal: "g".into(),
        role: Role::Worker,
        paths: vec![format!("src/{id}/**")],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
    }
}

fn lead() -> AgentInfo {
    AgentInfo {
        id: "a1".into(),
        name: "lead".into(),
        aliases: vec![],
        role: Role::Lead,
        kind: "claude".into(),
        pane_id: Some("w1:p1".into()),
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    }
}

struct World {
    d: tempfile::TempDir,
    p: Project,
}

fn world() -> World {
    let d = tempfile::tempdir().unwrap();
    let p = crate::project::open_unchecked(d.path()).unwrap();
    p.ledger.register_agent(lead()).unwrap();
    World { d, p }
}

fn live(status: &str) -> HashMap<String, String> {
    [("a1".to_string(), status.to_string())]
        .into_iter()
        .collect()
}

fn not_focused(_: &str) -> bool {
    false
}

#[test]
fn round_starts_after_history_then_notifies_gate_failure_once() {
    let w = world();
    let s = all_on();
    let mut st = State::default();
    let agents = vec![lead()];
    let busy = live("working");
    w.p.ledger.add_task(new_task("t1")).unwrap();
    w.p.ledger
        .emit(
            "task.review",
            Some("t1"),
            Some("a2"),
            json!({"gate": "failed"}),
        )
        .unwrap();
    // History before the first round is not notified.
    assert!(round(&w.p, &agents, &busy, &mut st, &s, 1000, &not_focused)
        .unwrap()
        .is_none());

    w.p.ledger
        .emit(
            "task.review",
            Some("t1"),
            Some("a2"),
            json!({"gate": "failed"}),
        )
        .unwrap();
    let n = round(&w.p, &agents, &busy, &mut st, &s, 1001, &not_focused)
        .unwrap()
        .unwrap();
    assert!(n.title.ends_with("gate failed: t1"), "{}", n.title);
    assert_eq!(n.body, "title of t1");

    // Same kind, same task: never again.
    w.p.ledger
        .emit(
            "task.review",
            Some("t1"),
            Some("a2"),
            json!({"gate": "failed"}),
        )
        .unwrap();
    assert!(round(&w.p, &agents, &busy, &mut st, &s, 2000, &not_focused)
        .unwrap()
        .is_none());

    // A second board reading the same ledger sees nothing new.
    let mut other = State::default();
    assert!(
        round(&w.p, &agents, &busy, &mut other, &s, 2000, &not_focused)
            .unwrap()
            .is_none()
    );
    let _ = &w.d;
}

#[test]
fn all_done_once_per_batch() {
    let w = world();
    let s = all_on();
    let mut st = State::default();
    let agents = vec![lead()];
    let busy = live("working");
    w.p.ledger.add_task(new_task("t1")).unwrap();
    assert!(round(&w.p, &agents, &busy, &mut st, &s, 0, &not_focused)
        .unwrap()
        .is_none());
    w.p.ledger.set_status("t1", TaskStatus::Done, None).unwrap();
    let n = round(&w.p, &agents, &busy, &mut st, &s, 100, &not_focused)
        .unwrap()
        .unwrap();
    assert_eq!(n.kinds, vec![Kind::AllDone]);
    assert_eq!(n.body, "1 task(s) done");
    assert!(round(&w.p, &agents, &busy, &mut st, &s, 200, &not_focused)
        .unwrap()
        .is_none());
    // A new batch.
    w.p.ledger.add_task(new_task("t2")).unwrap();
    assert!(round(&w.p, &agents, &busy, &mut st, &s, 300, &not_focused)
        .unwrap()
        .is_none());
    w.p.ledger.set_status("t2", TaskStatus::Done, None).unwrap();
    let n = round(&w.p, &agents, &busy, &mut st, &s, 400, &not_focused)
        .unwrap()
        .unwrap();
    assert_eq!(n.body, "2 task(s) done");
}

#[test]
fn lead_waiting_after_grace_and_not_while_focused() {
    let w = world();
    let s = all_on();
    let agents = vec![lead()];
    let mut st = State::default();
    let asking = live("blocked");
    assert!(round(&w.p, &agents, &asking, &mut st, &s, 0, &not_focused)
        .unwrap()
        .is_none());
    assert!(round(&w.p, &agents, &asking, &mut st, &s, 5, &not_focused)
        .unwrap()
        .is_none());
    let n = round(
        &w.p,
        &agents,
        &asking,
        &mut st,
        &s,
        LEAD_GRACE_SECS,
        &not_focused,
    )
    .unwrap()
    .unwrap();
    assert_eq!(n.kinds, vec![Kind::LeadWaiting]);
    assert_eq!(n.body, "the lead is asking you something");
    // Still the same wait: quiet.
    assert!(
        round(&w.p, &agents, &asking, &mut st, &s, 500, &not_focused)
            .unwrap()
            .is_none()
    );
    // It works, then asks again: a new notification.
    round(
        &w.p,
        &agents,
        &live("working"),
        &mut st,
        &s,
        600,
        &not_focused,
    )
    .unwrap();
    round(&w.p, &agents, &asking, &mut st, &s, 700, &not_focused).unwrap();
    assert!(round(
        &w.p,
        &agents,
        &asking,
        &mut st,
        &s,
        700 + LEAD_GRACE_SECS,
        &not_focused
    )
    .unwrap()
    .is_some());

    // The user looks at the lead's pane: no notification.
    let mut st = State::default();
    let focused = |p: &str| p == "w1:p1";
    round(&w.p, &agents, &asking, &mut st, &s, 0, &focused).unwrap();
    assert!(round(&w.p, &agents, &asking, &mut st, &s, 100, &focused)
        .unwrap()
        .is_none());
}

#[test]
fn lead_idle_waits_only_with_an_empty_board() {
    let mut t: Task = serde_json::from_value(json!({
        "id": "t1", "title": "t1", "goal": "", "role": "worker", "paths": [], "deps": [],
        "agent": null, "graph": null, "accept": null, "preview": null,
        "status": "queued", "assignee": null, "note": null,
        "created_at": 0, "updated_at": 0,
    }))
    .unwrap();
    assert_eq!(lead_waiting(Some("idle"), &[t.clone()]), None);
    assert_eq!(
        lead_waiting(Some("idle"), &[]),
        Some("the lead waits for your next goal")
    );
    t.status = TaskStatus::Done;
    assert!(lead_waiting(Some("done"), &[t]).is_some());
    assert_eq!(lead_waiting(Some("working"), &[]), None);
    assert_eq!(lead_waiting(None, &[]), None);
}

#[test]
fn disabled_sends_nothing() {
    let w = world();
    let mut s = all_on();
    s.enabled = false;
    let mut st = State::default();
    let agents = vec![lead()];
    w.p.ledger.add_task(new_task("t1")).unwrap();
    round(
        &w.p,
        &agents,
        &live("working"),
        &mut st,
        &s,
        0,
        &not_focused,
    )
    .unwrap();
    w.p.ledger
        .emit("task.review", Some("t1"), Some("a2"), json!({}))
        .unwrap();
    assert!(round(
        &w.p,
        &agents,
        &live("working"),
        &mut st,
        &s,
        1,
        &not_focused
    )
    .unwrap()
    .is_none());
}
