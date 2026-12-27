//! `jonggrang e2e run [SCENARIO…]`: real end-to-end scenarios. Each one
//! gets a fresh [`sandbox::Sandbox`] (temp git repo, its own candi session
//! `jg-e2e-<rand>`, isolated XDG config/state, the binary under test and
//! fake harnesses first on PATH), runs its steps (CLI commands, pane
//! screens, ledger and layout checks, all polled without fixed sleeps) and
//! is always torn down. Scenarios live in `e2e/*.yaml`.
use crate::style::{bold, dim, green, red, yellow};
use clap::{Args, Subcommand};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod fake;
mod redteam;
mod sandbox;
mod scenario;
mod steps;

use scenario::Scenario;
use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Ctrl-C (or SIGTERM) was received: steps stop, teardown still runs.
pub(crate) fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

extern "C" fn on_signal(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// Turn SIGINT / SIGTERM into [`interrupted`], so a sandbox is always torn
/// down (its children run in their own process groups and do not get the
/// terminal's Ctrl-C).
fn catch_signals() {
    // SAFETY: the handler only stores to an atomic (async-signal-safe).
    unsafe {
        libc::signal(
            libc::SIGINT,
            on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t,
        );
    }
}

#[derive(Subcommand)]
pub enum E2eCmd {
    /// Run scenarios (all, or the ones named: name, file stem or prefix).
    /// Prints PASS / FAIL / SKIP / XFAIL (known product bug) per scenario;
    /// exits 1 when any FAILs.
    Run(RunArgs),
    /// E2e reviewer: run the scenarios covering task tN's commit (its
    /// touched paths against each scenario's `covers:`), built from that
    /// commit, and approve or reject the task's `e2e` review lane.
    Review {
        /// The task (in approval).
        task: String,
        /// Only print which scenarios cover the change.
        #[arg(long)]
        plan: bool,
        /// Decide from this saved `e2e run --json` output instead of running.
        #[arg(long, value_name = "FILE")]
        results: Option<PathBuf>,
        /// Test with this binary and ./e2e instead of a build of the commit.
        #[arg(long)]
        here: bool,
        /// Keep each sandbox's temp dir.
        #[arg(long)]
        keep: bool,
        #[command(flatten)]
        who: crate::AgentArg,
    },
    /// List the scenarios.
    List {
        /// Scenario directory (default: ./e2e, else the source tree's e2e/).
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
    },
    /// The scripted fake harness (what `bin/<kind>` runs in a sandbox).
    #[command(hide = true)]
    FakeAgent {
        #[arg(long)]
        kind: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// One raw candi API call on a session's socket (default
    /// $CANDI_SESSION): prints the result as JSON, exits 1 on an API error.
    #[command(hide = true)]
    Api {
        method: String,
        /// Params as JSON (default `{}`).
        params: Option<String>,
        #[arg(long)]
        session: Option<String>,
    },
    /// Print a pane's screen text (default: the session's first pane).
    #[command(hide = true)]
    Screen {
        pane: Option<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long, default_value_t = 200)]
        lines: usize,
    },
    /// The sandbox's ssh: the real one, with $E2E_REMOTE_PREFIX in front of the
    /// remote command.
    #[command(hide = true)]
    SshWrap {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Args)]
pub struct RunArgs {
    /// Scenarios to run (default: all).
    pub scenarios: Vec<String>,
    /// Use this real harness (claude | pi) instead of the fake in
    /// scenarios marked `real_ok`.
    #[arg(long, value_name = "HARNESS")]
    pub real: Option<String>,
    /// Keep each sandbox's temp dir (the session is still stopped).
    #[arg(long)]
    pub keep: bool,
    /// Scenario directory (default: ./e2e, else the source tree's e2e/).
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// Multiply every step and scenario timeout by N, for a busy machine
    /// (a real harness already multiplies by 10). Waits are polled, so a
    /// passing step takes no longer.
    #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..=100))]
    pub slow: u64,
}

pub fn run(cmd: E2eCmd, root: Option<&Path>, json: bool) -> anyhow::Result<i32> {
    match cmd {
        E2eCmd::Review {
            task,
            plan,
            results,
            here,
            keep,
            who,
        } => crate::e2elane::review(
            &crate::project::resolve_root(root),
            crate::e2elane::ReviewOpts {
                task,
                who: crate::project::agent_opt(who.agent),
                plan,
                results,
                here,
                keep,
            },
            json,
        ),
        E2eCmd::FakeAgent { kind, args } => {
            let args: Vec<String> = args.into_iter().skip_while(|a| a == "--").collect();
            fake::run(&kind, &args)
        }
        E2eCmd::SshWrap { args } => {
            let args: Vec<String> = match args.first().map(String::as_str) {
                Some("--") => args[1..].to_vec(),
                _ => args,
            };
            fake::ssh_wrap(&args)
        }
        E2eCmd::Api {
            method,
            params,
            session,
        } => {
            let params: Value = match params.as_deref() {
                Some(p) => serde_json::from_str(p)
                    .map_err(|e| anyhow::anyhow!("params are not JSON: {e}"))?,
                None => json!({}),
            };
            let h = match session.or_else(|| std::env::var("CANDI_SESSION").ok()) {
                Some(s) => jg_runtime::Candi::for_session(&s)?,
                None => jg_runtime::Candi::connect()?,
            };
            let mut r = h.call(&method, params)?;
            // session.list/stop/delete run as jobs: wait for the outcome.
            if r["type"] == "session_job_started" {
                let job = r["job"].clone();
                let deadline = Instant::now() + Duration::from_secs(30);
                loop {
                    r = h.call("session.job.result", json!({ "job": job }))?;
                    if !r["outcome"].is_null() || Instant::now() >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            println!("{}", serde_json::to_string_pretty(&r)?);
            Ok(0)
        }
        E2eCmd::Screen {
            pane,
            session,
            lines,
        } => {
            let h = match session.or_else(|| std::env::var("CANDI_SESSION").ok()) {
                Some(s) => jg_runtime::Candi::for_session(&s)?,
                None => jg_runtime::Candi::connect()?,
            };
            let pane = match pane {
                Some(p) => p,
                None => h
                    .call("pane.list", json!({}))?
                    .get("panes")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(|p| p["pane_id"].as_str())
                    .map(String::from)
                    .ok_or_else(|| anyhow::anyhow!("the session has no pane"))?,
            };
            let r = h.call(
                "pane.read",
                json!({"pane_id": pane, "source": "recent", "lines": lines,
                       "format": "text", "strip_ansi": true}),
            )?;
            println!("{}", r["read"]["text"].as_str().unwrap_or_default());
            Ok(0)
        }
        E2eCmd::List { dir } => {
            let all = scenario::load_dir(&scenario_dir(dir.as_deref())?)?;
            if json {
                crate::task::print_json(
                    &all.iter()
                        .map(|s| {
                            json!({"name": s.name, "description": s.description,
                            "real_ok": s.real_ok, "known_fail": s.known_fail, "covers": s.covers,
                            "file": s.path})
                        })
                        .collect::<Vec<_>>(),
                );
            } else {
                for s in &all {
                    let mark = if s.known_fail.is_some() {
                        yellow(" (known_fail)")
                    } else {
                        String::new()
                    };
                    println!(
                        "{}  {}{mark}",
                        bold(&format!("{:<18}", s.name)),
                        s.description
                    );
                }
            }
            Ok(0)
        }
        E2eCmd::Run(a) => run_all(a, json),
    }
}

/// `--dir`, else `./e2e` when it holds scenarios, else the source tree's.
/// Each scenario's name and `covers:` globs, in file order.
pub(crate) fn load_covers(dir: &Path) -> anyhow::Result<Vec<crate::e2elane::Cover>> {
    Ok(scenario::load_dir(dir)?
        .into_iter()
        .map(|s| crate::e2elane::Cover {
            name: s.name,
            covers: s.covers,
        })
        .collect())
}

fn scenario_dir(flag: Option<&Path>) -> anyhow::Result<PathBuf> {
    if let Some(d) = flag {
        return Ok(d.to_path_buf());
    }
    let here = PathBuf::from("e2e");
    let has_yaml = |d: &Path| {
        std::fs::read_dir(d).is_ok_and(|mut r| {
            r.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "yaml")))
        })
    };
    if has_yaml(&here) {
        return Ok(here);
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e");
    if has_yaml(&src) {
        return Ok(src);
    }
    anyhow::bail!("no scenarios: no e2e/*.yaml here or in the source tree (pass --dir)")
}

/// A private copy of the binary under test for one `e2e run`: a hard link
/// next to it (instant, same filesystem), else a copy in the temp dir.
/// A rebuild during the run replaces the original file, not this one, so
/// the sandboxes do not see an "upgrade" (board re-exec, stale-agent
/// restarts, "jonggrang was upgraded" messages). Removed on drop.
struct Pinned {
    dir: PathBuf,
    path: PathBuf,
}

impl Pinned {
    fn new(exe: &Path) -> anyhow::Result<Pinned> {
        let name = format!(".jg-e2e-bin-{}", std::process::id());
        let near = exe.parent().map(|d| d.join(&name));
        for dir in near.into_iter().chain([std::env::temp_dir().join(&name)]) {
            let path = dir.join("jonggrang");
            let _ = std::fs::remove_dir_all(&dir);
            if std::fs::create_dir_all(&dir).is_err() {
                continue;
            }
            if std::fs::hard_link(exe, &path).is_ok() || std::fs::copy(exe, &path).is_ok() {
                return Ok(Pinned { dir, path });
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
        anyhow::bail!("cannot copy {} for the run", exe.display())
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The binary under test: $JG_E2E_BIN, else this one.
fn binary() -> anyhow::Result<PathBuf> {
    match std::env::var("JG_E2E_BIN") {
        Ok(b) if !b.is_empty() => {
            Ok(std::fs::canonicalize(&b).map_err(|e| anyhow::anyhow!("JG_E2E_BIN={b}: {e}"))?)
        }
        _ => Ok(std::env::current_exe()?),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Outcome {
    Pass,
    Fail,
    Skip,
    /// Failed, and marked `known_fail`.
    XFail,
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::Skip => "SKIP",
            Outcome::XFail => "XFAIL",
        }
    }
}

struct Report {
    name: String,
    outcome: Outcome,
    secs: f64,
    reason: Option<String>,
    /// For failures: the failed step, panes, ledger.
    detail: Value,
    notes: Vec<String>,
    steps: Vec<Value>,
}

fn run_all(a: RunArgs, json: bool) -> anyhow::Result<i32> {
    if let Some(k) = &a.real {
        if !jg_hook::harness::KINDS.contains(&k.as_str()) {
            anyhow::bail!(
                "--real {k}: not a harness ({})",
                jg_hook::harness::KINDS.join(" | ")
            );
        }
    }
    let exe = binary()?;
    let pinned = Pinned::new(&exe)?;
    let exe_run = pinned.path.clone();
    let all = scenario::load_dir(&scenario_dir(a.dir.as_deref())?)?;
    let chosen = scenario::select(all, &a.scenarios)?;
    let mut reports = Vec::new();
    catch_signals();
    for s in &chosen {
        if interrupted() {
            break;
        }
        if !json {
            eprintln!("{} {} {}", dim("…"), bold(&s.name), dim(&s.description));
        }
        let r = run_one(s, &exe_run, a.real.as_deref(), a.slow, a.keep, json);
        if !json {
            print_report(&r);
        }
        reports.push(r);
    }
    let count = |o: Outcome| reports.iter().filter(|r| r.outcome == o).count();
    let failed = count(Outcome::Fail);
    if json {
        crate::task::print_json(&json!({
            "binary": exe,
            "passed": count(Outcome::Pass),
            "failed": failed,
            "skipped": count(Outcome::Skip),
            "xfail": count(Outcome::XFail),
            "scenarios": reports.iter().map(|r| json!({
                "name": r.name,
                "status": r.outcome.word(),
                "secs": (r.secs * 10.0).round() / 10.0,
                "reason": r.reason,
                "detail": r.detail,
                "notes": r.notes,
                "steps": r.steps,
            })).collect::<Vec<_>>(),
        }));
    } else {
        println!(
            "\n{} passed, {} failed, {} skipped, {} known failures",
            count(Outcome::Pass),
            failed,
            count(Outcome::Skip),
            count(Outcome::XFail)
        );
    }
    Ok(if failed > 0 { 1 } else { 0 })
}

fn print_report(r: &Report) {
    let word = match r.outcome {
        Outcome::Pass => green("PASS "),
        Outcome::Fail => red("FAIL "),
        Outcome::Skip => yellow("SKIP "),
        Outcome::XFail => yellow("XFAIL"),
    };
    println!(
        "{word} {}  {}{}",
        bold(&format!("{:<18}", r.name)),
        dim(&format!("{:>6.1}s", r.secs)),
        r.reason
            .as_ref()
            .map(|x| format!("  {x}"))
            .unwrap_or_default()
    );
    if r.outcome == Outcome::Fail || r.outcome == Outcome::XFail {
        if let Some(e) = r.detail["error"].as_str() {
            for l in e.lines().take(40) {
                println!("      {l}");
            }
        }
        if r.outcome == Outcome::Fail {
            for p in r.detail["panes"].as_array().into_iter().flatten() {
                println!(
                    "      {} {}",
                    dim("── pane"),
                    p["pane"].as_str().unwrap_or("")
                );
                for l in p["tail"].as_str().unwrap_or("").lines() {
                    println!("      │ {l}");
                }
            }
            if let Some(log) = r.detail["server_log"].as_str().filter(|l| !l.is_empty()) {
                println!("      {}", dim("── candi server log"));
                for l in log.lines() {
                    println!("      │ {l}");
                }
            }
            if !r.detail["ledger"].is_null() {
                println!("      {}", dim("── ledger"));
                let text = serde_json::to_string_pretty(&r.detail["ledger"]).unwrap_or_default();
                for l in text.lines().take(60) {
                    println!("      {l}");
                }
            }
        }
    }
    for n in &r.notes {
        println!("      {} {n}", dim("note:"));
    }
}

/// Is a precondition met? `Err(reason)` skips the scenario.
fn check_requires(s: &Scenario) -> Result<(), String> {
    for r in &s.requires {
        let mut c = std::process::Command::new("sh");
        c.arg("-c")
            .arg(&r.run)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        let ok = match c.spawn() {
            Ok(mut child) => {
                let deadline = Instant::now() + Duration::from_secs(20);
                loop {
                    match child.try_wait() {
                        Ok(Some(st)) => break st.success(),
                        Ok(None) if Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(20))
                        }
                        _ => {
                            // SAFETY: kill(2) on the group made above.
                            unsafe {
                                libc::kill(-(child.id() as i32), libc::SIGKILL);
                            }
                            let _ = child.wait();
                            break false;
                        }
                    }
                }
            }
            Err(_) => false,
        };
        if !ok {
            return Err(r.reason.clone());
        }
    }
    Ok(())
}

fn run_one(
    s: &Scenario,
    exe: &Path,
    real: Option<&str>,
    slow: u64,
    keep: bool,
    json: bool,
) -> Report {
    let start = Instant::now();
    let mut report = Report {
        name: s.name.clone(),
        outcome: Outcome::Pass,
        secs: 0.0,
        reason: None,
        detail: Value::Null,
        notes: Vec::new(),
        steps: Vec::new(),
    };
    if let Err(reason) = check_requires(s) {
        report.outcome = Outcome::Skip;
        report.reason = Some(reason);
        return report;
    }
    let real = real.filter(|_| s.real_ok);
    let fakes: Vec<&str> = jg_hook::harness::KINDS
        .iter()
        .copied()
        .filter(|k| Some(*k) != real)
        .collect();
    let mut sb = match sandbox::Sandbox::create(exe, &fakes, &s.files) {
        Ok(sb) => sb,
        Err(e) => {
            report.outcome = Outcome::Fail;
            report.reason = Some(format!("sandbox: {e:#}"));
            report.detail = json!({"error": format!("{e:#}")});
            return report;
        }
    };
    // The harness the scenario's agents should use: the real one, else
    // claude (a fake). Set first, so the scenario's `env` may use it.
    sb.env
        .insert("E2E_HARNESS".into(), real.unwrap_or("claude").into());
    // The scenario file's directory, absolute: helper scripts shipped next
    // to the scenarios (e2e/*.py) are run from there.
    if let Some(dir) = s.path.parent() {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        sb.env.insert("E2E_DIR".into(), dir.display().to_string());
    }
    if let Some(k) = real {
        sb.env.insert("E2E_REAL".into(), k.into());
        report.notes.push(format!("real harness: {k}"));
    }
    for (k, v) in &s.env {
        let v = sb.expand(v);
        sb.env.insert(k.clone(), v);
    }
    let scale = (if real.is_some() { 10 } else { 1 }) * slow.max(1);
    sb.scale = scale;
    let deadline = start + Duration::from_secs(s.timeout_secs() * scale);
    let mut failure: Option<(usize, String, String)> = None;
    for (i, st) in s.steps.iter().enumerate() {
        if !st.runs(real.is_some()) {
            continue;
        }
        let t0 = Instant::now();
        if !json {
            eprint!("  {} {}", dim(&format!("{:>2}.", i + 1)), st.label());
        }
        let res = if Instant::now() >= deadline {
            Err(anyhow::anyhow!(
                "scenario timeout ({}s) reached",
                s.timeout_secs() * scale
            ))
        } else {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                steps::run(&mut sb, st, deadline)
            }))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("step panicked")))
        };
        let secs = t0.elapsed().as_secs_f64();
        if !json {
            eprintln!(
                "  {}{}",
                dim(&format!("{secs:.1}s")),
                if res.is_ok() {
                    String::new()
                } else {
                    format!(" {}", red("✗"))
                }
            );
        }
        report.steps.push(
            json!({"step": i + 1, "label": st.label(), "ok": res.is_ok(),
            "secs": (secs * 10.0).round() / 10.0}),
        );
        if let Err(e) = res {
            failure = Some((i + 1, st.label(), format!("{e:#}")));
            break;
        }
    }
    let diag = failure.as_ref().map(|_| steps::diagnostics(&sb));
    // Teardown steps: always, best effort, with their own short budget.
    let td_deadline = Instant::now() + Duration::from_secs(60);
    for st in &s.teardown {
        if let Err(e) = steps::run(&mut sb, st, td_deadline) {
            report.notes.push(format!(
                "teardown step `{}`: {}",
                st.label(),
                first_line(&format!("{e:#}"))
            ));
        }
    }
    report.notes.extend(sb.teardown(keep));
    report.secs = start.elapsed().as_secs_f64();
    if let Some((n, label, err)) = failure {
        let (panes, ledger, server_log) = diag.unwrap_or_default();
        report.detail = json!({"step": n, "label": label, "error": err,
            "panes": panes, "ledger": ledger, "server_log": server_log});
        match &s.known_fail {
            Some(why) => {
                report.outcome = Outcome::XFail;
                report.reason = Some(format!("known: {why} (step {n}: {})", first_line(&err)));
            }
            None => {
                report.outcome = Outcome::Fail;
                report.reason = Some(format!("step {n} `{label}`"));
            }
        }
    } else if let Some(why) = &s.known_fail {
        report.notes.push(format!(
            "marked known_fail ({why}) but passed: drop the mark"
        ));
    }
    report
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}
