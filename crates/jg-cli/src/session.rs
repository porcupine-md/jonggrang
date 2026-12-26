//! `jonggrang session move <target>`: move this project's team to another
//! candi session. Live terminals cannot migrate between candi servers, so a
//! move closes the team's space in its current session and runs `up` in the
//! target, keeping the ledger: the same agent names, tasks and leases. An
//! agent that held a task gets a `▶ resume` prompt, as after `team apply
//! --now`. See docs/sessions.md "Move a team to another session".
use crate::engine::JONGGRANG;
use crate::project::Project;
use crate::runtime::SHARED_SESSION;
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::{Args, Subcommand};
use jg_proto::*;
use jg_runtime::Candi;
use serde_json::json;
use std::io::Write;
use std::path::Path;

/// `jonggrang session …`.
#[derive(Subcommand, Debug)]
pub enum SessionCmd {
    /// Move this project's team to another candi session: close its space
    /// here, start it there with `up` (created when missing, started when
    /// stopped). The ledger stays: agents keep their names, tasks and
    /// leases; busy ones lose their live context and get a `▶ resume`
    /// prompt. Shows the plan and asks first (`--yes` skips; off a terminal
    /// `--yes` is needed).
    Move(MoveArgs),
}

#[derive(Args, Debug, Default)]
pub struct MoveArgs {
    /// The session to move the team to (`default` is the shared one).
    pub target: String,
    /// Do not ask.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Print the plan and change nothing.
    #[arg(long)]
    pub dry_run: bool,
}

/// Set on the detached copy of `session move` that carries on when the
/// command runs inside the space it closes.
const DETACHED_ENV: &str = "JG_SESSION_MOVE_DETACHED";

pub fn run(root: &Path, cmd: SessionCmd, json: bool) -> anyhow::Result<i32> {
    match cmd {
        SessionCmd::Move(a) => move_cmd(&crate::project::open(root)?, a, json),
    }
}

/// A candi session name: `default`, or letters, digits, `.`, `_`, `-` (at
/// most 64, not `.` or `..`, not a flag). The same rule as candi's.
pub fn valid_session_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// What the target session is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Running,
    Stopped,
    Missing,
}

/// One agent that restarts in the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mover {
    pub id: String,
    pub name: String,
    /// The task it holds (it keeps it and its leases).
    pub task: Option<String>,
    /// Working now: it loses its live context.
    pub working: bool,
}

/// The move, before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovePlan {
    pub from: String,
    pub workspace: String,
    pub to: String,
    pub target: Target,
    pub agents: Vec<Mover>,
}

impl MovePlan {
    /// One line per change, for the terminal and candi's confirmation.
    pub fn lines(&self) -> Vec<String> {
        let mut v = vec![format!(
            "close the team's space {} in session {}",
            self.workspace, self.from
        )];
        v.push(match self.target {
            Target::Running => format!("start the team in session {} (running)", self.to),
            Target::Stopped => format!("start session {} (stopped), then the team in it", self.to),
            Target::Missing => format!("create session {}, then start the team in it", self.to),
        });
        for a in &self.agents {
            v.push(match (&a.task, a.working) {
                (Some(t), true) => format!(
                    "restart {} — working on {t}: loses its live context, keeps {t} and its leases, gets a ▶ resume prompt",
                    a.name
                ),
                (Some(t), false) => format!(
                    "restart {} — keeps {t} and its leases, gets a ▶ resume prompt",
                    a.name
                ),
                (None, true) => format!("restart {} — working: loses its live context", a.name),
                (None, false) => format!("restart {}", a.name),
            });
        }
        v.push(format!(
            "session {} keeps running; other spaces are not touched",
            self.from
        ));
        v
    }

    /// Agents that lose live work.
    pub fn busy(&self) -> usize {
        self.agents
            .iter()
            .filter(|a| a.working || a.task.is_some())
            .count()
    }
}

/// The agents that restart: every agent not gone, the lead first, with
/// the task each holds.
pub fn movers(p: &Project) -> anyhow::Result<Vec<Mover>> {
    let mut v = Vec::new();
    let mut agents = p.ledger.list_agents()?;
    agents.sort_by_key(|a| (a.role != Role::Lead, a.name.clone()));
    for a in agents {
        if a.status == "gone" {
            continue;
        }
        let task = p.ledger.current_task(&a.id)?.map(|t| t.id);
        v.push(Mover {
            working: a.status == "working",
            id: a.id,
            name: a.name,
            task,
        });
    }
    Ok(v)
}

/// The steps that touch candi and start processes, faked in tests.
pub trait Runtime {
    /// What `session` is now.
    fn target(&self, session: &str) -> Target;
    /// Whether `session` still has `workspace`.
    fn has_space(&self, session: &str, workspace: &str) -> bool;
    /// Close `workspace` (only it) in `session`.
    fn close_space(&self, session: &str, workspace: &str) -> anyhow::Result<()>;
    /// `jonggrang up --session <to> --no-interactive` in `root`.
    fn up(&self, root: &Path, to: &str, json: bool) -> anyhow::Result<i32>;
    /// Whether this process runs in a pane of `session` (closing the
    /// team's space there may end it).
    fn inside(&self, session: &str) -> bool;
}

/// The real candi sessions.
struct Live;

impl Runtime for Live {
    fn target(&self, session: &str) -> Target {
        if Candi::for_session(session).is_ok_and(|h| h.ping().is_ok()) {
            Target::Running
        } else if crate::runtime::session_exists(session) {
            Target::Stopped
        } else {
            Target::Missing
        }
    }

    fn has_space(&self, session: &str, workspace: &str) -> bool {
        Candi::for_session(session)
            .and_then(|h| h.call("workspace.get", json!({ "workspace_id": workspace })))
            .is_ok()
    }

    fn close_space(&self, session: &str, workspace: &str) -> anyhow::Result<()> {
        let h = Candi::for_session(session).with_context(|| format!("session {session}"))?;
        h.call(
            "workspace.close",
            json!({ "workspace_id": workspace, "close_group": false }),
        )
        .with_context(|| format!("close space {workspace} in session {session}"))?;
        Ok(())
    }

    fn up(&self, root: &Path, to: &str, json: bool) -> anyhow::Result<i32> {
        let exe = std::env::current_exe().context("locate the jonggrang binary")?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--root")
            .arg(root)
            .args(["up", "--session", to, "--no-interactive"])
            .current_dir(root)
            .stdin(std::process::Stdio::null())
            // `up` must not think it runs inside the old session.
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_SOCKET_PATH")
            .env_remove("CANDI_CLIENT_SOCKET_PATH")
            .env_remove("CANDI_PANE_ID");
        if json {
            // Our stdout carries one JSON document: `up`'s report goes to stderr.
            use std::os::fd::AsFd;
            let err = std::io::stderr().as_fd().try_clone_to_owned()?;
            cmd.stdout(std::process::Stdio::from(err));
        }
        let status = cmd.status().context("run jonggrang up")?;
        Ok(status.code().unwrap_or(1))
    }

    fn inside(&self, session: &str) -> bool {
        inside(session)
    }
}

/// The session and space `up` recorded for this project.
fn recorded(root: &Path) -> Option<(String, String)> {
    let ws = crate::runtime::recorded_workspace(root)?;
    let session = crate::runtime::recorded_session(root)
        .flatten()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SHARED_SESSION.to_string());
    Some((session, ws))
}

/// Build the plan, or say why there is nothing to move.
pub fn plan(
    p: &Project,
    to: &str,
    rt: &dyn Runtime,
) -> anyhow::Result<std::result::Result<MovePlan, String>> {
    if !valid_session_name(to) {
        bail!("`{to}` is not a session name (letters, digits, `.`, `_`, `-`)");
    }
    let Some((from, workspace)) = recorded(&p.root) else {
        return Ok(Err(format!(
            "no team is running for this project: `jonggrang up --session {to}` starts it there"
        )));
    };
    if from == to {
        return Ok(Err(format!("the team already runs in session {to}")));
    }
    if !rt.has_space(&from, &workspace) {
        return Ok(Err(format!(
            "the team's space {workspace} is not running in session {from}: \
             `jonggrang up --session {to}` starts it there"
        )));
    }
    Ok(Ok(MovePlan {
        target: rt.target(to),
        agents: movers(p)?,
        from,
        workspace,
        to: to.to_string(),
    }))
}

/// Do the move: the ledger and runtime.json first, then close the old
/// space, then `up` in the target.
pub fn execute(p: &Project, plan: &MovePlan, rt: &dyn Runtime, json: bool) -> anyhow::Result<i32> {
    // Close the old space first: if that fails the team still runs where
    // it was, so the ledger, inboxes and runtime.json must stay untouched
    // (a retry then finds it, and up never starts a second team). Only
    // after the old agents are dead may their resume prompts be queued:
    // a live agent would read one through its hook just before dying.
    rt.close_space(&plan.from, &plan.workspace)?;
    // The agents restart with a fresh context: mark them gone (up
    // re-registers them by name, same ids) and queue the resume prompt
    // for each that keeps a task; the board delivers it after the kickoff.
    for m in &plan.agents {
        let info = p.ledger.get_agent(&m.id)?;
        p.ledger.register_agent(AgentInfo {
            pane_id: None,
            status: "gone".into(),
            ..info
        })?;
        if let Some(t) = &m.task {
            p.inbox.send(
                JONGGRANG,
                &m.id,
                &format!(
                    "▶ resume {}: the team moved to session {}, so you were restarted with a fresh \
                     context. Task {t} and its leases are still yours: call task_current, then \
                     continue it.",
                    m.name, plan.to
                ),
            )?;
        }
    }
    let _ = p.ledger.emit(
        "team.moved",
        None,
        None,
        json!({ "from": plan.from, "to": plan.to, "workspace": plan.workspace }),
    );
    point_runtime_at(&p.root, &plan.to)?;
    rt.up(&p.root, &plan.to, json)
}

/// runtime.json: forget the old space, record the target session (so a
/// failed `up` still leaves the project pointing at it).
fn point_runtime_at(root: &Path, session: &str) -> anyhow::Result<()> {
    let f = crate::link::runtime_file(root);
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap_or(json!({}));
    if let Some(o) = v.as_object_mut() {
        o.remove("workspace");
        o.remove("board_pane");
        o.remove("socket");
        o.insert("session".into(), json!(session));
    }
    std::fs::write(&f, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

/// Whether this process runs in a pane of `session`: closing the team's
/// space there may end it.
fn inside(session: &str) -> bool {
    let pane = std::env::var("CANDI_PANE_ID").is_ok_and(|v| !v.is_empty());
    let here = std::env::var("CANDI_SESSION")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| SHARED_SESSION.to_string());
    pane && here == session && std::env::var_os(DETACHED_ENV).is_none()
}

/// Run the rest of the move in a detached copy of this command, its
/// output in `.jonggrang/move.log`.
fn detach(root: &Path, to: &str) -> anyhow::Result<std::path::PathBuf> {
    let log = root.join(".jonggrang").join("move.log");
    let out = std::fs::File::create(&log).with_context(|| format!("create {}", log.display()))?;
    let exe = std::env::current_exe().context("locate the jonggrang binary")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--root")
        .arg(root)
        .args(["session", "move", to, "--yes"])
        .current_dir(root)
        .env(DETACHED_ENV, "1")
        .stdin(std::process::Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out);
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe; the copy leaves this pane's
    // process group, so closing the pane does not end it.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().context("start the move")?;
    Ok(log)
}

fn move_cmd(p: &Project, a: MoveArgs, json: bool) -> anyhow::Result<i32> {
    move_with(p, a, json, &Live)
}

fn move_with(p: &Project, a: MoveArgs, json: bool, rt: &dyn Runtime) -> anyhow::Result<i32> {
    use std::io::IsTerminal;
    let plan = match plan(p, &a.target, rt)? {
        Ok(plan) => plan,
        Err(why) => {
            if json {
                print_json(&json!({"changes": false, "lines": [why], "moved": false}));
            } else {
                println!("{why}");
            }
            return Ok(0);
        }
    };
    let lines = plan.lines();
    if a.dry_run {
        if json {
            print_json(&json!({"changes": true, "lines": lines, "from": plan.from,
                "to": plan.to, "workspace": plan.workspace, "busy": plan.busy(),
                "agents": plan.agents.iter().map(|m| &m.name).collect::<Vec<_>>()}));
        } else {
            println!("{} session move would:", bold("plan"));
            for l in &lines {
                println!("  {l}");
            }
        }
        return Ok(0);
    }
    if !a.yes {
        let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        if !tty || json {
            bail!("pass --yes to move the team (see the plan with --dry-run)");
        }
        eprintln!("Move the team from session {} to {}:", plan.from, plan.to);
        for l in &lines {
            eprintln!("  {l}");
        }
        eprint!("Move it? [y/N] ");
        std::io::stderr().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        if !matches!(line.trim(), "y" | "Y" | "yes") {
            println!("session move: nothing changed");
            return Ok(0);
        }
    }
    if rt.inside(&plan.from) {
        let log = detach(&p.root, &plan.to)?;
        if json {
            print_json(
                &json!({"moved": "started", "from": plan.from, "to": plan.to,
                "log": log}),
            );
        } else {
            println!(
                "{} moving the team to session {}: this pane closes with its space. \
                 Progress: {}; then `jonggrang attach --session {}`",
                cyan("▶"),
                bold(&plan.to),
                log.display(),
                plan.to
            );
        }
        return Ok(0);
    }
    let code = execute(p, &plan, rt, json)?;
    if json {
        print_json(
            &json!({"moved": code == 0, "from": plan.from, "to": plan.to,
            "workspace": plan.workspace, "up_exit": code}),
        );
    } else if code == 0 {
        println!(
            "{} team moved from session {} to {}: `jonggrang attach` joins it",
            green("✔"),
            bold(&plan.from),
            bold(&plan.to)
        );
    } else {
        eprintln!(
            "{} the old space is closed but `up` in session {} failed (exit {code}): \
             run `jonggrang up` to retry",
            yellow("!"),
            plan.to
        );
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        calls: RefCell<Vec<String>>,
        spaces: Vec<(String, String)>,
        target: Option<Target>,
        up_code: i32,
        close_fails: bool,
    }

    impl Runtime for Fake {
        fn target(&self, _: &str) -> Target {
            self.target.unwrap_or(Target::Missing)
        }
        fn has_space(&self, s: &str, w: &str) -> bool {
            self.spaces.iter().any(|(a, b)| a == s && b == w)
        }
        fn close_space(&self, s: &str, w: &str) -> anyhow::Result<()> {
            self.calls.borrow_mut().push(format!("close {s} {w}"));
            if self.close_fails {
                anyhow::bail!("workspace.close failed");
            }
            Ok(())
        }
        fn up(&self, _: &Path, to: &str, _: bool) -> anyhow::Result<i32> {
            self.calls.borrow_mut().push(format!("up {to}"));
            Ok(self.up_code)
        }
        fn inside(&self, _: &str) -> bool {
            false
        }
    }

    fn agent(id: &str, name: &str, role: Role, status: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: Some(format!("p-{id}")),
            status: status.into(),
            context_used: None,
            last_seen: 0,
        }
    }

    /// A project whose team runs in space w1 of session `from`.
    fn project(dir: &Path, from: &str) -> Project {
        let p = crate::project::open_unchecked(dir).unwrap();
        std::fs::write(
            crate::link::runtime_file(dir),
            json!({"socket": "/nowhere", "workspace": "w1", "session": from,
                "board_pane": "pb", "team_config": null})
            .to_string(),
        )
        .unwrap();
        p.ledger
            .register_agent(agent("a1", "lead", Role::Lead, "idle"))
            .unwrap();
        p.ledger
            .register_agent(agent("a2", "worker-1", Role::Worker, "working"))
            .unwrap();
        p.ledger
            .register_agent(agent("a3", "worker-2", Role::Worker, "gone"))
            .unwrap();
        p
    }

    fn fake(from: &str, target: Target) -> Fake {
        Fake {
            spaces: vec![(from.into(), "w1".into()), (from.into(), "w2".into())],
            target: Some(target),
            ..Fake::default()
        }
    }

    #[test]
    fn session_names_follow_candi() {
        for ok in ["default", "app", "my.app_2-x"] {
            assert!(valid_session_name(ok), "{ok}");
        }
        for bad in ["", "-x", ".", "..", "a b", "a/b", &"x".repeat(65)] {
            assert!(!valid_session_name(bad), "{bad}");
        }
    }

    #[test]
    fn plan_lists_the_live_agents_and_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "default");
        let plan = plan(&p, "scratch", &fake("default", Target::Stopped))
            .unwrap()
            .unwrap();
        assert_eq!(
            (plan.from.as_str(), plan.workspace.as_str()),
            ("default", "w1")
        );
        let names: Vec<_> = plan.agents.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["lead", "worker-1"], "gone agents do not restart");
        let lines = plan.lines();
        assert!(lines[0].contains("space w1 in session default"));
        assert!(lines[1].contains("start session scratch (stopped)"));
        assert!(lines[3].contains("worker-1 — working: loses its live context"));
        assert_eq!(plan.busy(), 1);
        let missing = MovePlan {
            target: Target::Missing,
            ..plan.clone()
        };
        assert!(missing.lines()[1].starts_with("create session scratch"));
    }

    #[test]
    fn nothing_to_move() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "app");
        let rt = fake("app", Target::Running);
        assert!(plan(&p, "app", &rt)
            .unwrap()
            .unwrap_err()
            .contains("already"));
        assert!(plan(&p, "-x", &rt).is_err());
        // The space is gone from its session.
        let gone = Fake::default();
        assert!(plan(&p, "other", &gone)
            .unwrap()
            .unwrap_err()
            .contains("not running"));
        std::fs::remove_file(crate::link::runtime_file(dir.path())).unwrap();
        assert!(plan(&p, "other", &rt)
            .unwrap()
            .unwrap_err()
            .contains("no team is running"));
    }

    #[test]
    fn move_closes_only_its_space_then_ups_in_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "default");
        let rt = fake("default", Target::Running);
        let mut plan = plan(&p, "scratch", &rt).unwrap().unwrap();
        // worker-1 holds a task (as current_task would report).
        plan.agents[1].task = Some("t7".into());
        assert_eq!(execute(&p, &plan, &rt, true).unwrap(), 0);
        assert_eq!(*rt.calls.borrow(), ["close default w1", "up scratch"]);
        // runtime.json points at the target, without the old space.
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(crate::link::runtime_file(dir.path())).unwrap(),
        )
        .unwrap();
        assert_eq!(v["session"], "scratch");
        assert!(v.get("workspace").is_none() && v.get("socket").is_none());
        // The agents are gone until up re-registers them by name.
        assert!(p
            .ledger
            .list_agents()
            .unwrap()
            .iter()
            .all(|a| a.status == "gone"));
        // Only the one with a task gets the resume prompt.
        let mail = p.inbox.unread("a2").unwrap();
        assert_eq!(mail.len(), 1);
        assert!(mail[0]
            .body
            .starts_with("▶ resume worker-1: the team moved to session scratch"));
        assert!(mail[0]
            .body
            .contains("Task t7 and its leases are still yours"));
        assert!(p.inbox.unread("a1").unwrap().is_empty());
    }

    #[test]
    fn dry_run_and_refusals_change_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "default");
        let rt = fake("default", Target::Missing);
        let a = MoveArgs {
            target: "scratch".into(),
            dry_run: true,
            ..Default::default()
        };
        assert_eq!(move_with(&p, a, true, &rt).unwrap(), 0);
        // No --yes off a terminal (tests have none): refused.
        let a = MoveArgs {
            target: "scratch".into(),
            ..Default::default()
        };
        assert!(move_with(&p, a, true, &rt).is_err());
        assert!(rt.calls.borrow().is_empty());
        assert_eq!(
            crate::runtime::recorded_workspace(dir.path()).as_deref(),
            Some("w1")
        );
    }

    #[test]
    fn a_failed_close_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "default");
        let rt = Fake {
            close_fails: true,
            ..fake("default", Target::Running)
        };
        let mut plan = plan(&p, "scratch", &rt).unwrap().unwrap();
        plan.agents[1].task = Some("t7".into());
        let before: Vec<_> = p
            .ledger
            .list_agents()
            .unwrap()
            .into_iter()
            .map(|a| (a.id, a.status))
            .collect();
        assert!(execute(&p, &plan, &rt, true).is_err());
        assert_eq!(*rt.calls.borrow(), ["close default w1"], "no up");
        let after: Vec<_> = p
            .ledger
            .list_agents()
            .unwrap()
            .into_iter()
            .map(|a| (a.id, a.status))
            .collect();
        assert_eq!(before, after, "agent statuses untouched");
        assert!(p.inbox.unread("a2").unwrap().is_empty(), "no resume queued");
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(crate::link::runtime_file(dir.path())).unwrap(),
        )
        .unwrap();
        assert_eq!(v["session"], "default");
        assert_eq!(v["workspace"], "w1");
        assert_eq!(v["socket"], "/nowhere");
        // A retry still finds the team.
        assert!(
            super::plan(&p, "scratch", &fake("default", Target::Running))
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn a_failed_up_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let p = project(dir.path(), "default");
        let rt = Fake {
            up_code: 3,
            ..fake("default", Target::Running)
        };
        let a = MoveArgs {
            target: "scratch".into(),
            yes: true,
            ..Default::default()
        };
        assert_eq!(move_with(&p, a, true, &rt).unwrap(), 3);
    }
}
