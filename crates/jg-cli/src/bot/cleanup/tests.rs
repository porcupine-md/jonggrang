//! Cleanup against a fake forge, a fake team and a real temp repository.
use super::*;
use crate::bot::Config;
use crate::forge::{Forge, Issue, Job, Kind, Pr, Run};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct Fg {
    states: Mutex<HashMap<u64, PrState>>,
    replies: Mutex<Vec<(u64, String)>>,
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
    fn can_write(&self, _: &Path, _: &str) -> bool {
        true
    }
    fn events(&self, _: &Path, _: &str, _: Option<&str>) -> anyhow::Result<Vec<Event>> {
        Ok(vec![])
    }
    fn reply(&self, _: &Path, n: u64, _: bool, b: &str) -> anyhow::Result<()> {
        self.replies.lock().unwrap().push((n, b.to_string()));
        Ok(())
    }
    fn create_pr(&self, _: &Path, _: &str, _: &str, _: &str, _: &str) -> anyhow::Result<String> {
        anyhow::bail!("not here")
    }
    fn review_comment(&self, _: &Path, _: u64, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn checkout_pr(&self, _: &Path, _: u64, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    fn pr_state(&self, _: &Path, n: u64) -> anyhow::Result<PrState> {
        self.states
            .lock()
            .unwrap()
            .get(&n)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("no PR {n}"))
    }
}

#[derive(Default)]
struct W {
    stopped: RefCell<Vec<PathBuf>>,
}
impl World for std::rc::Rc<W> {
    fn stop(&self, d: &Path) -> anyhow::Result<()> {
        self.stopped.borrow_mut().push(d.to_path_buf());
        Ok(())
    }
}

fn sh(dir: &Path, args: &[&str]) {
    let o = Proc::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "{args:?}: {o:?}");
}

/// A repository `app` (one commit on main) in a temp dir.
fn repo() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let repo = t.path().canonicalize().unwrap().join("app");
    std::fs::create_dir_all(&repo).unwrap();
    sh(&repo, &["init", "--quiet", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    sh(&repo, &["add", "a.txt"]);
    sh(&repo, &["commit", "--quiet", "-m", "init"]);
    (t, repo)
}

/// A picked-up issue `n` with PR `n + 100`, in a jonggrang worktree.
fn entry(repo: &Path, n: u64) -> Entry {
    let branch = format!("issue-{n}-fix");
    let (c, _) = crate::clone::create(repo, Some(&branch), None).unwrap();
    Entry {
        issue: n,
        title: "Fix".into(),
        branch,
        dir: Some(c.path.to_string_lossy().into_owned()),
        status: Status::Pr,
        assigned: true,
        pr: Some(n + 100),
        pr_url: Some(format!("https://github.com/o/r/pull/{}", n + 100)),
        pushed: Some(head(&c.path)),
        reason: None,
        since: 1,
    }
}

fn head(dir: &Path) -> String {
    let o = Proc::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn tick(h: &Cleanup, root: &Path, fg: &Fg, st: &mut State) -> anyhow::Result<()> {
    let cfg: Config = serde_yaml::from_str("login: jonggrang-dev\n").unwrap();
    let mut ctx = Ctx {
        root,
        forge: fg,
        kind: Kind::Github,
        config: &cfg,
        state: st,
    };
    h.tick(&mut ctx)
}

fn by_issue(st: &State, n: u64) -> Entry {
    pickup::entries(st)
        .into_iter()
        .find(|e| e.issue == n)
        .unwrap()
}

#[test]
fn merged_closed_open_and_dirty() {
    let (_t, repo) = repo();
    let w = std::rc::Rc::new(W::default());
    let h = Cleanup::new(Box::new(w.clone()), || 5000);
    let fg = Fg::default();
    let mut st = State::default();
    let es: Vec<Entry> = (1..=4).map(|n| entry(&repo, n)).collect();
    let dir = |n: usize| PathBuf::from(es[n - 1].dir.clone().unwrap());
    std::fs::write(dir(4).join("wip.txt"), "unsaved").unwrap();
    pickup::save_entries(&mut st, es.clone());
    {
        let mut s = fg.states.lock().unwrap();
        s.insert(101, PrState::Merged);
        s.insert(102, PrState::Closed);
        s.insert(103, PrState::Open);
        s.insert(104, PrState::Merged);
    }

    tick(&h, &repo, &fg, &mut st).unwrap();

    // Merged: team stopped, worktree and record gone, branch deleted.
    let e1 = by_issue(&st, 1);
    assert_eq!((e1.status, e1.since), (Status::Done, 5000));
    assert!(!dir(1).exists());
    assert!(!crate::clone::is_recorded(&repo, &dir(1)));
    assert!(!branch_exists(&repo, "issue-1-fix"));
    assert!(e1.reason.unwrap().starts_with("merged: worktree removed"));
    // Closed unmerged: worktree gone, branch kept, the issue is told.
    let e2 = by_issue(&st, 2);
    assert_eq!(e2.status, Status::Done);
    assert!(!dir(2).exists());
    assert!(branch_exists(&repo, "issue-2-fix"));
    // Open: untouched.
    assert_eq!(by_issue(&st, 3).status, Status::Pr);
    assert!(dir(3).is_dir());
    // Dirty: kept, team stopped, one comment.
    let e4 = by_issue(&st, 4);
    assert_eq!(e4.status, Status::Pr);
    assert!(dir(4).join("wip.txt").is_file());
    assert!(e4.reason.unwrap().contains("worktree kept"));
    assert_eq!(
        *w.stopped.borrow(),
        vec![dir(1), dir(2), dir(4)],
        "teams stopped"
    );
    let replies = fg.replies.lock().unwrap().clone();
    assert_eq!(replies.len(), 2, "{replies:?}");
    assert_eq!(replies[0].0, 2);
    assert!(replies[0].1.contains("closed without merging"));
    assert!(replies[0].1.contains("`issue-2-fix` stays"));
    assert_eq!(replies[1].0, 4);
    assert!(replies[1].1.contains("uncommitted changes"));
    assert!(replies[1].1.contains("wip.txt"));

    // Next poll: the dirty one is not told or stopped again.
    tick(&h, &repo, &fg, &mut st).unwrap();
    assert_eq!(fg.replies.lock().unwrap().len(), 2);
    assert_eq!(w.stopped.borrow().len(), 3);

    // Its changes dropped: removed at the next poll, without a second stop.
    std::fs::remove_file(dir(4).join("wip.txt")).unwrap();
    tick(&h, &repo, &fg, &mut st).unwrap();
    assert_eq!(by_issue(&st, 4).status, Status::Done);
    assert!(!dir(4).exists());
    assert!(!branch_exists(&repo, "issue-4-fix"));
    assert_eq!(w.stopped.borrow().len(), 3);
    assert!(!st.work.contains_key(NAME), "kept list emptied");
    // The open one and the main worktree are still there.
    assert!(dir(3).is_dir());
    assert!(repo.join("a.txt").is_file());
}

#[test]
fn a_worktree_jonggrang_did_not_make_is_left_alone() {
    let (t, repo) = repo();
    let w = std::rc::Rc::new(W::default());
    let h = Cleanup::new(Box::new(w.clone()), || 7);
    let fg = Fg::default();
    let mut st = State::default();
    let other = t.path().canonicalize().unwrap().join("mine");
    sh(
        &repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "issue-9-x",
            other.to_str().unwrap(),
        ],
    );
    let mut e = entry(&repo, 8);
    e.issue = 9;
    e.branch = "issue-9-x".into();
    e.dir = Some(other.to_string_lossy().into_owned());
    e.pr = Some(109);
    pickup::save_entries(&mut st, vec![e]);
    fg.states.lock().unwrap().insert(109, PrState::Merged);
    tick(&h, &repo, &fg, &mut st).unwrap();
    let e = by_issue(&st, 9);
    assert_eq!(e.status, Status::Done);
    let why = e.reason.unwrap();
    assert!(why.contains("left as is"), "{why}");
    assert!(
        why.contains("branch issue-9-x kept (checked out in"),
        "{why}"
    );
    assert!(other.is_dir());
    assert!(w.stopped.borrow().is_empty());
}

#[test]
fn forge_errors_keep_the_record_and_are_reported() {
    let (_t, repo) = repo();
    let h = Cleanup::new(Box::new(std::rc::Rc::new(W::default())), || 7);
    let fg = Fg::default();
    let mut st = State::default();
    pickup::save_entries(&mut st, vec![entry(&repo, 1)]);
    let err = tick(&h, &repo, &fg, &mut st).unwrap_err();
    assert!(format!("{err:#}").contains("#1: no PR 101"));
    assert_eq!(by_issue(&st, 1).status, Status::Pr);
}

#[test]
fn status_line_shows_done_records() {
    let (_t, repo) = repo();
    let h = Cleanup::new(Box::new(std::rc::Rc::new(W::default())), || 0);
    let fg = Fg::default();
    let mut st = State::default();
    pickup::save_entries(&mut st, vec![entry(&repo, 1)]);
    fg.states.lock().unwrap().insert(101, PrState::Merged);
    tick(&h, &repo, &fg, &mut st).unwrap();
    let lines = pickup::Pickup::real().status(&st);
    assert_eq!(
        lines,
        vec![
            "pickup #1 Fix: done 1970-01-01T00:00:00Z (merged: worktree removed, branch issue-1-fix deleted)"
                .to_string()
        ]
    );
    assert!(h.status(&st).is_empty());
}

#[test]
fn a_merged_branch_with_commits_after_the_push_is_kept() {
    let (_t, repo) = repo();
    let h = Cleanup::new(Box::new(std::rc::Rc::new(W::default())), || 9);
    let fg = Fg::default();
    let mut st = State::default();
    let late = entry(&repo, 1);
    let dir = PathBuf::from(late.dir.clone().unwrap());
    std::fs::write(dir.join("b.txt"), "b").unwrap();
    sh(&dir, &["add", "b.txt"]);
    sh(&dir, &["commit", "--quiet", "-m", "also fix X"]);
    let mut unknown = entry(&repo, 2);
    unknown.pushed = None;
    let clean = entry(&repo, 3);
    pickup::save_entries(&mut st, vec![late, unknown, clean]);
    for n in [101, 102, 103] {
        fg.states.lock().unwrap().insert(n, PrState::Merged);
    }
    tick(&h, &repo, &fg, &mut st).unwrap();

    let e1 = by_issue(&st, 1);
    assert_eq!(e1.status, Status::Done);
    assert!(
        !dir.exists(),
        "the worktree goes: its commits live on the branch"
    );
    assert!(branch_exists(&repo, "issue-1-fix"));
    let why = e1.reason.unwrap();
    assert!(
        why.contains("branch issue-1-fix kept: 1 commit(s) not in the pull request"),
        "{why}"
    );
    let replies = fg.replies.lock().unwrap().clone();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0].0, 1);
    assert!(replies[0].1.contains("also fix X"), "{}", replies[0].1);

    let why = by_issue(&st, 2).reason.unwrap();
    assert!(branch_exists(&repo, "issue-2-fix"));
    assert!(why.contains("not recorded"), "{why}");

    assert!(!branch_exists(&repo, "issue-3-fix"));

    // Done records are not looked at again: no second comment.
    tick(&h, &repo, &fg, &mut st).unwrap();
    assert_eq!(fg.replies.lock().unwrap().len(), 1);
}
