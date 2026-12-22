//! `up` (start the team in candi) and `watch` (the orchestrator loop).
use crate::board;
use crate::engine::Engine;
use crate::engine::Kickoff;
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use jg_runtime::{Candi, Readiness};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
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
    /// candi session name (default: $CANDI_SESSION, else `jonggrang`). Its
    /// server is started when none is running.
    #[arg(long)]
    pub session: Option<String>,
    /// Ask instead of automating: Claude runs with acceptEdits (prompts for
    /// shell commands) and the "trust this folder" dialog is left to you.
    /// Default is full automation: no permission prompts, trust accepted;
    /// jonggrang's hooks (leases, secrets) stay the guardrail.
    #[arg(long)]
    pub ask: bool,
    /// Kept for compatibility: automation is now the default.
    #[arg(long, hide = true)]
    pub yolo: bool,
    /// Do not send the kickoff prompts.
    #[arg(long)]
    pub no_kickoff: bool,
    /// Do not open the second tab `files` (the file viewer at the project root).
    #[arg(long)]
    pub no_files: bool,
    /// Seconds to wait for each agent to become idle.
    #[arg(long, default_value_t = 90, hide = true)]
    pub settle_secs: u64,
}

pub struct Member {
    /// Stable agent id (`JG_AGENT`), set by [`assign_ids`] before the panes
    /// are made; empty until then.
    pub id: String,
    /// Display name (lead, worker-1, …).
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
            id: String::new(),
            name: "lead".into(),
            role: Role::Lead,
            kind: check(lead)?,
        });
    }
    for (i, k) in workers.iter().filter(|k| !k.trim().is_empty()).enumerate() {
        team.push(Member {
            id: String::new(),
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

/// CLI args for each agent kind: permissions/trust, plus the appended
/// system prompt pointing at the skill (see [`skill_system_prompt`]).
pub fn agent_args(kind: &str, yolo: bool) -> Vec<String> {
    let mut args: Vec<String> = match kind {
        "claude" if yolo => vec!["--dangerously-skip-permissions".into()],
        "claude" => vec!["--permission-mode".into(), "acceptEdits".into()],
        // --approve trusts project-local files, so pi loads
        // .pi/extensions/jonggrang.ts without asking.
        "pi" => vec!["--approve".into()],
        _ => return vec![],
    };
    // Both Claude Code and Pi take `--append-system-prompt <text>`. candi
    // shell-quotes each argument; it must stay one line (no control chars).
    args.push("--append-system-prompt".into());
    args.push(skill_system_prompt(&jg_hook::skill_command()));
    args
}

/// `args` for display: the appended system prompt as `…`.
fn shown_args(args: &[String]) -> String {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        out.push(a.as_str());
        if a == "--append-system-prompt" {
            it.next();
            out.push("…");
        }
    }
    out.join(" ")
}

/// The short instruction appended to every managed agent's system prompt:
/// read the playbook before anything else. One line, no quotes.
pub fn skill_system_prompt(cmd: &str) -> String {
    format!(
        "You are an agent in a jonggrang team: several coding agents share this one checkout, \
         coordinated by tasks, file leases, a gate and messages. Before anything else, run `{cmd}` \
         in the shell and follow it; `{cmd} <topic>` gives details (`{cmd} --list` lists topics)."
    )
}

/// How long `up` keeps retrying a refused kickoff (`agent_not_ready` /
/// `agent_not_found`) after the agent looked ready.
const KICKOFF_WAIT: Duration = Duration::from_secs(90);

const TOOLS: &[&str] = &[
    "task_next",
    "task_current",
    "task_done",
    "task_block",
    "task_wait",
    "link_send",
    "link_inbox",
    "link_list",
    "mem_search",
    "mem_get",
    "mem_add",
];

pub fn kickoff_text(m: &Member) -> String {
    let pointer = jg_hook::skill_pointer();
    let base = if m.role == Role::Lead {
        "You are the lead. Plan with task_add; never edit code; watch with `jonggrang status`. \
         You get `[jonggrang] board update` messages when tasks finish, block, fail their gate, \
         wait on each other, resume, are reclaimed or deadlock."
            .to_string()
    } else {
        format!(
            "You are {}, a {} worker in a jonggrang team. Loop: call task_next; work only inside \
             your leased paths; coordinate with link_send / link_inbox; run the task's gate \
             command yourself until it passes, then call task_done (a failed gate there moves the \
             task to review and releases its leases); when task_next returns nothing, stop. \
             If you need another task's work first (its files are leased), call task_wait \
             {{on: \"tN\"}} (or {{path: ...}}) with a reason and end your turn: you keep your task \
             and are woken with a `▶ resume` prompt when it is done. \
             task_next shows the project memory for your paths (mem_search / mem_get for more). \
             When you finish, pass learnings to task_done: decisions, gotchas, conventions others \
             must know — not a diary.",
            m.name, m.kind
        )
    };
    let base = format!("{base} {pointer}");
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
        let names: Vec<String> = TOOLS.iter().map(|t| format!("jg_{t}")).collect();
        format!("{base} (Your jonggrang tools: {}.)", names.join(", "))
    }
}

/// A first-run dialog visible in an agent's pane, and the keys that accept it.
///
/// The keys depend on which option is highlighted (`❯`): Claude preselects
/// "No, exit" on some dialogs (e.g. trust when the folder declares hooks), so
/// pressing Enter blindly would quit the agent.
pub fn detect_dialog(text: &str) -> Option<(&'static str, Vec<&'static str>)> {
    let t = text.to_lowercase();
    let name = if t.contains("trust this folder") || t.contains("do you trust the files") {
        "trust"
    } else if t.contains("bypass permissions mode") && t.contains("yes, i accept") {
        "bypass"
    } else if t.contains("new mcp server") && t.contains(".mcp.json") {
        "mcp"
    } else {
        return None;
    };
    let highlighted = t.lines().find(|l| l.contains('❯')).unwrap_or("");
    let declines = ["no,", "no ", "exit", "without", "don't", "do not"]
        .iter()
        .any(|w| highlighted.contains(w));
    let keys = if declines {
        vec!["Down", "Enter"]
    } else {
        vec!["Enter"]
    };
    Some((name, keys))
}

/// The agent quit back to the shell (e.g. a declined dialog).
fn agent_exited(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("didn't start because") || t.contains("claude code exited")
}

/// candi only starts an agent in a pane whose shell is the sole foreground
/// process. A freshly created pane is still running the shell's startup
/// files, so `agent_pane_busy` is expected for a few seconds: retry for 30s.
fn start_when_shell_ready(
    h: &Candi,
    pane: &str,
    name: &str,
    kind: &str,
    args: &[String],
) -> jg_proto::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match h.start_agent(pane, name, kind, args) {
            Err(e) if e.to_string().contains("agent_pane_busy") && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(500));
            }
            other => return other,
        }
    }
}

/// Wait until the agent is ready for prompts, answering first-run dialogs
/// in its pane. Readiness is asked by *pane id* (`agent.get <pane>`), which
/// is stable: candi may drop the agent's name (e.g. after Claude's trust
/// dialog). Ready = status idle or done (Pi) and interactive (see
/// `jg_runtime::readiness_of`); right after `agent.start` the shell can look
/// idle, but the managed launch is still pending then. Returns "idle" when
/// ready, else the last status seen.
fn settle(h: &Candi, pane: &str, name: &str, timeout: Duration, trust: bool) -> String {
    let start = Instant::now();
    let mut answered: HashMap<&'static str, Instant> = HashMap::new();
    let mut status = "unknown".to_string();
    while start.elapsed() < timeout {
        status = match h.readiness(pane) {
            Ok(Readiness::Ready) => "idle".into(),
            Ok(Readiness::Starting(st)) => st,
            Err(_) => h.agent_status(pane).unwrap_or_else(|_| "unknown".into()),
        };
        // Only the bottom of the screen: an answered dialog may linger above.
        let text = h.read(pane, 30).unwrap_or_default();
        if agent_exited(&text) {
            eprintln!("  {} {name}: the agent exited (see its pane)", yellow("!"));
            return "exited".into();
        }
        let dialog = detect_dialog(&text);
        // A dialog can look idle to the detector: idle counts once no
        // unanswered dialog is on screen.
        if status == "idle"
            && dialog
                .as_ref()
                .is_none_or(|(d, _)| answered.contains_key(d))
        {
            return status;
        }
        if let Some((dialog, keys)) = dialog {
            // Trusting a folder lets its hooks and MCP servers run: that is
            // the human's call unless they passed --trust.
            if dialog == "trust" && !trust {
                eprintln!(
                    "  {} {name}: Claude asks whether to trust this folder. Attach and answer it, \
                     or rerun `up` without --ask to accept it for you.",
                    yellow("!")
                );
                return "needs-trust".into();
            }
            let due = answered
                .get(dialog)
                .is_none_or(|at| at.elapsed() > Duration::from_secs(5));
            if due {
                eprintln!(
                    "  {} {name}: accepting {dialog} dialog ({})",
                    dim("…"),
                    keys.join(" ")
                );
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

/// Give each member its stable id: an agent already known by that name (a
/// re-run of `up`) keeps its id; a new one is registered (status
/// "starting", no pane yet) and gets a fresh `a<N>`. Runs before the panes
/// exist because their env carries `JG_AGENT` = the id.
pub fn assign_ids(p: &Project, team: &mut [Member]) -> anyhow::Result<()> {
    for m in team.iter_mut() {
        if p.ledger.resolve_agent(&m.name)?.is_none() {
            p.ledger.register_agent(AgentInfo {
                id: String::new(),
                name: m.name.clone(),
                aliases: vec![],
                role: m.role,
                kind: m.kind.clone(),
                pane_id: None,
                status: "starting".into(),
                context_used: None,
                last_seen: now(),
            })?;
        }
        m.id = p
            .ledger
            .resolve_agent(&m.name)?
            .with_context(|| format!("agent {} was not registered", m.name))?;
    }
    Ok(())
}

fn pane_spec(
    p: &Project,
    m: &Member,
    session: Option<&str>,
    socket: Option<&std::path::Path>,
) -> PaneSpec {
    let mut env = BTreeMap::new();
    env.insert("JG_ROOT".into(), p.root.display().to_string());
    env.insert("JG_AGENT".into(), m.id.clone());
    env.insert("JG_ROLE".into(), m.role.as_str().into());
    env.insert("JG_KIND".into(), m.kind.clone());
    if let Some(s) = session {
        env.insert("CANDI_SESSION".into(), s.into());
    }
    if let Some(sock) = socket {
        env.insert("CANDI_SOCKET_PATH".into(), sock.display().to_string());
    }
    PaneSpec {
        cwd: p.root.clone(),
        env,
    }
}

/// candi agent names are unique per session: use ours, or prefix with the
/// project when it is taken.
fn candi_name(h: &Candi, project: &str, name: &str) -> String {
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

/// A pane in the `up` layout: a team member (index into the team) or the
/// board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Member(usize),
    Board,
}

/// One `pane.split`: split `target` in `dir`; `target` keeps `ratio` of the
/// space and `new` gets the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitStep {
    pub target: Slot,
    pub dir: &'static str,
    pub ratio: f32,
    pub new: Slot,
}

/// Share of the width the agent column keeps; the board gets the rest.
pub const AGENTS_RATIO: f32 = 0.64;
/// Share of the agent column's height the lead keeps above the workers.
pub const LEAD_RATIO: f32 = 0.34;

/// The splits that turn member 0's pane into the full layout:
///
/// ```text
/// ┌──────── lead ────────┬───────┐
/// ├─ worker-1 ┬ worker-2 ┤ board │   workers stacked when ≤ 2,
/// ├─ worker-3 ┴──────────┤       │   two per row when ≥ 3
/// └──────────────────────┴───────┘
/// ```
/// Members are numbered as in [`plan_team`]: lead first when present.
pub fn plan_layout(has_lead: bool, workers: usize) -> Vec<SplitStep> {
    let mut steps = vec![SplitStep {
        target: Slot::Member(0),
        dir: "right",
        ratio: AGENTS_RATIO,
        new: Slot::Board,
    }];
    let off = usize::from(has_lead);
    if workers == 0 {
        return steps;
    }
    let w = |i: usize| Slot::Member(off + i);
    if has_lead {
        steps.push(SplitStep {
            target: Slot::Member(0),
            dir: "down",
            ratio: LEAD_RATIO,
            new: w(0),
        });
    }
    let per_row = if workers <= 2 { 1 } else { 2 };
    let rows = workers.div_ceil(per_row);
    // Rows top to bottom: each split keeps 1/(rows left) for the row above.
    for r in 1..rows {
        steps.push(SplitStep {
            target: w((r - 1) * per_row),
            dir: "down",
            ratio: 1.0 / (rows - r + 1) as f32,
            new: w(r * per_row),
        });
    }
    for r in 0..rows {
        let head = r * per_row;
        if per_row == 2 && head + 1 < workers {
            steps.push(SplitStep {
                target: w(head),
                dir: "right",
                ratio: 0.5,
                new: w(head + 1),
            });
        }
    }
    steps
}

/// Shell-quote one word for `sh`.
fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub fn up(p: &Project, a: UpArgs, json: bool) -> anyhow::Result<i32> {
    let mut team = plan_team(&a.lead, &a.workers)?;
    let name = a
        .session
        .clone()
        .or_else(|| {
            std::env::var("CANDI_SESSION")
                .ok()
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| crate::runtime::DEFAULT_SESSION.to_string());
    // A session always wins over an inherited CANDI_SOCKET_PATH: when
    // jonggrang itself runs inside a candi pane, that variable points at the
    // user's own session, and the team must not land there.
    let (h, started) = crate::runtime::ensure_server(&name, &p.root)
        .with_context(|| format!("candi session `{name}`"))?;
    if started && !json {
        eprintln!(
            "{} started candi server for session {}",
            dim("·"),
            bold(&name)
        );
    }
    let session = Some(name);
    let project = p.name();
    let label = format!("jonggrang:{project}");

    assign_ids(p, &mut team)?;
    // Workspace: member 0 in the root pane, then the planned splits.
    let specs: Vec<PaneSpec> = team
        .iter()
        .map(|m| pane_spec(p, m, session.as_deref(), Some(h.socket_path())))
        .collect();
    let board_spec = board_spec(p, session.as_deref(), h.socket_path());
    let (ws, first) = h.create_workspace(&label, &specs[0])?;
    let mut pane_of: HashMap<Slot, String> = HashMap::from([(Slot::Member(0), first)]);
    let has_lead = team.first().is_some_and(|m| m.role == Role::Lead);
    let n_workers = team.len() - usize::from(has_lead);
    for st in plan_layout(has_lead, n_workers) {
        let target = pane_of[&st.target].clone();
        let spec = match st.new {
            Slot::Member(i) => &specs[i],
            Slot::Board => &board_spec,
        };
        let id = h
            .split_ratio(&target, st.dir, spec, st.ratio)
            .with_context(|| format!("split {target} {}", st.dir))?;
        pane_of.insert(st.new, id);
    }
    let panes: Vec<String> = (0..team.len())
        .map(|i| pane_of[&Slot::Member(i)].clone())
        .collect();
    let board = pane_of[&Slot::Board].clone();
    std::fs::write(
        crate::link::runtime_file(&p.root),
        serde_json::to_string_pretty(&json!({
            "socket": h.socket_path(),
            "session": session,
            "workspace": ws,
            "board_pane": board,
        }))?,
    )?;
    let _ = h.set_title(&board, crate::engine::BOARD_TITLE);

    // Register (status "starting": the board neither nudges nor delivers to
    // them until the kickoff is done), title, start.
    let hnames: Vec<String> = team
        .iter()
        .map(|m| candi_name(&h, &project, &m.name))
        .collect();
    let mut started = Vec::new();
    for ((m, pane), hname) in team.iter().zip(&panes).zip(&hnames) {
        let info = AgentInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            aliases: vec![],
            role: m.role,
            kind: m.kind.clone(),
            pane_id: Some(pane.clone()),
            status: "starting".into(),
            context_used: None,
            last_seen: now(),
        };
        let _ = h.set_title(pane, &crate::engine::pane_title(&info, None));
        p.ledger.register_agent(info)?;
        if a.no_kickoff {
            p.ledger.take_meta(&crate::engine::kickoff_key(&m.id))?;
        } else {
            crate::engine::set_kickoff(p, &m.id, &kickoff_text(m), hname)?;
        }
    }
    // The board runs while the team starts.
    let exe = std::env::current_exe()
        .map(|e| e.display().to_string())
        .unwrap_or_else(|_| "jonggrang".into());
    if let Err(e) = h.run_in_pane(&board, &format!("exec {} board", sh_quote(&exe))) {
        eprintln!("  {} board pane: {e}", yellow("!"));
    }
    // Second tab: the file viewer at the project root, left in the background.
    let files_pane = if a.no_files {
        None
    } else {
        files_tab(&h, &ws, p, json)
    };
    for ((m, pane), hname) in team.iter().zip(&panes).zip(&hnames) {
        let args = agent_args(&m.kind, !a.ask);
        if !json {
            println!(
                "{} {} {} in pane {}  {}",
                cyan("▶"),
                bold(&pad(&m.name, 9)),
                pad(&m.kind, 6),
                pane,
                dim(&format!("{} {}", m.kind, shown_args(&args)))
            );
        }
        start_when_shell_ready(&h, pane, hname, &m.kind, &args)
            .with_context(|| format!("start {} in {pane}", m.name))?;
        let _ = p.ledger.emit(
            "agent.started",
            None,
            Some(&m.id),
            json!({"kind": m.kind, "pane": pane, "workspace": ws, "candi_name": hname}),
        );
        started.push(hname.clone());
    }

    // Wait for each to be ready (answering dialogs), then kick off. The
    // kickoff was recorded as pending at registration; whoever delivers it
    // takes it, so if this fails the board delivers it later, once.
    let mut ready = Vec::new();
    for ((m, pane), hname) in team.iter().zip(&panes).zip(&started) {
        let st = settle(
            &h,
            pane,
            &m.name,
            Duration::from_secs(a.settle_secs),
            !a.ask,
        );
        let mut kicked = false;
        let mut pending = false;
        if st == "idle" {
            // candi may have dropped the name on the way: put it back.
            let _ = h.rename_agent(pane, hname);
        }
        if !a.no_kickoff {
            let info = p.ledger.get_agent(&m.id)?;
            if st == "idle" {
                match crate::engine::deliver_kickoff(p, &h, &info, KICKOFF_WAIT) {
                    Kickoff::Sent => kicked = true,
                    Kickoff::NotPending => {}
                    Kickoff::Failed(e) => {
                        pending = true;
                        eprintln!(
                            "  {} {}: kickoff not sent yet ({e}); the board will deliver it \
                             when the agent is ready",
                            yellow("!"),
                            m.name
                        );
                    }
                }
            } else {
                pending = true;
            }
        }
        if st != "idle" {
            eprintln!(
                "  {} {} is {st} after {}s: check its pane{}",
                yellow("!"),
                m.name,
                a.settle_secs,
                if pending {
                    "; the board will send the kickoff when it is ready"
                } else {
                    ""
                }
            );
        }
        // Leaves "starting": from here on the board may deliver/nudge (and
        // sends a pending kickoff first).
        let _ = p
            .ledger
            .heartbeat(&m.id, Some(if kicked { "working" } else { &st }), None);
        if !json {
            println!(
                "{} {}  {}{}",
                if kicked { green("✔") } else { yellow("!") },
                bold(&pad(&m.name, 9)),
                agent_status(&st),
                if kicked {
                    dim("  kickoff sent")
                } else if pending {
                    dim("  kickoff pending (board delivers it)")
                } else {
                    String::new()
                }
            );
        }
        ready.push(
            json!({"name": m.name, "kind": m.kind, "role": m.role.as_str(),
            "pane_id": pane, "candi_name": hname, "status": st, "kickoff": kicked,
            "kickoff_pending": pending}),
        );
    }

    let attach = match session.as_deref() {
        Some(crate::runtime::DEFAULT_SESSION) => "jonggrang attach".to_string(),
        Some(s) => format!("jonggrang attach --session {s}"),
        None => "jonggrang attach".to_string(),
    };
    if json {
        print_json(&json!({"workspace": ws, "label": label, "session": session,
            "attach": attach, "board_pane": board, "files_pane": files_pane,
            "agents": ready}));
    } else {
        println!("\n{} workspace {} ({})", green("✔"), bold(&ws), dim(&label));
        println!("  attach:  {}", cyan(&attach));
        println!(
            "  board:   pane {} ({})",
            bold(&board),
            dim("jonggrang board")
        );
        if let Some(fp) = &files_pane {
            println!(
                "  files:   tab {} pane {} ({})",
                bold(crate::files::FILES_TAB),
                bold(fp),
                dim("jonggrang files")
            );
        }
    }
    Ok(0)
}

/// Open the `files` tab (the file viewer at the project root) without
/// focusing it. A failure is a warning: the team still starts.
fn files_tab(h: &Candi, ws: &str, p: &Project, json: bool) -> Option<String> {
    let exe = crate::files::self_exe();
    match crate::files::open_tab(h, ws, &p.root, &exe, None, false, &p.root, false) {
        Ok(crate::files::Opened::Created { pane, .. }) => {
            if !json {
                println!(
                    "{} {} viewer in tab {}  {}",
                    cyan("▶"),
                    bold(&pad("files", 9)),
                    crate::files::FILES_TAB,
                    dim("jonggrang files")
                );
            }
            Some(pane)
        }
        Ok(crate::files::Opened::Focused(_)) => None,
        Err(e) => {
            eprintln!("  {} files tab: {e:#}", yellow("!"));
            None
        }
    }
}

/// The board pane: same project and candi socket, no agent identity.
fn board_spec(p: &Project, session: Option<&str>, socket: &std::path::Path) -> PaneSpec {
    let mut env = BTreeMap::new();
    env.insert("JG_ROOT".into(), p.root.display().to_string());
    env.insert("CANDI_SOCKET_PATH".into(), socket.display().to_string());
    if let Some(s) = session {
        env.insert("CANDI_SESSION".into(), s.into());
    }
    PaneSpec {
        cwd: p.root.clone(),
        env,
    }
}

pub fn watch(p: &Project, interval: u64, json: bool) -> anyhow::Result<i32> {
    let interval = Duration::from_secs(interval.max(1));
    let mut engine = Engine::new(json);
    loop {
        let round = engine.tick(p)?;
        let snap = board::snapshot(p, 8)?;
        if !json {
            let mut frame = board::render(p, &snap, Some(&round.live));
            if !engine.log.is_empty() {
                frame.push_str(&format!(" {}\n", bold("WATCH")));
                for (at, l) in engine.log.iter().rev().take(6).rev() {
                    frame.push_str(&format!("   {} {l}\n", dim(&clock(*at))));
                }
            }
            let candi_note = if round.candi {
                String::new()
            } else {
                format!("  {}", yellow("candi not reachable: board only"))
            };
            let mut o = std::io::stdout();
            let _ = writeln!(
                o,
                "\x1b[H\x1b[2J{frame}{}{candi_note}",
                dim("  watching · Ctrl-C to stop")
            );
            let _ = o.flush();
        }
        if board::all_done(&snap.tasks) {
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

/// HH:MM:SS in local time (UTC if the local zone can't be read).
pub fn clock(at: i64) -> String {
    let t: libc::time_t = at as libc::time_t;
    // SAFETY: localtime_r only writes into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // Tests (board snapshots) stay zone-independent.
    if cfg!(test) || unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        let s = at.rem_euclid(86_400);
        return format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    }
    format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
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
        let sp = skill_system_prompt(&jg_hook::skill_command());
        assert_eq!(
            agent_args("claude", false),
            [
                "--permission-mode",
                "acceptEdits",
                "--append-system-prompt",
                sp.as_str()
            ]
        );
        assert_eq!(
            agent_args("claude", true),
            [
                "--dangerously-skip-permissions",
                "--append-system-prompt",
                &sp
            ]
        );
        assert_eq!(
            agent_args("pi", false),
            ["--approve", "--append-system-prompt", &sp]
        );
        // One line, nothing candi refuses, no quote characters.
        assert!(!sp.chars().any(char::is_control) && !sp.contains(['\'', '"']));
        assert!(skill_system_prompt("jonggrang skill").contains("run `jonggrang skill`"));
    }

    fn steps(has_lead: bool, workers: usize) -> Vec<(Slot, &'static str, Slot)> {
        plan_layout(has_lead, workers)
            .into_iter()
            .map(|s| (s.target, s.dir, s.new))
            .collect()
    }

    #[test]
    fn layout_plans() {
        use Slot::*;
        // Board always first, to the right of member 0, 36% wide.
        let p = plan_layout(true, 2);
        assert_eq!(p[0].new, Board);
        assert!((p[0].ratio - 0.64).abs() < 1e-6);
        // lead + 2 workers: lead on top, workers stacked below.
        assert_eq!(
            steps(true, 2),
            [
                (Member(0), "right", Board),
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(2)),
            ]
        );
        // No lead, one worker: just the board.
        assert_eq!(steps(false, 1), [(Member(0), "right", Board)]);
        // lead + 4 workers: 2×2 grid under the lead.
        assert_eq!(
            steps(true, 4),
            [
                (Member(0), "right", Board),
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(3)),
                (Member(1), "right", Member(2)),
                (Member(3), "right", Member(4)),
            ]
        );
        // 3 workers, no lead: two on top, one full-width below.
        assert_eq!(
            steps(false, 3),
            [
                (Member(0), "right", Board),
                (Member(0), "down", Member(2)),
                (Member(0), "right", Member(1)),
            ]
        );
        // 6 workers: three equal rows (1/3, then 1/2 of the rest).
        let p = plan_layout(false, 6);
        let downs: Vec<f32> = p
            .iter()
            .filter(|s| s.dir == "down")
            .map(|s| s.ratio)
            .collect();
        assert_eq!(downs.len(), 2);
        assert!((downs[0] - 1.0 / 3.0).abs() < 1e-6 && (downs[1] - 0.5).abs() < 1e-6);
        // Every member gets exactly one pane.
        for (lead, n) in [(true, 1), (true, 3), (false, 5), (true, 7)] {
            let mut made: Vec<Slot> = plan_layout(lead, n).into_iter().map(|s| s.new).collect();
            made.push(Member(0));
            assert_eq!(made.len(), usize::from(lead) + n + 1, "{lead} {n}");
        }
        assert_eq!(sh_quote("/usr/bin/jonggrang"), "/usr/bin/jonggrang");
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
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
            Some(vec!["Down", "Enter"])
        );
        // Trust dialog as shown when the folder declares hooks: "No, exit"
        // is preselected, so Enter alone would quit Claude.
        let hooks_trust = " Quick safety check: Is this a project you created or one you trust?\n \
                           ⚠ This folder configures hooks\n ❯ No, exit\n   Yes, I trust this folder\n";
        assert_eq!(
            detect_dialog(hooks_trust),
            Some(("trust", vec!["Down", "Enter"]))
        );
        assert_eq!(
            detect_dialog(" ❯ 1. Yes, I trust this folder\n   2. No, exit").map(|d| d.1),
            Some(vec!["Enter"])
        );
        assert!(agent_exited(
            "Claude Code didn't start because this folder isn't trusted."
        ));
        assert_eq!(
            detect_dialog("> try \"write a test\"\n? for shortcuts"),
            None
        );
    }

    #[test]
    fn kickoff_mentions_mcp_names_for_claude() {
        let w = Member {
            id: "a2".into(),
            name: "worker-1".into(),
            role: Role::Worker,
            kind: "claude".into(),
        };
        let k = kickoff_text(&w);
        assert!(k.starts_with("You are worker-1, a claude worker in a jonggrang team."));
        assert!(k.contains("mcp__jonggrang__task_next"));
        let p = Member {
            id: "a3".into(),
            name: "worker-2".into(),
            role: Role::Worker,
            kind: "pi".into(),
        };
        assert!(!kickoff_text(&p).contains("mcp__"));
        assert!(k.contains("mcp__jonggrang__mem_search") && k.contains("learnings to task_done"));
        assert!(kickoff_text(&p).contains("jg_mem_add"));
        assert!(k.contains("mcp__jonggrang__task_wait") && k.contains("task_wait {on: \"tN\"}"));
        assert!(kickoff_text(&p).contains("jg_task_wait"));
    }
}
