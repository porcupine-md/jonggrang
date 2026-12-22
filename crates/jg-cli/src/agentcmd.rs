//! `jonggrang agent add|stop|restart|forget|prune|hide|show`: change a
//! running team (the candi session `up` recorded in `.jonggrang/runtime.json`).
use crate::engine::{reclaim_reason, PaneLive, JONGGRANG};
use crate::orchestrate::{self, Member};
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use crate::team::{AgentSpec, TabKind, TabSpec, Team};
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use jg_runtime::layout::Board;
use jg_runtime::Candi;
use serde_json::{json, Value};

#[derive(Args)]
pub struct AddArgs {
    /// worker | reviewer.
    #[arg(long, default_value = "worker")]
    pub role: String,
    /// claude | pi.
    #[arg(long, default_value = "claude")]
    pub harness: String,
    /// Display name (default: the next free worker-N).
    #[arg(long)]
    pub name: Option<String>,
    /// Agents tab (default: the tab with the board).
    #[arg(long)]
    pub tab: Option<String>,
    /// Also add it to jonggrang.yaml.
    #[arg(long)]
    pub save: bool,
    /// Add even when the team is already at max_agents. The lead's tools never set this.
    #[arg(long)]
    pub force: bool,
}

#[derive(Args)]
pub struct StopArgs {
    /// Agent name, id or former name.
    pub agent: String,
    /// Allow stopping the lead.
    #[arg(long)]
    pub force: bool,
}

/// The running session: candi, its workspace and session name.
struct Running {
    h: Candi,
    ws: String,
    session: Option<String>,
}

fn running(p: &Project) -> anyhow::Result<Running> {
    let v: Value = std::fs::read_to_string(crate::link::runtime_file(&p.root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .context("no running team here: start one with `jonggrang up`")?;
    let h = crate::link::candi_at(&p.root)
        .context("candi is not reachable: start the team with `jonggrang up`")?;
    let ws = v["workspace"]
        .as_str()
        .context("runtime.json has no workspace: restart with `jonggrang up`")?
        .to_string();
    Ok(Running {
        h,
        ws,
        session: v["session"].as_str().map(str::to_string),
    })
}

/// pane id → tab id for every pane of the workspace.
fn pane_tabs(r: &Running) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let l = r.h.call("pane.list", json!({ "workspace_id": r.ws }))?;
    Ok(l["panes"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some((
                        p["pane_id"].as_str()?.to_string(),
                        p["tab_id"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// The candi tab id of team tab `tab`: by label, else (the board's tab) the
/// tab holding the board pane.
fn tab_id(r: &Running, p: &Project, tab: &TabSpec) -> anyhow::Result<String> {
    if let Some(t) =
        r.h.tab_list(Some(&r.ws))?
            .into_iter()
            .find(|t| t.label == tab.name)
    {
        return Ok(t.tab_id);
    }
    if tab.board != Board::None {
        if let Some(b) = crate::link::board_pane(&p.root) {
            if let Some(t) = pane_tabs(r)?.get(&b) {
                return Ok(t.clone());
            }
        }
    }
    bail!("tab {:?} is not open in the running team", tab.name)
}

/// The team tab an agent belongs to: recorded by `up` / `agent add`, else
/// its entry in jonggrang.yaml, else the board's agents tab (else the first
/// agents tab). Only agents tabs of the current team file count, so a
/// temporary or `hidden` tab is never a home.
pub(crate) fn home_tab(p: &Project, team: &Team, info: &AgentInfo) -> Option<String> {
    let valid = |t: &String| team_tab_by_name(team, t).is_some();
    p.ledger
        .home_tab(&info.id)
        .ok()
        .flatten()
        .filter(valid)
        .or_else(|| {
            team.agents
                .iter()
                .find(|s| s.name == info.name || info.aliases.iter().any(|a| a == &s.name))
                .map(|s| s.tab.clone())
                .filter(valid)
        })
        .or_else(|| {
            team.tabs
                .iter()
                .find(|t| t.kind == TabKind::Agents && t.board != Board::None)
                .or_else(|| team.tabs.iter().find(|t| t.kind == TabKind::Agents))
                .map(|t| t.name.clone())
        })
}

/// Live agents (not gone, not hidden, with a pane that still exists in the
/// workspace, wherever it is now) whose home tab is `tab`, lead first, then
/// in jonggrang.yaml order, then by id. Chosen from the ledger and team
/// file, not from the panes currently in the tab, so a layout run after a
/// failed one gathers scattered panes back.
pub(crate) fn tab_members(
    p: &Project,
    team: &Team,
    panes: &std::collections::HashMap<String, String>,
    tab: &str,
) -> anyhow::Result<Vec<AgentInfo>> {
    let mut v: Vec<AgentInfo> = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|a| a.status != "gone")
        .filter(|a| p.ledger.hidden_origin(&a.id).ok().flatten().is_none())
        .filter(|a| a.pane_id.as_ref().is_some_and(|x| panes.contains_key(x)))
        .filter(|a| home_tab(p, team, a).as_deref() == Some(tab))
        .collect();
    let rank = |a: &AgentInfo| {
        let pos = team
            .agents
            .iter()
            .position(|s| s.name == a.name)
            .unwrap_or(usize::MAX);
        let n: u64 = a.id.trim_start_matches('a').parse().unwrap_or(u64::MAX);
        (a.role != Role::Lead, pos, n)
    };
    v.sort_by_key(rank);
    Ok(v)
}

/// Re-apply `tab`'s preset to its members (and the board when the tab owns
/// it). A failure is a warning: the team keeps running.
fn relayout(r: &Running, p: &Project, team: &Team, tab: &TabSpec, json: bool) {
    let tab = &crate::relayout::live_tab(p, tab);
    let go = || -> anyhow::Result<()> {
        let tid = tab_id(r, p, tab)?;
        let panes = pane_tabs(r)?;
        let members: Vec<String> = tab_members(p, team, &panes, &tab.name)?
            .into_iter()
            .filter_map(|a| a.pane_id)
            .collect();
        let board = (tab.board != Board::None)
            .then(|| crate::link::board_pane(&p.root))
            .flatten()
            .filter(|b| panes.contains_key(b));
        orchestrate::apply_tab_layout(&r.h, &r.ws, &tid, tab, &members, board.as_deref())
    };
    if let Err(e) = go() {
        if !json {
            eprintln!("  {} layout of tab {}: {e:#}", yellow("!"), tab.name);
        }
    }
}

/// The next `worker-N` no agent (id, name or alias) and no team entry uses.
pub fn next_worker_name(p: &Project, team: &Team) -> anyhow::Result<String> {
    for n in 1.. {
        let name = format!("worker-{n}");
        let in_team = team.agents.iter().any(|a| a.name == name);
        if !in_team && p.ledger.resolve_agent(&name)?.is_none() {
            return Ok(name);
        }
    }
    unreachable!()
}

fn team_tab<'a>(team: &'a Team, name: Option<&str>) -> anyhow::Result<&'a TabSpec> {
    let tab = match name {
        Some(n) => team
            .tabs
            .iter()
            .find(|t| t.name == n)
            .with_context(|| format!("no tab named {n:?} in jonggrang.yaml"))?,
        None => team
            .tabs
            .iter()
            .find(|t| t.kind == TabKind::Agents && t.board != Board::None)
            .or_else(|| team.tabs.iter().find(|t| t.kind == TabKind::Agents))
            .context("the team has no agents tab")?,
    };
    if tab.kind != TabKind::Agents {
        bail!("tab {:?} is not an agents tab", tab.name);
    }
    Ok(tab)
}

/// Tell every agent (and the board) about a team change.
fn announce(p: &Project, text: &str) {
    if p.inbox.send(JONGGRANG, BROADCAST, text).is_ok() {
        let _ = p
            .ledger
            .emit("link.sent", None, Some(JONGGRANG), json!({"to": BROADCAST}));
    }
}

pub fn add(p: &Project, a: AddArgs, json: bool) -> anyhow::Result<i32> {
    let role = match Role::parse(&a.role) {
        Some(r @ (Role::Worker | Role::Reviewer)) => r,
        _ => bail!("--role must be worker or reviewer (a team has one lead, from `up`)"),
    };
    if !crate::setup::KINDS.contains(&a.harness.as_str()) {
        bail!("unknown harness {:?}: use claude or pi", a.harness);
    }
    let mut team = Team::load_or_default(&p.root)?;
    let tab = team_tab(&team, a.tab.as_deref())?.clone();
    let name = match a.name {
        Some(n) => n,
        None => next_worker_name(p, &team)?,
    };
    if !valid_agent_name(&name) {
        bail!("agent name {name:?}: use lowercase letters, digits and '-' (not a<digits>)");
    }
    if p.ledger.resolve_agent(&name)?.is_some() || team.agents.iter().any(|x| x.name == name) {
        bail!("agent name {name} is taken");
    }
    let live = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|x| x.status != "gone" && x.pane_id.is_some())
        .count();
    if live >= team.max_agents && !a.force {
        bail!(
            "team is at max_agents ({}); stop an idle agent or raise max_agents",
            team.max_agents
        );
    }
    let r = running(p)?;
    let mut m = Member {
        id: String::new(),
        name: name.clone(),
        role,
        kind: a.harness.clone(),
        tab: tab.name.clone(),
    };
    orchestrate::assign_ids(p, std::slice::from_mut(&mut m))?;

    let (pane, hname) = launch(p, &r, &team, &tab, &m, &orchestrate::kickoff_text(&m))?;
    let _ = p.ledger.emit(
        "agent.added",
        None,
        Some(&m.id),
        json!({"name": m.name, "role": role.as_str(), "harness": m.kind, "tab": tab.name,
               "pane": pane, "candi_name": hname}),
    );
    relayout(&r, p, &team, &tab, json);
    if a.save {
        team.agents.push(AgentSpec {
            name: m.name.clone(),
            role: role.as_str().into(),
            harness: m.kind.clone(),
            tab: tab.name.clone(),
        });
        team.save(&p.root)?;
    }
    announce(
        p,
        &format!("{} joined as {} ({})", m.name, role.as_str(), m.kind),
    );
    if json {
        print_json(&json!({"id": m.id, "name": m.name, "role": role.as_str(),
            "harness": m.kind, "tab": tab.name, "pane_id": pane, "saved": a.save}));
    } else {
        println!(
            "{} {} joined as {} ({}) in tab {}, pane {}{}",
            green("✔"),
            bold(&m.name),
            role.as_str(),
            m.kind,
            tab.name,
            pane,
            if a.save {
                "; saved to jonggrang.yaml"
            } else {
                ""
            }
        );
    }
    Ok(0)
}

/// Spawn `m` in `tab` (beside the tab's last agent pane, else the board),
/// then as `up`: register it as starting on that pane (same id: a restart
/// keeps its name, aliases and tasks), record the kickoff (the board
/// delivers it once the agent is ready) and start the harness. Returns the
/// pane and the candi agent name.
fn launch(
    p: &Project,
    r: &Running,
    team: &Team,
    tab: &TabSpec,
    m: &Member,
    kickoff: &str,
) -> anyhow::Result<(String, String)> {
    let tid = tab_id(r, p, tab)?;
    let panes = pane_tabs(r)?;
    let members = tab_members(p, team, &panes, &tab.name)?;
    let beside = members
        .iter()
        .rev()
        .filter_map(|x| x.pane_id.clone())
        .find(|x| panes.get(x) == Some(&tid))
        .or_else(|| crate::link::board_pane(&p.root).filter(|b| panes.get(b) == Some(&tid)))
        .with_context(|| format!("tab {} has no pane to add beside", tab.name))?;
    let pane = orchestrate::spawn_member(p, &r.h, m, &beside, r.session.as_deref())?;
    let hname = orchestrate::candi_name(&r.h, &p.name(), &m.name);
    p.ledger.register_agent(AgentInfo {
        id: m.id.clone(),
        name: m.name.clone(),
        aliases: vec![],
        role: m.role,
        kind: m.kind.clone(),
        pane_id: Some(pane.clone()),
        status: "starting".into(),
        context_used: None,
        last_seen: now(),
    })?;
    let info = p.ledger.get_agent(&m.id)?;
    let task = p.ledger.current_task(&m.id)?;
    let _ =
        r.h.set_title(&pane, &crate::engine::pane_title(&info, task.as_ref()));
    crate::engine::set_kickoff(p, &m.id, kickoff, &hname)?;
    let args = orchestrate::agent_args(&m.kind, true);
    orchestrate::start_when_shell_ready(&r.h, &pane, &hname, &m.kind, &args)
        .with_context(|| format!("start {} in {pane}", m.name))?;
    Ok((pane, hname))
}

#[derive(Args)]
pub struct RestartArgs {
    /// Agent name, id or former name.
    pub agent: String,
}

/// Re-spawn a gone agent (stopped, or its pane died) with the same id,
/// name, harness, role and home tab, and the same kickoff as `agent add`.
/// A task it still holds stays its own (`task_next` hands it back).
pub fn restart(p: &Project, a: RestartArgs, json: bool) -> anyhow::Result<i32> {
    let info = p
        .ledger
        .get_agent(&a.agent)
        .with_context(|| format!("no agent {:?}", a.agent))?;
    let r = running(p)?;
    let panes = pane_tabs(&r)?;
    if let Some(pane) = info.pane_id.as_deref().filter(|x| panes.contains_key(*x)) {
        bail!(
            "{}'s pane {pane} is alive: stop it first (`jonggrang agent stop {}`)",
            info.name,
            info.name
        );
    }
    let team = Team::load_or_default(&p.root)?;
    let tab = match home_tab(p, &team, &info).and_then(|t| team_tab_by_name(&team, &t)) {
        Some(t) => t,
        None => team_tab(&team, None)?.clone(),
    };
    // A stale hidden mark would keep the new pane out of its tab's layout.
    let _ = p.ledger.unhide_agent(&info.id);
    let m = Member {
        id: info.id.clone(),
        name: info.name.clone(),
        role: info.role,
        kind: info.kind.clone(),
        tab: tab.name.clone(),
    };
    let kickoff = if m.role == Role::Lead {
        orchestrate::kickoff_text_for(&m, team.max_agents)
    } else {
        orchestrate::kickoff_text(&m)
    };
    let (pane, hname) = launch(p, &r, &team, &tab, &m, &kickoff)?;
    let task = p.ledger.current_task(&info.id)?.map(|t| t.id);
    let _ = p.ledger.emit(
        "agent.restarted",
        task.as_deref(),
        Some(&info.id),
        json!({"name": info.name, "role": info.role.as_str(), "harness": info.kind,
               "tab": tab.name, "pane": pane, "candi_name": hname, "task": task}),
    );
    relayout(&r, p, &team, &tab, json);
    let text = match &task {
        Some(t) => format!(
            "{} is back as {} ({}), still on task {t}",
            info.name,
            info.role.as_str(),
            info.kind
        ),
        None => format!(
            "{} is back as {} ({})",
            info.name,
            info.role.as_str(),
            info.kind
        ),
    };
    announce(p, &text);
    if json {
        print_json(
            &json!({"id": info.id, "name": info.name, "role": info.role.as_str(),
            "harness": info.kind, "tab": tab.name, "pane_id": pane, "task": task}),
        );
    } else {
        println!("{} {text} in tab {}, pane {pane}", green("✔"), tab.name);
    }
    Ok(0)
}

#[derive(Args)]
pub struct ForgetArgs {
    /// Agent name, id or former name.
    pub agent: String,
}

/// Remove a gone agent with no current task from the ledger: its name and
/// aliases are free again (its id is never reused).
pub fn forget(p: &Project, a: ForgetArgs, json: bool) -> anyhow::Result<i32> {
    let info = p.ledger.forget_agent(&a.agent)?;
    announce(p, &forgot_text(std::slice::from_ref(&info.name)));
    if json {
        print_json(&json!({"id": info.id, "name": info.name, "aliases": info.aliases}));
    } else {
        println!(
            "{} forgot {} ({}); the name is free",
            green("✔"),
            bold(&info.name),
            info.id
        );
    }
    Ok(0)
}

fn forgot_text(names: &[String]) -> String {
    format!(
        "{} {} removed from the team (gone)",
        names.join(", "),
        if names.len() == 1 { "was" } else { "were" }
    )
}

/// Forget every gone agent. One still holding a task is skipped.
pub fn prune(p: &Project, json: bool) -> anyhow::Result<i32> {
    let mut forgotten = Vec::new();
    let mut skipped = Vec::new();
    for info in p.ledger.list_agents()? {
        if info.status != "gone" {
            continue;
        }
        match p.ledger.forget_agent(&info.id) {
            Ok(a) => forgotten.push(json!({"id": a.id, "name": a.name})),
            Err(e) => {
                skipped.push(json!({"id": info.id, "name": info.name, "reason": e.to_string()}))
            }
        }
    }
    let names: Vec<String> = forgotten
        .iter()
        .filter_map(|x| x["name"].as_str().map(str::to_string))
        .collect();
    if !names.is_empty() {
        announce(p, &forgot_text(&names));
    }
    if json {
        print_json(&json!({"forgotten": forgotten, "skipped": skipped}));
        return Ok(0);
    }
    if forgotten.is_empty() && skipped.is_empty() {
        println!("no gone agents");
    }
    for x in &forgotten {
        println!(
            "{} forgot {}",
            green("✔"),
            bold(x["name"].as_str().unwrap_or("?"))
        );
    }
    for x in &skipped {
        println!(
            "{} kept {}: {}",
            yellow("!"),
            bold(x["name"].as_str().unwrap_or("?")),
            x["reason"].as_str().unwrap_or("")
        );
    }
    Ok(0)
}

pub fn stop(p: &Project, a: StopArgs, json: bool) -> anyhow::Result<i32> {
    let info = p
        .ledger
        .get_agent(&a.agent)
        .with_context(|| format!("no agent {:?}", a.agent))?;
    if info.role == Role::Lead && !a.force {
        bail!("{} is the lead: pass --force to stop it", info.name);
    }
    let team = Team::load_or_default(&p.root)?;
    let r = running(p).ok();
    // The tab it was in, for the re-layout (before its pane goes).
    let tab = r.as_ref().and_then(|r| {
        let tid = pane_tabs(r).ok()?.get(info.pane_id.as_ref()?)?.clone();
        let labels = r.h.tab_list(Some(&r.ws)).ok()?;
        let label = labels.into_iter().find(|t| t.tab_id == tid)?.label;
        team.tabs
            .iter()
            .find(|t| t.name == label)
            .or_else(|| team.tabs.iter().find(|t| t.board != Board::None))
            .cloned()
    });
    if let (Some(r), Some(pane)) = (&r, info.pane_id.as_deref()) {
        if let Err(e) = r.h.close_pane(pane) {
            if !json {
                eprintln!("  {} close pane {pane}: {e}", yellow("!"));
            }
        }
    }
    // Gone: no pane, status gone, and its task back in the queue by the
    // board's reclaim rule (a closed pane).
    p.ledger.register_agent(AgentInfo {
        pane_id: None,
        status: "gone".into(),
        ..info.clone()
    })?;
    let _ = p.ledger.unhide_agent(&info.id);
    let mut requeued = None;
    if let Some(t) = p.ledger.current_task(&info.id)? {
        if let Some(why) = reclaim_reason(&t, Some(&info), PaneLive::Gone, None, now()) {
            let note = format!("assignee {} gone", info.name);
            p.ledger
                .set_status(&t.id, TaskStatus::Queued, Some(&note))?;
            let _ = p.ledger.emit(
                "task.reclaimed",
                Some(&t.id),
                Some(&info.id),
                json!({"reason": format!("stopped ({why})"), "from": t.status.as_str()}),
            );
            requeued = Some(t.id);
        }
    }
    let _ = p.ledger.emit(
        "agent.stopped",
        None,
        Some(&info.id),
        json!({"name": info.name}),
    );
    if let (Some(r), Some(tab)) = (&r, &tab) {
        relayout(r, p, &team, tab, json);
    }
    let text = match &requeued {
        Some(t) => format!("{} left; its task {t} is back in the queue", info.name),
        None => format!("{} left", info.name),
    };
    announce(p, &text);
    if json {
        print_json(&json!({"id": info.id, "name": info.name, "requeued": requeued}));
    } else {
        println!("{} {text}", green("✔"));
    }
    Ok(0)
}

const HIDDEN_TAB: &str = "hidden";

/// One agent to hide (the board menu builds this).
pub struct HideArgs {
    /// Agent name, id or former name.
    pub agent: String,
}

/// `jonggrang agent hide [<agent>] [--all]`.
#[derive(Args)]
pub struct HideCmd {
    /// Agent name, id or former name. Omit with --all.
    pub agent: Option<String>,
    /// Hide every visible worker and reviewer (never the lead).
    #[arg(long)]
    pub all: bool,
}

/// `agent hide`: one agent, or `--all`.
pub fn hide_cmd(p: &Project, a: HideCmd, json: bool) -> anyhow::Result<i32> {
    if a.all {
        return hide_all(p, json);
    }
    let agent = a
        .agent
        .filter(|s| !s.is_empty())
        .context("pass an agent, or --all")?;
    hide(p, HideArgs { agent }, json)
}

#[derive(Args)]
pub struct ShowArgs {
    /// Agent name, id or former name. Omit with --all.
    pub agent: Option<String>,
    /// Bring every hidden agent back.
    #[arg(long)]
    pub all: bool,
}

/// Move the agent's pane into the background `hidden` tab. The process keeps
/// running and the pane id does not change. The team tab is laid out again
/// without that pane. `--all` hides every visible worker and reviewer.
pub fn hide(p: &Project, a: HideArgs, json: bool) -> anyhow::Result<i32> {
    let name = a.agent.as_str();
    let info = p
        .ledger
        .get_agent(name)
        .with_context(|| format!("no agent {name:?}"))?;
    if p.ledger.hidden_origin(&info.id)?.is_some() {
        if json {
            print_json(&json!({"id": info.id, "name": info.name, "hidden": true}));
        } else {
            println!("{} {} is already hidden", green("✔"), bold(&info.name));
        }
        return Ok(0);
    }
    let r = running(p)?;
    let team = Team::load_or_default(&p.root)?;
    let (pane, origin) = hide_one(p, &r, &team, &info)?;
    if let Some(tab) = team_tab_by_name(&team, &origin) {
        relayout(&r, p, &team, &tab, json);
    }
    focus_away(&r, &origin, &pane);
    if json {
        print_json(&json!({
            "id": info.id, "name": info.name, "pane_id": pane,
            "tab": origin, "hidden": true
        }));
    } else {
        println!(
            "{} {} hidden (still running, pane {pane}; back with `jonggrang agent show {}`)",
            green("✔"),
            bold(&info.name),
            info.name
        );
    }
    Ok(0)
}

/// Mark `info` hidden and park its pane. Returns (pane, home tab). The
/// caller lays the home tab out again.
fn hide_one(
    p: &Project,
    r: &Running,
    team: &Team,
    info: &AgentInfo,
) -> anyhow::Result<(String, String)> {
    let pane = info
        .pane_id
        .clone()
        .with_context(|| format!("{} has no pane to hide", info.name))?;
    let origin =
        home_tab(p, team, info).context("the team has no agents tab to restore a pane to")?;
    p.ledger.hide_agent(&info.id, &origin)?;
    park_hidden(r, &pane).with_context(|| format!("hide {}'s pane", info.name))?;
    let _ = p.ledger.emit(
        "agent.hidden",
        None,
        Some(&info.id),
        json!({"name": info.name, "tab": origin, "pane": pane}),
    );
    Ok((pane, origin))
}

/// Hide every worker and reviewer that is not gone, not hidden and has a
/// live pane; each tab left is laid out once.
fn hide_all(p: &Project, json: bool) -> anyhow::Result<i32> {
    let hidden: std::collections::HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let r = running(p)?;
    let panes = pane_tabs(&r)?;
    let who: Vec<AgentInfo> = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|a| a.role != Role::Lead && a.status != "gone" && !hidden.contains(&a.id))
        .filter(|a| a.pane_id.as_ref().is_some_and(|x| panes.contains_key(x)))
        .collect();
    let team = Team::load_or_default(&p.root)?;
    let mut rows = Vec::new();
    let mut tabs: Vec<String> = Vec::new();
    for info in &who {
        let (pane, origin) = hide_one(p, &r, &team, info)?;
        if !tabs.contains(&origin) {
            tabs.push(origin.clone());
        }
        rows.push(json!({"id": info.id, "name": info.name, "tab": origin, "pane_id": pane}));
    }
    for t in &tabs {
        if let Some(tab) = team_tab_by_name(&team, t) {
            relayout(&r, p, &team, &tab, json);
        }
        focus_away(&r, t, "");
    }
    if json {
        print_json(&json!({"hidden": rows}));
    } else if rows.is_empty() {
        println!("no visible workers or reviewers");
    } else {
        for row in &rows {
            println!(
                "{} {} hidden (pane {})",
                green("✔"),
                bold(row["name"].as_str().unwrap_or("?")),
                row["pane_id"].as_str().unwrap_or("?")
            );
        }
    }
    Ok(0)
}

/// Move a hidden pane back to the team tab it came from and re-apply that
/// tab's layout. `--all` shows every hidden agent.
pub fn show(p: &Project, a: ShowArgs, json: bool) -> anyhow::Result<i32> {
    let who: Vec<String> = if a.all {
        p.ledger
            .hidden_agents()?
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    } else {
        let name = a
            .agent
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("pass an agent, or --all")?;
        vec![p.ledger.get_agent(name)?.id]
    };
    if who.is_empty() {
        if json {
            print_json(&json!({"shown": []}));
        } else {
            println!("no hidden agents");
        }
        return Ok(0);
    }
    let r = running(p)?;
    let team = Team::load_or_default(&p.root)?;
    let mut shown = Vec::new();
    let mut tabs_done = std::collections::HashSet::new();
    for id in &who {
        let info = p.ledger.get_agent(id)?;
        // Back to its home team tab; a recorded origin that is no team
        // agents tab (an old temporary tab) is ignored.
        let origin = p
            .ledger
            .hidden_origin(&info.id)?
            .filter(|t| team_tab_by_name(&team, t).is_some())
            .or_else(|| home_tab(p, &team, &info))
            .with_context(|| format!("{} has no team tab to go back to", info.name))?;
        let pane = info
            .pane_id
            .clone()
            .with_context(|| format!("{} has no pane", info.name))?;
        let tab = team_tab_by_name(&team, &origin)
            .with_context(|| format!("no agents tab {origin:?} to show {} in", info.name))?;
        place_back(&r, p, &team, &tab, &pane)?;
        let _ = p.ledger.unhide_agent(&info.id);
        if tabs_done.insert(tab.name.clone()) {
            relayout(&r, p, &team, &tab, json);
        }
        shown.push(json!({"id": info.id, "name": info.name, "tab": origin, "pane_id": pane}));
    }
    if json {
        print_json(&json!({"shown": shown}));
    } else {
        for row in &shown {
            println!(
                "{} {} back in tab {} (pane {})",
                green("✔"),
                bold(row["name"].as_str().unwrap_or("?")),
                row["tab"].as_str().unwrap_or("?"),
                row["pane_id"].as_str().unwrap_or("?")
            );
        }
    }
    Ok(0)
}

/// Registered agents. A hidden pane is marked `hidden` (the process is still running).
pub fn list(p: &Project, json: bool) -> anyhow::Result<i32> {
    let hidden: std::collections::HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut rows = crate::link::agent_rows(p)?;
    for row in &mut rows {
        let id = row["id"].as_str().unwrap_or("");
        row["hidden"] = json!(hidden.contains(id));
    }
    if json {
        print_json(&rows);
        return Ok(0);
    }
    if rows.is_empty() {
        println!("{}", dim("no agents registered"));
        return Ok(0);
    }
    for r in &rows {
        let name = r["name"].as_str().unwrap_or("");
        let mark = if r["hidden"] == true { " hidden" } else { "" };
        println!(
            "{}  {}  {}{mark}",
            bold(&pad(name, 12)),
            pad(r["kind"].as_str().unwrap_or(""), 6),
            pad(r["status"].as_str().unwrap_or(""), 8)
        );
    }
    Ok(0)
}

/// Focus the agent's pane. Used by the board menu; the pane id is unchanged.
pub fn focus(p: &Project, agent: &str) -> anyhow::Result<String> {
    let info = p
        .ledger
        .get_agent(agent)
        .with_context(|| format!("no agent {agent:?}"))?;
    let pane = info
        .pane_id
        .as_deref()
        .with_context(|| format!("{} has no pane", info.name))?;
    let r = running(p)?;
    r.h.focus_pane(pane)
        .with_context(|| format!("focus {pane}"))?;
    Ok(format!("focused {} (pane {pane})", info.name))
}

fn team_tab_by_name(team: &Team, name: &str) -> Option<TabSpec> {
    team.tabs
        .iter()
        .find(|t| t.name == name && t.kind == TabKind::Agents)
        .cloned()
}

/// Move `pane` into the `hidden` tab, creating it (unfocused) on demand.
fn park_hidden(r: &Running, pane: &str) -> anyhow::Result<()> {
    let tabs = r.h.tab_list(Some(&r.ws))?;
    if let Some(tab) = tabs.iter().find(|t| t.label == HIDDEN_TAB) {
        let panes = pane_tabs(r)?;
        if panes.get(pane) == Some(&tab.tab_id) {
            return Ok(());
        }
        if let Some(target) = panes
            .iter()
            .find(|(id, t)| t.as_str() == tab.tab_id && id.as_str() != pane)
            .map(|(id, _)| id.clone())
        {
            return r
                .h
                .move_pane(pane, &tab.tab_id, "down", &target, 0.5)
                .context("move into the hidden tab");
        }
    }
    r.h.new_tab(pane, Some(&r.ws), Some(HIDDEN_TAB))
        .context("open the hidden tab")?;
    Ok(())
}

/// Put `pane` back in `tab`, beside a pane already there.
fn place_back(
    r: &Running,
    p: &Project,
    team: &Team,
    tab: &TabSpec,
    pane: &str,
) -> anyhow::Result<()> {
    let _ = team;
    let tid = tab_id(r, p, tab)?;
    let panes = pane_tabs(r)?;
    if panes.get(pane) == Some(&tid) {
        return Ok(());
    }
    let target = panes
        .iter()
        .find(|(id, t)| t.as_str() == tid && id.as_str() != pane)
        .map(|(id, _)| id.clone())
        .with_context(|| format!("tab {} has no pane to place {} beside", tab.name, pane))?;
    r.h.move_pane(pane, &tid, "right", &target, 0.5)
        .with_context(|| format!("move {pane} back to tab {}", tab.name))
}

/// If hiding focused the background tab, put focus back on a pane that stayed.
fn focus_away(r: &Running, origin: &str, away: &str) {
    let Ok(tabs) = r.h.tab_list(Some(&r.ws)) else {
        return;
    };
    let Some(tab) = tabs.into_iter().find(|t| t.label == origin) else {
        return;
    };
    let Ok(panes) = pane_tabs(r) else {
        return;
    };
    if let Some((id, _)) = panes
        .iter()
        .find(|(id, t)| t.as_str() == tab.tab_id && id.as_str() != away)
    {
        let _ = r.h.focus_pane(id);
    }
}
