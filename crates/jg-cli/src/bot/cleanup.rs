//! The bot's cleanup (docs/bot.md): once the pull/merge request of a
//! picked-up issue (`State::work["pickup"]`, status `pr`) is merged or
//! closed, stop its branch team, remove the worktree jonggrang made for it
//! under `<repo>.clones/` (only a recorded one, see `crate::clone`), delete
//! the local branch when merged and it has no commit after the one pickup
//! pushed (else keep it and list them on the issue; keep it too when
//! closed unmerged, and say so) and mark the record `done` with the time.
//!
//! A worktree with uncommitted changes is kept: the team is stopped, the
//! issue gets one comment saying why, and the bot tries again each poll.
//!
//! Stopping a team goes through [`World`], so tests need no candi session;
//! the git side runs for real (tests use a temp repository).
use super::command::Command;
use super::handler::{Ctx, Handler};
use super::pickup::{self, Entry, Status};
use super::State;
use crate::forge::{Event, PrState};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, Stdio};

/// Key in `State::work`.
pub const NAME: &str = "cleanup";

/// What the cleanup needs besides the forge and git.
pub trait World {
    /// Stop the branch team in worktree `dir` (`jonggrang down`).
    fn stop(&self, dir: &Path) -> anyhow::Result<()>;
}

/// The real branch teams: the pickup's `jonggrang down`.
pub struct Real;

impl World for Real {
    fn stop(&self, dir: &Path) -> anyhow::Result<()> {
        pickup::World::stop(&pickup::world::Real, dir)
    }
}

/// `State::work["cleanup"]`: issues already told that their worktree was
/// kept (their team is stopped too).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Work {
    #[serde(default)]
    kept: Vec<u64>,
}

fn load(state: &State) -> Work {
    state
        .work
        .get(NAME)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn save(state: &mut State, w: &Work) {
    if w.kept.is_empty() {
        state.work.remove(NAME);
    } else {
        state.work.insert(
            NAME.into(),
            serde_json::to_value(w).expect("cleanup state serialises"),
        );
    }
}

/// The cleanup behaviour (no commands of its own: it only ticks).
pub struct Cleanup {
    world: Box<dyn World>,
    now: fn() -> i64,
}

impl Cleanup {
    pub fn new(world: Box<dyn World>, now: fn() -> i64) -> Cleanup {
        Cleanup { world, now }
    }

    pub fn real() -> Cleanup {
        Cleanup::new(Box::new(Real), crate::style::now)
    }
}

impl Handler for Cleanup {
    fn name(&self) -> &'static str {
        NAME
    }

    fn handles(&self, _cmd: &Command) -> bool {
        false
    }

    fn handle(&self, _ctx: &mut Ctx, _ev: &Event, _cmd: &Command) -> anyhow::Result<()> {
        Ok(())
    }

    fn tick(&self, ctx: &mut Ctx) -> anyhow::Result<()> {
        let mut es = pickup::entries(ctx.state);
        if !es.iter().any(|e| e.status == Status::Pr) {
            return Ok(());
        }
        let repo = crate::clone::main_repo(ctx.root).unwrap_or_else(|_| ctx.root.to_path_buf());
        let mut w = load(ctx.state);
        let mut errs = Vec::new();
        for e in es.iter_mut().filter(|e| e.status == Status::Pr) {
            if let Err(err) = self.one(ctx, &repo, e, &mut w) {
                errs.push(format!("#{}: {err:#}", e.issue));
            }
        }
        pickup::save_entries(ctx.state, es);
        save(ctx.state, &w);
        if errs.is_empty() {
            Ok(())
        } else {
            anyhow::bail!("{}", errs.join("; "))
        }
    }

    /// Cleaned records show in the pickup's lines (`done <time>`).
    fn status(&self, _state: &State) -> Vec<String> {
        Vec::new()
    }
}

impl Cleanup {
    /// One entry whose pull/merge request is open: clean up when it is
    /// merged or closed.
    fn one(&self, ctx: &mut Ctx, repo: &Path, e: &mut Entry, w: &mut Work) -> anyhow::Result<()> {
        let Some(pr) = e.pr else {
            return Ok(());
        };
        let merged = match ctx.forge.pr_state(ctx.root, pr)? {
            PrState::Open => return Ok(()),
            PrState::Merged => true,
            PrState::Closed => false,
        };
        let review = ctx.kind.review_name();
        let word = if merged { "merged" } else { "closed unmerged" };
        let mut did = Vec::new();
        if let Some(dir) = e.dir.as_deref().map(PathBuf::from).filter(|d| d.is_dir()) {
            if !crate::clone::is_recorded(repo, &dir) {
                did.push(format!(
                    "worktree {} left as is (jonggrang did not make it)",
                    dir.display()
                ));
            } else {
                let dirty = crate::clone::uncommitted(&dir)?;
                if !dirty.is_empty() {
                    e.reason = Some(format!(
                        "{word}; worktree kept: {} uncommitted change(s)",
                        dirty.len()
                    ));
                    if !w.kept.contains(&e.issue) {
                        w.kept.push(e.issue);
                        let stop = match self.world.stop(&dir) {
                            Ok(()) => "I stopped its branch team".to_string(),
                            Err(err) => format!("stopping its branch team failed: {err:#}"),
                        };
                        let shown: Vec<&str> = dirty.iter().take(5).map(String::as_str).collect();
                        let more = if dirty.len() > 5 { "\n…" } else { "" };
                        ctx.forge.reply(
                            ctx.root,
                            e.issue,
                            false,
                            &format!(
                                "The {review} for this issue was {word} and {stop}, but its \
                                 worktree `{}` has uncommitted changes, so I kept it:\n\n\
                                 ```\n{}{more}\n```\n\nCommit or drop them and I remove it at \
                                 the next poll, or remove it yourself with `jonggrang branch \
                                 close {}`.",
                                dir.display(),
                                shown.join("\n"),
                                e.branch
                            ),
                        )?;
                    }
                    return Ok(());
                }
                if !w.kept.contains(&e.issue) {
                    // A team that is already down is fine: the worktree goes anyway.
                    let _ = self.world.stop(&dir);
                }
                crate::clone::remove_worktree(repo, &dir)?;
                did.push("worktree removed".to_string());
            }
        }
        if merged {
            if let Some(at) = checked_out(repo, &e.branch) {
                did.push(format!("branch {} kept (checked out in {at})", e.branch));
            } else if branch_exists(repo, &e.branch) {
                match unpushed(repo, e.pushed.as_deref(), &e.branch) {
                    Ok(later) if later.is_empty() => {
                        delete_branch(repo, &e.branch)?;
                        did.push(format!("branch {} deleted", e.branch));
                    }
                    Ok(later) => {
                        did.push(format!(
                            "branch {} kept: {} commit(s) not in the {review}",
                            e.branch,
                            later.len()
                        ));
                        let shown: Vec<&str> = later.iter().take(20).map(String::as_str).collect();
                        let more = if later.len() > 20 { "\n…" } else { "" };
                        ctx.forge.reply(
                            ctx.root,
                            e.issue,
                            false,
                            &format!(
                                "The {review} for this issue was merged, but the branch `{}` has \
                                 {} commit(s) made after I pushed it, which the {review} does \
                                 not have. I kept the branch so they are not lost:\n\n```\n{}{more}\n```",
                                e.branch,
                                later.len(),
                                shown.join("\n")
                            ),
                        )?;
                    }
                    Err(why) => did.push(format!("branch {} kept: {why}", e.branch)),
                }
            }
        } else {
            did.push(format!("branch {} kept", e.branch));
            let done = if did.len() > 1 {
                format!(" I cleaned up ({}).", did[..did.len() - 1].join(", "))
            } else {
                String::new()
            };
            ctx.forge.reply(
                ctx.root,
                e.issue,
                false,
                &format!(
                    "The {review} for this issue was closed without merging.{done} The branch \
                     `{}` stays, so the work is not lost.",
                    e.branch
                ),
            )?;
        }
        w.kept.retain(|n| *n != e.issue);
        e.status = Status::Done;
        e.since = (self.now)();
        e.reason = Some(format!("{word}: {}", did.join(", ")));
        Ok(())
    }
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    Proc::new("git")
        .arg("-C")
        .arg(repo)
        .args(["show-ref", "--verify", "--quiet"])
        .arg(format!("refs/heads/{branch}"))
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The worktree that has `branch` checked out, if any (git refuses to
/// delete such a branch).
fn checked_out(repo: &Path, branch: &str) -> Option<String> {
    let out = Proc::new("git")
        .arg("-C")
        .arg(repo)
        .args(["worktree", "list", "--porcelain"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let want = format!("branch refs/heads/{branch}");
    let mut path = None;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(p.to_string());
        } else if line == want {
            return path;
        }
    }
    None
}

/// Commits on local `branch` after `pushed` (`git log pushed..branch`,
/// one `<short sha> <subject>` line each). An error when the pushed commit
/// is not known: then the branch must not be deleted.
fn unpushed(repo: &Path, pushed: Option<&str>, branch: &str) -> Result<Vec<String>, String> {
    let pushed = pushed.ok_or("the commit I pushed is not recorded")?;
    let out = Proc::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "--format=%h %s"])
        .arg(format!("{pushed}..refs/heads/{branch}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git log failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cannot compare it with the pushed commit ({})",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect())
}

/// Delete local `branch` (forced: a squash or rebase merge on the forge
/// leaves it unmerged locally, and the forge said it was merged).
fn delete_branch(repo: &Path, branch: &str) -> anyhow::Result<()> {
    pickup::git(
        Proc::new("git")
            .arg("-C")
            .arg(repo)
            .args(["branch", "-D", branch]),
        "git branch -D",
    )
}

#[cfg(test)]
mod tests;
