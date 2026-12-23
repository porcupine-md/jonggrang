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
    let lead = agents.iter().find(|a| a.role == Role::Lead && a.status != "gone");
    for a in agents.iter().filter(|a| a.status != "gone" && a.pane_id.is_some()) {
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
                 binary (its task_done is refused). Reconnect it: in Claude Code run /mcp and \
                 reconnect jonggrang (other harnesses: restart your session).",
            )?;
            eng.note(format!("{} told to reconnect its MCP server (old binary)", a.name));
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
            Err(e) => eng.note(format!("restart {} on the new binary failed: {e:#}", a.name)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
