//! `up` (start the team in herdr) and `watch` (the orchestrator loop).
use crate::board;
use crate::link::deliver_pending;
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use jg_runtime::Herdr;
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::time::{Duration, Instant};

#[derive(Args)]
pub struct UpArgs {
    /// Lead agent kind: claude | pi | none.
    #[arg(long, default_value = "claude")]
    pub lead: String,
    /// Worker kinds, comma separated (worker-1, worker-2, ...).
    #[arg(long, value_delimiter = ',', default_value = "claude,pi")]
    pub workers: Vec<String>,
    /// herdr session name (default: $HERDR_SESSION, else the default session).
    #[arg(long)]
    pub session: Option<String>,
    /// Claude: --dangerously-skip-permissions instead of acceptEdits.
    #[arg(long)]
    pub yolo: bool,
    /// Do not send the kickoff prompts.
    #[arg(long)]
    pub no_kickoff: bool,
    /// Seconds to wait for each agent to become idle.
    #[arg(long, default_value_t = 90, hide = true)]
    pub settle_secs: u64,
}

pub struct Member {
    pub name: String,
    pub role: Role,
    pub kind: String,
}

/// lead (unless none), then worker-1.. in order.
pub fn plan_team(lead: &str, workers: &[String]) -> anyhow::Result<Vec<Member>> {
    let mut team = Vec::new();
    let check = |k: &str| -> anyhow::Result<String> {
        let k = k.trim().to_lowercase();
        if crate::setup::KINDS.contains(&k.as_str()) {
            Ok(k)
        } else {
            bail!("unknown agent kind {k:?}: use claude or pi")
        }
    };
    if !lead.eq_ignore_ascii_case("none") {
        team.push(Member {
            name: "lead".into(),
            role: Role::Lead,
            kind: check(lead)?,
        });
    }
    for (i, k) in workers.iter().filter(|k| !k.trim().is_empty()).enumerate() {
        team.push(Member {
            name: format!("worker-{}", i + 1),
            role: Role::Worker,
            kind: check(k)?,
        });
    }
    if team.is_empty() {
        bail!("nobody to start: give --lead and/or --workers");
    }
    Ok(team)
}

/// CLI args for each agent kind.
pub fn agent_args(kind: &str, yolo: bool) -> Vec<String> {
    match kind {
        "claude" if yolo => vec!["--dangerously-skip-permissions".into()],
        "claude" => vec!["--permission-mode".into(), "acceptEdits".into()],
        // --approve trusts project-local files, so pi loads
        // .pi/extensions/jonggrang.ts without asking.
        "pi" => vec!["--approve".into()],
        _ => vec![],
    }
}

const TOOLS: &[&str] = &[
    "task_next",
    "task_current",
    "task_done",
    "task_block",
    "link_send",
    "link_inbox",
    "link_list",
];

pub fn kickoff_text(m: &Member) -> String {
    let base = if m.role == Role::Lead {
        "You are the lead. Plan with task_add; never edit code; watch with `jonggrang status`."
            .to_string()
    } else {
        format!(
            "You are {}, a {} worker in a jonggrang team. Loop: call task_next; work only inside \
             your leased paths; coordinate with link_send / link_inbox; when the gate should pass \
             call task_done; if it fails fix and call again; when task_next returns nothing, stop.",
            m.name, m.kind
        )
    };
    if m.kind == "claude" {
        let mut names: Vec<String> = TOOLS
            .iter()
            .map(|t| format!("mcp__jonggrang__{t}"))
            .collect();
        if m.role == Role::Lead {
            names.insert(0, "mcp__jonggrang__task_add".into());
        }
        format!(
            "{base} (These are the jonggrang MCP tools: {}.)",
            names.join(", ")
        )
    } else {
        base
    }
}

/// A first-run dialog visible in an agent's pane, and the keys that accept it.
pub fn detect_dialog(text: &str) -> Option<(&'static str, &'static [&'static str])> {
    let t = text.to_lowercase();
    // Claude: workspace trust ("Do you trust the files in this folder?" /
    // "Yes, I trust this folder"). Option 1 (trust) is preselected.
    if t.contains("trust this folder")
        || t.contains("do you trust the files")
        || (t.contains("one you trust") && t.contains("yes"))
    {
        return Some(("trust", &["Enter"]));
    }
    // Claude --dangerously-skip-permissions warning: "1. No, exit" is
    // preselected; "2. Yes, I accept" is one down.
    if t.contains("bypass permissions mode") && t.contains("yes, i accept") {
        return Some(("bypass", &["Down", "Enter"]));
    }
    // Claude project MCP approval: option 1 enables the server(s).
    if t.contains("new mcp server") && t.contains(".mcp.json") {
        return Some(("mcp", &["Enter"]));
    }
    None
}

/// (status, interactive_ready) from `agent.get`; ready defaults to true for
/// servers that do not report it.
fn managed_state(h: &Herdr, pane: &str) -> (String, bool) {
    match h.call("agent.get", json!({"target": pane})) {
        Ok(v) => {
            let a = &v["agent"];
            let st = a["agent_status"].as_str().unwrap_or("unknown").to_string();
            (st, a["interactive_ready"].as_bool().unwrap_or(true))
        }
        Err(_) => (
            h.agent_status(pane).unwrap_or_else(|_| "unknown".into()),
            false,
        ),
    }
}

/// Wait until the agent in `pane` is idle, answering first-run dialogs.
/// Returns the last status seen.
fn settle(h: &Herdr, pane: &str, name: &str, timeout: Duration) -> String {
    let start = Instant::now();
    let mut answered: HashMap<&'static str, Instant> = HashMap::new();
    let mut status = "unknown".to_string();
    while start.elapsed() < timeout {
        let (st, ready) = managed_state(h, pane);
        // herdr accepts prompts only once the managed start has finished
        // (`interactive_ready`); before that "idle" may be the shell.
        status = if st == "idle" && !ready {
            "starting".into()
        } else {
            st
        };
        // Only the bottom of the screen: an answered dialog may linger above.
        let text = h.read(pane, 30).unwrap_or_default();
        let dialog = detect_dialog(&text);
        // A dialog can look idle to the detector: idle counts once no
        // unanswered dialog is on screen.
        if status == "idle" && dialog.is_none_or(|(d, _)| answered.contains_key(d)) {
            return status;
        }
        if let Some((dialog, keys)) = dialog {
            let due = answered
                .get(dialog)
                .is_none_or(|at| at.elapsed() > Duration::from_secs(5));
            if due {
                eprintln!("  {} {name}: accepting {dialog} dialog", dim("…"));
                if let Err(e) = h.call("pane.send_keys", json!({"pane_id": pane, "keys": keys})) {
                    eprintln!("  {} {name}: send_keys: {e}", yellow("!"));
                }
                answered.insert(dialog, Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(800));
    }
    status
}

fn pane_spec(p: &Project, m: &Member, session: Option<&str>) -> PaneSpec {
    let mut env = BTreeMap::new();
    env.insert("JG_ROOT".into(), p.root.display().to_string());
    env.insert("JG_AGENT".into(), m.name.clone());
    env.insert("JG_ROLE".into(), m.role.as_str().into());
    env.insert("JG_KIND".into(), m.kind.clone());
    if let Some(s) = session {
        env.insert("HERDR_SESSION".into(), s.into());
    }
    PaneSpec {
        cwd: p.root.clone(),
        env,
    }
}

/// herdr agent names are unique per session: use ours, or prefix with the
/// project when it is taken.
fn herdr_name(h: &Herdr, project: &str, name: &str) -> String {
    let taken = |n: &str| h.call("agent.get", json!({"target": n})).is_ok();
    if !taken(name) {
        return name.to_string();
    }
    let slug: String = project
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    let mut n = format!("{slug}-{name}");
    if !n.starts_with(|c: char| c.is_ascii_lowercase()) {
        n = format!("jg-{n}");
    }
    n.chars().take(32).collect()
}

pub fn up(p: &Project, a: UpArgs, json: bool) -> anyhow::Result<i32> {
    let team = plan_team(&a.lead, &a.workers)?;
    let session = a.session.clone().or_else(|| {
        std::env::var("HERDR_SESSION")
            .ok()
            .filter(|s| !s.is_empty())
    });
    if let Some(s) = &a.session {
        // Herdr::connect resolves the socket from HERDR_SESSION.
        std::env::set_var("HERDR_SESSION", s);
    }
    let h = Herdr::connect().context("herdr")?;
    let project = p.name();
    let label = format!("jonggrang:{project}");

    // Workspace + panes: first member in the root pane, then a spiral of
    // splits (right, down, right, ...) so panes stay roughly square.
    let specs: Vec<PaneSpec> = team
        .iter()
        .map(|m| pane_spec(p, m, session.as_deref()))
        .collect();
    let (ws, first) = h.create_workspace(&label, &specs[0])?;
    let mut panes = vec![first];
    for (i, spec) in specs.iter().enumerate().skip(1) {
        let dir = if i % 2 == 1 { "right" } else { "down" };
        let target = panes[i - 1].clone();
        panes.push(h.split(&target, dir, spec)?);
    }

    // Register, then start.
    let mut started = Vec::new();
    for (m, pane) in team.iter().zip(&panes) {
        p.ledger.register_agent(AgentInfo {
            name: m.name.clone(),
            role: m.role,
            kind: m.kind.clone(),
            pane_id: Some(pane.clone()),
            status: "starting".into(),
            context_used: None,
            last_seen: now(),
        })?;
        let hname = herdr_name(&h, &project, &m.name);
        let args = agent_args(&m.kind, a.yolo);
        if !json {
            println!(
                "{} {} {} in pane {}  {}",
                cyan("▶"),
                bold(&pad(&m.name, 9)),
                pad(&m.kind, 6),
                pane,
                dim(&format!("{} {}", m.kind, args.join(" ")))
            );
        }
        h.start_agent(pane, &hname, &m.kind, &args)
            .with_context(|| format!("start {} in {pane}", m.name))?;
        let _ = p.ledger.emit(
            "agent.started",
            None,
            Some(&m.name),
            json!({"kind": m.kind, "pane": pane, "workspace": ws}),
        );
        started.push(hname);
    }

    // Wait for each to be idle (answering trust dialogs), then kick off.
    let mut ready = Vec::new();
    for (m, pane) in team.iter().zip(&panes) {
        let st = settle(&h, pane, &m.name, Duration::from_secs(a.settle_secs));
        let _ = p.ledger.heartbeat(&m.name, Some(&st), None);
        let mut kicked = false;
        if st == "idle" && !a.no_kickoff {
            let text = kickoff_text(m);
            for attempt in 1..=3 {
                match h.prompt(pane, &text) {
                    Ok(()) => {
                        kicked = true;
                        break;
                    }
                    Err(e) if attempt == 3 => {
                        eprintln!("  {} {}: kickoff failed: {e}", yellow("!"), m.name)
                    }
                    Err(_) => std::thread::sleep(Duration::from_secs(2)),
                }
            }
        } else if st != "idle" {
            eprintln!(
                "  {} {} is {st} after {}s: check its pane{}",
                yellow("!"),
                m.name,
                a.settle_secs,
                if a.no_kickoff {
                    ""
                } else {
                    "; no kickoff sent"
                }
            );
        }
        if !json {
            println!(
                "{} {}  {}{}",
                if st == "idle" {
                    green("✔")
                } else {
                    yellow("!")
                },
                bold(&pad(&m.name, 9)),
                agent_status(&st),
                if kicked {
                    dim("  kickoff sent")
                } else {
                    String::new()
                }
            );
        }
        ready.push(
            json!({"name": m.name, "kind": m.kind, "role": m.role.as_str(),
            "pane_id": pane, "herdr_name": started[ready.len()], "status": st, "kickoff": kicked}),
        );
    }

    let attach = match &session {
        Some(s) => format!("herdr session attach {s}"),
        None => "herdr".to_string(),
    };
    if json {
        print_json(&json!({"workspace": ws, "label": label, "session": session,
            "attach": attach, "agents": ready}));
    } else {
        println!("\n{} workspace {} ({})", green("✔"), bold(&ws), dim(&label));
        println!("  attach:  {}", cyan(&attach));
        println!("  board:   {}", cyan("jonggrang watch"));
    }
    Ok(0)
}

/// The ready task `info` would get from `next_task`, without claiming it.
fn candidate<'a>(info: &AgentInfo, ready: &'a [Task], leases: &[Lease]) -> Option<&'a Task> {
    ready.iter().find(|t| {
        t.role == info.role
            && t.agent.as_deref().is_none_or(|k| k == info.kind)
            && !t
                .paths
                .iter()
                .any(|g| leases.iter().any(|l| jg_core::globs_overlap(g, &l.glob)))
    })
}

pub fn watch(p: &Project, interval: u64, json: bool) -> anyhow::Result<i32> {
    let interval = Duration::from_secs(interval.max(1));
    let mut nudged: HashSet<(String, String)> = HashSet::new();
    let mut log: Vec<String> = Vec::new();
    let note = |log: &mut Vec<String>, s: String| {
        if json {
            println!("{}", json!({"at": now(), "action": s}));
        }
        log.push(format!("{} {s}", dim(&clock())));
        let n = log.len();
        if n > 6 {
            log.drain(..n - 6);
        }
    };
    loop {
        let h = crate::link::herdr();
        let agents = p.ledger.list_agents()?;
        let mut live: HashMap<String, String> = HashMap::new();
        if let Some(h) = &h {
            for a in &agents {
                if let Some(pane) = a.pane_id.as_deref() {
                    if let Ok(st) = h.agent_status(pane) {
                        live.insert(a.name.clone(), st);
                    }
                }
            }
            // Deliver pending messages to idle agents.
            for a in &agents {
                if live.get(&a.name).map(String::as_str) != Some("idle") {
                    continue;
                }
                match deliver_pending(h, &p.ledger, &p.inbox, &a.name) {
                    Ok(true) => {
                        live.insert(a.name.clone(), "working".into());
                        note(&mut log, format!("delivered messages to {}", a.name));
                    }
                    Ok(false) => {}
                    Err(e) => note(&mut log, format!("delivery to {} failed: {e}", a.name)),
                }
            }
            // Nudge idle workers without a task toward a ready task.
            let ready = p.ledger.ready_tasks()?;
            let leases = p.ledger.leases()?;
            let mut offered: HashSet<String> = HashSet::new();
            for a in agents.iter().filter(|a| a.role != Role::Lead) {
                if live.get(&a.name).map(String::as_str) != Some("idle") {
                    continue;
                }
                if p.ledger.current_task(&a.name)?.is_some() {
                    continue;
                }
                let rest: Vec<Task> = ready
                    .iter()
                    .filter(|t| !offered.contains(&t.id))
                    .cloned()
                    .collect();
                let Some(t) = candidate(a, &rest, &leases) else {
                    continue;
                };
                offered.insert(t.id.clone());
                if !nudged.insert((a.name.clone(), t.id.clone())) {
                    continue;
                }
                let Some(pane) = a.pane_id.as_deref() else {
                    continue;
                };
                match h.prompt(pane, "There is a ready task for you: call task_next.") {
                    Ok(()) => {
                        live.insert(a.name.clone(), "working".into());
                        note(&mut log, format!("nudged {} toward {}", a.name, t.id));
                    }
                    Err(e) => note(&mut log, format!("nudge {} failed: {e}", a.name)),
                }
            }
        }

        let snap = board::snapshot(p, 8)?;
        let all_done =
            !snap.tasks.is_empty() && snap.tasks.iter().all(|t| t.status == TaskStatus::Done);
        if !json {
            let mut frame = board::render(p, &snap, Some(&live));
            if !log.is_empty() {
                frame.push_str(&format!(" {}\n", bold("WATCH")));
                for l in &log {
                    frame.push_str(&format!("   {l}\n"));
                }
            }
            let herdr_note = if h.is_some() {
                String::new()
            } else {
                format!("  {}", yellow("herdr not reachable: board only"))
            };
            let mut o = std::io::stdout();
            let _ = writeln!(
                o,
                "\x1b[H\x1b[2J{frame}{}{herdr_note}",
                dim("  watching · Ctrl-C to stop")
            );
            let _ = o.flush();
        }
        if all_done {
            summary(p, &snap, json);
            return Ok(0);
        }
        std::thread::sleep(interval);
    }
}

fn summary(p: &Project, s: &board::Snapshot, json: bool) {
    if json {
        let tasks: Vec<_> = s
            .tasks
            .iter()
            .map(
                |t| json!({"id": t.id, "title": t.title, "assignee": t.assignee, "commit": t.note}),
            )
            .collect();
        println!(
            "{}",
            json!({"done": true, "project": p.name(), "tasks": tasks})
        );
        return;
    }
    println!(
        "\n {} all {} task(s) done in {}",
        green("✔"),
        s.tasks.len(),
        bold(&p.name())
    );
    for t in &s.tasks {
        println!(
            "   {} {}  {}  {}  {}",
            green("✔"),
            bold(&t.id),
            pad(&trunc(&t.title, 36), 36),
            magenta(t.assignee.as_deref().unwrap_or("—")),
            dim(&t
                .note
                .as_deref()
                .map(|c| format!("commit {c}"))
                .unwrap_or_default())
        );
    }
}

/// HH:MM:SS (UTC).
fn clock() -> String {
    let s = now().rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_names_and_args() {
        let t = plan_team("claude", &["claude".into(), "pi".into()]).unwrap();
        let names: Vec<_> = t.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["lead", "worker-1", "worker-2"]);
        assert_eq!(t[0].role, Role::Lead);
        assert!(plan_team("none", &[]).is_err());
        assert!(plan_team("codex", &[]).is_err());
        assert_eq!(
            agent_args("claude", false),
            ["--permission-mode", "acceptEdits"]
        );
        assert_eq!(
            agent_args("claude", true),
            ["--dangerously-skip-permissions"]
        );
        assert_eq!(agent_args("pi", false), ["--approve"]);
    }

    #[test]
    fn dialogs() {
        assert_eq!(
            detect_dialog("Do you trust the files in this folder?\n❯ 1. Yes, proceed").map(|d| d.0),
            Some("trust")
        );
        assert_eq!(
            detect_dialog("Quick safety check\n ❯ 1. Yes, I trust this folder\n   2. No, exit")
                .map(|d| d.0),
            Some("trust")
        );
        assert_eq!(
            detect_dialog("WARNING: Claude Code running in Bypass Permissions mode\n❯ 1. No, exit\n  2. Yes, I accept")
                .map(|d| d.1),
            Some(&["Down", "Enter"][..])
        );
        assert_eq!(
            detect_dialog("> try \"write a test\"\n? for shortcuts"),
            None
        );
    }

    #[test]
    fn kickoff_mentions_mcp_names_for_claude() {
        let w = Member {
            name: "worker-1".into(),
            role: Role::Worker,
            kind: "claude".into(),
        };
        let k = kickoff_text(&w);
        assert!(k.starts_with("You are worker-1, a claude worker in a jonggrang team."));
        assert!(k.contains("mcp__jonggrang__task_next"));
        let p = Member {
            name: "worker-2".into(),
            role: Role::Worker,
            kind: "pi".into(),
        };
        assert!(!kickoff_text(&p).contains("mcp__"));
    }
}
