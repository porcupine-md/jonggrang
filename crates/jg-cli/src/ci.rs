//! CI reactions: watch the CI runs of commits pushed from this checkout and
//! turn a failed run into a fix task (docs/ci.md).
//!
//! The board calls [`tick`] every round. It does nothing while the team
//! file's `ci.react` is off or the forge CLI (gh or glab, see
//! `crate::forge`) is missing or logged out. Otherwise, at
//! most every [`POLL_SECS`], a background thread:
//! 1. watches the upstream commit of the current branch when it moved (a
//!    push from this checkout): a `ci.watch` event;
//! 2. lists the runs of every watched commit not settled yet
//!    (`gh run list --commit`, or GitLab pipelines through `glab api`); each completed run is one `ci.run` event,
//!    and a commit whose runs all completed gets `ci.settled`;
//! 3. for each failed job of a failed run adds a task
//!    `ci-fix-<shortsha>-<job>` (`ci.fix`), with the failed steps and the
//!    end of their log (`gh run view --log-failed`, `glab api …/trace`) in its goal, redacted;
//! 4. stops at `ci.max_attempts` fix tasks per job and branch since that
//!    workflow last passed there: then the lead gets a message (`ci.limit`).
//! 5. with `ci.pr_comments`, each new comment on the branch's pull request
//!    becomes a task `ci-pr-<number>-<n>` (`ci.pr`), under the same limit
//!    per pull request and head commit.
//!
//! All state is in those ledger events, so a restarted board or several
//! boards never add the same task twice. `jonggrang ci watch` does one
//! round by hand; `jonggrang ci status` reads the events.
use crate::engine::JONGGRANG;
use crate::project::Project;
use crate::style::now;
use anyhow::{bail, Context};
use clap::Subcommand;
use jg_proto::{Event, Inbox, Ledger, NewTask, Role};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::thread::JoinHandle;

#[cfg(test)]
mod tests;

use crate::forge::{self, Forge, Job, Run};

/// Seconds between two board polls.
pub const POLL_SECS: i64 = 30;
/// A commit whose runs are not all done after this long is dropped.
pub const WATCH_SECS: i64 = 24 * 3600;
/// Log lines kept per failed job.
pub const LOG_LINES: usize = 150;
/// Most paths a fix task leases from its log.
pub const MAX_PATHS: usize = 20;

/// The `ci:` block of jonggrang.yaml.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Watch pushed commits and add fix tasks. Off by default.
    #[serde(default)]
    pub react: bool,
    /// Fix tasks per job and branch until the workflow passes again; then
    /// the lead gets a message instead.
    #[serde(default = "default_max_attempts")]
    pub max_attempts: usize,
    /// New pull request comments become tasks too.
    #[serde(default)]
    pub pr_comments: bool,
}

fn default_max_attempts() -> usize {
    2
}

impl Default for Config {
    fn default() -> Self {
        Config {
            react: false,
            max_attempts: default_max_attempts(),
            pr_comments: false,
        }
    }
}

impl Config {
    pub fn is_default(&self) -> bool {
        *self == Config::default()
    }

    /// The `ci:` block of the team file in use (default without one). Only
    /// that block is read, so a problem elsewhere in the file does not turn
    /// CI reactions off.
    pub fn load(root: &Path) -> anyhow::Result<Config> {
        let Some(f) = crate::team::Team::active_path(root) else {
            return Ok(Config::default());
        };
        let src = std::fs::read_to_string(&f).with_context(|| format!("read {}", f.display()))?;
        Config::from_yaml(&src).with_context(|| format!("{}: ci", f.display()))
    }

    /// The `ci:` block of a team file's text.
    pub fn from_yaml(src: &str) -> anyhow::Result<Config> {
        let doc: serde_yaml::Value = serde_yaml::from_str(src)?;
        match doc.get("ci") {
            None | Some(serde_yaml::Value::Null) => Ok(Config::default()),
            Some(v) => Ok(serde_yaml::from_value(v.clone())?),
        }
    }
}

#[derive(Subcommand)]
pub enum CiCmd {
    /// Watched commits, their CI runs (✓ passed, ✗ failed, … running) and
    /// the fix tasks added for them.
    Status,
    /// Watch a pushed commit and check its CI runs now (the board keeps
    /// checking every 30s while `ci.react` is on). Default: the upstream
    /// commit of the current branch, else HEAD.
    Watch {
        /// The commit to watch (any form git rev-parse takes).
        #[arg(long, value_name = "SHA")]
        sha: Option<String>,
    },
}

pub fn run(root: &Path, c: CiCmd, json: bool) -> anyhow::Result<i32> {
    match c {
        CiCmd::Status => status(&crate::project::open(root)?, json),
        CiCmd::Watch { sha } => {
            crate::setup::auto_init(root)?;
            watch_cmd(&crate::project::open(root)?, &*forge::open(root), sha, json)
        }
    }
}

// ───────────────────────────── git ─────────────────────────────

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The current branch's upstream: (full sha, branch name on the remote).
pub fn upstream(root: &Path) -> Option<(String, String)> {
    let sha = git(root, &["rev-parse", "--verify", "-q", "@{u}"])?;
    let name = git(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )?;
    let branch = name.split_once('/').map(|(_, b)| b).unwrap_or(&name);
    Some((sha, branch.to_string()))
}

fn current_branch(root: &Path) -> String {
    git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default()
}

// ───────────────────────────── events ─────────────────────────────

/// What the `ci.*` events say so far.
#[derive(Debug, Default)]
pub struct Seen {
    /// (sha, branch, at), oldest first.
    pub watched: Vec<(String, String, i64)>,
    pub settled: HashSet<String>,
    /// Run ids recorded as completed.
    pub runs: HashSet<u64>,
    /// Every `ci.run` / `ci.fix` / `ci.limit` / `ci.pr` event, in order.
    pub log: Vec<Event>,
}

impl Seen {
    pub fn read(p: &Project) -> anyhow::Result<Seen> {
        let mut s = Seen::default();
        for e in p.ledger.events_since(0)? {
            if !e.kind.starts_with("ci.") {
                continue;
            }
            let sha = e.data["sha"].as_str().unwrap_or("").to_string();
            match e.kind.as_str() {
                "ci.watch" => {
                    if !s.watched.iter().any(|w| w.0 == sha) {
                        let b = e.data["branch"].as_str().unwrap_or("").to_string();
                        s.watched.push((sha, b, e.at));
                    }
                }
                "ci.settled" => {
                    s.settled.insert(sha);
                }
                "ci.run" => {
                    if let Some(id) = e.data["run"].as_u64() {
                        s.runs.insert(id);
                    }
                    s.log.push(e);
                }
                _ => s.log.push(e),
            }
        }
        Ok(s)
    }

    /// Fix tasks (or limit notes) already made for job `job` of `sha`.
    fn handled(&self, sha: &str, job: &str) -> bool {
        self.log.iter().any(|e| {
            matches!(e.kind.as_str(), "ci.fix" | "ci.limit")
                && e.data["sha"] == sha
                && e.data["job"] == job
        })
    }

    /// Fix tasks for `job` of `workflow` on `branch` since that workflow
    /// last passed on the branch: the commit chain.
    pub fn attempts(&self, branch: &str, workflow: &str, job: &str) -> usize {
        let since = self
            .log
            .iter()
            .filter(|e| {
                e.kind == "ci.run"
                    && e.data["branch"] == branch
                    && e.data["workflow"] == workflow
                    && e.data["conclusion"] == "success"
            })
            .map(|e| e.seq)
            .max()
            .unwrap_or(0);
        self.log
            .iter()
            .filter(|e| {
                e.kind == "ci.fix"
                    && e.seq > since
                    && e.data["branch"] == branch
                    && e.data["workflow"] == workflow
                    && e.data["job"] == job
            })
            .count()
    }
}

fn emit(p: &Project, kind: &str, task: Option<&str>, data: Value) -> anyhow::Result<()> {
    p.ledger.emit(kind, task, Some(JONGGRANG), data)?;
    Ok(())
}

/// Watch `sha` unless it is watched already. True when it is new.
pub fn add_watch(p: &Project, seen: &mut Seen, sha: &str, branch: &str) -> anyhow::Result<bool> {
    if seen.watched.iter().any(|w| w.0 == sha) {
        return Ok(false);
    }
    emit(p, "ci.watch", None, json!({"sha": sha, "branch": branch}))?;
    seen.watched
        .push((sha.to_string(), branch.to_string(), now()));
    Ok(true)
}

// ───────────────────────────── one round ─────────────────────────────

/// One poll: watch the upstream when it moved, then check every pending
/// commit. Returns one line per thing done.
pub fn poll(
    p: &Project,
    fg: &dyn Forge,
    cfg: &Config,
    follow_upstream: bool,
) -> anyhow::Result<Vec<String>> {
    let mut seen = Seen::read(p)?;
    let mut notes = Vec::new();
    if follow_upstream {
        if let Some((sha, branch)) = upstream(&p.root) {
            let newest = seen.watched.iter().rfind(|w| w.1 == branch);
            if newest.is_none_or(|w| w.0 != sha) && add_watch(p, &mut seen, &sha, &branch)? {
                notes.push(format!("ci: watching {} on {branch}", short(&sha)));
            }
        }
    }
    let t = now();
    let pending: Vec<(String, String)> = seen
        .watched
        .iter()
        .filter(|w| !seen.settled.contains(&w.0) && t - w.2 < WATCH_SECS)
        .map(|w| (w.0.clone(), w.1.clone()))
        .collect();
    for (sha, branch) in pending {
        notes.extend(check_commit(p, fg, cfg, &mut seen, &sha, &branch)?);
    }
    if cfg.react && cfg.pr_comments {
        notes.extend(pr_comments(p, fg, cfg, &mut seen)?);
    }
    Ok(notes)
}

fn check_commit(
    p: &Project,
    fg: &dyn Forge,
    cfg: &Config,
    seen: &mut Seen,
    sha: &str,
    branch: &str,
) -> anyhow::Result<Vec<String>> {
    let mut notes = Vec::new();
    let runs = fg.runs(&p.root, sha)?;
    for r in &runs {
        if !r.completed() || seen.runs.contains(&r.database_id) {
            continue;
        }
        let b = if r.head_branch.is_empty() {
            branch
        } else {
            &r.head_branch
        };
        let data = json!({
            "sha": sha, "branch": b, "run": r.database_id, "workflow": r.workflow(),
            "conclusion": r.conclusion, "url": r.url,
        });
        let seq = p
            .ledger
            .emit("ci.run", None, Some(JONGGRANG), data.clone())?;
        seen.runs.insert(r.database_id);
        seen.log.push(Event {
            seq,
            at: now(),
            kind: "ci.run".into(),
            task_id: None,
            agent: Some(JONGGRANG.into()),
            data,
        });
        let mark = if r.failed() { "✗" } else { "✓" };
        notes.push(format!(
            "ci: {mark} {} on {} ({})",
            r.workflow(),
            short(sha),
            r.conclusion
        ));
        if r.failed() {
            // For notifications (notify.rs): no log text here.
            emit(
                p,
                "ci.failed",
                None,
                json!({"workflow": r.workflow(), "branch": b, "run": r.database_id}),
            )?;
            if cfg.react {
                notes.extend(react(p, fg, cfg, seen, sha, b, r)?);
            } else {
                notes.push("ci: ci.react is off: no fix task".into());
            }
        }
    }
    if !runs.is_empty() && runs.iter().all(|r| r.completed()) {
        emit(p, "ci.settled", None, json!({"sha": sha}))?;
        seen.settled.insert(sha.to_string());
    }
    Ok(notes)
}

/// A failed run: a fix task per failed job, or a message to the lead.
fn react(
    p: &Project,
    fg: &dyn Forge,
    cfg: &Config,
    seen: &mut Seen,
    sha: &str,
    branch: &str,
    run: &Run,
) -> anyhow::Result<Vec<String>> {
    let jobs = fg.jobs(&p.root, run)?;
    let failed: Vec<&Job> = jobs
        .iter()
        .filter(|j| forge::failed(&j.conclusion))
        .collect();
    if failed.is_empty() {
        return Ok(vec![]);
    }
    let todo: Vec<&Job> = failed
        .iter()
        .copied()
        .filter(|j| !seen.handled(sha, &j.name))
        .collect();
    let logs = if todo.is_empty() {
        Default::default()
    } else {
        fg.failed_logs(&p.root, run, &todo)
    };
    let mut notes = Vec::new();
    for job in failed {
        if seen.handled(sha, &job.name) {
            continue;
        }
        let wf = run.workflow();
        let n = seen.attempts(branch, wf, &job.name);
        if n >= cfg.max_attempts {
            let text = format!(
                "CI job '{}' ({wf}) failed again on {} ({branch}): {}. It already had {n} fix task(s) since it last passed (ci.max_attempts), so no new task was added. Look at it yourself.",
                job.name,
                short(sha),
                run.url
            );
            tell_lead(p, &text)?;
            let data = json!({"sha": sha, "branch": branch, "workflow": wf, "job": job.name});
            let seq = p
                .ledger
                .emit("ci.limit", None, Some(JONGGRANG), data.clone())?;
            seen.log.push(event(seq, "ci.limit", None, data));
            notes.push(format!("ci: {} hit the limit: told the lead", job.name));
            continue;
        }
        let log = logs.get(&job.name).map(String::as_str).unwrap_or("");
        let accept = fg
            .job_command(&p.root, run, job)
            .or_else(|| default_gate(&p.root));
        let task = fix_task(
            &p.root,
            sha,
            branch,
            run,
            job,
            log,
            accept,
            (n + 1, cfg.max_attempts),
        );
        let id = free_id(p, task.id.as_deref().unwrap_or("ci-fix"));
        let added = p
            .ledger
            .add_task(NewTask {
                id: Some(id),
                ..task
            })
            .context("add CI fix task")?;
        let data = json!({
            "sha": sha, "branch": branch, "workflow": wf, "job": job.name,
            "run": run.database_id, "task": added.id,
        });
        let seq = p
            .ledger
            .emit("ci.fix", Some(&added.id), Some(JONGGRANG), data.clone())?;
        seen.log.push(event(seq, "ci.fix", Some(&added.id), data));
        notes.push(format!("ci: added {} for job {}", added.id, job.name));
    }
    Ok(notes)
}

fn event(seq: i64, kind: &str, task: Option<&str>, data: Value) -> Event {
    Event {
        seq,
        at: now(),
        kind: kind.into(),
        task_id: task.map(Into::into),
        agent: Some(JONGGRANG.into()),
        data,
    }
}

/// `base`, else `base-2`, `base-3` … whichever no task has.
fn free_id(p: &Project, base: &str) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                base.to_string()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|id| p.ledger.get_task(id).is_err())
        .expect("some id is free")
}

/// Message every lead; without one the event log still has it.
fn tell_lead(p: &Project, text: &str) -> anyhow::Result<()> {
    for a in p.ledger.list_agents()? {
        if a.role == Role::Lead && a.status != "gone" {
            p.inbox.send(JONGGRANG, &a.id, text)?;
        }
    }
    Ok(())
}

pub fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// `Test (ubuntu, stable)` → `test-ubuntu-stable`, at most 30 characters.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(30).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "job".into()
    } else {
        out
    }
}

// ───────────────────────────── the fix task ─────────────────────────────

/// The task for one failed job (its id is a base for [`free_id`]). `log`
/// is the job's cleaned log, `accept` its gate, `attempt` (n, max).
#[allow(clippy::too_many_arguments)]
pub fn fix_task(
    root: &Path,
    sha: &str,
    branch: &str,
    run: &Run,
    job: &Job,
    log: &str,
    accept: Option<String>,
    attempt: (usize, usize),
) -> NewTask {
    let (attempt, max) = attempt;
    let steps = job.failed_steps();
    let lines: Vec<&str> = log.lines().collect();
    let tail = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    let tail = redact(&tail);
    let paths = paths_in_log(root, &tail);
    let mut goal = format!(
        "CI job '{}' of workflow '{}' failed on commit {} (branch {branch}).\nRun: {}\nFailed steps: {}\nFix task {attempt} of {max} for this job since it last passed.\n\n",
        job.name,
        run.workflow(),
        short(sha),
        run.url,
        if steps.is_empty() { "(none named)".to_string() } else { steps.join(", ") },
    );
    if tail.trim().is_empty() {
        goal.push_str("The forge gave no log for the failed job. Open the run to read it.\n");
    } else {
        goal.push_str(&format!(
            "Last lines of the failed step log (secrets redacted):\n```\n{}\n```\n",
            tail.trim_end()
        ));
    }
    if paths.is_empty() {
        goal.push_str(
            "\nNo file named in the log exists in this repo, so this task leases nothing: call lease_extend with the files you need first.\n",
        );
    }
    goal.push_str("\nFind the cause, fix it, and make the gate pass.");
    NewTask {
        id: Some(format!("ci-fix-{}-{}", short(sha), slug(&job.name))),
        title: format!("Fix CI: {} failed on {}", job.name, short(sha)),
        goal,
        role: Role::Worker,
        paths,
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept,
        preview: None,
        reviews: None,
    }
}

/// jonggrang's secret redaction, plus a `<REDACTED>` for each word that
/// still looks like a secret (GitHub, Slack, API tokens).
pub fn redact(text: &str) -> String {
    let red = jg_hook::security::redact(text);
    red.lines()
        .map(|l| {
            l.split(' ')
                .map(|w| {
                    if jg_hook::security::looks_secret(w).is_some() || gitlab_token(w) {
                        "<REDACTED>"
                    } else {
                        w
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A GitLab token (`glpat-…`, `glptt-…`, `glrt-…`, `gldt-…`, `glcbt-…`,
/// `glsoat-…`) inside `word`: jg-hook's patterns do not know them.
fn gitlab_token(word: &str) -> bool {
    ["glpat-", "glptt-", "glrt-", "gldt-", "glcbt-", "glsoat-"]
        .iter()
        .any(|p| {
            word.match_indices(p).any(|(i, _)| {
                word[i + p.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .count()
                    >= 20
            })
        })
}

/// The last `n` lines of `job`'s part of a `--log-failed` output, without
/// the job and step columns, timestamps and color codes.
pub fn job_log(log: &str, job: &str, n: usize) -> String {
    let lines: Vec<String> = log
        .lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let (j, _step, rest) = (it.next()?, it.next()?, it.next()?);
            (j == job).then(|| clean_line(rest))
        })
        .collect();
    let from = lines.len().saturating_sub(n);
    lines[from..].join("\n")
}

pub(crate) fn clean_line(l: &str) -> String {
    // `2024-05-01T10:00:00.1234567Z text`
    let l = match l.split_once(' ') {
        Some((ts, rest)) if ts.len() >= 20 && ts.ends_with('Z') && ts.as_bytes()[4] == b'-' => rest,
        _ => l,
    };
    let mut out = String::with_capacity(l.len());
    let mut chars = l.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Repo files named in `log`: `src/a.rs:12:5`, `./x/y.py`, or an absolute
/// CI path ending in a repo path. At most [`MAX_PATHS`], in log order.
pub fn paths_in_log(root: &Path, log: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let sep = |c: char| c.is_whitespace() || "'\"`()[]{}<>,;:=|".contains(c);
    for tok in log.split(sep) {
        let tok = tok.trim_start_matches("./");
        if tok.len() < 3 || !tok.contains('.') || tok.contains("://") {
            continue;
        }
        let tok = tok.trim_end_matches('.');
        let found = if tok.starts_with('/') {
            // /home/runner/work/repo/repo/src/a.rs → the longest suffix that exists.
            tok.match_indices('/')
                .map(|(i, _)| &tok[i + 1..])
                .find(|s| s.contains('/') && is_repo_file(root, s))
        } else {
            is_repo_file(root, tok).then_some(tok)
        };
        if let Some(f) = found {
            if !out.iter().any(|o| o == f) {
                out.push(f.to_string());
                if out.len() == MAX_PATHS {
                    break;
                }
            }
        }
    }
    out
}

fn is_repo_file(root: &Path, rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel
            .split('/')
            .any(|c| c == ".." || c == ".git" || c == ".jonggrang")
        && root.join(rel).is_file()
}

/// The failing job's command from its workflow file, when every failed
/// step is a one-line `run:` without `${{ }}` expressions.
pub fn job_command(
    root: &Path,
    workflow: &str,
    job: &str,
    failed_steps: &[String],
) -> Option<String> {
    if failed_steps.is_empty() {
        return None;
    }
    let dir = root.join(".github/workflows");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    for f in files {
        let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "yml" && ext != "yaml" {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&f) else {
            continue;
        };
        let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&src) else {
            continue;
        };
        let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let name = doc.get("name").and_then(|n| n.as_str()).unwrap_or(stem);
        if name != workflow && stem != workflow {
            continue;
        }
        let jobs = doc.get("jobs")?.as_mapping()?;
        for (key, spec) in jobs {
            let key = key.as_str().unwrap_or("");
            let shown = spec.get("name").and_then(|n| n.as_str()).unwrap_or(key);
            let matrix = job.strip_prefix(shown).is_some_and(|r| r.starts_with(" ("));
            if job != shown && job != key && !matrix {
                continue;
            }
            let steps = spec.get("steps")?.as_sequence()?;
            let mut cmds = Vec::new();
            for want in failed_steps {
                let step = steps.iter().find(|s| {
                    let run = s.get("run").and_then(|r| r.as_str()).unwrap_or("");
                    let n = s.get("name").and_then(|n| n.as_str());
                    n == Some(want.as_str())
                        || (n.is_none() && want.strip_prefix("Run ") == Some(run.trim()))
                })?;
                let run = step.get("run")?.as_str()?.trim();
                if run.contains('\n') || run.contains("${{") || run.is_empty() {
                    return None;
                }
                let shell = step.get("shell").and_then(|s| s.as_str()).unwrap_or("bash");
                if !matches!(shell, "bash" | "sh") {
                    return None;
                }
                match step.get("working-directory").and_then(|d| d.as_str()) {
                    Some(d) if d.contains("${{") => return None,
                    Some(d) => cmds.push(format!("(cd {d} && {run})")),
                    None => cmds.push(run.to_string()),
                }
            }
            return Some(cmds.join(" && "));
        }
    }
    None
}

/// The gate when the job's command is not known.
pub fn default_gate(root: &Path) -> Option<String> {
    if root.join("Cargo.toml").is_file() {
        Some("cargo test --workspace".into())
    } else if root.join("package.json").is_file() {
        Some("npm test".into())
    } else if root.join("go.mod").is_file() {
        Some("go test ./...".into())
    } else {
        None
    }
}

// ───────────────────────────── pull request comments ─────────────────────────────

fn pr_comments(
    p: &Project,
    fg: &dyn Forge,
    cfg: &Config,
    seen: &mut Seen,
) -> anyhow::Result<Vec<String>> {
    let Some(pr) = fg.review(&p.root)? else {
        return Ok(vec![]);
    };
    let ours: Vec<&Event> = seen
        .log
        .iter()
        .filter(|e| e.kind == "ci.pr" && e.data["pr"] == pr.number)
        .collect();
    let known: HashSet<String> = ours
        .iter()
        .flat_map(|e| {
            let mut ids: Vec<String> = e.data["seen"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            ids.extend(e.data["comment"].as_str().map(String::from));
            ids
        })
        .collect();
    let mut notes = Vec::new();
    if ours.is_empty() {
        // First look at this pull request: older comments are not news.
        let ids: Vec<&str> = pr.comments.iter().map(|c| c.id.as_str()).collect();
        let data = json!({"pr": pr.number, "seen": ids});
        let seq = p
            .ledger
            .emit("ci.pr", None, Some(JONGGRANG), data.clone())?;
        seen.log.push(event(seq, "ci.pr", None, data));
        return Ok(notes);
    }
    let mut used = ours
        .iter()
        .filter(|e| e.data["head"] == pr.head_ref_oid.as_str() && e.data["task"].is_string())
        .count();
    let mut total = ours.iter().filter(|e| e.data["task"].is_string()).count();
    let mut writers: HashMap<String, bool> = HashMap::new();
    for c in pr.comments.iter().filter(|c| !known.contains(&c.id)) {
        let who = c
            .author
            .as_ref()
            .map(|a| a.login.as_str())
            .filter(|l| !l.is_empty())
            .unwrap_or("unknown");
        let mut data = json!({"pr": pr.number, "head": pr.head_ref_oid, "comment": c.id});
        // Comment text is untrusted: only people who may write to the repo
        // get a task from it (same check as issue import).
        let writer = *writers
            .entry(who.to_string())
            .or_insert_with(|| who != "unknown" && fg.can_write(&p.root, who));
        if !writer {
            data["untrusted"] = json!(who);
            notes.push(format!(
                "ci: PR #{} comment by {who} skipped (no write access)",
                pr.number
            ));
        } else if used >= cfg.max_attempts {
            tell_lead(
                p,
                &format!(
                    "New comment by {who} on PR #{} ({}), but it already has {used} comment task(s) for this commit (ci.max_attempts). No task added.",
                    pr.number, c.url
                ),
            )?;
            notes.push(format!(
                "ci: PR #{} comment over the limit: told the lead",
                pr.number
            ));
        } else {
            let body = redact(&c.body);
            let id = free_id(p, &format!("ci-pr-{}-{}", pr.number, total + 1));
            let added = p
                .ledger
                .add_task(NewTask {
                    id: Some(id),
                    title: format!("PR #{} comment by {who}", pr.number),
                    goal: format!(
                        "{}\n\nAddress the comment. This task leases nothing: call lease_extend with the files you change.",
                        crate::github::untrusted_block(
                            &format!("Review comment on {} #{}", fg.kind().review_name(), pr.number),
                            who,
                            &c.url,
                            &body,
                        )
                    ),
                    role: Role::Worker,
                    paths: vec![],
                    deps: vec![],
                    agent: None,
                    profile: None,
                    graph: None,
                    accept: default_gate(&p.root),
                    preview: None,
                    reviews: None,
                })
                .context("add PR comment task")?;
            data["task"] = json!(added.id);
            used += 1;
            total += 1;
            notes.push(format!(
                "ci: added {} for a PR #{} comment",
                added.id, pr.number
            ));
        }
        let seq = p
            .ledger
            .emit("ci.pr", None, Some(JONGGRANG), data.clone())?;
        seen.log.push(event(seq, "ci.pr", None, data));
    }
    Ok(notes)
}

// ───────────────────────────── the board ─────────────────────────────

/// What a background poll hands back to the board.
pub struct Outcome {
    pub notes: Vec<String>,
    pub badge: Option<String>,
    /// Why the feature is off (the forge CLI missing or logged out).
    pub off: Option<String>,
}

/// Board state across rounds.
#[derive(Default)]
pub struct State {
    job: Option<JoinHandle<anyhow::Result<Outcome>>>,
    last: i64,
    /// The header's CI text, e.g. `CI ✓ 1a2b3c4`.
    pub badge: Option<String>,
    noted: Option<String>,
}

/// From `Engine::tick`: collect a finished poll, start the next one.
/// Returns the lines to log.
pub fn tick(p: &Project, st: &mut State) -> Vec<String> {
    let mut out = Vec::new();
    if st.job.as_ref().is_some_and(|j| j.is_finished()) {
        let job = st.job.take().expect("checked");
        let msg = match job.join() {
            Ok(Ok(o)) => {
                out.extend(o.notes);
                st.badge = o.badge;
                set_badge(st.badge.clone());
                o.off.map(|w| format!("ci: off: {w}"))
            }
            Ok(Err(e)) => Some(format!("ci: {e:#}")),
            Err(_) => Some("ci: poll panicked".into()),
        };
        match msg {
            Some(m) if st.noted.as_deref() != Some(m.as_str()) => {
                st.noted = Some(m.clone());
                out.push(m);
            }
            Some(_) => {}
            None => st.noted = None,
        }
    }
    if st.job.is_some() {
        return out;
    }
    // A broken team file is logged by autoscale already.
    let Ok(cfg) = Config::load(&p.root) else {
        return out;
    };
    if !cfg.react {
        st.badge = None;
        set_badge(None);
        return out;
    }
    let t = now();
    if t - st.last < POLL_SECS {
        return out;
    }
    st.last = t;
    let root = p.root.clone();
    st.job = Some(std::thread::spawn(move || {
        let fg = forge::open(&root);
        if let Err(why) = fg.check(&root) {
            return Ok(Outcome {
                notes: vec![],
                badge: None,
                off: Some(why),
            });
        }
        let p = crate::project::open(&root)?;
        let notes = poll(&p, &*fg, &cfg, true)?;
        Ok(Outcome {
            notes,
            badge: badge(&Seen::read(&p)?),
            off: None,
        })
    }));
    out
}

/// The badge of this process's engine, for the board header (the TUI
/// draws from another thread than the engine ticks in).
static BADGE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn set_badge(b: Option<String>) {
    if let Ok(mut g) = BADGE.lock() {
        *g = b;
    }
}

/// The board header's CI text (`CI ✓ 1a2b3c4`) and whether a run failed;
/// `None` while CI reactions are off or nothing is watched.
pub fn header_badge() -> Option<(String, bool)> {
    let b = BADGE.lock().ok()?.clone()?;
    let failed = b.contains('✗');
    Some((b, failed))
}

/// The newest watched commit's state: `CI … abc1234` while runs are
/// pending, `CI ✗` when one failed, else `CI ✓`.
pub fn badge(seen: &Seen) -> Option<String> {
    let (sha, _, _) = seen.watched.last()?;
    let runs: Vec<&Event> = seen
        .log
        .iter()
        .filter(|e| e.kind == "ci.run" && e.data["sha"] == sha.as_str())
        .collect();
    let mark = if runs
        .iter()
        .any(|e| forge::failed(e.data["conclusion"].as_str().unwrap_or("")))
    {
        "✗"
    } else if !seen.settled.contains(sha) {
        "…"
    } else {
        "✓"
    };
    Some(format!("CI {mark} {}", short(sha)))
}

// ───────────────────────────── doctor ─────────────────────────────

/// `jonggrang doctor`'s line, when the team file has a `ci:` block:
/// (name, ok, detail).
pub fn doctor_check(root: &Path) -> Option<(String, bool, String)> {
    let cfg = Config::load(root).ok()?;
    if !cfg.react {
        return None;
    }
    let kind = forge::detect(root);
    Some(match forge::of(kind).check(root) {
        Ok(()) => (
            "ci".into(),
            true,
            format!(
                "on: {} ({}) is installed and logged in",
                kind.id(),
                kind.cli()
            ),
        ),
        Err(why) => (
            "ci".into(),
            false,
            format!(
                "off: {why}. Install {cli} and run `{cli} auth login`",
                cli = kind.cli()
            ),
        ),
    })
}

// ───────────────────────────── commands ─────────────────────────────

fn watch_cmd(p: &Project, fg: &dyn Forge, sha: Option<String>, json: bool) -> anyhow::Result<i32> {
    let cfg = Config::load(&p.root)?;
    if let Err(why) = fg.check(&p.root) {
        bail!("ci: {why}");
    }
    let (sha, branch) = match sha {
        Some(s) => {
            let full = git(
                &p.root,
                &["rev-parse", "--verify", "-q", &format!("{s}^{{commit}}")],
            )
            .unwrap_or(s);
            (full, current_branch(&p.root))
        }
        None => match upstream(&p.root) {
            Some(u) => u,
            None => (
                git(&p.root, &["rev-parse", "HEAD"]).context("no commit to watch")?,
                current_branch(&p.root),
            ),
        },
    };
    let mut seen = Seen::read(p)?;
    add_watch(p, &mut seen, &sha, &branch)?;
    let notes = poll(p, fg, &cfg, false)?;
    if json {
        crate::task::print_json(
            &json!({"sha": sha, "branch": branch, "react": cfg.react, "notes": notes}),
        );
    } else {
        println!("watching {} on {branch}", short(&sha));
        if !cfg.react {
            println!("ci.react is off in jonggrang.yaml: runs are recorded, no fix task is added");
        }
        for n in &notes {
            println!("{n}");
        }
    }
    Ok(0)
}

/// One watched commit as `ci status` shows it.
#[derive(Serialize)]
struct Row {
    sha: String,
    branch: String,
    settled: bool,
    runs: Vec<Value>,
    tasks: Vec<String>,
}

fn rows(seen: &Seen) -> Vec<Row> {
    let mut by: HashMap<&str, Row> = HashMap::new();
    for (sha, branch, _) in &seen.watched {
        by.insert(
            sha,
            Row {
                sha: sha.clone(),
                branch: branch.clone(),
                settled: seen.settled.contains(sha),
                runs: vec![],
                tasks: vec![],
            },
        );
    }
    for e in &seen.log {
        let Some(r) = e.data["sha"].as_str().and_then(|s| by.get_mut(s)) else {
            continue;
        };
        match e.kind.as_str() {
            "ci.run" => r.runs.push(json!({
                "workflow": e.data["workflow"], "conclusion": e.data["conclusion"], "url": e.data["url"],
            })),
            "ci.fix" => r.tasks.extend(e.data["task"].as_str().map(String::from)),
            _ => {}
        }
    }
    seen.watched
        .iter()
        .rev()
        .filter_map(|w| by.remove(w.0.as_str()))
        .collect()
}

fn status(p: &Project, json: bool) -> anyhow::Result<i32> {
    let cfg = Config::load(&p.root)?;
    let fg = forge::open(&p.root);
    let gh_state = fg.check(&p.root);
    let seen = Seen::read(p)?;
    let rows = rows(&seen);
    if json {
        crate::task::print_json(&json!({
            "react": cfg.react,
            "max_attempts": cfg.max_attempts,
            "pr_comments": cfg.pr_comments,
            "forge": fg.kind().id(),
            "gh": gh_state.as_ref().err().map(String::as_str).unwrap_or("ok"),
            "commits": rows,
        }));
        return Ok(0);
    }
    let state = match (&gh_state, cfg.react) {
        (Err(why), _) => format!("off: {why}"),
        (Ok(()), false) => "off: ci.react is false in jonggrang.yaml".into(),
        (Ok(()), true) => format!(
            "on: max_attempts {}, pr_comments {}",
            cfg.max_attempts, cfg.pr_comments
        ),
    };
    println!("ci {state}");
    if rows.is_empty() {
        println!("no commit watched yet (jonggrang ci watch)");
    }
    for r in rows {
        println!("{} {}", short(&r.sha), r.branch);
        if r.runs.is_empty() {
            println!("  … no completed run yet");
        }
        for run in &r.runs {
            let c = run["conclusion"].as_str().unwrap_or("");
            let mark = if forge::failed(c) { "✗" } else { "✓" };
            println!(
                "  {mark} {} ({c}) {}",
                run["workflow"].as_str().unwrap_or(""),
                run["url"].as_str().unwrap_or("")
            );
        }
        if !r.settled && !r.runs.is_empty() {
            println!("  … more runs pending");
        }
        for t in r.tasks {
            println!("  fix task {t}");
        }
    }
    Ok(0)
}
