//! The watchdog: find agents stuck on a task and recover them.
//!
//! An agent that holds a claimed or running task is stuck when:
//!
//! - its context is at `context_handoff` % or more ([`Reason::Context`]);
//! - it has been working for `stuck_minutes` with its tokens rising, but
//!   made no file edit, task call or message ([`Reason::Spinning`]);
//! - the same tool call failed [`REPEAT_FAILS`] times in a row with no
//!   progress between ([`Reason::Repeating`]). The hook records each failed
//!   call as a `tool.failed` event.
//!
//! What the board does, one step per round ([`tick`]):
//!
//! 1. The agent is nudged with the reason. Event `agent.stuck`.
//! 2. Still stuck `stuck_minutes / 2` later, or at once when its context is
//!    at [`CONTEXT_NOW`] or more: with no uncommitted edits in its task's
//!    files, the task goes back to the queue and the agent is restarted
//!    fresh. With edits, the agent is asked to `task_handoff` with a note.
//! 3. Still holding the task `stuck_minutes / 2` after that: the lead is
//!    told, with the commands that restart the agent. Edits are never
//!    discarded.
//!
//! The board row shows `stuck: <reason>` while the record ([`stuck_key`])
//! exists. Event `agent.recovered` when it ends.
//!
//! An agent that holds no task but handed its last one off, or a worker at
//! `context_handoff` % with no task, is restarted fresh at once
//! ([`fresh_due`], event `agent.refreshed`): `next_task` refuses it a claim
//! until then (`jg_core::fresh`), so it cannot take back the task it just
//! gave up and sit stuck on it again. Each round stores `context_handoff`
//! for that check (`0` while the watchdog is off).
//!
//! Before any of that, at `context_checkpoint` % (default 60, 0 = off) the
//! agent is asked once per task to write a checkpoint note (`task_note`:
//! done so far, files touched, what is left, how to verify), so the next
//! holder can pick the task up ([`checkpoint`], `jg_core::task`).
use crate::engine::{Engine, JONGGRANG};
use crate::project::Project;
use crate::restale::Restarter;
use jg_proto::{AgentInfo, Event, Inbox, Ledger, Role, Task, TaskStatus};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::process::Command;

pub mod fresh;

/// The same failing call this many times in a row is a stuck agent.
pub const REPEAT_FAILS: u32 = 3;
/// Context at or above this skips the nudge's grace time.
pub const CONTEXT_NOW: f32 = 0.95;

fn default_stuck_minutes() -> u64 {
    15
}

fn default_context_handoff() -> u8 {
    90
}

fn default_context_checkpoint() -> u8 {
    60
}

fn yes() -> bool {
    true
}

fn default_disk_prune_percent() -> u8 {
    85
}

fn default_disk_prune_older_than() -> String {
    "2h".into()
}

/// The `watchdog:` block of `jonggrang.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Minutes of work without progress before an agent is stuck; the
    /// next step comes half this later.
    #[serde(default = "default_stuck_minutes")]
    pub stuck_minutes: u64,
    /// Context use (percent) at which an agent is stuck.
    #[serde(default = "default_context_handoff")]
    pub context_handoff: u8,
    /// Context use (percent) at which an agent holding a task is asked,
    /// once per task, for a checkpoint note (`task_note`). 0 = off.
    #[serde(default = "default_context_checkpoint")]
    pub context_checkpoint: u8,
    /// Disk use (percent) at which the board prunes the cargo target dir
    /// by itself, as `jonggrang clean --older-than <disk_prune_older_than>`
    /// (`crate::clean::auto_tick`). 0 = off. Independent of `enabled`.
    #[serde(default = "default_disk_prune_percent")]
    pub disk_prune_percent: u8,
    /// Age of the units the automatic prune removes (e.g. 2h, 1d).
    #[serde(default = "default_disk_prune_older_than")]
    pub disk_prune_older_than: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            stuck_minutes: default_stuck_minutes(),
            context_handoff: default_context_handoff(),
            context_checkpoint: default_context_checkpoint(),
            disk_prune_percent: default_disk_prune_percent(),
            disk_prune_older_than: default_disk_prune_older_than(),
        }
    }
}

impl Config {
    pub fn is_default(&self) -> bool {
        *self == Config::default()
    }

    /// Check the values; `src` is the team file, for line numbers.
    pub fn validate(&self, src: &str) -> anyhow::Result<()> {
        let err = |field: &str, msg: &str| -> anyhow::Error {
            let file = crate::team::TEAM_FILE;
            match crate::team::key_line(src, "watchdog", field) {
                Some(n) => anyhow::anyhow!("{file} line {n}: watchdog.{field}: {msg}"),
                None => anyhow::anyhow!("{file}: watchdog.{field}: {msg}"),
            }
        };
        if self.stuck_minutes < 1 {
            return Err(err("stuck_minutes", "must be at least 1"));
        }
        if !(1..=100).contains(&self.context_handoff) {
            return Err(err("context_handoff", "must be a percent from 1 to 100"));
        }
        if self.context_checkpoint > 100 {
            return Err(err(
                "context_checkpoint",
                "must be a percent from 1 to 100, or 0 for off",
            ));
        }
        if self.disk_prune_percent > 100 {
            return Err(err(
                "disk_prune_percent",
                "must be a percent from 1 to 100, or 0 for off",
            ));
        }
        if crate::clean::parse_age(&self.disk_prune_older_than).is_err() {
            return Err(err(
                "disk_prune_older_than",
                "must be an age such as 2h, 1d or 1w",
            ));
        }
        Ok(())
    }

    fn stuck_secs(&self) -> i64 {
        self.stuck_minutes as i64 * 60
    }

    /// The grace time between steps: half of `stuck_minutes`.
    fn step_secs(&self) -> i64 {
        (self.stuck_secs() / 2).max(30)
    }

    fn context_frac(&self) -> f32 {
        f32::from(self.context_handoff) / 100.0
    }
}

/// Why an agent is stuck.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    /// Context use, 0..=1.
    Context(f32),
    /// Working with rising tokens and no progress, for this many minutes.
    Spinning(i64),
    /// The same failing call (its signature), this many times.
    Repeating(String, u32),
}

impl Reason {
    /// Short text for the board row and events.
    pub fn text(&self) -> String {
        match self {
            Reason::Context(c) => format!("context {:.0}%", c * 100.0),
            Reason::Spinning(m) => format!("no progress for {m}m"),
            Reason::Repeating(sig, n) => {
                let sig: String = sig.chars().take(60).collect();
                format!("same call failed {n}x ({sig})")
            }
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Reason::Context(_) => "context",
            Reason::Spinning(_) => "spinning",
            Reason::Repeating(..) => "repeating",
        }
    }

    /// What the nudge asks the agent to do.
    fn advice(&self) -> &'static str {
        match self {
            Reason::Context(_) => {
                "Finish now, or call task_handoff with a note on what is done and what is left."
            }
            Reason::Spinning(_) => {
                "Make an edit, or call task_block (missing info) or task_handoff (cannot finish)."
            }
            Reason::Repeating(..) => {
                "Stop repeating it. Try another way, or call task_block with what you need."
            }
        }
    }
}

/// One look at an agent, taken each board round.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub at: i64,
    /// The task it holds.
    pub task: String,
    /// candi (or its last heartbeat) says it is working.
    pub working: bool,
    /// Its tokens, all tasks summed.
    pub tokens: u64,
    /// Changes whenever it makes progress: an edit, a task call, a message.
    pub progress: String,
}

/// Progress tracking for one agent across rounds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    task: String,
    progress: String,
    /// Start of the current stretch of work without progress.
    since: i64,
    tokens_since: u64,
    tokens: u64,
    working: bool,
    /// The last failed call and how many times in a row it failed.
    fail_sig: Option<String>,
    fails: u32,
}

impl Track {
    /// Take a new sample. Progress, a new task or a pause in work starts
    /// a new stretch. Progress or a new task also clears the failures.
    pub fn observe(&mut self, s: &Sample) {
        let moved = s.task != self.task || s.progress != self.progress;
        if moved {
            self.fail_sig = None;
            self.fails = 0;
        }
        if moved || !s.working || !self.working {
            self.since = s.at;
            self.tokens_since = s.tokens;
        }
        self.task = s.task.clone();
        self.progress = s.progress.clone();
        self.tokens = s.tokens;
        self.working = s.working;
    }

    /// A `tool.failed` event for this agent.
    pub fn failed(&mut self, sig: &str) {
        if self.fail_sig.as_deref() == Some(sig) {
            self.fails += 1;
        } else {
            self.fail_sig = Some(sig.to_string());
            self.fails = 1;
        }
    }

    /// Progress seen in the event stream (a task call, a message).
    pub fn progressed(&mut self, at: i64) {
        self.fail_sig = None;
        self.fails = 0;
        self.since = at;
        self.tokens_since = self.tokens;
    }
}

/// Is the agent stuck, and why? Pure. `context` is its context use.
pub fn detect(cfg: &Config, context: Option<f32>, t: &Track, now: i64) -> Option<Reason> {
    if let Some(c) = context.filter(|c| *c >= cfg.context_frac()) {
        return Some(Reason::Context(c));
    }
    if t.fails >= REPEAT_FAILS {
        return Some(Reason::Repeating(
            t.fail_sig.clone().unwrap_or_default(),
            t.fails,
        ));
    }
    let quiet = now - t.since;
    if t.working && quiet >= cfg.stuck_secs() && t.tokens > t.tokens_since {
        return Some(Reason::Spinning(quiet / 60));
    }
    None
}

/// Events by an agent that count as progress.
fn is_progress(kind: &str) -> bool {
    kind.starts_with("task.")
        || kind.starts_with("review.")
        || kind.starts_with("lease.")
        || matches!(kind, "link.sent" | "memory.added")
}

/// The step an agent's recovery reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Nudged,
    HandoffAsked,
    LeadTold,
}

/// A stuck agent, kept in the ledger's meta under [`stuck_key`] so the
/// board, `watch` and a restarted board agree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub reason: String,
    pub kind: String,
    pub task: String,
    /// When it was found stuck.
    pub since: i64,
    pub stage: Stage,
    /// When the stage was reached.
    pub at: i64,
}

/// `meta` key of a stuck agent's [`Record`].
pub fn stuck_key(agent: &str) -> String {
    format!("watchdog.stuck.{agent}")
}

fn load(p: &Project, agent: &str) -> Option<Record> {
    let raw = p.ledger.get_meta(&stuck_key(agent)).ok()??;
    serde_json::from_str(&raw).ok()
}

fn save(p: &Project, agent: &str, r: &Record) -> anyhow::Result<()> {
    p.ledger
        .set_meta(&stuck_key(agent), &serde_json::to_string(r)?)?;
    Ok(())
}

/// Stuck agents by id: the reason the board shows.
pub fn stuck_reasons(l: &jg_core::SqliteLedger) -> HashMap<String, String> {
    let prefix = stuck_key("");
    let mut m = HashMap::new();
    for k in l.meta_keys(&prefix).unwrap_or_default() {
        let Some(id) = k.strip_prefix(&prefix) else {
            continue;
        };
        let Some(r) = l
            .get_meta(&k)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Record>(&raw).ok())
        else {
            continue;
        };
        m.insert(id.to_string(), r.reason);
    }
    m
}

/// Kept across rounds.
#[derive(Default)]
pub struct State {
    tracks: HashMap<String, Track>,
    /// Last event seq read; `None` before the first round.
    seen: Option<i64>,
}

/// Uncommitted changes (git status) in task `t`'s files: those it touched
/// and any under its leased paths. When git cannot tell, say yes: edits
/// are never discarded on a guess.
pub fn has_edits(p: &Project, t: &Task) -> bool {
    let touched: HashSet<String> = match p.ledger.touched(&t.id) {
        Ok(v) => v.into_iter().map(|x| x.path).collect(),
        Err(_) => return true,
    };
    let out = Command::new("git")
        .args(["status", "--porcelain", "-z", "--untracked-files=all"])
        .current_dir(&p.root)
        .output();
    let Some(out) = out.ok().filter(|o| o.status.success()) else {
        return true;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut entries = text.split('\0');
    while let Some(e) = entries.next() {
        if e.len() < 4 {
            continue;
        }
        let (code, path) = e.split_at(3);
        // A rename's entry is followed by its source path.
        if code.starts_with('R') || code.starts_with('C') {
            entries.next();
        }
        let path = path.trim_end_matches('/');
        if touched.contains(path) || t.paths.iter().any(|g| jg_core::glob::matches(g, path)) {
            return true;
        }
    }
    false
}

/// One board round.
pub fn tick(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
) -> anyhow::Result<()> {
    let actor = crate::restale::installed_restarter(p);
    tick_with(p, agents, live, eng, actor.as_ref(), crate::style::now())
}

/// [`tick`] with the [`Restarter`] and the time given.
pub fn tick_with(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
    actor: &dyn Restarter,
    now: i64,
) -> anyhow::Result<()> {
    let Ok(team) = crate::team::Team::load_or_default(&p.root) else {
        return Ok(()); // autoscale already reports a broken team file
    };
    let cfg = team.watchdog;
    let mut st = std::mem::take(&mut eng.watchdog);
    let r = round(p, agents, live, eng, &mut st, actor, &cfg, now);
    eng.watchdog = st;
    r
}

#[allow(clippy::too_many_arguments)]
fn round(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    eng: &mut Engine,
    st: &mut State,
    actor: &dyn Restarter,
    cfg: &Config,
    now: i64,
) -> anyhow::Result<()> {
    if !cfg.enabled {
        // Turned off: drop what is shown, quietly.
        for a in agents {
            let _ = p.ledger.take_meta(&stuck_key(&a.id));
        }
        // Nothing would restart a refused agent: no claim guard either.
        let _ = p.ledger.set_context_limit(0);
        *st = State::default();
        return Ok(());
    }
    // `next_task` refuses a claim at this limit (jg_core::fresh).
    let _ = p.ledger.set_context_limit(cfg.context_handoff);
    let tokens = crate::board::usage_by_agent(&p.ledger.usage_totals().unwrap_or_default());
    let events = read_events(p, st, now, cfg)?;
    let lead = agents
        .iter()
        .find(|a| a.role == Role::Lead && a.status != "gone")
        .map(|a| a.id.clone());
    for a in agents.iter().filter(|a| a.status != "gone") {
        let task = p
            .ledger
            .current_task(&a.id)?
            .filter(|t| matches!(t.status, TaskStatus::Claimed | TaskStatus::Running));
        let rec = load(p, &a.id);
        let Some(task) = task else {
            st.tracks.remove(&a.id);
            if let Some(why) = fresh_due(p, cfg, a, now)? {
                restart_fresh(p, eng, actor, a, rec.as_ref(), &why, lead.as_deref(), now)?;
            } else if let Some(r) = rec {
                recovered(p, eng, a, &r, "no task in hand")?;
            }
            continue;
        };
        let working = match live.get(&a.id) {
            Some(s) => s == "working",
            None => a.status == "working",
        };
        let sample = Sample {
            at: now,
            task: task.id.clone(),
            working,
            tokens: tokens.get(&a.id).map_or(0, |u| u.tokens()),
            progress: progress_mark(p, &task),
        };
        checkpoint(p, eng, cfg, a, &task)?;
        let track = st.tracks.entry(a.id.clone()).or_default();
        track.observe(&sample);
        for e in events.iter().filter(|e| by(e, a)) {
            if e.kind == "tool.failed" {
                if let Some(sig) = e.data["sig"].as_str() {
                    track.failed(sig);
                }
            } else if is_progress(&e.kind) {
                track.progressed(e.at);
            }
        }
        let reason = detect(cfg, a.context_used, track, now);
        match (rec, reason) {
            (None, None) => {}
            (Some(r), None) => recovered(p, eng, a, &r, "making progress again")?,
            (Some(r), Some(why)) if r.task == task.id => {
                step(p, eng, actor, cfg, a, &task, r, &why, lead.as_deref(), now)?;
            }
            (old, Some(why)) => {
                if let Some(r) = old {
                    recovered(p, eng, a, &r, "on a new task")?;
                }
                let r = Record {
                    reason: why.text(),
                    kind: why.kind().into(),
                    task: task.id.clone(),
                    since: now,
                    stage: Stage::Nudged,
                    at: now,
                };
                save(p, &a.id, &r)?;
                let _ = p.ledger.emit(
                    "agent.stuck",
                    Some(&task.id),
                    Some(&a.id),
                    json!({"reason": r.reason, "kind": r.kind}),
                );
                eng.note(format!(
                    "{} looks stuck on {}: {}",
                    a.name, task.id, r.reason
                ));
                if matches!(why, Reason::Context(c) if c >= CONTEXT_NOW) {
                    step(p, eng, actor, cfg, a, &task, r, &why, lead.as_deref(), now)?;
                } else {
                    p.inbox.send(
                        JONGGRANG,
                        &a.id,
                        &format!(
                            "[jonggrang] watchdog: you look stuck on {} ({}). {}",
                            task.id,
                            r.reason,
                            why.advice()
                        ),
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// Ask `a` once per task for a checkpoint note when its context is at
/// `context_checkpoint` % or more (and below `context_handoff`, where the
/// stuck steps take over). Event `task.checkpoint_asked`.
fn checkpoint(
    p: &Project,
    eng: &mut Engine,
    cfg: &Config,
    a: &AgentInfo,
    task: &Task,
) -> anyhow::Result<()> {
    let Some(c) = a.context_used else {
        return Ok(());
    };
    if !should_checkpoint(cfg, c) {
        return Ok(());
    }
    let pct = (c * 100.0).round().clamp(0.0, 100.0) as u8;
    if !p.ledger.ask_checkpoint(&task.id, &a.id, pct)? {
        return Ok(());
    }
    p.inbox
        .send(JONGGRANG, &a.id, &checkpoint_text(&task.id, pct))?;
    eng.note(format!(
        "{} asked for a checkpoint note on {} (context {pct}%)",
        a.name, task.id
    ));
    Ok(())
}

/// Is context use `c` (0..=1) in the checkpoint band? Pure.
pub fn should_checkpoint(cfg: &Config, c: f32) -> bool {
    cfg.context_checkpoint > 0
        && c >= f32::from(cfg.context_checkpoint) / 100.0
        && c < cfg.context_frac()
}

/// The board's checkpoint request.
pub fn checkpoint_text(task: &str, pct: u8) -> String {
    format!(
        "[jonggrang] checkpoint: your context is at {pct}% on {task}. Call task_note now with a \
         short checkpoint: what is done, the files touched, what is left, how to verify. Then \
         keep working. Whoever holds {task} next sees it (task_next, task_get), and \
         task_handoff without a note reuses it."
    )
}

/// The next recovery step for a stuck agent, when its time has come.
#[allow(clippy::too_many_arguments)]
fn step(
    p: &Project,
    eng: &mut Engine,
    actor: &dyn Restarter,
    cfg: &Config,
    a: &AgentInfo,
    task: &Task,
    mut r: Record,
    why: &Reason,
    lead: Option<&str>,
    now: i64,
) -> anyhow::Result<()> {
    r.reason = why.text();
    r.kind = why.kind().into();
    let urgent = matches!(why, Reason::Context(c) if *c >= CONTEXT_NOW);
    let due = now - r.at >= cfg.step_secs();
    let tell_lead = |text: &str| -> anyhow::Result<()> {
        if let Some(l) = lead.filter(|l| *l != a.id) {
            p.inbox
                .send(JONGGRANG, l, &format!("[jonggrang] watchdog: {text}"))?;
        }
        Ok(())
    };
    match r.stage {
        Stage::Nudged if due || urgent => {
            if has_edits(p, task) {
                p.inbox.send(
                    JONGGRANG,
                    &a.id,
                    &format!(
                        "[jonggrang] watchdog: you are still stuck on {} ({}). Call task_handoff \
                         now with a note: what is done, what is left, what failed (omit the note \
                         to reuse your checkpoint note from task_note). Your edits stay.",
                        task.id, r.reason
                    ),
                )?;
                eng.note(format!("{} asked to hand off {}", a.name, task.id));
                r.stage = Stage::HandoffAsked;
                r.at = now;
                save(p, &a.id, &r)?;
            } else {
                requeue_and_restart(p, eng, actor, a, task, &r, &tell_lead)?;
            }
        }
        Stage::HandoffAsked if due => {
            let text = format!(
                "{} is stuck on {} ({}) and did not hand it off. Its edits are kept in the tree. \
                 To restart it: `jonggrang agent stop {}`, then `jonggrang agent restart {}`.",
                a.name, task.id, r.reason, a.name, a.name
            );
            tell_lead(&text)?;
            eng.note(format!("lead told: {} stuck on {}", a.name, task.id));
            r.stage = Stage::LeadTold;
            r.at = now;
            save(p, &a.id, &r)?;
        }
        _ => save(p, &a.id, &r)?,
    }
    Ok(())
}

/// No edits to keep: put the task back and restart the agent fresh.
fn requeue_and_restart(
    p: &Project,
    eng: &mut Engine,
    actor: &dyn Restarter,
    a: &AgentInfo,
    task: &Task,
    r: &Record,
    tell_lead: &dyn Fn(&str) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let note = format!("watchdog: {} stuck ({})", a.name, r.reason);
    p.ledger
        .set_status(&task.id, TaskStatus::Queued, Some(&note))?;
    let _ = p.ledger.emit(
        "task.reclaimed",
        Some(&task.id),
        Some(&a.id),
        json!({"reason": note, "from": task.status.as_str()}),
    );
    let hidden = p
        .ledger
        .hidden_agents()
        .unwrap_or_default()
        .iter()
        .any(|(id, _)| *id == a.id);
    match actor.restart(&a.id) {
        Ok(()) => {
            if hidden {
                let _ = actor.hide(&a.id);
            }
            let _ = p.ledger.take_meta(&stuck_key(&a.id));
            let _ = p.ledger.emit(
                "agent.recovered",
                Some(&task.id),
                Some(&a.id),
                json!({"reason": r.reason, "how": "requeued and restarted"}),
            );
            let text = format!(
                "{} was stuck on {} ({}) with no edits: {} is back in the queue and {} restarted fresh.",
                a.name, task.id, r.reason, task.id, a.name
            );
            eng.note(text.clone());
            tell_lead(&text)?;
        }
        Err(e) => {
            let mut r = r.clone();
            r.stage = Stage::LeadTold;
            r.at = crate::style::now();
            save(p, &a.id, &r)?;
            let text = format!(
                "{} was stuck on {} ({}). {} is back in the queue, but restarting {} failed: {e:#}. \
                 Try `jonggrang agent stop {}`, then `jonggrang agent restart {}`.",
                a.name, task.id, r.reason, task.id, a.name, a.name, a.name
            );
            eng.note(text.clone());
            tell_lead(&text)?;
        }
    }
    Ok(())
}

/// `meta` key: when the board last restarted agent `id` fresh for
/// [`fresh_due`], so a failed (or not yet visible) restart is not repeated
/// every round.
pub fn fresh_key(agent: &str) -> String {
    format!("watchdog.fresh_at.{agent}")
}

/// Must `a`, which holds no task, be restarted fresh now? It handed its
/// task off (`jg_core::fresh` mark), or it is a worker at the context
/// limit: `next_task` refuses it either way. Not while it is starting, not
/// in any task (a waiting one included), and at most once per
/// `stuck_minutes / 2`.
fn fresh_due(p: &Project, cfg: &Config, a: &AgentInfo, now: i64) -> anyhow::Result<Option<String>> {
    if matches!(a.status.as_str(), "starting" | "gone") || p.ledger.current_task(&a.id)?.is_some() {
        return Ok(None);
    }
    let last = p
        .ledger
        .get_meta(&fresh_key(&a.id))?
        .and_then(|v| v.parse::<i64>().ok());
    if last.is_some_and(|t| now - t < cfg.step_secs()) {
        return Ok(None);
    }
    if let Some(why) = p.ledger.fresh_mark(&a.id)? {
        return Ok(Some(why));
    }
    Ok(match a.context_used {
        Some(c) if a.role == Role::Worker && c >= cfg.context_frac() => {
            Some(format!("context {:.0}% with no task", c * 100.0))
        }
        _ => None,
    })
}

/// Restart `a`, which holds no task, with a fresh session at once, so it
/// can claim again (instead of "recovered: no task in hand"). Event
/// `agent.refreshed`, and `agent.recovered` when it had a stuck record.
#[allow(clippy::too_many_arguments)]
fn restart_fresh(
    p: &Project,
    eng: &mut Engine,
    actor: &dyn Restarter,
    a: &AgentInfo,
    rec: Option<&Record>,
    why: &str,
    lead: Option<&str>,
    now: i64,
) -> anyhow::Result<()> {
    p.ledger.set_meta(&fresh_key(&a.id), &now.to_string())?;
    let hidden = p
        .ledger
        .hidden_agents()
        .unwrap_or_default()
        .iter()
        .any(|(id, _)| *id == a.id);
    match actor.restart(&a.id) {
        Ok(()) => {
            if hidden {
                let _ = actor.hide(&a.id);
            }
            let _ = p.ledger.clear_needs_fresh(&a.id);
            let _ = p.ledger.emit(
                "agent.refreshed",
                None,
                Some(&a.id),
                json!({"why": why, "context": a.context_used}),
            );
            if let Some(r) = rec {
                p.ledger.take_meta(&stuck_key(&a.id))?;
                let _ = p.ledger.emit(
                    "agent.recovered",
                    Some(&r.task),
                    Some(&a.id),
                    json!({"reason": r.reason, "how": "restarted fresh"}),
                );
            }
            eng.note(format!("{} restarted fresh ({why})", a.name));
        }
        Err(e) => {
            let text = format!(
                "{} must restart fresh before it claims again ({why}), but restarting it failed: \
                 {e:#}. Try `jonggrang agent stop {}`, then `jonggrang agent restart {}`.",
                a.name, a.name, a.name
            );
            eng.note(text.clone());
            if let Some(l) = lead.filter(|l| *l != a.id) {
                p.inbox
                    .send(JONGGRANG, l, &format!("[jonggrang] watchdog: {text}"))?;
            }
        }
    }
    Ok(())
}

fn recovered(
    p: &Project,
    eng: &mut Engine,
    a: &AgentInfo,
    r: &Record,
    how: &str,
) -> anyhow::Result<()> {
    p.ledger.take_meta(&stuck_key(&a.id))?;
    let _ = p.ledger.emit(
        "agent.recovered",
        Some(&r.task),
        Some(&a.id),
        json!({"reason": r.reason, "how": how}),
    );
    eng.note(format!("{} recovered ({how})", a.name));
    Ok(())
}

/// Did agent `a` cause event `e`? Events name an agent by id or name.
fn by(e: &Event, a: &AgentInfo) -> bool {
    e.agent
        .as_deref()
        .is_some_and(|x| x == a.id || x == a.name || a.aliases.iter().any(|al| al == x))
}

/// New events since the last round. The first round reads the last
/// `stuck_minutes` of history, so a restarted board still counts them.
fn read_events(p: &Project, st: &mut State, now: i64, cfg: &Config) -> anyhow::Result<Vec<Event>> {
    let from = st.seen.unwrap_or(0);
    let mut ev = p.ledger.events_since(from)?;
    if st.seen.is_none() {
        ev.retain(|e| now - e.at <= cfg.stuck_secs());
    }
    if let Some(last) = ev.last() {
        st.seen = Some(last.seq);
    } else if st.seen.is_none() {
        st.seen = Some(from);
    }
    Ok(ev)
}

/// Changes when the task's files change: how many it touched and the
/// newest modification time among them.
fn progress_mark(p: &Project, t: &Task) -> String {
    let touched = p.ledger.touched(&t.id).unwrap_or_default();
    let newest = touched
        .iter()
        .filter_map(|x| std::fs::metadata(p.root.join(&x.path)).ok())
        .filter_map(|m| m.modified().ok())
        .filter_map(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .max()
        .unwrap_or(0);
    format!("{}:{newest}", touched.len())
}

#[cfg(test)]
mod tests;
