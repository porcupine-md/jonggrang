//! `jonggrang agent add|stop`: change a running team (the candi session
//! `up` recorded in `.jonggrang/runtime.json`).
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

/// Live agents (with a pane, not gone) whose pane is in `tab_id`, lead
/// first, then in jonggrang.yaml order, then by id.
fn tab_members(
    p: &Project,
    team: &Team,
    panes: &std::collections::HashMap<String, String>,
    tab_id: &str,
) -> anyhow::Result<Vec<AgentInfo>> {
    let mut v: Vec<AgentInfo> = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|a| a.status != "gone")
        .filter(|a| {
            a.pane_id
                .as_ref()
                .and_then(|x| panes.get(x))
                .map(String::as_str)
                == Some(tab_id)
        })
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

/// Re-apply `tab`'s preset to its current members (and the board when it
/// lives there). A failure is a warning: the team keeps running.
fn relayout(r: &Running, p: &Project, team: &Team, tab: &TabSpec, json: bool) {
    let go = || -> anyhow::Result<()> {
        let tid = tab_id(r, p, tab)?;
        let panes = pane_tabs(r)?;
        let members: Vec<String> = tab_members(p, team, &panes, &tid)?
            .into_iter()
            .filter_map(|a| a.pane_id)
            .collect();
        let board = crate::link::board_pane(&p.root).filter(|b| panes.get(b) == Some(&tid));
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

    // Beside the tab's last agent pane, else the board (an empty tab).
    let tid = tab_id(&r, p, &tab)?;
    let panes = pane_tabs(&r)?;
    let members = tab_members(p, &team, &panes, &tid)?;
    let beside = members
        .last()
        .and_then(|x| x.pane_id.clone())
        .or_else(|| crate::link::board_pane(&p.root).filter(|b| panes.get(b) == Some(&tid)))
        .with_context(|| format!("tab {} has no pane to add beside", tab.name))?;
    let pane = orchestrate::spawn_member(p, &r.h, &m, &beside, r.session.as_deref())?;

    // As `up`: register as starting, record the kickoff (the board delivers
    // it once the agent is ready), start the harness.
    let hname = orchestrate::candi_name(&r.h, &p.name(), &m.name);
    p.ledger.register_agent(AgentInfo {
        id: m.id.clone(),
        name: m.name.clone(),
        aliases: vec![],
        role,
        kind: m.kind.clone(),
        pane_id: Some(pane.clone()),
        status: "starting".into(),
        context_used: None,
        last_seen: now(),
    })?;
    let info = p.ledger.get_agent(&m.id)?;
    let _ =
        r.h.set_title(&pane, &crate::engine::pane_title(&info, None));
    crate::engine::set_kickoff(p, &m.id, &orchestrate::kickoff_text(&m), &hname)?;
    let args = orchestrate::agent_args(&m.kind, true);
    orchestrate::start_when_shell_ready(&r.h, &pane, &hname, &m.kind, &args)
        .with_context(|| format!("start {} in {pane}", m.name))?;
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
