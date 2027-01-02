//! `jonggrang doctor`: checks the machine, the candi session and the
//! project, and says what to type when something is wrong.
//!
//! Each check has a level. `fail` makes the exit code 1; `warn` and `info`
//! do not. `--report` prints the same checks as plain text to paste into a
//! bug report: no environment values, the home directory shortened to `~`.
use crate::setup::{harness_commands, harness_on_path, KINDS};
use crate::style::*;
use crate::task::print_json;
use jg_proto::{AgentInfo, Lease, Ledger, Task, TaskStatus};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Options of `jonggrang doctor`.
#[derive(clap::Args, Debug, Default)]
pub struct DoctorArgs {
    /// Print a plain-text block to paste into a bug report: versions and
    /// checks, no environment values, home shortened to ~.
    #[arg(long)]
    pub report: bool,
    /// Also ask this SSH host for its jonggrang version
    /// (`ssh <host> jonggrang --version`, 5 s timeout).
    #[arg(long, value_name = "HOST")]
    pub remote: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Info,
    Warn,
    Fail,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        }
    }
}

/// One line of the doctor's output.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub name: String,
    pub level: Level,
    pub detail: String,
    /// What to type to fix it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

fn check(name: &str, level: Level, detail: impl Into<String>) -> Check {
    Check {
        name: name.into(),
        level,
        detail: detail.into(),
        fix: None,
    }
}

impl Check {
    fn fix(mut self, f: impl Into<String>) -> Check {
        self.fix = Some(f.into());
        self
    }
}

/// `[board.keys]` / `[viewer.keys]` in the candi config: unknown actions,
/// bad keys and conflicts (each ignored, the default kept).
pub(crate) fn keys_check(config: &Path) -> Check {
    let (board, viewer) = jg_view::keys::load(config);
    let problems: Vec<String> = board
        .problems
        .iter()
        .chain(&viewer.problems)
        .cloned()
        .collect();
    if !problems.is_empty() {
        return check("keys", Level::Warn, problems.join("; ")).fix(format!(
            "edit {} (action names: docs/keybindings.md)",
            config.display()
        ));
    }
    let n = board.rebinds() + viewer.rebinds();
    if n == 0 {
        check("keys", Level::Ok, "board and viewer keys: defaults")
    } else {
        check(
            "keys",
            Level::Ok,
            format!("board and viewer keys: {n} action(s) rebound"),
        )
    }
}

/// The outer terminal's image protocol (docs/images.md). The terminal is
/// probed only when doctor prints to it; JSON and reports use the environment.
pub(crate) fn graphics_check(quiet: bool) -> Check {
    let detection = if quiet {
        candi::graphics_detect::detect_from_environment()
    } else {
        candi::graphics_detect::detect_current_terminal()
    };
    check("graphics", Level::Info, detection.summary())
}

/// `jonggrang doctor`.
pub fn run(root: &Path, a: &DoctorArgs, json: bool) -> anyhow::Result<i32> {
    let mut checks = Vec::new();
    checks.push(check(
        "jonggrang",
        Level::Info,
        format!(
            "{} (candi {}), {}/{}, {}",
            env!("CARGO_PKG_VERSION"),
            candi::version(),
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        ),
    ));
    checks.push(candi_check());
    if let Some(host) = &a.remote {
        checks.push(remote_check(host));
    }
    let team_kinds = team_harnesses(root);
    checks.extend(harness_checks(root, &team_kinds));
    let ledger = crate::project::open(root).ok();
    checks.push(database_check(root, ledger.as_ref()));
    if let Some(p) = &ledger {
        let tasks = p.ledger.list_tasks(None).unwrap_or_default();
        let leases = p.ledger.leases().unwrap_or_default();
        let agents = p.ledger.list_agents().unwrap_or_default();
        checks.extend(lease_checks(&tasks, &leases, &agents));
        checks.extend(agent_checks(&agents, crate::style::now()));
    }
    checks.push(keys_check(&candi::config_path()));
    checks.push(graphics_check(json || a.report));
    checks.push(gitignore_check(root));
    checks.push(notify_check(root));
    checks.push(disk_check(&root.join(".jonggrang")));
    if let Some(c) = target_check(root) {
        checks.push(c);
    }
    // The security lane needs git, node and the pinned skill: a missing one
    // only matters to teams that review for security.
    for (n, ok, d) in crate::security::doctor_checks() {
        checks.push(check(&n, if ok { Level::Ok } else { Level::Warn }, d));
    }
    // The forge (docs/forges.md): which one, and whether its CLI works. A
    // missing CLI only matters to CI reactions and issue import.
    let (d, ok) = crate::forge::doctor_line(root);
    checks.push(check("forge", if ok { Level::Ok } else { Level::Info }, d));
    // The repository bot (docs/bot.md), when a `bot:` block is set.
    if let Some((d, ok)) = crate::bot::doctor_line(root) {
        checks.push(check("bot", if ok { Level::Ok } else { Level::Warn }, d));
    }
    // CI reactions (docs/ci.md): when ci.react is on, say whether the forge
    // CLI (gh or glab) works.
    if let Some((n, ok, d)) = crate::ci::doctor_check(root) {
        checks.push(check(&n, if ok { Level::Ok } else { Level::Warn }, d));
    }

    let failed = checks.iter().any(|c| c.level == Level::Fail);
    let home = home();
    if a.report {
        print!("{}", report(&checks, home.as_deref()));
    } else if json {
        print_json(&json!({"ok": !failed, "checks": checks}));
    } else {
        print!("{}", text(&checks));
    }
    Ok(if failed { 1 } else { 0 })
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The checks as colored text.
pub fn text(checks: &[Check]) -> String {
    let w = checks
        .iter()
        .map(|c| c.name.chars().count())
        .max()
        .unwrap_or(10)
        .clamp(10, 18);
    let mut o = String::new();
    for c in checks {
        let mark = match c.level {
            Level::Ok => green("✔"),
            Level::Info => dim("·"),
            Level::Warn => yellow("!"),
            Level::Fail => red("✗"),
        };
        o.push_str(&format!(" {mark} {}  {}\n", pad(&c.name, w), c.detail));
        if let Some(f) = &c.fix {
            o.push_str(&format!("   {}  {}\n", pad("", w), cyan(&format!("→ {f}"))));
        }
    }
    let n = |l: Level| checks.iter().filter(|c| c.level == l).count();
    o.push_str(&format!(
        "\n {} failed, {} warnings\n",
        n(Level::Fail),
        n(Level::Warn)
    ));
    o
}

/// `/home/me/x` → `~/x` (only whole path components).
pub fn shorten_home(s: &str, home: Option<&Path>) -> String {
    let Some(h) = home.map(|h| h.display().to_string()) else {
        return s.to_string();
    };
    let h = h.trim_end_matches('/');
    if h.is_empty() || h == "/" {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(h) {
        let after = &rest[i + h.len()..];
        let ends = after.is_empty()
            || after.starts_with('/')
            || !after
                .starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '.');
        out.push_str(&rest[..i]);
        out.push_str(if ends { "~" } else { h });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The `--report` block: plain text, home shortened, nothing from the
/// environment but the home path itself (which it hides).
pub fn report(checks: &[Check], home: Option<&Path>) -> String {
    let mut o = String::from("```\njonggrang doctor report\n");
    for c in checks {
        o.push_str(&format!(
            "[{}] {}: {}\n",
            c.level.word(),
            c.name,
            shorten_home(&c.detail, home)
        ));
        if let Some(f) = &c.fix {
            o.push_str(&format!("       fix: {}\n", shorten_home(f, home)));
        }
    }
    let n = |l: Level| checks.iter().filter(|c| c.level == l).count();
    o.push_str(&format!(
        "{} failed, {} warnings\n```\n",
        n(Level::Fail),
        n(Level::Warn)
    ));
    o
}

// ─────────────────────────────── candi ───────────────────────────────

fn candi_check() -> Check {
    let h = match jg_runtime::Candi::connect() {
        Ok(h) => h,
        Err(e) => {
            return check("candi server", Level::Warn, format!("not reachable: {e}"))
                .fix("jonggrang up")
        }
    };
    let sock = h.socket_path().display().to_string();
    match h.call("ping", json!({})) {
        Ok(v) => {
            let ver = v.get("version").and_then(|x| x.as_str()).unwrap_or("?");
            let proto = v
                .get("protocol")
                .map(|x| x.to_string())
                .unwrap_or_else(|| "?".into());
            let c = check(
                "candi server",
                Level::Ok,
                format!("version {ver}, protocol {proto}, socket {sock}"),
            );
            if ver != candi::version() && ver != env!("CARGO_PKG_VERSION") && ver != "?" {
                Check {
                    level: Level::Warn,
                    detail: format!("{}; this binary has candi {}", c.detail, candi::version()),
                    ..c
                }
                .fix("jonggrang up (upgrades the running session in place)")
            } else {
                c
            }
        }
        Err(e) => check(
            "candi server",
            Level::Fail,
            format!("socket {sock} does not answer: {e}"),
        )
        .fix("jonggrang up"),
    }
}

fn remote_check(host: &str) -> Check {
    let name = format!("remote {host}");
    let r = run_with_timeout(
        Command::new("ssh").args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=5",
            "--",
            host,
            "sh -lc 'jonggrang --version'",
        ]),
        Duration::from_secs(8),
    );
    match r {
        Some(out) if !out.trim().is_empty() => check(&name, Level::Ok, first_line(&out)),
        _ => check(
            &name,
            Level::Fail,
            "no answer to `jonggrang --version` over ssh",
        )
        .fix(format!("ssh {host} jonggrang --version")),
    }
}

// ───────────────────────────── harnesses ─────────────────────────────

/// Harnesses the team file starts (they must be installed).
fn team_harnesses(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = crate::team::Team::load(root)
        .ok()
        .flatten()
        .map(|t| t.agents.into_iter().map(|a| a.harness).collect())
        .unwrap_or_default();
    v.retain(|h| !h.is_empty());
    v.sort();
    v.dedup();
    v
}

fn harness_checks(root: &Path, team: &[String]) -> Vec<Check> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for k in KINDS {
        let in_team = team.iter().any(|t| t == k);
        match harness_on_path(k, jg_hook::on_path) {
            Some(p) => {
                let ver =
                    run_with_timeout(Command::new(&p).arg("--version"), Duration::from_secs(3))
                        .map(|s| first_line(&s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "version unknown".into());
                out.push(check(k, Level::Ok, format!("{ver} ({})", p.display())));
                let at = jg_hook::harness::integration(k, root);
                let level = if at.starts_with("project files from an older") {
                    Level::Warn
                } else {
                    Level::Ok
                };
                let c = check(&format!("{k} hooks"), level, at);
                out.push(if level == Level::Warn {
                    c.fix("jonggrang up --no-start")
                } else {
                    c
                });
            }
            None if in_team => out.push(
                check(
                    k,
                    Level::Fail,
                    format!(
                        "the team starts {k}, but it is not on PATH (looked for {})",
                        harness_commands(k).join(", ")
                    ),
                )
                .fix(format!("install {k}, or change the team: jonggrang setup")),
            ),
            None => missing.push(*k),
        }
    }
    if !missing.is_empty() {
        out.push(check("not installed", Level::Info, missing.join(", ")));
    }
    out
}

// ───────────────────────────── project ─────────────────────────────

fn database_check(root: &Path, p: Option<&crate::project::Project>) -> Check {
    let db = jg_core::db_path(root);
    let shown = db
        .strip_prefix(root)
        .map(|r| r.display().to_string())
        .unwrap_or_else(|_| db.display().to_string());
    if !db.is_file() {
        return check("database", Level::Fail, "missing").fix("jonggrang up --no-start");
    }
    match p.map(|p| p.ledger.list_tasks(None)) {
        Some(Ok(t)) => check(
            "database",
            Level::Ok,
            format!("{shown} ({} tasks)", t.len()),
        ),
        Some(Err(e)) => check("database", Level::Fail, e.to_string()),
        None => check("database", Level::Fail, format!("{shown} does not open")),
    }
}

/// Which OS channel notifications use here, and whether they are on.
fn notify_check(root: &Path) -> Check {
    let s = crate::notify::load(root);
    let ch = crate::notify::channel();
    if !s.enabled {
        return check("notifications", Level::Info, "off (notify: enabled: false)");
    }
    let os = if s.os {
        format!("OS channel {}", ch.name())
    } else {
        "OS channel off".to_string()
    };
    let c = check(
        "notifications",
        Level::Info,
        format!(
            "on; {os}; candi toast {}",
            if s.toast { "on" } else { "off" }
        ),
    );
    if s.os && ch == crate::notify::Channel::Osc && std::env::consts::OS == "linux" {
        c.fix("install notify-send (libnotify) for desktop notifications")
    } else {
        c
    }
}

fn gitignore_check(root: &Path) -> Check {
    let ok = std::fs::read_to_string(root.join(".gitignore"))
        .map(|s| {
            s.lines()
                .any(|l| l.trim().trim_matches('/').trim_end_matches("/*") == ".jonggrang")
        })
        .unwrap_or(false);
    if ok {
        check(".gitignore", Level::Ok, ".jonggrang/ ignored")
    } else {
        check(".gitignore", Level::Warn, ".jonggrang/ not ignored").fix("jonggrang up --no-start")
    }
}

/// Gone: stopped or its pane died.
fn is_gone(a: &AgentInfo) -> bool {
    a.status == "gone" || a.pane_id.is_none()
}

/// Leases nobody can use: the task is not claimed, running or waiting, or
/// its holder is gone. Each says what frees it.
pub fn lease_checks(tasks: &[Task], leases: &[Lease], agents: &[AgentInfo]) -> Vec<Check> {
    let mut by_task: Vec<(&str, &str, Vec<&str>)> = Vec::new();
    // A parked lease of a task in review or blocked is expected: it keeps
    // that task's uncommitted files. Stuck only once the task is gone or
    // finished.
    let parked_ok = |l: &&Lease| {
        jg_core::is_parked(l)
            && tasks.iter().any(|t| {
                t.id == l.task_id
                    && matches!(
                        t.status,
                        TaskStatus::Review | TaskStatus::Blocked | TaskStatus::Queued
                    )
            })
    };
    for l in leases.iter().filter(|l| !parked_ok(l)) {
        match by_task.iter_mut().find(|(t, _, _)| *t == l.task_id) {
            Some(e) => e.2.push(&l.glob),
            None => by_task.push((&l.task_id, &l.holder, vec![&l.glob])),
        }
    }
    let mut out = Vec::new();
    for (task, holder, globs) in by_task {
        let t = tasks.iter().find(|t| t.id == task);
        let agent = agents.iter().find(|a| a.id == holder || a.name == holder);
        let name = agent.map(|a| a.name.as_str()).unwrap_or(holder);
        let status = t.map(|t| t.status);
        let holder_gone = agent.is_none_or(is_gone);
        let why = match status {
            None => Some("the task no longer exists".to_string()),
            Some(s) if !s.is_active() => Some(format!("task {task} is {}", s.as_str())),
            Some(_) if holder_gone => Some(format!("its holder {name} is gone")),
            Some(_) => None,
        };
        let why = why.map(|w| (w, stuck_fix(task, status, name)));
        if let Some((why, fix)) = why {
            out.push(
                check(
                    "stuck lease",
                    Level::Warn,
                    format!("{} held by {task}: {why}", globs.join(", ")),
                )
                .fix(fix),
            );
        }
    }
    if out.is_empty() && !leases.is_empty() {
        out.push(check(
            "leases",
            Level::Ok,
            format!("{} held, none stuck", leases.len()),
        ));
    }
    out
}

/// What frees a stuck lease of `task` (status `None`: the task is gone),
/// held by `holder`. Only commands that work for that status; otherwise
/// what to do instead.
pub fn stuck_fix(task: &str, status: Option<TaskStatus>, holder: &str) -> String {
    let cancel = format!("jonggrang task cancel {task} --reason \"stuck lease\"");
    match status {
        // retry releases a queued task's stale leases (the board's
        // self-heal does too, each round).
        Some(TaskStatus::Review | TaskStatus::Blocked | TaskStatus::Queued) => {
            format!("jonggrang task retry {task}")
        }
        Some(TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting) => {
            format!("jonggrang agent restart {holder}  (or: {cancel})")
        }
        Some(TaskStatus::Done | TaskStatus::Approval | TaskStatus::Cancelled) | None => {
            crate::lease::release_command(task)
        }
    }
}

/// An agent marked working that has not been seen for this long is stale.
pub const STALE_SECS: i64 = 30 * 60;

/// Gone agents (a name each still takes) and stale ones.
pub fn agent_checks(agents: &[AgentInfo], now: i64) -> Vec<Check> {
    let mut out = Vec::new();
    let gone: Vec<&str> = agents
        .iter()
        .filter(|a| is_gone(a))
        .map(|a| a.name.as_str())
        .collect();
    if !gone.is_empty() {
        out.push(
            check(
                "gone agents",
                Level::Info,
                format!("{}: {}", gone.len(), gone.join(", ")),
            )
            .fix("jonggrang agent prune  (or: jonggrang agent restart <name>)"),
        );
    }
    for a in agents.iter().filter(|a| !is_gone(a)) {
        let quiet = now - a.last_seen;
        if a.status == "working" && quiet > STALE_SECS {
            out.push(
                check(
                    "stale agent",
                    Level::Warn,
                    format!(
                        "{} is marked working but was last seen {} ago",
                        a.name,
                        crate::report::fmt_dur(quiet)
                    ),
                )
                .fix(format!(
                    "jonggrang agent stop {0} && jonggrang agent restart {0}",
                    a.name
                )),
            );
        }
    }
    out
}

/// Free space where `.jonggrang/` lives, and the database size.
fn disk_check(dir: &Path) -> Check {
    let at = if dir.is_dir() {
        dir.to_path_buf()
    } else {
        dir.parent().unwrap_or(Path::new(".")).to_path_buf()
    };
    let db = std::fs::metadata(dir.join("state.db"))
        .map(|m| m.len())
        .unwrap_or(0);
    let df = run_with_timeout(
        Command::new("df").arg("-Pk").arg(&at),
        Duration::from_secs(3),
    );
    match df.as_deref().and_then(parse_df_avail_kb) {
        Some(kb) => {
            let level = disk_level(kb);
            let c = check(
                "disk",
                level,
                format!(
                    "{} free for {}; state.db {}",
                    human_bytes(kb * 1024),
                    at.display(),
                    human_bytes(db)
                ),
            );
            if level == Level::Ok {
                c
            } else {
                c.fix("free some disk space: the ledger and agents write there")
            }
        }
        None => check("disk", Level::Info, "free space unknown (`df` failed)"),
    }
}

/// The cargo target dir's size, when the disk it is on is filling: warn
/// over [`TARGET_WARN_BYTES`] on a disk over 85% used, pointing at
/// `jonggrang clean`. `None` without a target dir; `du` gets 5 s.
fn target_check(root: &Path) -> Option<Check> {
    let target = crate::clean::target_dir(root, None);
    if !target.is_dir() {
        return None;
    }
    let df = run_with_timeout(
        Command::new("df").arg("-Pk").arg(&target),
        Duration::from_secs(3),
    );
    let used_pct = df.as_deref().and_then(parse_df_used_pct)?;
    if used_pct < 85 {
        return Some(check(
            "target",
            Level::Ok,
            format!("{}: disk {used_pct}% used", target.display()),
        ));
    }
    let du = run_with_timeout(
        Command::new("du").arg("-sk").arg(&target),
        Duration::from_secs(5),
    );
    let kb: u64 = du
        .as_deref()
        .and_then(|o| o.split_whitespace().next()?.parse().ok())?;
    let level = target_level(kb * 1024, used_pct);
    let c = check(
        "target",
        level,
        format!(
            "{} is {}; disk {used_pct}% used",
            target.display(),
            human_bytes(kb * 1024)
        ),
    );
    Some(if level == Level::Ok {
        c
    } else {
        c.fix("jonggrang clean --dry-run, then jonggrang clean (prunes build units unused for 3 days)")
    })
}

/// A target dir over this size on a disk over 85% used is a warning.
pub const TARGET_WARN_BYTES: u64 = 50 << 30;

pub fn target_level(bytes: u64, used_pct: u8) -> Level {
    if bytes > TARGET_WARN_BYTES && used_pct >= 85 {
        Level::Warn
    } else {
        Level::Ok
    }
}

/// The "Capacity" column of `df -Pk` output, without the `%`.
pub fn parse_df_used_pct(out: &str) -> Option<u8> {
    out.lines()
        .nth(1)?
        .split_whitespace()
        .nth(4)?
        .trim_end_matches('%')
        .parse()
        .ok()
}

/// Fail under 100 MiB, warn under 1 GiB.
pub fn disk_level(avail_kb: u64) -> Level {
    if avail_kb < 100 * 1024 {
        Level::Fail
    } else if avail_kb < 1024 * 1024 {
        Level::Warn
    } else {
        Level::Ok
    }
}

/// The "Available" column of `df -Pk` output (KiB).
pub fn parse_df_avail_kb(out: &str) -> Option<u64> {
    out.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()
}

pub fn human_bytes(b: u64) -> String {
    let x = b as f64;
    if b >= 1 << 30 {
        format!("{:.1} GB", x / (1u64 << 30) as f64)
    } else if b >= 1 << 20 {
        format!("{:.1} MB", x / (1u64 << 20) as f64)
    } else if b >= 1 << 10 {
        format!("{:.0} KB", x / 1024.0)
    } else {
        format!("{b} B")
    }
}

fn first_line(s: &str) -> String {
    let l = s
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    l.chars().take(80).collect()
}

/// stdout of `cmd` (stdin closed), or `None` when it fails, exits non-zero
/// or runs past `limit` (then it is killed).
fn run_with_timeout(cmd: &mut Command, limit: Duration) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let out = child.wait_with_output().ok()?;
                return st
                    .success()
                    .then(|| String::from_utf8_lossy(&out.stdout).into_owned());
            }
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests;
