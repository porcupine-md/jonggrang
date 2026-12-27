//! Stale-binary restarts against a ledger, a fake installed binary and a
//! fake restarter (the real one shells out to `agent stop` + `restart`).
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

impl Fake {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.calls.borrow_mut())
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

struct World {
    _d: tempfile::TempDir,
    p: Project,
    exe: PathBuf,
    agents: Vec<AgentInfo>,
}

/// lead a1, worker-1 a2, worker-2 a3; every MCP server records `exe` (v1).
fn world(team: &str) -> World {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("jonggrang.yaml"), team).unwrap();
    let p = crate::project::open_unchecked(d.path()).unwrap();
    let exe = d.path().join("bin-jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let agents = vec![
        agent("a1", "lead", Role::Lead),
        agent("a2", "worker-1", Role::Worker),
        agent("a3", "worker-2", Role::Worker),
    ];
    for a in &agents {
        p.ledger.register_agent(a.clone()).unwrap();
        record_at(&p, &a.id, &exe);
    }
    World {
        _d: d,
        p,
        exe,
        agents,
    }
}

/// A reinstall: a new file at the same path.
fn upgrade(w: &World, version: &str) {
    std::fs::remove_file(&w.exe).unwrap();
    std::fs::write(&w.exe, version).unwrap();
}

const TEAM: &str = "tabs:\n  - name: team\n    board: right\nagents:\n  - {name: lead, role: lead, harness: claude, tab: team}\n";

fn idle(ids: &[&str]) -> HashMap<String, String> {
    ids.iter()
        .map(|i| (i.to_string(), "idle".to_string()))
        .collect()
}

fn round(w: &World, live: &HashMap<String, String>, eng: &mut Engine, f: &Fake) {
    tick_with(&w.p, &w.agents, live, eng, f).unwrap();
}

fn inbox(w: &World, id: &str) -> Vec<String> {
    w.p.inbox
        .unread(id)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn an_idle_stale_agent_is_restarted_once_per_upgrade() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    let live = idle(&["a1", "a2", "a3"]);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty(), "nothing replaced yet");
    assert!(stale(&w.p, "a2").is_none());

    upgrade(&w, "v2-new");
    assert!(stale(&w.p, "a2").is_some());
    round(&w, &live, &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
    let told = inbox(&w, "a1");
    assert!(
        told.contains(&"worker-1 restarted on the new binary".to_string()),
        "{told:?}"
    );
    // Its restarted server has not recorded the new binary yet: still
    // stale, but never restarted twice for one upgrade.
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty());
    // The new server records the new binary; the next upgrade restarts again.
    record_at(&w.p, "a2", &w.exe);
    assert!(stale(&w.p, "a2").is_none());
    upgrade(&w, "v3-newer");
    round(&w, &live, &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
}

#[test]
fn a_busy_agent_waits_until_its_task_is_out_of_its_hands() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger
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
    w.p.ledger.next_task("a2").unwrap().expect("claimed");
    upgrade(&w, "v2-new");
    // worker-1 holds t1; worker-2 is mid-turn.
    let mut live = idle(&["a1", "a2"]);
    live.insert("a3".into(), "working".into());
    round(&w, &live, &mut eng, &f);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty());
    let notes: Vec<&String> = eng.log.iter().map(|(_, s)| s).collect();
    assert_eq!(
        notes
            .iter()
            .filter(|s| s.contains("restart after its task t1"))
            .count(),
        1,
        "noted once: {notes:?}"
    );
    // t1 goes to review, worker-2's turn ends: both restart.
    w.p.ledger
        .set_status("t1", TaskStatus::Review, Some("gate failed"))
        .unwrap();
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert_eq!(f.take(), ["restart a2", "restart a3"]);
}

#[test]
fn the_lead_is_only_told_once() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    // Only the lead's server is old (the workers already run v2).
    upgrade(&w, "v2-new");
    record_at(&w.p, "a2", &w.exe);
    record_at(&w.p, "a3", &w.exe);
    let live = idle(&["a1", "a2", "a3"]);
    round(&w, &live, &mut eng, &f);
    round(&w, &live, &mut eng, &f);
    assert!(f.take().is_empty(), "the lead is never restarted");
    let told = inbox(&w, "a1");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("/mcp"), "{told:?}");
}

#[test]
fn a_hidden_agent_goes_back_to_hidden() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    w.p.ledger.hide_agent("a3", "team").unwrap();
    upgrade(&w, "v2-new");
    round(&w, &idle(&["a1", "a3"]), &mut eng, &f);
    assert_eq!(f.take(), ["restart a3", "hide a3"]);
}

#[test]
fn opt_out_restarts_and_tells_nobody() {
    let w = world(&format!("auto_restart_stale: false\n{TEAM}"));
    let (mut eng, f) = (Engine::new(false), Fake::default());
    upgrade(&w, "v2-new");
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert!(f.take().is_empty());
    assert!(inbox(&w, "a1").is_empty());
    let t = Team::load_or_default(w.p.root.as_path()).unwrap();
    assert!(!t.auto_restart_stale);
    // The default is left out of a written file.
    assert!(
        !serde_yaml::to_string(&Team::parse(TEAM).unwrap().compacted())
            .unwrap()
            .contains("auto_restart_stale")
    );
}

/// The board's own binary at `d/jonggrang`, stamped at "startup".
fn self_watch(d: &tempfile::TempDir) -> SelfWatch {
    let exe = d.path().join("jonggrang");
    std::fs::write(&exe, "v1").unwrap();
    let start = stamp(&exe);
    SelfWatch::at(exe, start)
}

fn reinstall(w: &SelfWatch, body: &str) {
    // A new file (new inode), as an installer's rename does.
    let tmp = w.path().with_extension("new");
    std::fs::write(&tmp, body).unwrap();
    std::fs::rename(&tmp, w.path()).unwrap();
}

#[test]
fn board_on_its_installed_build_does_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut w = self_watch(&d);
    assert_eq!(w.check(true), SelfStep::Fine);
    assert_eq!(w.check(false), SelfStep::Fine);
    assert!(w.notice.is_none());
}

#[test]
fn board_reexecs_once_per_new_build() {
    let d = tempfile::tempdir().unwrap();
    let mut w = self_watch(&d);
    reinstall(&w, "v2-build");
    assert_eq!(w.check(true), SelfStep::Reexec);
    // Same fingerprint again (the exec did not happen): no loop.
    assert_eq!(w.check(true), SelfStep::Notice);
    assert_eq!(w.notice.as_deref(), Some(SELF_NOTICE));
    // Another build: one more try.
    reinstall(&w, "v3-build-longer");
    assert_eq!(w.check(true), SelfStep::Reexec);
}

#[test]
fn board_with_auto_restart_off_only_shows_the_notice() {
    let d = tempfile::tempdir().unwrap();
    let mut w = self_watch(&d);
    reinstall(&w, "v2-build");
    assert_eq!(w.check(false), SelfStep::Notice);
    assert!(w.notice.as_deref().unwrap().contains("press R"));
    // R restarts by hand.
    assert_eq!(w.force(), SelfStep::Reexec);
}

#[test]
fn board_keeps_running_when_exec_fails() {
    let d = tempfile::tempdir().unwrap();
    let mut w = self_watch(&d);
    reinstall(&w, "v2-build");
    assert_eq!(w.check(true), SelfStep::Reexec);
    let e = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "nope");
    w.exec_failed(&e);
    assert!(w
        .notice
        .as_deref()
        .unwrap()
        .contains("restart failed: nope"));
    assert_eq!(w.check(true), SelfStep::Notice);
    assert!(w.notice.as_deref().unwrap().contains("restart failed"));
}

#[test]
fn board_started_from_a_replaced_binary_is_stale_and_half_installs_wait() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("jonggrang");
    let mut w = SelfWatch::at(exe.clone(), None);
    // Nothing installed yet: wait.
    assert_eq!(w.check(true), SelfStep::Fine);
    std::fs::write(&exe, "v2").unwrap();
    assert_eq!(w.check(true), SelfStep::Reexec);
}

#[test]
fn self_restart_follows_the_team_file() {
    let d = tempfile::tempdir().unwrap();
    assert!(self_enabled(d.path()));
    let team = format!("auto_restart_stale: false\n{TEAM}");
    std::fs::write(d.path().join("jonggrang.yaml"), team).unwrap();
    assert!(!self_enabled(d.path()));
}

#[test]
fn board_retries_a_failed_exec_a_few_times_spaced() {
    let d = tempfile::tempdir().unwrap();
    let mut w = self_watch(&d);
    reinstall(&w, "v2-build");
    assert_eq!(w.check(true), SelfStep::Reexec);
    let e = std::io::Error::other("busy");
    for _ in 0..EXEC_RETRIES {
        w.exec_failed(&e);
        // Not before the spacing.
        assert_eq!(w.check(true), SelfStep::Notice);
        w.failed_ago(EXEC_RETRY_AFTER);
        assert_eq!(w.check(true), SelfStep::Reexec);
    }
    w.exec_failed(&e);
    w.failed_ago(EXEC_RETRY_AFTER);
    // Out of retries for this build: the notice (R still works).
    assert_eq!(w.check(true), SelfStep::Notice);
    assert_eq!(w.force(), SelfStep::Reexec);
    // Off: never retried.
    let d2 = tempfile::tempdir().unwrap();
    let mut off = self_watch(&d2);
    reinstall(&off, "v2");
    off.exec_failed(&e);
    off.failed_ago(EXEC_RETRY_AFTER);
    assert_eq!(off.check(false), SelfStep::Notice);
}

#[test]
fn argv0_resolves_against_cwd_or_path() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    // `a/jonggrang` is not executable: skipped, as a shell would.
    std::fs::write(a.join("jonggrang"), "x").unwrap();
    let exe = b.join("jonggrang");
    std::fs::write(&exe, "x").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths([&a, &b]).unwrap();
    let r = |s: &str| resolve_argv0(Path::new(s), Some(d.path()), Some(&path));
    assert_eq!(r("jonggrang"), Some(exe.clone()));
    assert_eq!(r("b/jonggrang"), Some(d.path().join("b/jonggrang")));
    assert_eq!(r("/x/jonggrang"), Some(PathBuf::from("/x/jonggrang")));
    assert_eq!(r("nope"), None);
    assert_eq!(r(""), None);
}

#[test]
fn a_symlinked_install_counts_when_its_target_changes() {
    // Homebrew: bin/jonggrang -> Cellar/<version>/bin/jonggrang.
    let d = tempfile::tempdir().unwrap();
    let (v1, v2) = (d.path().join("v1"), d.path().join("v2"));
    std::fs::write(&v1, "v1").unwrap();
    std::fs::write(&v2, "v2-longer").unwrap();
    let link = d.path().join("jonggrang");
    std::os::unix::fs::symlink(&v1, &link).unwrap();
    let mut w = SelfWatch::at(link.clone(), stamp(&v1));
    assert_eq!(w.check(true), SelfStep::Fine);
    let tmp = d.path().join("jonggrang.new");
    std::os::unix::fs::symlink(&v2, &tmp).unwrap();
    std::fs::rename(&tmp, &link).unwrap();
    assert_eq!(w.check(true), SelfStep::Reexec);
    assert_eq!(w.path(), link.as_path());
}

#[test]
fn a_new_local_mcp_set_restarts_idle_workers_and_tells_the_lead() {
    let w = world(TEAM);
    let (mut eng, f) = (Engine::new(false), Fake::default());
    let st = crate::localmcp::forward::State {
        session: "proj".into(),
        names: vec!["gh".into()],
        ..Default::default()
    };
    assert_eq!(
        crate::localmcp::forward::mark_restarts(&w.p, &st).unwrap(),
        2
    );
    let told = inbox(&w, "a1");
    assert!(
        told.iter()
            .any(|m| m.contains("local-gh") && m.contains("session proj")),
        "{told:?}"
    );
    // worker-2 is mid-turn: only worker-1 restarts now; the lead never.
    let mut live = idle(&["a1", "a2"]);
    live.insert("a3".into(), "working".into());
    round(&w, &live, &mut eng, &f);
    assert_eq!(f.take(), ["restart a2"]);
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert_eq!(f.take(), ["restart a3"]);
    round(&w, &idle(&["a1", "a2", "a3"]), &mut eng, &f);
    assert!(f.take().is_empty(), "once per change");
}
