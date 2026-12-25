//! `jonggrang task revert <id>`: undo a done task's commits (lead or human).
//!
//! The task's commits are found by their `Jonggrang-Task:` trailer, as
//! `diff` and `security` find them. They are reverted newest first with
//! `git revert --no-commit`, then committed as one commit
//! `revert <id>: <title>` through jonggrang's own commit path
//! ([`jg_core::gate::commit_paths`]). The task becomes `cancelled` with the
//! note `reverted` ([`jg_core::cancel::REVERTED`]); no new status.
//!
//! Safety:
//! - Refused while a file those commits touched has uncommitted changes.
//! - Later done tasks that depend on the task or touched the same files
//!   are listed; the CLI asks before going on (`--yes` skips the question).
//! - On a conflict the revert is undone: the touched files go back to
//!   `HEAD`, and the rest of the tree is not touched.
//!
//! git runs as a child process with arguments, never through a shell.
use crate::project::Project;
use crate::style::*;
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Args)]
pub struct RevertArgs {
    /// Id of the done task to revert.
    pub id: String,
    /// Show the commits and files, change nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Do not ask when later done tasks depend on it or touched its files.
    #[arg(long, short = 'y')]
    pub yes: bool,
    #[command(flatten)]
    pub who: crate::AgentArg,
}

/// One of the task's commits.
#[derive(Debug, Clone, Serialize)]
pub struct CommitRef {
    pub sha: String,
    pub short: String,
    pub subject: String,
}

/// A later done task that the revert may break.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Later {
    pub id: String,
    /// `depends on <id>` and/or `touched <files>`.
    pub why: String,
}

/// What a revert would do. See [`plan`].
#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub task: TaskId,
    pub title: String,
    /// Newest first: the order they are reverted in.
    pub commits: Vec<CommitRef>,
    /// Files the commits touched, sorted.
    pub files: Vec<String>,
    /// Of those, the ones with uncommitted changes (refused when any).
    pub dirty: Vec<String>,
    pub later: Vec<Later>,
}

/// What [`apply`] did.
#[derive(Debug, Clone)]
pub struct Reverted {
    /// Short sha of the revert commit.
    pub commit: String,
    /// Queued tasks that depended on it and are blocked now.
    pub blocked: Vec<TaskId>,
}

fn git_raw(root: &Path, args: &[&str]) -> anyhow::Result<std::process::Output> {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("run git")
}

fn git(root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = git_raw(root, args)?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Files commit `sha` touched.
fn commit_files(root: &Path, sha: &str) -> anyhow::Result<Vec<String>> {
    let out = git(
        root,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "-z",
            "--root",
            sha,
        ],
    )?;
    Ok(out
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

/// Of `files`, those with uncommitted changes (also untracked ones).
pub fn dirty_files(root: &Path, files: &[String]) -> anyhow::Result<Vec<String>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
    ];
    args.extend(files.iter().map(String::as_str));
    let out = git(root, &args)?;
    let mut dirty = BTreeSet::new();
    let mut parts = out.split('\0').filter(|s| !s.is_empty());
    while let Some(e) = parts.next() {
        if e.len() > 3 {
            dirty.insert(e[3..].to_string());
        }
        // A rename or copy carries its source path next.
        if matches!(e.as_bytes().first(), Some(b'R' | b'C')) {
            parts.next();
        }
    }
    Ok(dirty.into_iter().collect())
}

/// Later done tasks (done or awaiting approval) that depend on `id`, or
/// whose commits after `id`'s first commit touched any of `files`.
fn later_tasks(
    p: &Project,
    id: &str,
    first: &str,
    files: &BTreeSet<String>,
) -> anyhow::Result<Vec<Later>> {
    let mut touched: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let range = format!("{first}..HEAD");
    let out = git(
        &p.root,
        &[
            "log",
            "--name-only",
            "--format=%x1e%(trailers:key=Jonggrang-Task,valueonly,separator=%x1d)",
            &range,
        ],
    )?;
    for chunk in out.split('\x1e').filter(|c| !c.trim().is_empty()) {
        let mut lines = chunk.lines();
        let tasks: Vec<&str> = lines
            .next()
            .unwrap_or("")
            .split('\x1d')
            .map(str::trim)
            .filter(|t| !t.is_empty() && *t != id)
            .collect();
        if tasks.is_empty() {
            continue;
        }
        for f in lines.map(str::trim).filter(|f| files.contains(*f)) {
            for t in &tasks {
                touched
                    .entry(t.to_string())
                    .or_default()
                    .insert(f.to_string());
            }
        }
    }
    let mut later = Vec::new();
    for t in p.ledger.list_tasks(None)? {
        if t.id == id || !matches!(t.status, TaskStatus::Done | TaskStatus::Approval) {
            continue;
        }
        let mut why = Vec::new();
        if t.deps.iter().any(|d| d == id) {
            why.push(format!("depends on {id}"));
        }
        if let Some(fs) = touched.get(&t.id) {
            why.push(format!(
                "touched {}",
                fs.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        if !why.is_empty() {
            later.push(Later {
                id: t.id,
                why: why.join("; "),
            });
        }
    }
    later.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(later)
}

/// Work out what reverting done task `id` would do. Refused unless the
/// task is done and has at least one commit.
pub fn plan(p: &Project, id: &str) -> anyhow::Result<Plan> {
    let t = p.ledger.get_task(id)?;
    if t.status != TaskStatus::Done {
        bail!(
            "task {id} is {}: only a done task can be reverted",
            t.status.as_str()
        );
    }
    let mut shas = crate::security::task_commits(&p.root, &t.id)?;
    let Some(first) = shas.first().cloned() else {
        bail!("task {id} has no commit (no `Jonggrang-Task: {id}` trailer in the history)");
    };
    shas.reverse();
    let mut commits = Vec::new();
    let mut files = BTreeSet::new();
    for sha in &shas {
        let line = git(&p.root, &["log", "-1", "--format=%h%x1f%s", sha])?;
        let (short, subject) = line.trim().split_once('\x1f').unwrap_or((sha, ""));
        commits.push(CommitRef {
            sha: sha.clone(),
            short: short.to_string(),
            subject: subject.to_string(),
        });
        files.extend(commit_files(&p.root, sha)?);
    }
    let later = later_tasks(p, &t.id, &first, &files)?;
    let files: Vec<String> = files.into_iter().collect();
    let dirty = dirty_files(&p.root, &files)?;
    Ok(Plan {
        task: t.id,
        title: t.title,
        commits,
        files,
        dirty,
        later,
    })
}

/// Commit message of the revert commit, with jonggrang's trailers.
/// `Jonggrang-Reverts:` names the task; there is no `Jonggrang-Task:`
/// trailer, so `diff` and a second revert still see only the task's own
/// commits.
pub fn message(plan: &Plan, by: Option<&str>) -> String {
    let mut m = format!("revert {}: {}\n\n", plan.task, plan.title);
    m.push_str(&format!(
        "Reverts the commit(s) of task {}, newest first:\n",
        plan.task
    ));
    for c in &plan.commits {
        m.push_str(&format!("  {} {}\n", c.short, c.subject));
    }
    m.push_str(&format!("\nJonggrang-Reverts: {}\n", plan.task));
    if let Some(a) = by {
        m.push_str(&format!("Jonggrang-Agent: {a}\n"));
    }
    let co = std::env::var("JONGGRANG_COAUTHOR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| jg_core::DEFAULT_COAUTHOR.to_string());
    m.push_str(&format!("Co-authored-by: {co}\n"));
    m
}

/// Put `files` back as they are in `HEAD` and drop git's revert state.
/// The files were clean before the revert started, so nothing of anyone
/// else's is lost. Other files are not touched.
fn roll_back(root: &Path, files: &[String]) {
    let _ = git_raw(root, &["revert", "--quit"]);
    let _ = git_raw(root, &["update-ref", "-d", "REVERT_HEAD"]);
    if files.is_empty() {
        return;
    }
    let mut reset = vec!["reset", "-q", "HEAD", "--"];
    reset.extend(files.iter().map(String::as_str));
    let _ = git_raw(root, &reset);
    let mut ls = vec!["ls-tree", "-r", "--name-only", "-z", "HEAD", "--"];
    ls.extend(files.iter().map(String::as_str));
    let in_head: BTreeSet<String> = git(root, &ls)
        .unwrap_or_default()
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let restore: Vec<&str> = files
        .iter()
        .filter(|f| in_head.contains(*f))
        .map(String::as_str)
        .collect();
    if !restore.is_empty() {
        let mut co = vec!["checkout", "HEAD", "--"];
        co.extend(&restore);
        let _ = git_raw(root, &co);
    }
    for f in files.iter().filter(|f| !in_head.contains(*f)) {
        let _ = std::fs::remove_file(root.join(f));
    }
}

/// Revert the plan's commits into one commit and mark the task reverted.
/// `by`: the acting agent, or None for a human.
pub fn apply(p: &Project, plan: &Plan, by: Option<&str>) -> anyhow::Result<Reverted> {
    let dirty = dirty_files(&p.root, &plan.files)?;
    if !dirty.is_empty() {
        bail!(
            "refused: uncommitted changes in files task {} touched: {}. Commit or move them first",
            plan.task,
            dirty.join(", ")
        );
    }
    let mut args = vec!["revert", "--no-commit"];
    args.extend(plan.commits.iter().map(|c| c.sha.as_str()));
    let out = git_raw(&p.root, &args)?;
    if !out.status.success() {
        roll_back(&p.root, &plan.files);
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        bail!(
            "revert of {} conflicts, so it was aborted and the files are as they were: {first}",
            plan.task
        );
    }
    // A partial commit is refused while git still records a revert.
    let _ = git_raw(&p.root, &["revert", "--quit"]);
    let _ = git_raw(&p.root, &["update-ref", "-d", "REVERT_HEAD"]);
    let commit = match jg_core::gate::commit_paths(&p.root, &plan.files, &message(plan, by)) {
        Ok(Some(c)) => c,
        Ok(None) => {
            roll_back(&p.root, &plan.files);
            bail!("revert of {} changes nothing: no commit made", plan.task);
        }
        Err(e) => {
            roll_back(&p.root, &plan.files);
            bail!("commit the revert of {}: {e}", plan.task);
        }
    };
    let by_label = by.unwrap_or("human");
    let r = p
        .ledger
        .mark_reverted(&plan.task, by_label, &commit)
        .with_context(|| format!("revert committed as {commit}, but marking the task failed"))?;
    let _ = p.ledger.mem_sync();
    Ok(Reverted {
        commit,
        blocked: r.blocked,
    })
}

fn print_plan(plan: &Plan) {
    println!("{} {}: {}", bold("revert"), bold(&plan.task), plan.title);
    println!("  commits, newest first:");
    for c in &plan.commits {
        println!("    {} {}", yellow(&c.short), c.subject);
    }
    println!("  files:");
    for f in &plan.files {
        let mark = if plan.dirty.contains(f) {
            red(" (uncommitted changes)")
        } else {
            String::new()
        };
        println!("    {f}{mark}");
    }
    print_later(&plan.later);
}

fn print_later(later: &[Later]) {
    if later.is_empty() {
        return;
    }
    println!("  {} later done task(s) may break:", yellow("warning:"));
    for l in later {
        println!("    {} {}", bold(&l.id), dim(&l.why));
    }
}

fn plan_json(plan: &Plan) -> serde_json::Value {
    serde_json::to_value(plan).unwrap_or_default()
}

/// Ask on the terminal; false when stdin is not one.
fn confirm(q: &str) -> bool {
    if !std::io::stdin().is_terminal() {
        return false;
    }
    print!("{q} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim(), "y" | "Y" | "yes")
}

/// `jonggrang task revert`.
pub fn run(p: &Project, a: RevertArgs, json: bool) -> anyhow::Result<i32> {
    let by = crate::identity::require_lead(p, a.who.agent, "task revert")?;
    let plan = plan(p, &a.id)?;
    if a.dry_run {
        if json {
            crate::task::print_json(&plan_json(&plan));
        } else {
            print_plan(&plan);
            println!("  {}", dim("dry run: nothing changed"));
        }
        return Ok(0);
    }
    if !plan.dirty.is_empty() {
        bail!(
            "refused: uncommitted changes in files task {} touched: {}. Commit or move them first",
            plan.task,
            plan.dirty.join(", ")
        );
    }
    if !plan.later.is_empty() && !a.yes {
        if json || !std::io::stdin().is_terminal() {
            let list: Vec<String> = plan
                .later
                .iter()
                .map(|l| format!("{} ({})", l.id, l.why))
                .collect();
            bail!(
                "later done tasks may break: {}. Pass --yes to revert anyway",
                list.join(", ")
            );
        }
        print_later(&plan.later);
        if !confirm(&format!("revert {} anyway?", plan.task)) {
            println!("not reverted");
            return Ok(1);
        }
    }
    let r = apply(p, &plan, by.as_deref())?;
    if json {
        let mut v = plan_json(&plan);
        v["commit"] = json!(r.commit);
        v["blocked"] = json!(r.blocked);
        v["status"] = json!(TaskStatus::Cancelled.as_str());
        crate::task::print_json(&v);
        return Ok(0);
    }
    println!(
        "{} {} reverted in {} ({} commit(s), {} file(s)); it is cancelled now",
        cyan("↶"),
        bold(&plan.task),
        yellow(&r.commit),
        plan.commits.len(),
        plan.files.len()
    );
    for b in &r.blocked {
        println!(
            "  {} {} blocked: {}",
            red("■"),
            bold(b),
            jg_core::cancel::dep_note(&plan.task)
        );
    }
    Ok(0)
}

/// Lines the board's revert prompt shows for done task `id`.
pub fn board_lines(p: &Project, id: &str) -> anyhow::Result<Vec<String>> {
    let plan = plan(p, id)?;
    let mut v = vec![format!(
        "{} commit(s), {} file(s)",
        plan.commits.len(),
        plan.files.len()
    )];
    if !plan.dirty.is_empty() {
        v.push(format!("uncommitted: {}", plan.dirty.join(", ")));
    }
    for l in &plan.later {
        v.push(format!("warning: {} {}", l.id, l.why));
    }
    Ok(v)
}

/// Revert done task `id` from the board (a human); the flash text.
pub fn board_apply(p: &Project, id: &str) -> String {
    let done = plan(p, id).and_then(|plan| apply(p, &plan, None));
    match done {
        Ok(r) => format!("{id} reverted in {}; it is cancelled now", r.commit),
        Err(e) => format!("revert {id}: {e:#}"),
    }
}
