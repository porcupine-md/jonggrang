//! `jonggrang security …`: the security review lane, powered by the
//! security-audit skill (<https://github.com/cloudflare/security-audit-skill>,
//! MIT). jonggrang does not port the skill: it installs a pinned copy and
//! runs its node scripts.
//!
//! - `install` fetches the skill at a pinned commit ([`PINNED_REF`]) into
//!   jonggrang's config dir (`~/.config/jonggrang/skills/security-audit`,
//!   never the project), copies it with links resolved, and records the
//!   commit and a content hash ([`MANIFEST`]). Every later command checks
//!   the hash, so the scripts that run are the reviewed ones.
//! - `packet <task>` builds the diff-review packet of the task's commits
//!   (`diff-review/build-packet.cjs`) into `.jonggrang/reviews/<task>/`.
//!   Exit 10 (nothing to review) approves the security lane.
//! - `gate <task>` checks the reviewer's reply (`diff-review/gate.cjs`) with
//!   the policy of `review.lanes.security` and approves (0) or rejects (1)
//!   the lane; an incomplete review (2, 4) is never approved: the lead is
//!   told. Exit 3 asks for the optional second check (`verify.md`).
//! - `audit` runs `advise.cjs` for the lead: the plan and cost of a full
//!   audit (the audit itself is a multi-agent run the skill documents).
use crate::project::Project;
use crate::style::*;
use anyhow::{bail, Context};
use clap::Subcommand;
use jg_hook::review_guard::{self, SECURITY_LANE};
use jg_proto::{Inbox, Ledger, Role};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where the skill comes from.
pub const SKILL_REPO: &str = "https://github.com/cloudflare/security-audit-skill.git";
/// The latest reviewed commit of the skill: what `install` fetches.
pub const PINNED_REF: &str = "ff8913ca900023b4b50b7d0db54fb9c321d7d29f";
/// The skill inside its repository.
pub const SKILL_SUBDIR: &str = "skills/security-audit";
/// The install record inside the installed skill.
pub const MANIFEST: &str = ".jonggrang-install.json";
/// Oldest node the skill's scripts support.
pub const NODE_MIN: u32 = 18;
/// Gate policy while the threat model is new (the skill's advice: start
/// with `never`, read the comments, then switch to `high`).
pub const DEFAULT_FAIL_ON: &str = "never";
pub const DEFAULT_MIN_CONFIDENCE: &str = "medium";
/// The diff-review exit status for "nothing to review".
pub const EXIT_NOTHING: i32 = 10;
/// Most of the gate comment a rejection carries.
const REASON_MAX: usize = 6000;

#[derive(Subcommand)]
pub enum SecurityCmd {
    /// Fetch the security-audit skill at a pinned commit into
    /// ~/.config/jonggrang/skills/security-audit (never the project).
    Install {
        /// Commit to install (hex; default: the latest reviewed one).
        #[arg(long = "ref", value_name = "SHA")]
        git_ref: Option<String>,
        /// Replace an installed copy of another commit (or a modified one).
        #[arg(long)]
        force: bool,
        /// Repository to fetch from (default: the skill's GitHub repository).
        /// Development only: refused unless JONGGRANG_SKILL_FROM_OK=1, and
        /// never a path inside the project.
        #[arg(long, hide = true)]
        from: Option<String>,
    },
    /// Build the diff-review packet of a task's commit(s) into
    /// .jonggrang/reviews/<task>/. Nothing to review: the security lane is
    /// approved.
    Packet {
        task: String,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Check the reviewer's JSON reply and approve or reject the security
    /// lane (policy: review.lanes.security.fail_on / min_confidence).
    Gate {
        task: String,
        /// The reviewer's reply (default .jonggrang/reviews/<task>/review-output.txt).
        #[arg(long)]
        input: Option<PathBuf>,
        /// Second check, step 2: the checker's reply.
        #[arg(long)]
        verdicts: Option<PathBuf>,
        /// The second check cannot be run: decide on the first gate run.
        #[arg(long, conflicts_with = "verdicts")]
        no_check: bool,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// Lead: the security-audit skill's plan and cost estimate for a full
    /// audit of this repository (advise.cjs; reads only).
    Audit {
        /// Print the command instead of running it.
        #[arg(long)]
        dry_run: bool,
    },
}

/// What `install` recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub source: String,
    /// The full commit.
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// [`content_hash`] of the installed files.
    pub hash: String,
    pub installed_at: i64,
}

/// `$XDG_CONFIG_HOME/jonggrang/skills/security-audit` (else under
/// `~/.config`).
pub fn skill_dir() -> Option<PathBuf> {
    crate::team::global_path()
        .and_then(|p| p.parent().map(|d| d.join("skills").join("security-audit")))
}

pub fn run(root: &Path, cmd: SecurityCmd, json: bool) -> anyhow::Result<i32> {
    let dir = skill_dir().context("no config dir: set HOME or XDG_CONFIG_HOME")?;
    match cmd {
        SecurityCmd::Install {
            git_ref,
            force,
            from,
        } => {
            if let Some(f) = &from {
                check_from(
                    root,
                    f,
                    std::env::var_os(FROM_OK_ENV).is_some_and(|v| v == "1"),
                )?;
            }
            let source = from.unwrap_or_else(|| SKILL_REPO.into());
            let r = git_ref.unwrap_or_else(|| PINNED_REF.into());
            let (m, fresh) = install(&dir, &source, &r, force)?;
            if json {
                crate::task::print_json(&json!({"dir": dir, "manifest": m, "installed": fresh}));
            } else if fresh {
                println!(
                    "{} security-audit skill {} installed in {}",
                    green("✔"),
                    short(&m.git_ref),
                    dir.display()
                );
            } else {
                println!(
                    "{} security-audit skill {} already installed in {}",
                    green("✔"),
                    short(&m.git_ref),
                    dir.display()
                );
            }
            Ok(0)
        }
        SecurityCmd::Packet { task, who } => {
            let p = crate::project::open(root)?;
            let me = crate::project::agent_opt(who.agent);
            let out = packet(&p, &dir, &task, me.as_deref())?;
            report(&out, json);
            Ok(out.code)
        }
        SecurityCmd::Gate {
            task,
            input,
            verdicts,
            no_check,
            who,
        } => {
            let p = crate::project::open(root)?;
            let me = crate::project::agent_opt(who.agent);
            let step = match (verdicts, no_check) {
                (Some(v), _) => Step::Verdicts(v),
                (None, true) => Step::NoCheck,
                (None, false) => Step::First,
            };
            let out = gate(&p, &dir, &task, input.as_deref(), step, me.as_deref())?;
            report(&out, json);
            Ok(out.code)
        }
        SecurityCmd::Audit { dry_run } => audit(root, &dir, dry_run, json),
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(8)]
}

/// The result of `packet` / `gate`: the exit status and what to tell the
/// caller (and what happened in the ledger).
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub code: i32,
    pub message: String,
}

fn report(o: &Outcome, json: bool) {
    if json {
        crate::task::print_json(&json!({"exit": o.code, "message": o.message}));
    } else {
        println!("{}", o.message);
    }
}

// ───────────────────────────── install ─────────────────────────────

/// A commit id as `--ref` takes it: 7 to 40 hex digits.
fn is_sha(s: &str) -> bool {
    (7..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("run git")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Allows `install --from`.
const FROM_OK_ENV: &str = "JONGGRANG_SKILL_FROM_OK";

/// May `install --from source` run? Only when the developer asked for it
/// (`allowed`: `JONGGRANG_SKILL_FROM_OK=1`), and never from inside the
/// project at `root`: its commits are what the skill reviews, and a skill
/// installed from them would review (and approve) itself.
fn check_from(root: &Path, source: &str, allowed: bool) -> anyhow::Result<()> {
    if !allowed {
        bail!(
            "`--from` installs the skill from another repository, for developing jonggrang only: \
             set {FROM_OK_ENV}=1 to use it"
        );
    }
    let local = source.strip_prefix("file://").unwrap_or(source);
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    if let (Some(src), Some(root)) = (canon(Path::new(local)), canon(root)) {
        if src.starts_with(&root) {
            bail!("`--from {source}` is inside this project: the skill may not come from the code it reviews");
        }
    }
    Ok(())
}

/// Install the skill from `source` at commit `git_ref` into `dest`
/// (replaced only with `force`, or when it is the same commit and intact).
/// Returns the manifest and whether anything was installed.
pub fn install(
    dest: &Path,
    source: &str,
    git_ref: &str,
    force: bool,
) -> anyhow::Result<(Manifest, bool)> {
    let want = git_ref.trim().to_ascii_lowercase();
    if !is_sha(&want) {
        bail!("--ref {git_ref:?}: give a commit (7 to 40 hex digits), not a branch or tag: the skill is pinned");
    }
    if dest.join(MANIFEST).is_file() {
        match installed(dest) {
            Ok(m) if m.git_ref.starts_with(&want) && !force => return Ok((m, false)),
            Ok(m) if !force => bail!(
                "{} holds the skill at {}; pass --force to replace it with {want}",
                dest.display(),
                short(&m.git_ref)
            ),
            Err(e) if !force => bail!("{e:#}; pass --force to reinstall"),
            _ => {}
        }
    } else if dest.exists() && !force {
        bail!(
            "{} exists but was not installed by jonggrang; pass --force to replace it",
            dest.display()
        );
    }
    let parent = dest.parent().context("skill dir has no parent")?;
    std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let tag = std::process::id();
    let fetch = parent.join(format!(".security-audit.fetch-{tag}"));
    let staging = parent.join(format!(".security-audit.new-{tag}"));
    for d in [&fetch, &staging] {
        let _ = std::fs::remove_dir_all(d);
    }
    let r = (|| -> anyhow::Result<Manifest> {
        std::fs::create_dir_all(&fetch)?;
        git(&fetch, &["init", "-q"])?;
        // A pinned commit: fetch just it, else (a short id, or a server that
        // refuses) everything and look it up.
        let sha = match git(&fetch, &["fetch", "-q", "--depth", "1", source, &want]) {
            Ok(_) if want.len() == 40 => git(&fetch, &["rev-parse", "FETCH_HEAD"])?,
            _ => {
                git(
                    &fetch,
                    &["fetch", "-q", source, "+refs/heads/*:refs/remotes/src/*"],
                )?;
                git(
                    &fetch,
                    &["rev-parse", "--verify", &format!("{want}^{{commit}}")],
                )
                .with_context(|| format!("commit {want} is not in {source}"))?
            }
        };
        if !sha.starts_with(&want) {
            bail!("fetched {sha}, not {want}");
        }
        git(&fetch, &["checkout", "-q", "--detach", &sha])?;
        let src = fetch.join(SKILL_SUBDIR);
        for need in ["diff-review/build-packet.cjs", "diff-review/gate.cjs"] {
            if !src.join(need).is_file() {
                bail!("{source} at {sha} has no {SKILL_SUBDIR}/{need}");
            }
        }
        let top = fetch.canonicalize()?;
        copy_resolved(&src, &staging, &top, 0)?;
        // MIT: the license travels with the copy.
        if fetch.join("LICENSE").is_file() {
            std::fs::copy(fetch.join("LICENSE"), staging.join("LICENSE"))?;
        }
        let m = Manifest {
            source: source.to_string(),
            git_ref: sha,
            hash: content_hash(&staging)?,
            installed_at: crate::style::now(),
        };
        std::fs::write(staging.join(MANIFEST), serde_json::to_string_pretty(&m)?)?;
        Ok(m)
    })();
    let _ = std::fs::remove_dir_all(&fetch);
    let m = match r {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    let old = parent.join(format!(".security-audit.old-{tag}"));
    if dest.exists() {
        std::fs::rename(dest, &old).with_context(|| format!("move {} away", dest.display()))?;
    }
    std::fs::rename(&staging, dest).with_context(|| format!("install {}", dest.display()))?;
    let _ = std::fs::remove_dir_all(&old);
    Ok((m, true))
}

/// Copy `src` to `dst`, following links; a link that leaves `top` (the
/// fetched checkout) is refused. `.git` is skipped.
fn copy_resolved(src: &Path, dst: &Path, top: &Path, depth: usize) -> anyhow::Result<()> {
    if depth > 32 {
        bail!(
            "{}: directories nest too deep (a link loop?)",
            src.display()
        );
    }
    std::fs::create_dir_all(dst)?;
    let mut entries: Vec<_> = std::fs::read_dir(src)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        if name == ".git" {
            continue;
        }
        let from = e.path();
        let real = from
            .canonicalize()
            .with_context(|| format!("{}: a broken link", from.display()))?;
        if !real.starts_with(top) {
            bail!(
                "{} links outside the skill's repository ({}): refused",
                from.display(),
                real.display()
            );
        }
        let to = dst.join(&name);
        if real.is_dir() {
            copy_resolved(&real, &to, top, depth + 1)?;
        } else {
            std::fs::copy(&real, &to).with_context(|| format!("copy {}", from.display()))?;
        }
    }
    Ok(())
}

/// Every regular file under `dir` (relative, `/`-separated, sorted),
/// [`MANIFEST`] left out.
fn files(dir: &Path) -> anyhow::Result<Vec<String>> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) -> anyhow::Result<()> {
        for e in std::fs::read_dir(d)? {
            let e = e?;
            let p = e.path();
            let t = e.file_type()?;
            if t.is_dir() {
                walk(base, &p, out)?;
            } else {
                let rel = p.strip_prefix(base)?.to_string_lossy().replace('\\', "/");
                if rel != MANIFEST {
                    out.push(rel);
                }
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// A hash of the files under `dir`: git's object id of a listing of each
/// file's path and blob id (no hashing crate needed: git is required anyway).
pub fn content_hash(dir: &Path) -> anyhow::Result<String> {
    let fs = files(dir)?;
    if fs.is_empty() {
        bail!("{} holds no files", dir.display());
    }
    // Absolute paths, raw content: inside a work tree git would resolve
    // the paths from its top level and apply its attributes.
    let abs: Vec<String> = fs
        .iter()
        .map(|f| dir.join(f).display().to_string())
        .collect();
    let ids = hash_object(
        dir,
        &["--no-filters", "--stdin-paths"],
        abs.join("\n").as_bytes(),
    )?;
    let ids: Vec<&str> = ids.lines().collect();
    if ids.len() != fs.len() {
        bail!(
            "git hash-object returned {} ids for {} files",
            ids.len(),
            fs.len()
        );
    }
    let listing: String = fs
        .iter()
        .zip(ids)
        .map(|(f, id)| format!("{id} {f}\n"))
        .collect();
    hash_object(dir, &["--stdin"], listing.as_bytes())
}

fn hash_object(dir: &Path, args: &[&str], stdin: &[u8]) -> anyhow::Result<String> {
    let mut c = Command::new("git")
        .arg("hash-object")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("run git hash-object")?;
    c.stdin.take().context("stdin")?.write_all(stdin)?;
    let out = c.wait_with_output()?;
    if !out.status.success() {
        bail!(
            "git hash-object: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The installed skill's manifest, after checking that its files are the
/// ones installed.
pub fn installed(dir: &Path) -> anyhow::Result<Manifest> {
    let text = std::fs::read_to_string(dir.join(MANIFEST)).with_context(|| {
        format!(
            "the security-audit skill is not installed in {}: run `jonggrang security install`",
            dir.display()
        )
    })?;
    let m: Manifest = serde_json::from_str(&text).context("read the install record")?;
    let now = content_hash(dir)?;
    if now != m.hash {
        bail!(
            "the security-audit skill in {} changed since it was installed (commit {}): reinstall with `jonggrang security install --force`",
            dir.display(),
            short(&m.git_ref)
        );
    }
    Ok(m)
}

/// `node --version` as (major, full text), with the binary jonggrang runs.
pub fn node_version() -> Option<(u32, String)> {
    let out = Command::new(node_bin()).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let major = v.trim_start_matches('v').split('.').next()?.parse().ok()?;
    Some((major, v))
}

fn node_bin() -> OsString {
    std::env::var_os("JONGGRANG_NODE")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "node".into())
}

/// Run one of the skill's scripts. Returns the exit status, stdout and stderr.
fn node(
    skill: &Path,
    script: &str,
    args: &[OsString],
    cwd: &Path,
) -> anyhow::Result<(i32, String, String)> {
    match node_version() {
        Some((m, _)) if m >= NODE_MIN => {}
        Some((_, v)) => {
            bail!("node {v} is too old: the security-audit skill needs node {NODE_MIN} or later")
        }
        None => {
            bail!("node is not on PATH: the security-audit skill needs node {NODE_MIN} or later")
        }
    }
    let out = Command::new(node_bin())
        .arg(skill.join(script))
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("run node {script}"))?;
    Ok((
        out.status.code().unwrap_or(2),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

// ───────────────────────────── packet ─────────────────────────────

/// The task's commits (its `Jonggrang-Task:` trailer), oldest first.
pub fn task_commits(root: &Path, task: &str) -> anyhow::Result<Vec<String>> {
    if !jg_core::valid_task_id(task) {
        bail!("{task:?} is not a task id");
    }
    let pat = format!("^Jonggrang-Task: {}$", task.replace('.', "\\."));
    let out = git(
        root,
        &["log", "--reverse", "--format=%H", &format!("--grep={pat}")],
    )?;
    Ok(out.lines().map(str::to_string).collect())
}

fn rel_dir(root: &Path, task: &str) -> PathBuf {
    root.join(review_guard::review_dir(task))
}

/// Who acts on the lane: the caller, when it is a reviewer with focus
/// `security`. `Err` says why not.
fn security_reviewer(p: &Project, who: Option<&str>) -> Result<String, String> {
    let Some(who) = who else {
        return Err("no agent (JG_AGENT): run it as the security reviewer".into());
    };
    let a = p
        .ledger
        .get_agent(who)
        .map_err(|_| format!("{who} is not an agent of this team"))?;
    if a.role != Role::Reviewer {
        return Err(format!(
            "{} is a {}, not a security reviewer",
            a.name,
            a.role.as_str()
        ));
    }
    let focus = p.ledger.agent_focus(&a.id).map_err(|e| e.to_string())?;
    if focus != SECURITY_LANE {
        return Err(format!(
            "{} reviews lane {focus}, not {SECURITY_LANE}",
            a.name
        ));
    }
    Ok(a.id)
}

/// Build the packet of `task`'s commits. See the module docs.
pub fn packet(p: &Project, skill: &Path, task: &str, who: Option<&str>) -> anyhow::Result<Outcome> {
    installed(skill)?;
    let t = p.ledger.get_task(task)?;
    let commits = task_commits(&p.root, &t.id)?;
    let (Some(first), Some(last)) = (commits.first(), commits.last()) else {
        bail!("task {task} has no commit yet (no `Jonggrang-Task: {task}` trailer in the history)");
    };
    let dir = rel_dir(&p.root, task);
    std::fs::create_dir_all(&dir)?;
    let packet = dir.join("review-packet.md");
    let meta = dir.join("review-meta.json");
    let mut args: Vec<OsString> = vec![
        "--repo".into(),
        p.root.clone().into(),
        "--base".into(),
        format!("{first}^").into(),
        "--head".into(),
        last.into(),
        "--no-merge-base".into(),
        "--out".into(),
        packet.clone().into(),
        "--meta".into(),
        meta.clone().into(),
    ];
    let baseline = p.root.join(".jonggrang/security/baseline.json");
    if baseline.is_file() {
        args.push("--baseline".into());
        args.push(baseline.into());
    }
    let (code, out, err) = node(skill, "diff-review/build-packet.cjs", &args, &p.root)?;
    let _ = p.ledger.emit(
        "security.packet",
        Some(task),
        who,
        json!({"exit": code, "base": format!("{first}^"), "head": last}),
    );
    let rel = |f: &Path| f.strip_prefix(&p.root).unwrap_or(f).display().to_string();
    Ok(match code {
        0 => Outcome {
            code: 0,
            message: format!(
                "{}\nPacket: {} (meta {}). Read it as your whole instructions with read-only tools, write your JSON reply to {}, then run `jonggrang security gate {task}`.",
                out.trim(),
                rel(&packet),
                rel(&meta),
                review_guard::reply_file(task),
            ),
        },
        EXIT_NOTHING => {
            let note = format!(
                "security review: nothing to review in {task} ({}): only documentation, tests, lockfiles, generated or binary files",
                out.trim().lines().last().unwrap_or("no reviewable change")
            );
            Outcome {
                code: EXIT_NOTHING,
                message: act(p, task, who, Act::Approve(note)),
            }
        }
        c => Outcome {
            code: if c == 0 { 2 } else { c },
            message: format!(
                "build-packet failed (exit {c}): {}{}",
                err.trim(),
                if out.trim().is_empty() {
                    String::new()
                } else {
                    format!("\n{}", out.trim())
                }
            ),
        },
    })
}

// ───────────────────────────── gate ─────────────────────────────

/// Which gate run this is.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The first run (writes the second check's prompt when a finding blocks).
    First,
    /// The second run, with the checker's reply.
    Verdicts(PathBuf),
    /// The first run, deciding on it: the second check cannot be run.
    NoCheck,
}

/// What the gate's result does to the lane.
enum Act {
    Approve(String),
    Reject(String),
    TellLead(String),
}

/// Apply `a` as reviewer `who` (only a security reviewer acts). Returns the
/// line that says what happened.
fn act(p: &Project, task: &str, who: Option<&str>, a: Act) -> String {
    let me = security_reviewer(p, who);
    match a {
        Act::Approve(note) => match me {
            Ok(me) => {
                match p
                    .ledger
                    .review_approve_lane(task, &me, Some(SECURITY_LANE), Some(&note))
                {
                    Ok(t) => format!(
                        "{} security lane of {task} approved: {note} (task is {})",
                        green("✔"),
                        t.status.as_str()
                    ),
                    Err(e) => format!(
                        "{} {note}\nApproving the security lane failed: {e}",
                        red("✗")
                    ),
                }
            }
            Err(why) => format!("{note}\nNo ledger change: {why}."),
        },
        Act::Reject(reason) => match me {
            Ok(me) => match p
                .ledger
                .review_reject_lane(task, &me, Some(SECURITY_LANE), &reason)
            {
                Ok(t) => {
                    let mut told = String::new();
                    if let Some(a) = &t.assignee {
                        let body = format!(
                            "Security review rejected task {task} ({}). The findings:\n{reason}\nIt is queued for you again (its commit stays). Call task_next to take it back, fix it, and task_done.",
                            t.title
                        );
                        if p.inbox.send(&me, a, &body).is_ok() {
                            told = format!(
                                " {} was told.",
                                jg_proto::AgentNames::of(&p.ledger).name(a)
                            );
                        }
                    }
                    format!(
                        "{} security lane of {task} rejected: it is {} again.{told}\n{reason}",
                        red("✗"),
                        t.status.as_str()
                    )
                }
                Err(e) => format!("Rejecting the security lane failed: {e}\n{reason}"),
            },
            Err(why) => format!("{reason}\nNo ledger change: {why}."),
        },
        Act::TellLead(text) => {
            // Only the security reviewer's run speaks for the lane (a
            // human trying the gate by hand does not page the lead).
            let me = match me {
                Ok(me) => me,
                Err(why) => {
                    return format!(
                        "{} {text}\nNo ledger change and nobody told: {why}.",
                        yellow("!")
                    )
                }
            };
            let _ = p.ledger.emit(
                "security.incomplete",
                Some(task),
                Some(&me),
                json!({"note": text}),
            );
            let lead = p
                .ledger
                .list_agents()
                .unwrap_or_default()
                .into_iter()
                .find(|a| a.role == Role::Lead && a.status != "gone");
            match lead {
                Some(l) if p.inbox.send(&me, &l.id, &text).is_ok() => {
                    format!(
                        "{} {text}\nThe lead ({}) was told; the lane is not approved.",
                        yellow("!"),
                        l.name
                    )
                }
                _ => format!(
                    "{} {text}\nNo lead to tell; the lane is not approved.",
                    yellow("!")
                ),
            }
        }
    }
}

/// The first line of the gate's comment that says something (its headline).
fn headline(comment: &str) -> String {
    let l = comment
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("security gate passed");
    l.chars().take(300).collect()
}

fn cap(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n).collect();
        out.push_str("\n… (cut; see the full comment)");
        out
    }
}

/// Run the gate on the reviewer's reply to `task`'s packet and act on the
/// result. See the module docs for the exit statuses.
pub fn gate(
    p: &Project,
    skill: &Path,
    task: &str,
    input: Option<&Path>,
    step: Step,
    who: Option<&str>,
) -> anyhow::Result<Outcome> {
    installed(skill)?;
    p.ledger.get_task(task)?;
    let dir = rel_dir(&p.root, task);
    let meta = dir.join("review-meta.json");
    if !meta.is_file() {
        bail!("no packet for {task}: run `jonggrang security packet {task}` first");
    }
    let input = input
        .map(Path::to_path_buf)
        .unwrap_or_else(|| p.root.join(review_guard::reply_file(task)));
    let lane = p
        .ledger
        .review_config()?
        .lanes
        .get(SECURITY_LANE)
        .cloned()
        .unwrap_or_default();
    let fail_on = lane.fail_on.unwrap_or_else(|| DEFAULT_FAIL_ON.into());
    let min_conf = lane
        .min_confidence
        .unwrap_or_else(|| DEFAULT_MIN_CONFIDENCE.into());
    let comment = dir.join("review-comment.md");
    let check = dir.join("review-check.md");
    let mut args: Vec<OsString> = vec![
        "--input".into(),
        input.clone().into(),
        "--meta".into(),
        meta.into(),
        "--repo".into(),
        p.root.clone().into(),
        "--fail-on".into(),
        fail_on.clone().into(),
        "--min-confidence".into(),
        min_conf.clone().into(),
        "--markdown".into(),
        comment.clone().into(),
        "--sarif".into(),
        dir.join("review.sarif").into(),
        "--json".into(),
        dir.join("review-result.json").into(),
    ];
    match &step {
        Step::Verdicts(v) => {
            args.push("--verdicts".into());
            args.push(v.clone().into());
        }
        Step::First | Step::NoCheck => {
            args.push("--check-packet".into());
            args.push(check.clone().into());
            args.push("--packet".into());
            args.push(dir.join("review-packet.md").into());
        }
    }
    let (code, _out, err) = node(skill, "diff-review/gate.cjs", &args, &p.root)?;
    let _ = p.ledger.emit(
        "security.gate",
        Some(task),
        who,
        json!({"exit": code, "fail_on": fail_on, "min_confidence": min_conf,
               "step": match &step { Step::First => "first", Step::Verdicts(_) => "verdicts", Step::NoCheck => "no-check" }}),
    );
    let text = std::fs::read_to_string(&comment).unwrap_or_default();
    let rel_comment = review_guard::review_dir(task) + "/review-comment.md";
    let message = match code {
        0 => act(
            p,
            task,
            who,
            Act::Approve(format!("security gate passed (fail_on {fail_on}): {}", headline(&text))),
        ),
        1 => act(
            p,
            task,
            who,
            Act::Reject(format!("{}\n(full comment: {rel_comment})", cap(text.trim(), REASON_MAX))),
        ),
        3 if step == Step::NoCheck => act(
            p,
            task,
            who,
            Act::Reject(format!(
                "{}\nThe second check of these findings was not done (the reviewer could not start a read-only sub-check), so they block as reported.\n(full comment: {rel_comment})",
                cap(text.trim(), REASON_MAX)
            )),
        ),
        3 => format!(
            "{} Findings block, none with confidence high: run the second check. Start ONE read-only sub-agent (read and search tools only) whose whole prompt is {}; write its final reply to {}; then run `jonggrang security gate {task} --verdicts {}`. If you cannot start a sub-agent, do not write the verdicts yourself: run `jonggrang security gate {task} --no-check`.",
            yellow("?"),
            review_guard::review_dir(task) + "/review-check.md",
            review_guard::verdicts_file(task),
            review_guard::verdicts_file(task),
        ),
        2 => act(
            p,
            task,
            who,
            Act::TellLead(format!(
                "The security review of {task} did not complete (gate exit 2: the reviewer's reply is missing or malformed, or a file could not be read). {}{} See {rel_comment}.",
                headline(&text),
                if err.trim().is_empty() { String::new() } else { format!(" ({})", err.trim().lines().last().unwrap_or_default()) }
            )),
        ),
        4 => act(
            p,
            task,
            who,
            Act::TellLead(format!(
                "The security review of {task} covered only part of the change (gate exit 4: the packet did not hold every changed line; no finding blocks). {} See {rel_comment}; split the task or review the rest by hand.",
                headline(&text)
            )),
        ),
        c => act(
            p,
            task,
            who,
            Act::TellLead(format!(
                "The security gate of {task} failed (exit {c}): {}",
                err.trim()
            )),
        ),
    };
    Ok(Outcome { code, message })
}

// ───────────────────────────── audit ─────────────────────────────

fn audit(root: &Path, skill: &Path, dry_run: bool, json: bool) -> anyhow::Result<i32> {
    let args: Vec<OsString> = vec!["--repo".into(), root.into(), "--skip-symlinks".into()];
    let shown = format!(
        "node {} --repo {} --skip-symlinks",
        skill.join("advise.cjs").display(),
        root.display()
    );
    let doc = skill.join("UNIT-REVIEW.md");
    if dry_run {
        if json {
            crate::task::print_json(&json!({"command": shown, "doc": doc}));
        } else {
            println!("would run: {shown}");
        }
        return Ok(0);
    }
    installed(skill)?;
    let (code, out, err) = node(skill, "advise.cjs", &args, root)?;
    if json {
        crate::task::print_json(&json!({"exit": code, "advice": out, "stderr": err, "doc": doc}));
    } else {
        print!("{out}");
        if !err.trim().is_empty() {
            eprintln!("{}", err.trim_end());
        }
        println!(
            "\n{} The full audit is a multi-agent run (one read-only reviewer per unit, then the later passes): follow {} with the steps above. jonggrang does not start it for you.",
            dim("·"),
            doc.display()
        );
    }
    Ok(code)
}

// ───────────────────────────── doctor ─────────────────────────────

/// `doctor` lines: node, git, and the installed skill. (name, ok, detail).
pub fn doctor_checks() -> Vec<(String, bool, String)> {
    let mut out = Vec::new();
    let git_v = Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success());
    out.push(match git_v {
        Some(o) => (
            "git".into(),
            true,
            String::from_utf8_lossy(&o.stdout).trim().to_string(),
        ),
        None => ("git".into(), false, "not on PATH".into()),
    });
    let dir = skill_dir();
    let skill = dir.as_deref().map(|d| (d, d.join(MANIFEST).is_file()));
    let has_skill = skill.is_some_and(|(_, i)| i);
    out.push(match node_version() {
        Some((m, v)) if m >= NODE_MIN => ("node".into(), true, v),
        Some((_, v)) => (
            "node".into(),
            !has_skill,
            format!("{v}: the security-audit skill needs {NODE_MIN}+"),
        ),
        None => (
            "node".into(),
            !has_skill,
            format!("not on PATH (needed by the security lane: node {NODE_MIN}+)"),
        ),
    });
    out.push(match skill {
        Some((d, true)) => match installed(d) {
            Ok(m) => (
                "security skill".into(),
                true,
                format!("{} at {}", d.display(), short(&m.git_ref)),
            ),
            Err(e) => ("security skill".into(), false, format!("{e:#}")),
        },
        Some((_, false)) | None => (
            "security skill".into(),
            true,
            "not installed (optional: `jonggrang security install`)".into(),
        ),
    });
    out
}

#[cfg(test)]
mod tests;
