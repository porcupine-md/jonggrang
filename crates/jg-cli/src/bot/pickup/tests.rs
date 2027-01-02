//! Pickup against a fake forge and a fake team world.
use super::*;
use crate::bot::{handler::Handler, poll_once, Config};
use crate::forge::{EventKind, Forge, Issue, Job, Pr, Run};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct Fg {
    events: Mutex<Vec<Event>>,
    replies: Mutex<Vec<(u64, String)>>,
    prs: Mutex<Vec<String>>,
}
impl Forge for Fg {
    fn kind(&self) -> Kind {
        Kind::Github
    }
    fn check(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn runs(&self, _: &Path, _: &str) -> anyhow::Result<Vec<Run>> {
        Ok(vec![])
    }
    fn jobs(&self, _: &Path, _: &Run) -> anyhow::Result<Vec<Job>> {
        Ok(vec![])
    }
    fn failed_logs(&self, _: &Path, _: &Run, _: &[&Job]) -> HashMap<String, String> {
        HashMap::new()
    }
    fn job_command(&self, _: &Path, _: &Run, _: &Job) -> Option<String> {
        None
    }
    fn review(&self, _: &Path) -> anyhow::Result<Option<Pr>> {
        Ok(None)
    }
    fn issues(&self, _: &Path, _: &str, _: usize) -> anyhow::Result<Vec<Issue>> {
        Ok(vec![])
    }
    fn comment(&self, _: &Path, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn close(&self, _: &Path, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn can_write(&self, _: &Path, l: &str) -> bool {
        l == "ann"
    }
    fn events(&self, _: &Path, _: &str, _: Option<&str>) -> anyhow::Result<Vec<Event>> {
        Ok(std::mem::take(&mut *self.events.lock().unwrap()))
    }
    fn reply(&self, _: &Path, n: u64, _: bool, b: &str) -> anyhow::Result<()> {
        self.replies.lock().unwrap().push((n, b.to_string()));
        Ok(())
    }
    fn create_pr(&self, _: &Path, h: &str, b: &str, _: &str, body: &str) -> anyhow::Result<String> {
        self.prs.lock().unwrap().push(format!("{h}->{b}: {body}"));
        Ok("https://github.com/o/r/pull/77".into())
    }
    fn review_comment(&self, _: &Path, _: u64, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn checkout_pr(&self, _: &Path, _: u64, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct W {
    assignees: RefCell<Vec<String>>,
    progress: RefCell<HashMap<String, Progress>>,
    log: RefCell<Vec<String>>,
}
impl World for std::rc::Rc<W> {
    fn issue(&self, _: &Path, n: u64) -> anyhow::Result<Detail> {
        Ok(Detail {
            number: n,
            title: format!("Fix thing {n}"),
            author: "ann".into(),
            state: "open".into(),
            assignees: self.assignees.borrow().clone(),
            ..Default::default()
        })
    }
    fn start(&self, _: &Path, b: &str, goal: &str) -> anyhow::Result<PathBuf> {
        assert!(goal.contains("bot picked this issue up"), "{goal}");
        assert!(goal.contains("has write access"), "{goal}");
        self.log.borrow_mut().push(format!("start {b}"));
        Ok(PathBuf::from(format!("/wt/{b}")))
    }
    fn progress(&self, d: &Path, _: i64) -> Progress {
        let b = d.file_name().unwrap().to_string_lossy().into_owned();
        self.progress
            .borrow()
            .get(&b)
            .cloned()
            .unwrap_or(Progress::Working)
    }
    fn stop(&self, d: &Path) -> anyhow::Result<()> {
        self.log.borrow_mut().push(format!("stop {}", d.display()));
        Ok(())
    }
    fn push(&self, _: &Path, b: &str) -> anyhow::Result<()> {
        self.log.borrow_mut().push(format!("push {b}"));
        Ok(())
    }
    fn base(&self, _: &Path, _: &str) -> String {
        "main".into()
    }
    fn picked_elsewhere(&self, _: &Path, _: u64) -> Option<String> {
        None
    }
    fn trust_all(&self, _: &Path) -> bool {
        false
    }
}

fn ev(id: &str, n: u64, kind: EventKind, body: &str) -> Event {
    Event {
        id: id.into(),
        kind,
        number: n,
        pr: false,
        author: "ann".into(),
        body: body.into(),
        url: String::new(),
        created: "2026-12-26T00:00:00Z".into(),
    }
}

#[test]
fn queue_pr_stop_unassign_and_stuck() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cfg: Config = serde_yaml::from_str("login: jonggrang-dev\nmax_teams: 1\n").unwrap();
    let w = std::rc::Rc::new(W::default());
    *w.assignees.borrow_mut() = vec!["jonggrang-dev".into()];
    let hs: Vec<Box<dyn Handler>> = vec![Box::new(Pickup::new(Box::new(w.clone())))];
    let fg = Fg::default();
    let mut st = State::default();
    *fg.events.lock().unwrap() = vec![
        ev("a1", 1, EventKind::Assigned, ""),
        ev("c2", 2, EventKind::Mention, "@jonggrang-dev pickup"),
    ];
    poll_once(root, &fg, &cfg, &mut st, &hs, 1000).unwrap();
    let es = entries(&st);
    assert_eq!(
        (es[0].status, es[1].status),
        (Status::Running, Status::Queued)
    );
    assert!(es[0].assigned && !es[1].assigned);
    let b1 = es[0].branch.clone();
    let r = fg.replies.lock().unwrap().clone();
    assert!(r[0].1.contains("Picked up on branch"), "{r:?}");
    assert!(r[1].1.contains("queued"), "{r:?}");
    // Team 1 is done: push, pull request, link; issue 2 starts.
    w.progress
        .borrow_mut()
        .insert(b1.clone(), Progress::Done(vec![]));
    poll_once(root, &fg, &cfg, &mut st, &hs, 1060).unwrap();
    let es = entries(&st);
    assert_eq!(es[0].status, Status::Pr);
    assert_eq!(es[0].pr, Some(77));
    assert_eq!(es[1].status, Status::Running);
    assert!(fg.prs.lock().unwrap()[0].contains("Closes #1"));
    assert!(w.log.borrow().contains(&format!("push {b1}")));
    assert!(team_for(&st, None, Some(77)).is_some_and(|e| e.issue == 1));
    // Stuck team 2: reason on the issue, team stopped.
    let b2 = es[1].branch.clone();
    w.progress.borrow_mut().insert(
        b2.clone(),
        Progress::Stuck("task t1 is blocked: no key".into()),
    );
    poll_once(root, &fg, &cfg, &mut st, &hs, 1120).unwrap();
    assert_eq!(entries(&st)[1].status, Status::Failed);
    assert!(fg
        .replies
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .contains("no key"));
    // Assigned issue 3, then unassigned: stopped.
    *fg.events.lock().unwrap() = vec![ev("a3", 3, EventKind::Assigned, "")];
    poll_once(root, &fg, &cfg, &mut st, &hs, 1180).unwrap();
    assert_eq!(entries(&st)[2].status, Status::Running);
    w.assignees.borrow_mut().clear();
    poll_once(root, &fg, &cfg, &mut st, &hs, 1240).unwrap();
    assert_eq!(entries(&st)[2].status, Status::Stopped);
    assert!(fg
        .replies
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .1
        .contains("unassigned"));
    // `@bot stop` on issue 4.
    *fg.events.lock().unwrap() = vec![ev("c4", 4, EventKind::Mention, "@jonggrang-dev pickup")];
    poll_once(root, &fg, &cfg, &mut st, &hs, 1300).unwrap();
    *fg.events.lock().unwrap() = vec![ev("c5", 4, EventKind::Mention, "@jonggrang-dev stop")];
    poll_once(root, &fg, &cfg, &mut st, &hs, 1360).unwrap();
    assert_eq!(entries(&st)[3].status, Status::Stopped);
    assert!(w
        .log
        .borrow()
        .iter()
        .any(|l| l.starts_with("stop /wt/issue-4")));
    assert_eq!(hs[0].status(&st).len(), 4);
}

#[test]
fn urls_and_progress() {
    assert_eq!(
        pr_number("https://gitlab.com/g/p/-/merge_requests/9"),
        Some(9)
    );
    use world::https_url;
    assert_eq!(
        https_url("git@github.com:o/r.git").as_deref(),
        Some("https://github.com/o/r.git")
    );
    assert_eq!(
        https_url("ssh://git@gl.x:2222/g/p.git").as_deref(),
        Some("https://gl.x/g/p.git")
    );
    assert_eq!(
        https_url("https://u@github.com/o/r").as_deref(),
        Some("https://github.com/o/r")
    );
    assert_eq!(https_url("/local/path"), None);
    assert_eq!(progress_of(Path::new("/nonexistent/wt"), 0), Progress::Gone);
}
