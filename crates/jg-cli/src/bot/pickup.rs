//! The bot's pickup (docs/bot.md): an issue assigned to the bot, or
//! `@bot pickup` from a maintainer on an issue, gets a branch team
//! (`issue-N-<title>`, as the issues tab makes it) whose lead plans the
//! issue right away. At most `bot.max_teams` run at once; the rest wait
//! in order. Each poll ([`Handler::tick`]) watches the running teams: all
//! tasks done → push the branch with the bot's login, open the pull/merge
//! request (`Closes #N`) and link it on the issue; a blocked task or a gate
//! that stays failed → say why on the issue and stop the team. `@bot stop`,
//! unassigning the bot or closing the issue stops it too.
//!
//! The record lives in `State::work["pickup"]` (`{"issues": [Entry …]}`):
//! issue → branch → worktree → pull request. The relay reads it through
//! [`entries`] and [`team_for`].
//!
//! Everything outside the forge goes through [`World`], so tests run with
//! a fake team and no candi session.
use super::command::Command;
use super::handler::{Ctx, Handler};
use super::State;
use crate::forge::{Event, Kind};
use crate::issues::{self, Done};
use anyhow::Context;
use jg_proto::{Ledger, TaskStatus};
use jg_view::issues::Detail;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};

pub mod world;

/// Key in `State::work`.
pub const NAME: &str = "pickup";
/// A task whose gate failed (`review`) and stayed so this long is stuck.
pub const STUCK_SECS: i64 = 30 * 60;

/// Where one picked-up issue stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Waiting for a free team slot (`bot.max_teams`).
    Queued,
    /// Its branch team works on it.
    Running,
    /// The pull/merge request is open.
    Pr,
    /// Stopped (`@bot stop`, unassigned, issue closed, team gone).
    Stopped,
    /// Stopped because the team got stuck (`reason` says why).
    Failed,
    /// Its pull/merge request was merged or closed and the bot cleaned up
    /// (`crate::bot::cleanup`; `reason` says what it did, `since` when).
    Done,
}

/// One picked-up issue (`State::work["pickup"].issues[]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub issue: u64,
    pub title: String,
    pub branch: String,
    /// The branch team's worktree, once started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    pub status: Status,
    /// Picked up because the issue was assigned to the bot (unassigning
    /// then stops it).
    #[serde(default)]
    pub assigned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    /// The commit pushed for the pull/merge request (HEAD read before the
    /// push). Cleanup keeps a merged branch that has commits after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Unix seconds of the last status change.
    pub since: i64,
}

impl Entry {
    fn active(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Work {
    #[serde(default)]
    issues: Vec<Entry>,
}

fn load(state: &State) -> Work {
    state
        .work
        .get(NAME)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn save(state: &mut State, w: &Work) {
    state.work.insert(
        NAME.into(),
        serde_json::to_value(w).expect("pickup state serialises"),
    );
}

/// Every picked-up issue, in pickup order.
pub fn entries(state: &State) -> Vec<Entry> {
    load(state).issues
}

/// Write back the entries (all of them, as [`entries`] gave them).
pub fn save_entries(state: &mut State, issues: Vec<Entry>) {
    save(state, &Work { issues });
}

/// The latest entry for issue `issue` or pull request `pr` (the relay
/// finds a branch team with it).
#[allow(dead_code)]
pub fn team_for(state: &State, issue: Option<u64>, pr: Option<u64>) -> Option<Entry> {
    entries(state)
        .into_iter()
        .rev()
        .find(|e| Some(e.issue) == issue || (pr.is_some() && e.pr == pr))
}

/// How a branch team is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// No task yet: the lead is planning.
    Planning,
    Working,
    /// Every task done (or cancelled), at least one done.
    Done(Vec<Done>),
    /// Cannot go on: why.
    Stuck(String),
    /// The worktree or its ledger is gone.
    Gone,
}

/// What the pickup needs besides the forge: the issue (read with the
/// bot's login) and the branch teams.
pub trait World {
    /// Issue `n` with its state and assignees.
    fn issue(&self, root: &Path, n: u64) -> anyhow::Result<Detail>;
    /// Make branch `branch` and start its team, and give its lead `goal`.
    /// Returns the worktree.
    fn start(&self, root: &Path, branch: &str, goal: &str) -> anyhow::Result<PathBuf>;
    fn progress(&self, dir: &Path, now: i64) -> Progress;
    /// Stop the team in `dir` (the worktree and branch stay).
    fn stop(&self, dir: &Path) -> anyhow::Result<()>;
    /// Push `branch` from `dir` with the bot's login.
    fn push(&self, dir: &Path, branch: &str) -> anyhow::Result<()>;
    /// The branch pull requests go into.
    fn base(&self, root: &Path, branch: &str) -> String;
    /// Was issue `n` picked up outside the bot (issues tab, task import)?
    fn picked_elsewhere(&self, root: &Path, n: u64) -> Option<String>;
    /// Does the team file trust every issue author's `accept:`/`paths:`
    /// lines (`github.trust_issue_lines`)?
    fn trust_all(&self, root: &Path) -> bool;
}

/// The pickup behaviour.
pub struct Pickup {
    world: Box<dyn World>,
}

impl Pickup {
    pub fn new(world: Box<dyn World>) -> Pickup {
        Pickup { world }
    }

    /// With the real branch teams and the bot's forge login.
    pub fn real() -> Pickup {
        Pickup::new(Box::new(world::Real))
    }
}

/// `now` for state changes: the clock (tests set no clock; one source).
fn now() -> i64 {
    crate::style::now()
}

impl Handler for Pickup {
    fn name(&self) -> &'static str {
        NAME
    }

    fn handles(&self, cmd: &Command) -> bool {
        matches!(cmd, Command::Pickup | Command::Stop)
    }

    fn handle(&self, ctx: &mut Ctx, ev: &Event, cmd: &Command) -> anyhow::Result<()> {
        match cmd {
            Command::Stop => self.stop_cmd(ctx, ev),
            _ => self.pickup_cmd(ctx, ev),
        }
    }

    fn tick(&self, ctx: &mut Ctx) -> anyhow::Result<()> {
        let mut w = load(ctx.state);
        let mut errs = Vec::new();
        let login = ctx.config.login.clone();
        for i in 0..w.issues.len() {
            if !w.issues[i].active() {
                continue;
            }
            if let Err(e) = self.watch(ctx, &mut w.issues[i], &login) {
                errs.push(format!("#{}: {e:#}", w.issues[i].issue));
            }
        }
        // Free slots go to the queue, oldest first.
        let max = ctx.config.max_teams;
        for i in 0..w.issues.len() {
            let running = w
                .issues
                .iter()
                .filter(|e| e.status == Status::Running)
                .count();
            if running >= max {
                break;
            }
            if w.issues[i].status != Status::Queued {
                continue;
            }
            if let Err(e) = self.start(ctx, &mut w.issues[i]) {
                errs.push(format!("#{}: {e:#}", w.issues[i].issue));
            }
        }
        save(ctx.state, &w);
        if errs.is_empty() {
            Ok(())
        } else {
            anyhow::bail!("{}", errs.join("; "))
        }
    }

    fn status(&self, state: &State) -> Vec<String> {
        entries(state).iter().map(line).collect()
    }
}

/// One `jonggrang bot status` line.
fn line(e: &Entry) -> String {
    let what = match e.status {
        Status::Queued => "queued".to_string(),
        Status::Running => format!("running on {}", e.branch),
        Status::Pr => format!("pull request {}", e.pr_url.as_deref().unwrap_or("(no URL)")),
        Status::Stopped => "stopped".to_string(),
        Status::Failed => "failed".to_string(),
        Status::Done => format!("done {}", jg_core::memory::rfc3339(e.since)),
    };
    let why = e
        .reason
        .as_deref()
        .map(|r| format!(" ({r})"))
        .unwrap_or_default();
    format!("pickup #{} {}: {what}{why}", e.issue, e.title)
}

impl Pickup {
    fn pickup_cmd(&self, ctx: &mut Ctx, ev: &Event) -> anyhow::Result<()> {
        let who = if ev.author.is_empty() {
            String::new()
        } else {
            format!("@{} ", ev.author)
        };
        if ev.pr {
            return ctx.reply(
                ev,
                &format!("{who}pickup works on issues, not on pull requests."),
            );
        }
        let mut w = load(ctx.state);
        if let Some(e) = w.issues.iter().find(|e| e.issue == ev.number && e.active()) {
            let msg = match e.status {
                Status::Queued => format!("{who}this issue is already queued for pickup."),
                _ => format!(
                    "{who}this issue is already picked up on branch `{}`.",
                    e.branch
                ),
            };
            return ctx.reply(ev, &msg);
        }
        let d = self
            .world
            .issue(ctx.root, ev.number)
            .with_context(|| format!("read issue #{}", ev.number))?;
        if d.state != "open" {
            return ctx.reply(
                ev,
                &format!("{who}this issue is {}: nothing to pick up.", d.state),
            );
        }
        if let Some(p) = self.world.picked_elsewhere(ctx.root, ev.number) {
            return ctx.reply(ev, &format!("{who}this issue is already picked up ({p})."));
        }
        let mut e = Entry {
            issue: ev.number,
            title: d.title.clone(),
            branch: issues::branch_name(ev.number, &d.title),
            dir: None,
            status: Status::Queued,
            assigned: ev.kind == crate::forge::EventKind::Assigned,
            pr: None,
            pr_url: None,
            pushed: None,
            reason: None,
            since: now(),
        };
        let running = w
            .issues
            .iter()
            .filter(|e| e.status == Status::Running)
            .count();
        if running >= ctx.config.max_teams {
            let ahead = w
                .issues
                .iter()
                .filter(|e| e.status == Status::Queued)
                .count();
            w.issues.push(e);
            save(ctx.state, &w);
            return ctx.reply(
                ev,
                &format!(
                    "{who}queued: {running} branch team(s) are already at work (the most is {}). \
                     {ahead} issue(s) are ahead of this one; it starts when a team finishes.",
                    ctx.config.max_teams
                ),
            );
        }
        let r = self.start_with(ctx, &mut e, &d);
        w.issues.push(e);
        save(ctx.state, &w);
        r
    }

    fn stop_cmd(&self, ctx: &mut Ctx, ev: &Event) -> anyhow::Result<()> {
        let mut w = load(ctx.state);
        let found = w.issues.iter_mut().rev().find(|e| {
            e.active()
                && (if ev.pr {
                    e.pr == Some(ev.number)
                } else {
                    e.issue == ev.number
                })
        });
        let Some(e) = found else {
            return ctx.reply(
                ev,
                &format!("@{} there is no work of mine to stop here.", ev.author),
            );
        };
        let msg = format!("stopped on request of @{}", ev.author);
        let r = self.halt(e, Status::Stopped, &msg);
        let reply = match &r {
            Ok(()) => format!(
                "Stopped the work on #{} (branch `{}`), as @{} asked. The branch stays.",
                e.issue, e.branch, ev.author
            ),
            Err(err) => format!(
                "Marked the work on #{} as stopped, but stopping its team failed: {err:#}",
                e.issue
            ),
        };
        save(ctx.state, &w);
        ctx.reply(ev, &reply)
    }

    /// Start a queued entry (from the tick): read the issue again first.
    fn start(&self, ctx: &mut Ctx, e: &mut Entry) -> anyhow::Result<()> {
        let d = self.world.issue(ctx.root, e.issue)?;
        if d.state != "open" {
            e.status = Status::Stopped;
            e.reason = Some(format!("issue is {}", d.state));
            e.since = now();
            return Ok(());
        }
        self.start_with(ctx, e, &d)
    }

    fn start_with(&self, ctx: &mut Ctx, e: &mut Entry, d: &Detail) -> anyhow::Result<()> {
        let trusted = self.world.trust_all(ctx.root)
            || (!d.author.is_empty() && ctx.forge.can_write(ctx.root, &d.author));
        let goal = lead_goal(d, trusted);
        match self.world.start(ctx.root, &e.branch, &goal) {
            Ok(dir) => {
                e.dir = Some(dir.to_string_lossy().into_owned());
                e.status = Status::Running;
                e.reason = None;
                e.since = now();
                ctx.forge.reply(
                    ctx.root,
                    e.issue,
                    false,
                    &format!(
                        "Picked up on branch `{}`. A jonggrang branch team works on it: its lead \
                         plans the issue into tasks now. When every task is done I push the \
                         branch and open a {} that closes this issue. Comment `@{} stop` to \
                         stop it.",
                        e.branch,
                        review_name(ctx.kind),
                        ctx.config.login
                    ),
                )
            }
            Err(err) => {
                e.status = Status::Failed;
                e.reason = Some(format!("could not start the team: {err:#}"));
                e.since = now();
                ctx.forge.reply(
                    ctx.root,
                    e.issue,
                    false,
                    &format!("I could not start a branch team for this issue: {err:#}"),
                )
            }
        }
    }

    /// One running or queued entry: still wanted? Then, if running, how is
    /// its team doing?
    fn watch(&self, ctx: &mut Ctx, e: &mut Entry, login: &str) -> anyhow::Result<()> {
        let d = self.world.issue(ctx.root, e.issue)?;
        let assigned = d.assignees.iter().any(|a| a.eq_ignore_ascii_case(login));
        let why = if d.state != "open" {
            Some(format!("the issue is {}", d.state))
        } else if e.assigned && !assigned {
            Some("the bot was unassigned".to_string())
        } else {
            None
        };
        if let Some(why) = why {
            let was_running = e.status == Status::Running;
            let r = self.halt(e, Status::Stopped, &why);
            if was_running || d.state == "open" {
                let tail = match r {
                    Ok(()) => String::new(),
                    Err(err) => format!(" (stopping the team failed: {err:#})"),
                };
                ctx.forge.reply(
                    ctx.root,
                    e.issue,
                    false,
                    &format!("Stopped the work on this issue: {why}.{tail}"),
                )?;
            }
            return Ok(());
        }
        if e.status != Status::Running {
            return Ok(());
        }
        let Some(dir) = e.dir.clone().map(PathBuf::from) else {
            e.status = Status::Failed;
            e.reason = Some("no worktree recorded".into());
            return Ok(());
        };
        match self.world.progress(&dir, now()) {
            Progress::Planning | Progress::Working => Ok(()),
            Progress::Gone => {
                e.status = Status::Stopped;
                e.reason = Some("the branch team is gone".into());
                e.since = now();
                ctx.forge.reply(
                    ctx.root,
                    e.issue,
                    false,
                    &format!(
                        "The branch team for this issue (`{}`) is gone, so I stopped watching it.",
                        e.branch
                    ),
                )
            }
            Progress::Stuck(why) => {
                let r = self.halt(e, Status::Failed, &why);
                let tail = match r {
                    Ok(()) => String::new(),
                    Err(err) => format!(" (stopping the team failed: {err:#})"),
                };
                ctx.forge.reply(
                    ctx.root,
                    e.issue,
                    false,
                    &format!(
                        "The branch team on `{}` is stuck, so I stopped it: {why}.{tail} \
                         The branch stays; a maintainer can take it from here.",
                        e.branch
                    ),
                )
            }
            Progress::Done(done) => self.open_pr(ctx, e, &dir, &done),
        }
    }

    fn open_pr(
        &self,
        ctx: &mut Ctx,
        e: &mut Entry,
        dir: &Path,
        done: &[Done],
    ) -> anyhow::Result<()> {
        // Read before the push: a commit landing in between makes the
        // record older than the push, never newer.
        let head = head_of(dir);
        self.world
            .push(dir, &e.branch)
            .with_context(|| format!("push {}", e.branch))?;
        let base = self.world.base(ctx.root, &e.branch);
        let body = issues::pr_body(e.issue, done);
        let url = ctx
            .forge
            .create_pr(ctx.root, &e.branch, &base, &e.title, &body)?;
        e.pr = pr_number(&url);
        e.pr_url = Some(url.clone());
        e.pushed = head;
        e.status = Status::Pr;
        e.reason = None;
        e.since = now();
        ctx.forge.reply(
            ctx.root,
            e.issue,
            false,
            &format!(
                "Every task is done: {} {url} (from `{}` into `{base}`). It closes this issue \
                 when merged; I never merge.",
                review_name(ctx.kind),
                e.branch
            ),
        )
    }

    /// Stop the entry's team (when it runs) and mark it `status`.
    fn halt(&self, e: &mut Entry, status: Status, why: &str) -> anyhow::Result<()> {
        let r = match (&e.status, &e.dir) {
            (Status::Running, Some(d)) => self.world.stop(Path::new(d)),
            _ => Ok(()),
        };
        e.status = status;
        e.reason = Some(why.to_string());
        e.since = now();
        r
    }
}

/// The lead's goal: the issues tab's, but the bot opens the pull request.
pub fn lead_goal(d: &Detail, trusted: bool) -> String {
    let g = issues::lead_goal(d, trusted);
    let pr = format!(
        "When every task is done, the user opens the pull request with `jonggrang issues pr {}`.",
        d.number
    );
    g.replace(
        &pr,
        "The repository bot picked this issue up: when every task is done it pushes the branch \
         and opens the pull request itself. Do not push and do not open one. A task you cannot \
         finish: task_block it with the reason (the bot posts it on the issue).",
    )
}

fn review_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Github => "pull request",
        Kind::Gitlab => "merge request",
    }
}

/// The commit checked out in `dir` (`None` when it is no git worktree).
fn head_of(dir: &Path) -> Option<String> {
    let out = Proc::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !sha.is_empty()).then_some(sha)
}

/// The number at the end of a pull/merge request URL.
pub fn pr_number(url: &str) -> Option<u64> {
    url.trim_end_matches('/').rsplit('/').next()?.parse().ok()
}

/// How the branch team in `dir` is doing, from its ledger.
pub fn progress_of(dir: &Path, now: i64) -> Progress {
    if !dir.join(".jonggrang").is_dir() {
        return Progress::Gone;
    }
    let Ok(p) = crate::project::open_unchecked(dir) else {
        return Progress::Gone;
    };
    let Ok(tasks) = p.ledger.list_tasks(None) else {
        return Progress::Gone;
    };
    progress_from(&p, &tasks, now)
}

fn progress_from(p: &crate::project::Project, tasks: &[jg_proto::Task], now: i64) -> Progress {
    if tasks.is_empty() {
        return Progress::Planning;
    }
    if let Some(t) = tasks.iter().find(|t| t.status == TaskStatus::Blocked) {
        let why = t.note.as_deref().unwrap_or("no reason given");
        return Progress::Stuck(format!("task {} ({}) is blocked: {why}", t.id, t.title));
    }
    if let Some(t) = tasks
        .iter()
        .find(|t| t.status == TaskStatus::Review && now - t.updated_at >= STUCK_SECS)
    {
        return Progress::Stuck(format!(
            "the gate of task {} ({}) failed and nobody fixed it in {} minutes",
            t.id,
            t.title,
            STUCK_SECS / 60
        ));
    }
    let finished = tasks
        .iter()
        .all(|t| matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled));
    let done: Vec<&jg_proto::Task> = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .collect();
    if finished && !done.is_empty() {
        return Progress::Done(issues::done_tasks(p, &done));
    }
    if finished {
        return Progress::Stuck("every task was cancelled".into());
    }
    Progress::Working
}

/// Run git in `dir`; an error with its stderr when it fails.
pub(crate) fn git(cmd: &mut Proc, what: &str) -> anyhow::Result<()> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("run {what}"))?;
    if !out.status.success() {
        anyhow::bail!(
            "{what} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
