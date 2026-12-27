//! Agents left on a replaced `jonggrang` binary.
//!
//! A reinstall (and a session upgrade, which keeps panes) swaps the binary
//! under every agent's long-lived `jonggrang mcp`: it keeps running the old
//! code, and its `task_done` is refused. Hooks and pi's tools start a new
//! process per call, so the MCP server is the only stale part.
//!
//! Each `jonggrang mcp` records the binary it runs as ([`record`]: path and
//! a stamp of the file). The board compares that with the file at the path
//! now ([`tick`]): when they differ the agent is stale. Unless the team
//! file says `auto_restart_stale: false`, an idle stale worker or reviewer
//! (no task in hand, its pane ready) is stopped and restarted on the new
//! binary (same id, name, harness, model, placement), once per upgrade,
//! and the lead is told. A busy one waits until its task leaves its hands
//! (done, approval, review). The lead is never restarted: it gets one
//! message saying how to reconnect its own server.
use crate::engine::{Engine, JONGGRANG};
use crate::project::Project;
use crate::team::Team;
use jg_proto::{AgentInfo, Inbox, Ledger, Role};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// `meta` key: the binary an agent's MCP server runs, `{"path", "stamp"}`.
pub fn exe_key(agent: &str) -> String {
    format!("exe.{agent}")
}

/// `meta` key: the binary stamp an agent was last restarted (or, for the
/// lead, told) for, so it happens once per upgrade.
fn done_key(agent: &str) -> String {
    format!("exe.handled.{agent}")
}

/// What identifies the file at `p`; a reinstall changes it.
pub fn stamp(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (m.dev(), m.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0u64, 0u64);
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some(format!("{dev}:{ino}:{mtime}:{}", m.len()))
}

/// The usable path of a possibly replaced executable: Linux reports the
/// running one as "/…/jonggrang (deleted)" once the file was swapped.
fn live_exe(p: &Path) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => PathBuf::from(s),
        None => p.to_path_buf(),
    }
}

/// The `jonggrang` binary at its installed path (`$JONGGRANG_BIN` wins).
fn installed_exe() -> PathBuf {
    std::env::var_os("JONGGRANG_BIN")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().map(|p| live_exe(&p)))
        .unwrap_or_else(|| PathBuf::from("jonggrang"))
}

/// Record that `agent`'s MCP server runs the binary at `exe` (now).
pub fn record_at(p: &Project, agent: &str, exe: &Path) {
    let Some(s) = stamp(exe) else { return };
    let v = json!({"path": exe, "stamp": s});
    let _ = p.ledger.set_meta(&exe_key(agent), &v.to_string());
}

/// Called by `jonggrang mcp` at startup for its agent (an id, name or alias).
pub fn record(p: &Project, agent: Option<&str>) {
    let Some(id) = agent.and_then(|a| p.ledger.get_agent(a).ok()).map(|a| a.id) else {
        return;
    };
    if let Ok(exe) = std::env::current_exe() {
        record_at(p, &id, &live_exe(&exe));
    }
}

/// The stamp of the binary now installed where `agent`'s server came
/// from, when that differs from the one it runs: the agent is stale.
pub fn stale(p: &Project, agent: &str) -> Option<String> {
    let raw = p.ledger.get_meta(&exe_key(agent)).ok()??;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let path = PathBuf::from(v["path"].as_str()?);
    // A missing file is an install half done: the next round decides.
    let now = stamp(&path)?;
    (v["stamp"].as_str()? != now).then_some(now)
}

/// Restarts an agent on the installed binary (tests use a fake).
pub trait Restarter {
    /// Stop `id` and restart it (same id, name, harness, model, tab).
    fn restart(&self, id: &str) -> anyhow::Result<()>;
    /// Park `id` on the hidden tab again.
    fn hide(&self, id: &str) -> anyhow::Result<()>;
    /// Apply the team file's change for `id` (queued by `team apply` while
    /// it was busy).
    fn apply_config(&self, _id: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// The installed `jonggrang` binary, run as `agent stop` + `agent restart`.
struct Cli {
    exe: PathBuf,
    root: PathBuf,
}

impl Cli {
    fn run(&self, args: &[&str]) -> anyhow::Result<()> {
        let out = Command::new(&self.exe)
            .arg("--root")
            .arg(&self.root)
            .arg("--json")
            .args(args)
            .output()?;
        if !out.status.success() {
            anyhow::bail!(
                "jonggrang {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(())
    }
}

impl Restarter for Cli {
    fn restart(&self, id: &str) -> anyhow::Result<()> {
        self.run(&["agent", "stop", id])?;
        self.run(&["agent", "restart", id])
    }

    fn hide(&self, id: &str) -> anyhow::Result<()> {
        self.run(&["agent", "hide", id])
    }

    fn apply_config(&self, id: &str) -> anyhow::Result<()> {
        self.run(&["team", "apply", "--only", id])
    }
}

/// The installed binary as a [`Restarter`] (`agent stop` + `agent restart`).
pub fn installed_restarter(p: &Project) -> Box<dyn Restarter> {
    Box::new(Cli {
        exe: installed_exe(),
        root: p.root.clone(),
    })
}

/// Agents with a queued `team apply` change that may take it now: idle
/// (no task, not working) and their pane ready. Pure, for the board round.
pub fn due_config_changes(
    pending: &[String],
    agents: &[AgentInfo],
    has_task: impl Fn(&str) -> bool,
    live: &HashMap<String, String>,
) -> Vec<String> {
    pending
        .iter()
        .filter(|id| {
            agents
                .iter()
                .any(|a| &a.id == *id && a.status != "gone" && a.pane_id.is_some())
                && !has_task(id)
                && live
                    .get(*id)
                    .is_some_and(|s| jg_runtime::is_ready_status(s))
        })
        .cloned()
        .collect()
}

/// Apply the `team apply` changes that waited for their agent to be idle.
fn apply_config_changes(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
    actor: &dyn Restarter,
) -> anyhow::Result<()> {
    let prefix = crate::team::apply::PENDING_PREFIX;
    let pending: Vec<String> = p
        .ledger
        .meta_keys(prefix)?
        .into_iter()
        .filter_map(|k| k.strip_prefix(prefix).map(str::to_string))
        .collect();
    if pending.is_empty() {
        return Ok(());
    }
    let has_task = |id: &str| p.ledger.current_task(id).ok().flatten().is_some();
    for id in due_config_changes(&pending, agents, has_task, live) {
        // Once, whatever happens: a failure is reported, not retried.
        p.ledger.take_meta(&crate::team::apply::pending_key(&id))?;
        let name = agents
            .iter()
            .find(|a| a.id == id)
            .map_or(id.clone(), |a| a.name.clone());
        match actor.apply_config(&id) {
            Ok(()) => eng.note(format!("{name} restarted with its new team-file spec")),
            Err(e) => eng.note(format!("applying the team file to {name} failed: {e:#}")),
        }
    }
    Ok(())
}

/// Restart the agents an attached user's new set of local MCP servers
/// marked (`jonggrang mcp-forward register`, docs/local-mcp.md) once they
/// are idle: MCP servers load only at start. Busy ones wait.
fn apply_local_mcp_changes(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
    actor: &dyn Restarter,
) -> anyhow::Result<()> {
    let prefix = crate::localmcp::forward::RESTART_PREFIX;
    let marked: Vec<String> = p
        .ledger
        .meta_keys(prefix)?
        .into_iter()
        .filter_map(|k| k.strip_prefix(prefix).map(str::to_string))
        .collect();
    if marked.is_empty() {
        return Ok(());
    }
    let has_task = |id: &str| p.ledger.current_task(id).ok().flatten().is_some();
    let hidden: HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    for id in due_config_changes(&marked, agents, has_task, live) {
        p.ledger.take_meta(&format!("{prefix}{id}"))?;
        let name = agents
            .iter()
            .find(|a| a.id == id)
            .map_or(id.clone(), |a| a.name.clone());
        match actor.restart(&id) {
            Ok(()) => {
                if hidden.contains(&id) {
                    let _ = actor.hide(&id);
                }
                eng.note(format!("{name} restarted onto the new local MCP servers"));
            }
            Err(e) => eng.note(format!(
                "restart {name} onto the new local MCP servers failed: {e:#}"
            )),
        }
    }
    // Marks for agents that are gone are dropped.
    for id in marked {
        if !agents.iter().any(|a| a.id == id && a.status != "gone") {
            p.ledger.take_meta(&format!("{prefix}{id}"))?;
        }
    }
    Ok(())
}

/// Kept across rounds: agents already noted as waiting for their task.
#[derive(Default)]
pub struct State {
    deferred: HashSet<String>,
}

/// One board round (after the deliveries: `live` is candi's status per
/// agent id, as the round left it).
pub fn tick(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
) -> anyhow::Result<()> {
    let cli = Cli {
        exe: installed_exe(),
        root: p.root.clone(),
    };
    tick_with(p, agents, live, eng, &cli)
}

/// [`tick`] with the [`Restarter`] given.
pub fn tick_with(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
    actor: &dyn Restarter,
) -> anyhow::Result<()> {
    let Ok(team) = Team::load_or_default(&p.root) else {
        return Ok(()); // autoscale already reports a broken team file
    };
    apply_config_changes(p, agents, live, eng, actor)?;
    apply_local_mcp_changes(p, agents, live, eng, actor)?;
    if !team.auto_restart_stale {
        eng.restale = State::default();
        return Ok(());
    }
    let hidden: HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let lead = agents
        .iter()
        .find(|a| a.role == Role::Lead && a.status != "gone");
    for a in agents
        .iter()
        .filter(|a| a.status != "gone" && a.pane_id.is_some())
    {
        let Some(now) = stale(p, &a.id) else {
            eng.restale.deferred.remove(&a.id);
            continue;
        };
        if p.ledger.get_meta(&done_key(&a.id))?.as_deref() == Some(now.as_str()) {
            continue;
        }
        if a.role == Role::Lead {
            p.ledger.set_meta(&done_key(&a.id), &now)?;
            p.inbox.send(
                JONGGRANG,
                &a.id,
                "[jonggrang] jonggrang was upgraded; your own MCP server still runs the old \
                 binary (its task_done is refused if the installed binary is older). Reconnect it: in Claude Code run /mcp and \
                 reconnect jonggrang (other harnesses: restart your session).",
            )?;
            eng.note(format!(
                "{} told to reconnect its MCP server (old binary)",
                a.name
            ));
            continue;
        }
        let busy = p.ledger.current_task(&a.id)?;
        let ready = live
            .get(&a.id)
            .is_some_and(|s| jg_runtime::is_ready_status(s));
        if busy.is_some() || !ready {
            if eng.restale.deferred.insert(a.id.clone()) {
                let why = match &busy {
                    Some(t) => format!("after its task {}", t.id),
                    None => "once it is idle".to_string(),
                };
                eng.note(format!("{} runs the old binary: restart {why}", a.name));
            }
            continue;
        }
        // Once per upgrade, whatever happens next.
        p.ledger.set_meta(&done_key(&a.id), &now)?;
        eng.restale.deferred.remove(&a.id);
        match actor.restart(&a.id) {
            Ok(()) => {
                if hidden.contains(&a.id) {
                    let _ = actor.hide(&a.id);
                }
                let _ = p.ledger.emit(
                    "agent.stale_restarted",
                    None,
                    Some(&a.id),
                    json!({"name": a.name}),
                );
                let text = format!("{} restarted on the new binary", a.name);
                if let Some(l) = lead {
                    p.inbox.send(JONGGRANG, &l.id, &text)?;
                }
                eng.note(text);
            }
            Err(e) => eng.note(format!(
                "restart {} on the new binary failed: {e:#}",
                a.name
            )),
        }
    }
    Ok(())
}

/// The board's own binary: `jonggrang board` and `jonggrang watch` run for
/// days, so a reinstall leaves them on the old code (orchestrator fixes
/// never take effect). They check between rounds with [`SelfWatch::check`]
/// and re-exec the installed binary ([`reexec`]) with the same argv, cwd
/// and env, so the board pane keeps its place.
///
/// What is watched is the path this process was started from ([`self_path`]:
/// argv[0], looked up in `PATH` when it has no directory, symlinks kept so
/// a Homebrew upgrade that repoints `bin/jonggrang` counts), never
/// `$JONGGRANG_BIN`. It is compared with the file the process really runs
/// ([`running_stamp`]: on Linux `/proc/self/exe`, which still stats the old
/// inode after the installer's rename).
pub struct SelfWatch {
    path: PathBuf,
    /// Stamp of the file this process runs; `None` when unknown (then any
    /// file at `path` counts as a new build).
    start: Option<String>,
    /// The stamp a re-exec was last attempted for: once per new build
    /// (plus [`EXEC_RETRIES`] retries after a failed exec).
    tried: Option<String>,
    /// Failed execs for `tried`, and when the last one failed.
    failed: u32,
    failed_at: Option<std::time::Instant>,
    /// Why the board still runs the old build, for its header.
    pub notice: Option<String>,
}

/// What the board does after a round.
#[derive(Debug, PartialEq, Eq)]
pub enum SelfStep {
    /// Still on the installed build (or an install is half done).
    Fine,
    /// Restore the terminal and call [`reexec`].
    Reexec,
    /// Stay on the old build; [`SelfWatch::notice`] says why.
    Notice,
}

/// Header notice when the board stays on the old build.
pub const SELF_NOTICE: &str = "jonggrang was updated — press R to restart the board";

/// Env var a re-exec'd board finds at startup, to log that it restarted.
pub const REEXEC_ENV: &str = "JG_BOARD_REEXEC";

/// The line (and event) logged by a board that re-exec'd itself.
pub const REEXEC_NOTE: &str = "board restarted on the new jonggrang build";

/// A failed exec of a new build is retried this many times…
pub const EXEC_RETRIES: u32 = 3;
/// …this long apart (an install racing the exec, a full process table).
pub const EXEC_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

/// The path this process was started from: argv[0] made absolute (looked
/// up in `PATH` when it has no `/`), when it is the file this process runs;
/// else `current_exe` without Linux's " (deleted)".
pub fn self_path() -> PathBuf {
    let running = running_stamp();
    let argv0 = std::env::args_os().next().map(PathBuf::from);
    let cwd = std::env::current_dir().ok();
    let path = std::env::var_os("PATH");
    if let Some(p) = argv0.and_then(|a| resolve_argv0(&a, cwd.as_deref(), path.as_deref())) {
        if running.is_none() || stamp(&p) == running {
            return p;
        }
    }
    std::env::current_exe()
        .ok()
        .map(|p| live_exe(&p))
        .unwrap_or_else(|| PathBuf::from("jonggrang"))
}

/// argv[0] as a path: absolute against `cwd` when it has a `/`, else the
/// first executable file of that name in `path`.
pub fn resolve_argv0(
    a: &Path,
    cwd: Option<&Path>,
    path: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if a.as_os_str().is_empty() {
        return None;
    }
    if a.components().count() > 1 || a.is_absolute() {
        return Some(if a.is_absolute() {
            a.to_path_buf()
        } else {
            cwd?.join(a)
        });
    }
    std::env::split_paths(path?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(a))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.is_file() && m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    m.is_file()
}

/// Stamp of the file this process runs. Linux: `/proc/self/exe`, which
/// stats the running inode even once the installer renamed a new file over
/// it. Elsewhere: `current_exe` now, so call it at startup.
pub fn running_stamp() -> Option<String> {
    #[cfg(target_os = "linux")]
    if let Some(s) = stamp(Path::new("/proc/self/exe")) {
        return Some(s);
    }
    let exe = std::env::current_exe().ok()?;
    if exe.to_str().is_some_and(|s| s.ends_with(" (deleted)")) {
        return None;
    }
    stamp(&exe)
}

impl SelfWatch {
    /// For this process: the path it was started from, and the file it runs.
    pub fn new() -> Self {
        Self::at(self_path(), running_stamp())
    }

    /// Watch `path`, whose stamp at startup was `start`.
    pub fn at(path: PathBuf, start: Option<String>) -> Self {
        SelfWatch {
            path,
            start,
            tried: None,
            failed: 0,
            failed_at: None,
            notice: None,
        }
    }

    /// The installed binary to re-exec.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Between rounds: has the binary been replaced, and what to do.
    /// `enabled` is the team file's `auto_restart_stale`.
    pub fn check(&mut self, enabled: bool) -> SelfStep {
        // A missing file is an install half done: the next round decides.
        let Some(now) = stamp(&self.path) else {
            return SelfStep::Fine;
        };
        if self.start.as_deref() == Some(now.as_str()) {
            self.notice = None;
            return SelfStep::Fine;
        }
        if enabled {
            if self.tried.as_deref() != Some(now.as_str()) {
                self.tried = Some(now);
                self.failed = 0;
                self.failed_at = None;
                return SelfStep::Reexec;
            }
            // Same build, and its exec failed: retry a few times, spaced.
            let due = self
                .failed_at
                .is_some_and(|t| t.elapsed() >= EXEC_RETRY_AFTER);
            if due && self.failed <= EXEC_RETRIES {
                self.failed_at = None;
                return SelfStep::Reexec;
            }
        }
        if self.notice.is_none() {
            self.notice = Some(SELF_NOTICE.to_string());
        }
        SelfStep::Notice
    }

    /// `R` on the board: re-exec now, whatever was tried before.
    pub fn force(&mut self) -> SelfStep {
        self.tried = stamp(&self.path);
        self.failed = 0;
        self.failed_at = None;
        SelfStep::Reexec
    }

    /// [`reexec`] returned: keep running on the old build and say so.
    pub fn exec_failed(&mut self, e: &std::io::Error) {
        self.failed += 1;
        self.failed_at = Some(std::time::Instant::now());
        self.notice = Some(format!("{SELF_NOTICE} (restart failed: {e})"));
    }

    /// Tests: pretend the last failed exec was `ago` ago.
    #[cfg(test)]
    pub fn failed_ago(&mut self, ago: std::time::Duration) {
        self.failed_at = std::time::Instant::now().checked_sub(ago);
    }
}

impl Default for SelfWatch {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether the team file allows restarting on a new build (default yes).
pub fn self_enabled(root: &Path) -> bool {
    Team::load_or_default(root).map_or(true, |t| t.auto_restart_stale)
}

/// Replace this process with `exe`, same argv, cwd and env (plus
/// [`REEXEC_ENV`]). Returns only on failure.
#[cfg(unix)]
pub fn reexec(exe: &Path) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut args = std::env::args_os();
    let mut cmd = Command::new(exe);
    if let Some(a0) = args.next() {
        cmd.arg0(a0);
    }
    cmd.args(args).env(REEXEC_ENV, "1").exec()
}

#[cfg(not(unix))]
pub fn reexec(_exe: &Path) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, "re-exec needs unix")
}

/// At board startup: record what the board watches (event
/// `board.self_watch`: path and stamps, to tell later why it did or did not
/// restart) and, if this process is a re-exec, log that once.
pub fn note_reexec(p: &Project, eng: &mut Engine) {
    let path = self_path();
    let _ = p.ledger.emit(
        "board.self_watch",
        None,
        None,
        json!({
            "path": path,
            "running": running_stamp(),
            "installed": stamp(&path),
            "version": env!("CARGO_PKG_VERSION"),
        }),
    );
    if std::env::var_os(REEXEC_ENV).is_none() {
        return;
    }
    // Commands the board spawns must not inherit it.
    std::env::remove_var(REEXEC_ENV);
    let _ = p.ledger.emit("board.reexec", None, None, json!({}));
    eng.note(REEXEC_NOTE.to_string());
}

#[cfg(test)]
mod tests;
