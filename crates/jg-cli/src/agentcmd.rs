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
    /// claude | pi | codex | opencode (default claude, or the profile's).
    /// Given, only a gone agent of this harness is reused.
    #[arg(long)]
    pub harness: Option<String>,
    /// Model, in the harness's form (claude: opus; pi: provider/id; codex:
    /// gpt-5.5; opencode: provider/model).
    #[arg(long)]
    pub model: Option<String>,
    /// Thinking effort: off | minimal | low | medium | high | xhigh | max
    /// (refused when the harness cannot express it).
    #[arg(long)]
    pub effort: Option<String>,
    /// A jonggrang.yaml `profiles:` name: harness, model and effort from it;
    /// --harness/--model/--effort override.
    #[arg(long)]
    pub profile: Option<String>,
    /// Reviewers only: the review lane it works (default `code`, e.g.
    /// `security`; see the team file's `review:` block).
    #[arg(long)]
    pub focus: Option<String>,
    /// Harness, model and effort in one: KIND[:MODEL][@EFFORT] (e.g.
    /// `pi:openai/gpt-5.5@high`), as `setup` / `init` take them.
    #[arg(long, value_name = "SPEC", conflicts_with_all = ["harness", "model", "effort"])]
    pub spec: Option<String>,
    /// Display name (default: the next free worker-N).
    #[arg(long)]
    pub name: Option<String>,
    /// tab (a tab of its own) | role (the workers / reviewers tab) | pane
    /// (share --tab). Default: the team's `placement`.
    #[arg(long, value_name = "tab|role|pane")]
    pub placement: Option<String>,
    /// Share this agents tab (implies --placement pane; default: the tab
    /// with the board).
    #[arg(long)]
    pub tab: Option<String>,
    /// Also add it to jonggrang.yaml.
    #[arg(long)]
    pub save: bool,
    /// Add even when the team is already at max_agents. The lead's tools never set this.
    #[arg(long)]
    pub force: bool,
    /// Always start a new session: never restart a gone one (see
    /// `reuse_gone`). Takes the lowest free name of a gone agent of that
    /// role and harness holding no task (forgetting the gone entry), else
    /// the next new worker-N.
    #[arg(long)]
    pub fresh: bool,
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
pub(crate) struct Running {
    pub(crate) h: Candi,
    pub(crate) ws: String,
    session: Option<String>,
}

pub(crate) fn running(p: &Project) -> anyhow::Result<Running> {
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

/// A candi tab of the team's workspace (the one `up` recorded). Each
/// workspace holds its own team, so tab lookups never leave it: another
/// team's `hidden` or `team` tab is not ours.
pub(crate) struct OpenTab {
    pub(crate) tab_id: String,
    pub(crate) workspace_id: String,
}

/// The tabs of the team's workspace.
pub(crate) fn all_tabs(r: &Running) -> anyhow::Result<Vec<jg_runtime::TabSummary>> {
    r.h.tab_list(Some(&r.ws)).context("tab.list")
}

/// The tab labelled `label` in the team's workspace.
pub(crate) fn open_tab(r: &Running, label: &str) -> anyhow::Result<Option<OpenTab>> {
    let tabs = all_tabs(r)?;
    let tab = tabs
        .iter()
        .find(|t| t.label == label && t.workspace_id == r.ws);
    Ok(tab.map(|t| OpenTab {
        tab_id: t.tab_id.clone(),
        workspace_id: t.workspace_id.clone(),
    }))
}

/// pane id → tab id for every pane of workspace `ws`.
pub(crate) fn panes_in(
    r: &Running,
    ws: &str,
) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let l = r.h.call("pane.list", json!({ "workspace_id": ws }))?;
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

/// pane id → tab id for every pane of the runtime workspace.
fn pane_tabs(r: &Running) -> anyhow::Result<std::collections::HashMap<String, String>> {
    panes_in(r, &r.ws)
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
    if let Some(t) =
        crate::placement::placed_tab(crate::placement::of(p, team, info), &info.name, info.role)
    {
        return Some(t);
    }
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
        .or_else(|| team.agents_tab().map(|t| t.name.clone()))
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
pub(crate) fn relayout(r: &Running, p: &Project, team: &Team, tab: &TabSpec, json: bool) {
    let tab = &crate::relayout::live_tab(p, tab);
    let go = || -> anyhow::Result<()> {
        // Prefer the tab wherever it is open (another workspace counts).
        // `tab_id` still covers the board-pane fallback when the label is gone.
        let (tid, ws) = match open_tab(r, &tab.name)? {
            Some(t) => (t.tab_id, t.workspace_id),
            // A placement tab whose agent left (stopped, hidden): nothing to lay out.
            None if tab.synthetic => return Ok(()),
            None => (tab_id(r, p, tab)?, r.ws.clone()),
        };
        let panes = panes_in(r, &ws)?;
        let members: Vec<String> = tab_members(p, team, &panes, &tab.name)?
            .into_iter()
            .filter_map(|a| a.pane_id)
            .collect();
        let board = (tab.board != Board::None)
            .then(|| crate::link::board_pane(&p.root))
            .flatten()
            .filter(|b| panes.contains_key(b));
        orchestrate::apply_tab_layout(&r.h, &ws, &tid, tab, &members, board.as_deref())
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

pub(crate) fn team_tab<'a>(team: &'a Team, name: Option<&str>) -> anyhow::Result<&'a TabSpec> {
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
pub(crate) fn announce(p: &Project, text: &str) {
    if p.inbox.send(JONGGRANG, BROADCAST, text).is_ok() {
        let _ = p
            .ledger
            .emit("link.sent", None, Some(JONGGRANG), json!({"to": BROADCAST}));
    }
}

pub fn add(p: &Project, mut a: AddArgs, json: bool) -> anyhow::Result<i32> {
    if let Some(spec) = a.spec.take() {
        let s = crate::wizard::Sel::parse_for("--spec", &spec)?;
        a.harness = Some(s.harness);
        a.model = s.model;
        a.effort = s.effort;
    }
    let role = match Role::parse(&a.role) {
        Some(r @ (Role::Worker | Role::Reviewer)) => r,
        _ => bail!("--role must be worker or reviewer (a team has one lead, from `up`)"),
    };
    if let Some(h) = a.harness.as_deref() {
        if !crate::setup::KINDS.contains(&h) {
            bail!("unknown harness {h:?}: use {}", jg_hook::harness::or_list());
        }
    }
    let mut file = Team::load_or_default(&p.root)?;
    let mut team = crate::placement::augment(p, &file);
    // Explicit placement (`--tab` alone means sharing that tab).
    let placement: Option<crate::placement::Placement> = match (&a.placement, &a.tab) {
        (Some(x), _) => Some(
            x.parse()
                .map_err(|e: String| anyhow::anyhow!("--placement {e}"))?,
        ),
        (None, Some(_)) => Some(crate::placement::Placement::Pane),
        (None, None) => None,
    };
    if a.tab.is_some() && placement != Some(crate::placement::Placement::Pane) {
        bail!("--tab is for --placement pane");
    }
    let mut sel = team.select(
        a.harness.as_deref(),
        a.model.as_deref(),
        a.effort.as_deref(),
        a.profile.as_deref(),
    )?;
    if let Some(f) = a.focus.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        if role != Role::Reviewer {
            bail!("--focus is for reviewers (--role reviewer)");
        }
        if !valid_lane(f) {
            bail!("--focus {f:?}: use lowercase letters, digits, '-' or '_'");
        }
        // `code` is the default: leave it unset.
        sel.model.focus = (f != DEFAULT_LANE).then(|| f.to_string());
    }
    // Asked for a harness (itself or through a profile) or a model: only a
    // gone agent that ran exactly that is reused.
    let want_kind = (a.harness.is_some() || a.profile.is_some()).then_some(sel.harness.as_str());
    let want_model = [&a.model, &a.effort, &a.profile, &a.focus]
        .iter()
        .any(|x| x.is_some())
        .then_some(&sel.model);
    let given_tab = match a.tab.as_deref() {
        Some(t) => Some(team_tab(&team, Some(t))?.clone()),
        None => None,
    };
    if !a.fresh {
        let only_tab = given_tab.as_ref().map(|t| t.name.as_str());
        let gone = reusable(
            p,
            &team,
            role,
            want_kind,
            want_model,
            a.name.as_deref(),
            only_tab,
        )?;
        if let Some(info) = gone {
            check_cap(p, &team, a.force)?;
            if let Some(pl) = placement {
                crate::placement::set_agent_override(p, &info.id, pl)?;
                if let Some(t) = &given_tab {
                    p.ledger.set_home_tab(&info.id, &t.name)?;
                }
            }
            return rejoin(p, &mut file, info, a.save, json);
        }
    }
    let harness = sel.harness.clone();
    // `--fresh` without a name: the lowest free name of a gone agent of this
    // role and harness, when lower than the next new worker-N.
    let mut slot = None;
    let name = match a.name {
        Some(n) => n,
        None => {
            let next = next_worker_name(p, &team)?;
            let gone = if a.fresh {
                let agents = p.ledger.list_agents()?;
                fresh_slot(
                    &agents,
                    role,
                    &harness,
                    |id| p.ledger.current_task(id).ok().flatten().is_some(),
                    |n| team.agents.iter().any(|x| x.name == n),
                )
            } else {
                None
            };
            match gone.filter(|g| name_number(&g.name) < name_number(&next)) {
                Some(g) => {
                    let n = g.name.clone();
                    slot = Some(g);
                    n
                }
                None => next,
            }
        }
    };
    if !valid_agent_name(&name) {
        bail!("agent name {name:?}: use lowercase letters, digits and '-' (not a<digits>)");
    }
    if slot.is_none()
        && (p.ledger.resolve_agent(&name)?.is_some() || team.agents.iter().any(|x| x.name == name))
    {
        bail!("agent name {name} is taken");
    }
    check_cap(p, &team, a.force)?;
    if let Some(g) = &slot {
        // Its name and aliases become free; the new agent gets a new id.
        p.ledger.forget_agent(&g.id)?;
    }
    let pl = placement.unwrap_or(file.placement);
    let others = crate::placement::placed_agents(p, &file);
    let tab = match crate::placement::ensure_tab(&mut team, &others, pl, &name, role) {
        Some(t) => t,
        None => match &given_tab {
            Some(t) => t.clone(),
            None => team_tab(&team, None)?.clone(),
        },
    };
    let r = running(p)?;
    let mut m = Member {
        id: String::new(),
        name: name.clone(),
        role,
        kind: harness,
        tab: tab.name.clone(),
        model: sel.model.clone(),
    };
    orchestrate::assign_ids(p, std::slice::from_mut(&mut m))?;
    if let Some(pl) = placement {
        crate::placement::set_agent_override(p, &m.id, pl)?;
    }

    let (pane, hname) = launch(p, &r, &team, &tab, &m, &orchestrate::kickoff_text(&m))?;
    crate::compact::hide_new(p, &r, &team, &m.id);
    let _ = p.ledger.emit(
        "agent.added",
        None,
        Some(&m.id),
        json!({"name": m.name, "role": role.as_str(), "harness": m.kind, "tab": tab.name,
               "pane": pane, "candi_name": hname, "model": m.model.model,
               "effort": m.model.effort, "profile": m.model.profile, "focus": m.model.focus,
               "by": caller()}),
    );
    relayout(&r, p, &team, &tab, json);
    crate::placement::sort_tabs_or_warn(&r, &team, json);
    if a.save {
        // The file names a tab of its own: the shared tab (kept in the file
        // when `agent place` opened it), else the main agents tab.
        let file_tab = if pl == crate::placement::Placement::Pane {
            if !file.tabs.iter().any(|t| t.name == tab.name) {
                let mut t = tab.clone();
                t.synthetic = false;
                file.tabs.push(t);
            }
            tab.name.clone()
        } else {
            team_tab(&file, None)?.name.clone()
        };
        file.agents.push(AgentSpec {
            name: m.name.clone(),
            role: role.as_str().into(),
            harness: m.kind.clone(),
            tab: file_tab,
            model: m.model.model.clone(),
            effort: m.model.effort.clone(),
            profile: m.model.profile.clone(),
            focus: m.model.focus.clone(),
            placement: placement.filter(|x| *x != file.placement),
        });
        file.max_agents = file.max_agents.max(file.agents.len());
        file.save(&p.root)?;
    }
    let label = crate::team::kind_label(&m.kind, &m.model);
    announce(
        p,
        &format!(
            "{} joined as {} ({label})",
            crate::team::shown_name(&m.name, Some(&m.model)),
            role.as_str()
        ),
    );
    if json {
        print_json(&json!({"id": m.id, "name": m.name, "role": role.as_str(),
            "harness": m.kind, "model": m.model.model, "effort": m.model.effort,
            "profile": m.model.profile, "focus": m.model.focus, "tab": tab.name,
            "pane_id": pane, "saved": a.save, "reused": false}));
    } else {
        println!(
            "{} {} joined as {} ({}) in tab {}, pane {}{}",
            green("✔"),
            bold(&m.name),
            role.as_str(),
            label,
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

/// `agent add` refuses once the live agents (not gone, with a pane) reach
/// `max_agents`, unless `force`.
fn check_cap(p: &Project, team: &Team, force: bool) -> anyhow::Result<()> {
    let live = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|x| x.status != "gone" && x.pane_id.is_some())
        .count();
    if live >= team.max_agents && !force {
        bail!(
            "team is at max_agents ({}); stop an idle agent or raise max_agents",
            team.max_agents
        );
    }
    Ok(())
}

/// Sort key for "lowest-numbered": the number ending the name
/// (`worker-3` → 3), names without one last, then the name.
pub(crate) fn name_number(name: &str) -> (u64, String) {
    let digits: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (digits.parse().unwrap_or(u64::MAX), name.to_string())
}

/// The gone agent whose name `agent add --fresh` takes, pure: the
/// lowest-numbered gone agent of `role` and `harness` that holds no task
/// (`has_task`) and that no team-file entry names (`in_file`). A running
/// agent is never picked.
pub(crate) fn fresh_slot(
    agents: &[AgentInfo],
    role: Role,
    harness: &str,
    has_task: impl Fn(&str) -> bool,
    in_file: impl Fn(&str) -> bool,
) -> Option<AgentInfo> {
    agents
        .iter()
        .filter(|a| {
            a.status == "gone"
                && a.role == role
                && a.kind == harness
                && !has_task(&a.id)
                && !in_file(&a.name)
        })
        .min_by_key(|a| name_number(&a.name))
        .cloned()
}

/// Is gone worker `info` too full to carry on? Its last known context use
/// is above `above` percent (never for the lead or a reviewer, nor with
/// `above` 100 or an unknown context).
pub(crate) fn too_full(info: &AgentInfo, above: u8) -> Option<u8> {
    if info.role != Role::Worker || above >= 100 {
        return None;
    }
    let pct = (info.context_used? * 100.0).round().clamp(0.0, 100.0) as u8;
    (pct > above).then_some(pct)
}

/// The handoff note a too-full worker's task gets on a fresh restart.
pub(crate) fn fresh_note(name: &str, pct: u8, old: Option<&str>) -> String {
    let mut t = format!(
        "{name} was restarted with a fresh session (its last one was at {pct}% context): \
         read this note, the task goal and `jonggrang diff` of the task's files before you go on."
    );
    if let Some(o) = old.map(str::trim).filter(|o| !o.is_empty()) {
        t.push_str(" Earlier note: ");
        t.push_str(o);
    }
    t
}

/// Before relaunching gone `info`: when it is [`too_full`], record that the
/// restart starts fresh. Its task, if any, stays its own with a handoff
/// note; the lead is told why; event `agent.restart_fresh`. Returns the
/// percent when it was too full.
pub(crate) fn restart_fresh_if_full(p: &Project, info: &AgentInfo) -> Option<u8> {
    let above = Team::load_or_default(&p.root)
        .map(|t| t.restart_fresh_above)
        .unwrap_or(crate::team::DEFAULT_RESTART_FRESH_ABOVE);
    let pct = too_full(info, above)?;
    let task = p.ledger.current_task(&info.id).ok().flatten().map(|t| t.id);
    if let Some(t) = &task {
        let old = p.ledger.task_note(t).ok().flatten().map(|n| n.text);
        let _ = p
            .ledger
            .add_task_note(t, &info.id, &fresh_note(&info.name, pct, old.as_deref()));
    }
    let _ = p.ledger.emit(
        "agent.restart_fresh",
        task.as_deref(),
        Some(&info.id),
        json!({"name": info.name, "context": pct, "above": above}),
    );
    let lead = p
        .ledger
        .list_agents()
        .ok()
        .and_then(|v| v.into_iter().find(|a| a.role == Role::Lead));
    if let Some(lead) = lead {
        let held = match &task {
            Some(t) => format!("; task {t} stays its own with a handoff note"),
            None => String::new(),
        };
        let _ = p.inbox.send(
            JONGGRANG,
            &lead.id,
            &format!(
                "{} restarts with a fresh session: its last one was at {pct}% context \
                 (restart_fresh_above: {above}){held}.",
                info.name
            ),
        );
    }
    Some(pct)
}

/// The gone agent `agent add` restarts instead of adding a new one, if any.
/// An explicit `name` of a gone agent picks that one (it must have `role`,
/// and `harness` and `model` when given; its task, if any, stays its own).
/// Otherwise, with `reuse_gone` on: the lowest-numbered gone agent of
/// `role` (and `harness`, model selection and home tab `only_tab`, when
/// given) that holds no task.
fn reusable(
    p: &Project,
    team: &Team,
    role: Role,
    harness: Option<&str>,
    model: Option<&jg_core::AgentModel>,
    name: Option<&str>,
    only_tab: Option<&str>,
) -> anyhow::Result<Option<AgentInfo>> {
    let model_ok = |info: &AgentInfo| -> anyhow::Result<bool> {
        Ok(match model {
            None => true,
            Some(m) => p.ledger.agent_model(&info.id)? == *m,
        })
    };
    if let Some(n) = name {
        if p.ledger.resolve_agent(n)?.is_none() {
            return Ok(None);
        }
        let info = p.ledger.get_agent(n)?;
        if info.status != "gone" {
            return Ok(None);
        }
        if info.role != role || harness.is_some_and(|h| h != info.kind) || !model_ok(&info)? {
            bail!(
                "{} is a gone {} ({}): `agent restart {}` brings it back as that, \
                 or pick another name",
                info.name,
                info.role.as_str(),
                crate::team::kind_label(&info.kind, &p.ledger.agent_model(&info.id)?),
                info.name
            );
        }
        return Ok(Some(info));
    }
    if !team.reuse_gone {
        return Ok(None);
    }
    let mut found = Vec::new();
    for info in p.ledger.list_agents()? {
        if info.status != "gone"
            || info.role != role
            || harness.is_some_and(|h| h != info.kind)
            || !model_ok(&info)?
            || p.ledger.current_task(&info.id)?.is_some()
        {
            continue;
        }
        if let Some(t) = only_tab {
            if home_tab(p, team, &info).as_deref() != Some(t) {
                continue;
            }
        }
        found.push(info);
    }
    Ok(found.into_iter().min_by_key(|x| name_number(&x.name)))
}

/// `agent add` reusing gone `info`: restart it as `agent restart` does,
/// announce "<name> rejoined", print `reused: true`.
fn rejoin(
    p: &Project,
    team: &mut Team,
    info: AgentInfo,
    save: bool,
    json: bool,
) -> anyhow::Result<i32> {
    let r = running(p)?;
    ensure_gone(&r, &info)?;
    let live = crate::placement::augment(p, team);
    restart_fresh_if_full(p, &info);
    let back = relaunch(p, &r, &live, &info, json)?;
    let model = p.ledger.agent_model(&info.id)?;
    if save && !team.agents.iter().any(|x| x.name == info.name) {
        let tab = if team.tabs.iter().any(|t| t.name == back.tab) {
            back.tab.clone()
        } else {
            team_tab(team, None)?.name.clone()
        };
        team.agents.push(AgentSpec {
            name: info.name.clone(),
            role: info.role.as_str().into(),
            harness: info.kind.clone(),
            tab,
            model: model.model.clone(),
            effort: model.effort.clone(),
            profile: model.profile.clone(),
            focus: model.focus.clone(),
            placement: None,
        });
        team.save(&p.root)?;
    }
    let mut text = format!(
        "{} rejoined as {} ({})",
        info.name,
        info.role.as_str(),
        crate::team::kind_label(&info.kind, &model)
    );
    if let Some(t) = &back.task {
        text.push_str(&format!(", still on task {t}"));
    }
    announce(p, &text);
    if json {
        print_json(
            &json!({"id": info.id, "name": info.name, "role": info.role.as_str(),
            "harness": info.kind, "model": model.model, "effort": model.effort,
            "profile": model.profile, "tab": back.tab, "pane_id": back.pane, "saved": save,
            "reused": true, "task": back.task}),
        );
    } else {
        println!(
            "{} {text} (restarted, not new) in tab {}, pane {}",
            green("✔"),
            back.tab,
            back.pane
        );
    }
    Ok(0)
}

/// Spawn `m` in `tab` (beside the tab's last agent pane, else the board),
/// then as `up`: register it as starting on that pane (same id: a restart
/// keeps its name, aliases and tasks), record the kickoff (the board
/// delivers it once the agent is ready) and start the harness. Returns the
/// pane and the candi agent name.
pub(crate) fn launch(
    p: &Project,
    r: &Running,
    team: &Team,
    tab: &TabSpec,
    m: &Member,
    kickoff: &str,
) -> anyhow::Result<(String, String)> {
    // `up --ask` is kept for new agents and restarts alike: never escalate.
    let yolo = orchestrate::relaunch_yolo(p, Some(&m.id))?;
    let launch = orchestrate::agent_launch(
        &m.kind,
        &m.model,
        yolo,
        team.ask.allow_jonggrang_tools,
        &p.root,
        &team.env_passthrough,
    )?;
    let pane = match tab_id(r, p, tab) {
        Ok(tid) => {
            let panes = pane_tabs(r)?;
            let members = tab_members(p, team, &panes, &tab.name)?;
            let beside = members
                .iter()
                .rev()
                .filter_map(|x| x.pane_id.clone())
                .find(|x| panes.get(x) == Some(&tid))
                .or_else(|| crate::link::board_pane(&p.root).filter(|b| panes.get(b) == Some(&tid)))
                .with_context(|| format!("tab {} has no pane to add beside", tab.name))?;
            orchestrate::spawn_member(p, &r.h, m, &beside, r.session.as_deref(), &launch.env)?
        }
        // Not open (an agent's own tab, or a shared tab whose agents all
        // left): open it with the agent's pane as its first pane.
        Err(_) => {
            let spec = orchestrate::pane_spec(
                p,
                m,
                r.session.as_deref(),
                Some(r.h.socket_path()),
                &launch.env,
            );
            orchestrate::tab_with_env(&r.h, &r.ws, &tab.name, &spec)
                .with_context(|| format!("open tab {} for {}", tab.name, m.name))?
                .1
        }
    };
    let hname = orchestrate::candi_name(&r.h, &r.ws, &p.name(), &m.name);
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
    p.ledger.set_agent_workspace(&m.id, &r.ws)?;
    p.ledger.set_agent_model(&m.id, &m.model)?;
    orchestrate::record_launch_mode(p, &m.id, &m.kind, yolo)?;
    let info = p.ledger.get_agent(&m.id)?;
    let task = p.ledger.current_task(&m.id)?;
    let _ =
        r.h.set_title(&pane, &crate::engine::pane_title(&info, task.as_ref()));
    crate::engine::set_kickoff(p, &m.id, kickoff, &hname)?;
    orchestrate::start_when_shell_ready(&r.h, &pane, &hname, &m.kind, &launch.args, &launch.scrub)
        .with_context(|| format!("start {} in {pane}", m.name))?;
    Ok((pane, hname))
}

#[derive(Args)]
pub struct RestartArgs {
    /// Agent name, id or former name: a gone agent, or one whose harness
    /// quit to a shell (restarted in that same pane; the lead too). Or use
    /// --pane / --idle / --all / --gone.
    #[arg(
        required_unless_present_any = ["idle", "all", "gone", "pane"],
        conflicts_with_all = ["idle", "all", "gone", "pane"]
    )]
    pub agent: Option<String>,
    /// Restart the pane PANE (a candi pane id) to what jonggrang started in
    /// it: its agent (as `agent restart NAME`), the board, or a viewer
    /// (files, git, changes, issues), whose command runs again.
    #[arg(long, value_name = "PANE", conflicts_with_all = ["idle", "all", "gone"])]
    pub pane: Option<String>,
    /// With NAME / --pane: bring back the agent's own last conversation
    /// (the session its hooks recorded: claude `--resume <id>`, codex
    /// `resume <id>`, opencode/pi `--session …`; never the folder's newest)
    /// instead of a fresh one. Fails when no session is recorded.
    #[arg(long, conflicts_with_all = ["idle", "all", "gone"])]
    pub resume: bool,
    /// With NAME / --pane: restart it even though its harness (or program)
    /// still runs: it loses its current context; an agent's task and leases
    /// stay its own and it gets a `▶ resume` prompt.
    #[arg(long, conflicts_with_all = ["idle", "all", "gone"])]
    pub force: bool,
    /// Restart every live idle agent (no task, not working): a fresh
    /// context, same id, name, harness, model and tab. Gone agents are left
    /// out (--gone).
    #[arg(long, conflicts_with = "all")]
    pub idle: bool,
    /// Restart every live agent, working ones too: they lose their current
    /// context, but their task and leases stay theirs and they get a
    /// `▶ resume` prompt.
    #[arg(long)]
    pub all: bool,
    /// Start every gone agent again (stopped, or its pane died). Alone, or
    /// with --idle / --all to add them to those.
    #[arg(long)]
    pub gone: bool,
    /// With --idle / --all / --gone: the lead too (left out by default).
    #[arg(long)]
    pub include_lead: bool,
    /// Print who would restart and change nothing (`--json`: structured;
    /// with NAME / --pane, `confirm` says whether something still runs).
    #[arg(long)]
    pub dry_run: bool,
}

/// One agent `agent restart --idle|--all` restarts.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct RestartPick {
    pub id: String,
    pub name: String,
    /// It holds a task or is working: it loses its current context.
    pub working: bool,
    pub gone: bool,
    pub task: Option<String>,
}

/// One agent it leaves alone, and why.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct RestartSkip {
    pub name: String,
    pub why: String,
}

/// Which agents `agent restart --idle|--all|--gone` picks.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RestartSel {
    /// Live idle agents (`--idle` or `--all`).
    pub idle: bool,
    /// Working agents too (`--all`).
    pub all: bool,
    /// Gone agents (`--gone`).
    pub gone: bool,
    pub include_lead: bool,
}

/// Who `--idle` / `--all` / `--gone` restarts, pure. `task(id)`: the task
/// the agent holds. The lead only with `include_lead`; working agents only
/// with `all`; gone agents only with `gone`.
pub(crate) fn restart_plan(
    agents: &[AgentInfo],
    task: impl Fn(&str) -> Option<String>,
    sel: RestartSel,
) -> (Vec<RestartPick>, Vec<RestartSkip>) {
    let RestartSel {
        idle,
        all,
        gone: with_gone,
        include_lead,
    } = sel;
    let mut pick = Vec::new();
    let mut skip = Vec::new();
    for a in agents {
        let gone = a.status == "gone" || a.pane_id.is_none();
        let held = task(&a.id);
        let working = !gone && (held.is_some() || a.status == "working");
        if a.role == Role::Lead && !include_lead {
            skip.push(RestartSkip {
                name: a.name.clone(),
                why: "the lead (--include-lead)".into(),
            });
        } else if gone && !with_gone {
            skip.push(RestartSkip {
                name: a.name.clone(),
                why: "gone (--gone)".into(),
            });
        } else if !gone && !idle && !all {
            skip.push(RestartSkip {
                name: a.name.clone(),
                why: "live (--idle)".into(),
            });
        } else if working && !all {
            skip.push(RestartSkip {
                name: a.name.clone(),
                why: match &held {
                    Some(t) => format!("working on {t} (--all)"),
                    None => "working (--all)".into(),
                },
            });
        } else {
            pick.push(RestartPick {
                id: a.id.clone(),
                name: a.name.clone(),
                working,
                gone,
                task: held,
            });
        }
    }
    (pick, skip)
}

/// The plan as lines, for the CLI and the space menu's confirmation.
pub(crate) fn restart_lines(pick: &[RestartPick], skip: &[RestartSkip]) -> Vec<String> {
    let mut v = Vec::new();
    let names = |f: &dyn Fn(&RestartPick) -> bool, show: &dyn Fn(&RestartPick) -> String| {
        pick.iter().filter(|p| f(p)).map(show).collect::<Vec<_>>()
    };
    let idle = names(&|p| !p.working, &|p| {
        if p.gone {
            format!("{} (gone)", p.name)
        } else {
            p.name.clone()
        }
    });
    if !idle.is_empty() {
        v.push(format!("Restart: {}", idle.join(", ")));
    }
    let busy = names(&|p| p.working, &|p| match &p.task {
        Some(t) => format!("{} on {t}", p.name),
        None => p.name.clone(),
    });
    if !busy.is_empty() {
        v.push(format!(
            "Restart (working, loses its current context; task and leases kept): {}",
            busy.join(", ")
        ));
    }
    if !skip.is_empty() {
        v.push(format!(
            "Keep: {}",
            skip.iter()
                .map(|s| format!("{}: {}", s.name, s.why))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if pick.is_empty() {
        v.insert(0, "Nothing to restart".into());
    }
    v
}

/// `jonggrang agent restart <agent>` (a gone agent) or `--idle` / `--all`
/// / `--gone`.
pub fn restart(p: &Project, a: RestartArgs, json: bool) -> anyhow::Result<i32> {
    let one = revive::One {
        resume: a.resume,
        force: a.force,
        dry_run: a.dry_run,
    };
    if let Some(pane) = &a.pane {
        return revive::restart_pane(p, pane, one, json);
    }
    match a.agent {
        Some(agent) => revive::restart_agent(p, &agent, one, json),
        None => {
            let sel = RestartSel {
                idle: a.idle || a.all,
                all: a.all,
                gone: a.gone,
                include_lead: a.include_lead,
            };
            restart_many(p, sel, a.dry_run, json)
        }
    }
}

fn restart_many(p: &Project, sel: RestartSel, dry_run: bool, json: bool) -> anyhow::Result<i32> {
    let agents = p.ledger.list_agents()?;
    let task = |id: &str| p.ledger.current_task(id).ok().flatten().map(|t| t.id);
    let (pick, skip) = restart_plan(&agents, task, sel);
    let lines = restart_lines(&pick, &skip);
    let working = pick.iter().filter(|x| x.working).count();
    // The menu asks with `--all --dry-run`: how many --all would interrupt.
    let mut errors = Vec::new();
    let mut done = Vec::new();
    if !dry_run && !pick.is_empty() {
        let r = running(p)?;
        for x in &pick {
            match restart_live(p, &r, x, json) {
                Ok(()) => done.push(x.name.clone()),
                Err(e) => errors.push(format!("{}: {e:#}", x.name)),
            }
        }
        if !done.is_empty() {
            announce(p, &format!("restarted: {}", done.join(", ")));
        }
    }
    if json {
        print_json(&json!({"dry_run": dry_run, "changes": !pick.is_empty(),
            "restart": pick, "skip": skip, "working": working, "lines": lines,
            "restarted": done, "errors": errors}));
        return Ok(if errors.is_empty() { 0 } else { 1 });
    }
    if dry_run {
        println!("{} agent restart would:", bold("plan"));
    }
    for l in &lines {
        println!("  {l}");
    }
    if !dry_run && !done.is_empty() {
        println!("{} restarted {}", green("✔"), done.join(", "));
    }
    for e in &errors {
        eprintln!("  {} {e}", yellow("!"));
    }
    Ok(if errors.is_empty() { 0 } else { 1 })
}

/// Restart `x` in place: close its live pane (its task is not requeued),
/// relaunch it with the same id, name, harness, model and tab, park it
/// again when it was hidden, and send a working one the `▶ resume` prompt.
fn restart_live(p: &Project, r: &Running, x: &RestartPick, json: bool) -> anyhow::Result<()> {
    let info = p.ledger.get_agent(&x.id)?;
    let hidden = p.ledger.hidden_origin(&info.id)?.is_some();
    if let Some(pane) = info.pane_id.as_deref().filter(|_| !x.gone) {
        let _ = r.h.close_pane(pane);
    }
    let gone = AgentInfo {
        pane_id: None,
        status: "gone".into(),
        ..info.clone()
    };
    // Only a gone one (`--gone`) is checked: a live restart is fresh anyway.
    let full = x.gone.then(|| restart_fresh_if_full(p, &info)).flatten();
    p.ledger.register_agent(gone.clone())?;
    let team = crate::placement::live_team(p)?;
    let back = relaunch(p, r, &team, &gone, json)?;
    if hidden {
        let now = p.ledger.get_agent(&x.id)?;
        let _ = hide_one(p, r, &team, &now);
    }
    if let Some(t) = &back.task {
        let note = if full.is_some() {
            " Read its handoff note (task_current shows it) first."
        } else {
            ""
        };
        p.inbox.send(
            JONGGRANG,
            &x.id,
            &format!(
                "▶ resume {}: you were restarted with a fresh context. Task {t} and its leases \
                 are still yours: call task_current, then continue it.{note}",
                x.name
            ),
        )?;
    }
    Ok(())
}

/// Restart idle agent `id` in place with a fresh session, without a
/// broadcast: no "left" / "is back" message reaches the other agents
/// (their unread mail would refuse their `task_done`). Re-parks it when it
/// was hidden. For the board's fresh-after-task round.
pub(crate) fn restart_quiet(p: &Project, id: &str) -> anyhow::Result<()> {
    let info = p.ledger.get_agent(id)?;
    let r = running(p)?;
    let x = RestartPick {
        id: info.id.clone(),
        name: info.name.clone(),
        working: false,
        gone: info.status == "gone" || info.pane_id.is_none(),
        task: p.ledger.current_task(&info.id)?.map(|t| t.id),
    };
    restart_live(p, &r, &x, true)
}

/// Re-spawn a gone agent (stopped, or its pane died) with the same id,
/// name, harness, role and home tab, and the same kickoff as `agent add`.
/// A task it still holds stays its own (`task_next` hands it back).
fn restart_one(p: &Project, agent: &str, json: bool) -> anyhow::Result<i32> {
    let info = p
        .ledger
        .get_agent(agent)
        .with_context(|| format!("no agent {agent:?}"))?;
    let r = running(p)?;
    ensure_gone(&r, &info)?;
    let team = crate::placement::live_team(p)?;
    restart_fresh_if_full(p, &info);
    let Back { tab, pane, task } = relaunch(p, &r, &team, &info, json)?;
    let label = crate::team::kind_label(&info.kind, &p.ledger.agent_model(&info.id)?);
    let text = match &task {
        Some(t) => format!(
            "{} is back as {} ({label}), still on task {t}",
            info.name,
            info.role.as_str(),
        ),
        None => format!("{} is back as {} ({label})", info.name, info.role.as_str()),
    };
    announce(p, &text);
    if json {
        print_json(
            &json!({"id": info.id, "name": info.name, "role": info.role.as_str(),
            "harness": info.kind, "tab": tab, "pane_id": pane, "task": task}),
        );
    } else {
        println!("{} {text} in tab {tab}, pane {pane}", green("✔"));
    }
    Ok(0)
}

/// Refuse to restart an agent whose pane is still alive.
fn ensure_gone(r: &Running, info: &AgentInfo) -> anyhow::Result<()> {
    let panes = pane_tabs(r)?;
    if let Some(pane) = info.pane_id.as_deref().filter(|x| panes.contains_key(*x)) {
        bail!(
            "{}'s pane {pane} is alive: stop it first (`jonggrang agent stop {}`)",
            info.name,
            info.name
        );
    }
    Ok(())
}

/// Where a restarted agent came back: its home tab, new pane, held task.
pub(crate) struct Back {
    pub(crate) tab: String,
    pub(crate) pane: String,
    pub(crate) task: Option<String>,
}

/// Re-spawn gone `info` with its id, name, harness, role and home tab
/// (else the agents tab), its kickoff, an `agent.restarted` event and a
/// relayout of that tab. Shared by `agent restart` and `agent add`'s reuse.
pub(crate) fn relaunch(
    p: &Project,
    r: &Running,
    team: &Team,
    info: &AgentInfo,
    json: bool,
) -> anyhow::Result<Back> {
    let tab = match home_tab(p, team, info).and_then(|t| team_tab_by_name(team, &t)) {
        Some(t) => t,
        None => team_tab(team, None)?.clone(),
    };
    // A stale hidden mark would keep the new pane out of its tab's layout.
    let _ = p.ledger.unhide_agent(&info.id);
    let m = Member {
        id: info.id.clone(),
        name: info.name.clone(),
        role: info.role,
        kind: info.kind.clone(),
        tab: tab.name.clone(),
        // A restart runs the model, effort and profile it started with.
        model: p.ledger.agent_model(&info.id)?,
    };
    let kickoff = if m.role == Role::Lead {
        orchestrate::kickoff_text_for(&m, team.max_agents)
    } else {
        orchestrate::kickoff_text(&m)
    };
    // A fresh start: its old conversation must not come back later.
    let _ = p.ledger.forget_agent_session(&m.id);
    let (pane, hname) = launch(p, r, team, &tab, &m, &kickoff)?;
    crate::compact::hide_new(p, r, team, &m.id);
    let task = p.ledger.current_task(&info.id)?.map(|t| t.id);
    let _ = p.ledger.emit(
        "agent.restarted",
        task.as_deref(),
        Some(&info.id),
        json!({"name": info.name, "role": info.role.as_str(), "harness": info.kind,
               "tab": tab.name, "pane": pane, "candi_name": hname, "task": task}),
    );
    relayout(r, p, team, &tab, json);
    crate::placement::sort_tabs_or_warn(r, team, json);
    Ok(Back {
        tab: tab.name,
        pane,
        task,
    })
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

/// Gone workers the board forgets now, pure: gone (no live pane), holding
/// no task (`has_task`), and not seen for more than `minutes` (`last_seen`,
/// its last heartbeat). Never the lead or a reviewer; `minutes` 0 = never.
pub(crate) fn prune_due(
    agents: &[AgentInfo],
    has_task: impl Fn(&str) -> bool,
    now: i64,
    minutes: u32,
) -> Vec<String> {
    if minutes == 0 {
        return Vec::new();
    }
    let limit = i64::from(minutes) * 60;
    agents
        .iter()
        .filter(|a| {
            a.role == Role::Worker
                && a.status == "gone"
                && a.pane_id.is_none()
                && now - a.last_seen > limit
                && !has_task(&a.id)
        })
        .map(|a| a.id.clone())
        .collect()
}

/// Board round: forget the gone workers [`prune_due`] names (setting
/// `prune_gone_after`, minutes). Quiet: a board log line, no broadcast,
/// whose unread mail would refuse other agents' `task_done`.
pub(crate) fn prune_tick(
    p: &Project,
    agents: &[AgentInfo],
    eng: &mut crate::engine::Engine,
) -> anyhow::Result<()> {
    let Ok(team) = Team::load_or_default(&p.root) else {
        return Ok(()); // autoscale already reports a broken team file
    };
    let due = prune_due(
        agents,
        |id| p.ledger.current_task(id).ok().flatten().is_some(),
        now(),
        team.prune_gone_after,
    );
    for id in due {
        if let Ok(a) = p.ledger.forget_agent(&id) {
            eng.note(format!(
                "forgot gone {} (gone over {} min, no task); the name is free",
                a.name, team.prune_gone_after
            ));
        }
    }
    Ok(())
}

pub fn stop(p: &Project, a: StopArgs, json: bool) -> anyhow::Result<i32> {
    let info = p
        .ledger
        .get_agent(&a.agent)
        .with_context(|| format!("no agent {:?}", a.agent))?;
    if info.role == Role::Lead && !a.force {
        bail!("{} is the lead: pass --force to stop it", info.name);
    }
    let (text, requeued) = stop_agent(p, &info, json)?;
    if json {
        print_json(&json!({"id": info.id, "name": info.name, "requeued": requeued}));
    } else {
        println!("{} {text}", green("✔"));
    }
    Ok(0)
}

/// Stop `info`: close its pane (and its own tab), mark it gone, requeue
/// its task, re-layout and announce it. Returns the announcement and the
/// requeued task. Prints nothing but warnings (none with `json`).
pub(crate) fn stop_agent(
    p: &Project,
    info: &AgentInfo,
    json: bool,
) -> anyhow::Result<(String, Option<String>)> {
    let team = crate::placement::live_team(p)?;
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
        // Its own tab (placement `tab`) goes with it, whatever else was
        // opened in it.
        if crate::placement::of(p, &team, info) == crate::placement::Placement::Tab {
            if let Ok(Some(t)) = open_tab(r, &info.name) {
                let _ = r.h.call("tab.close", json!({"tab_id": t.tab_id}));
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
        if let Some(why) = reclaim_reason(&t, Some(info), PaneLive::Gone, None, now()) {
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
        json!({"name": info.name, "by": caller()}),
    );
    if let (Some(r), Some(tab)) = (&r, &tab) {
        relayout(r, p, &team, tab, json);
    }
    let text = match &requeued {
        Some(t) => format!("{} left; its task {t} is back in the queue", info.name),
        None => format!("{} left", info.name),
    };
    announce(p, &text);
    Ok((text, requeued))
}

pub(crate) const HIDDEN_TAB: &str = "hidden";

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
    let team = crate::placement::live_team(p)?;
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
pub(crate) fn hide_one(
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
/// live pane in the team's workspace. Returns (agent, pane, home tab) per
/// hidden agent; the caller lays those tabs out again.
pub(crate) fn hide_visible(
    p: &Project,
    r: &Running,
    team: &Team,
) -> anyhow::Result<Vec<(AgentInfo, String, String)>> {
    let hidden: std::collections::HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let panes = pane_tabs(r)?;
    let who: Vec<AgentInfo> = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter(|a| a.role != Role::Lead && a.status != "gone" && !hidden.contains(&a.id))
        .filter(|a| a.pane_id.as_ref().is_some_and(|x| panes.contains_key(x)))
        .collect();
    let mut out = Vec::new();
    for info in who {
        let (pane, origin) = hide_one(p, r, team, &info)?;
        out.push((info, pane, origin));
    }
    Ok(out)
}

/// Hide every worker and reviewer that is not gone, not hidden and has a
/// live pane; each tab left is laid out once.
fn hide_all(p: &Project, json: bool) -> anyhow::Result<i32> {
    let r = running(p)?;
    let team = crate::placement::live_team(p)?;
    let mut rows = Vec::new();
    let mut tabs: Vec<String> = Vec::new();
    for (info, pane, origin) in hide_visible(p, &r, &team)? {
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
    let team = crate::placement::live_team(p)?;
    let mut shown = Vec::new();
    let mut tabs_done = std::collections::HashSet::new();
    for id in &who {
        let info = p.ledger.get_agent(id)?;
        let (pane, landed) = show_one(p, &r, &team, &info)?;
        if tabs_done.insert(landed.clone()) {
            if let Some(t) = team_tab_by_name(&team, &landed) {
                relayout(&r, p, &team, &t, json);
            }
        }
        shown.push(json!({"id": info.id, "name": info.name, "tab": landed, "pane_id": pane}));
    }
    crate::placement::sort_tabs_or_warn(&r, &team, json);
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

/// Move hidden `info`'s pane back to its home team tab (recreated if gone)
/// and forget that it is hidden. Returns (pane, team tab it landed in);
/// the caller lays that tab out again.
pub(crate) fn show_one(
    p: &Project,
    r: &Running,
    team: &Team,
    info: &AgentInfo,
) -> anyhow::Result<(String, String)> {
    // Back to its home team tab; a recorded origin that is no team
    // agents tab (an old temporary tab) is ignored.
    let origin = p
        .ledger
        .hidden_origin(&info.id)?
        .filter(|t| team_tab_by_name(team, t).is_some())
        .or_else(|| home_tab(p, team, info))
        .with_context(|| format!("{} has no team tab to go back to", info.name))?;
    let pane = info
        .pane_id
        .clone()
        .with_context(|| format!("{} has no pane", info.name))?;
    let tab = team_tab_by_name(team, &origin)
        .with_context(|| format!("no agents tab {origin:?} to show {} in", info.name))?;
    let landed = place_back(r, p, team, &tab, &pane)?;
    let _ = p.ledger.unhide_agent(&info.id);
    Ok((pane, landed))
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
    let r = running(p).ok();
    for row in &mut rows {
        let id = row["id"].as_str().unwrap_or("");
        row["hidden"] = json!(hidden.contains(id));
        // Its pane only runs a shell: the harness quit (`agent restart`).
        let exited = match (&r, row["pane_id"].as_str()) {
            (Some(r), Some(pane)) if row["status"] != "gone" => {
                revive::pane_state(&r.h, pane) == revive::PaneState::Shell
            }
            _ => false,
        };
        row["harness_exited"] = json!(exited);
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
        let mut mark = if r["hidden"] == true { " hidden" } else { "" }.to_string();
        if r["harness_exited"] == true {
            mark.push_str(&format!(" exited (jonggrang agent restart {name})"));
        }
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

pub(crate) fn team_tab_by_name(team: &Team, name: &str) -> Option<TabSpec> {
    team.tabs
        .iter()
        .find(|t| t.name == name && t.kind == TabKind::Agents)
        .cloned()
}

/// Move `pane` into the `hidden` tab, creating it (unfocused) on demand.
/// An existing `hidden` tab in another workspace is reused.
pub(crate) fn park_hidden(r: &Running, pane: &str) -> anyhow::Result<()> {
    if let Some(tab) = open_tab(r, HIDDEN_TAB)? {
        let panes = panes_in(r, &tab.workspace_id)?;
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
    // No hidden tab yet, or it has no pane to split (candi closes an empty
    // tab). Open one in the team's workspace, unfocused.
    r.h.new_tab(pane, Some(&r.ws), Some(HIDDEN_TAB))
        .context("open the hidden tab")?;
    Ok(())
}

/// Put `pane` back in `tab`. Returns the team-tab name it landed in.
///
/// The home tab may have been closed when its last pane left, or it may
/// live in another workspace. Recreate it (the pane itself becomes the new
/// tab, so no extra shell pane is spawned). If that fails, fall back to
/// [`Team::agents_tab`] — never a `kind: board` tab.
fn place_back(
    r: &Running,
    p: &Project,
    team: &Team,
    tab: &TabSpec,
    pane: &str,
) -> anyhow::Result<String> {
    let _ = p;
    if let Some(open) = open_tab(r, &tab.name)? {
        if move_beside(r, pane, &open, &tab.name).is_ok() {
            return Ok(tab.name.clone());
        }
    }
    if r.h.new_tab(pane, Some(&r.ws), Some(&tab.name)).is_ok() {
        return Ok(tab.name.clone());
    }
    if let Some(fallback) = team.agents_tab().filter(|t| t.name != tab.name) {
        if let Some(open) = open_tab(r, &fallback.name)? {
            move_beside(r, pane, &open, &fallback.name).with_context(|| {
                format!(
                    "could not recreate tab {} or place the pane in {}",
                    tab.name, fallback.name
                )
            })?;
            return Ok(fallback.name.clone());
        }
    }
    anyhow::bail!(
        "{} has no team tab to go back to (could not recreate {})",
        pane,
        tab.name
    )
}

/// Split `pane` into `open` beside a pane already there. Already there is ok.
pub(crate) fn move_beside(
    r: &Running,
    pane: &str,
    open: &OpenTab,
    tab_name: &str,
) -> anyhow::Result<()> {
    let panes = panes_in(r, &open.workspace_id)?;
    if panes.get(pane) == Some(&open.tab_id) {
        return Ok(());
    }
    let target = panes
        .iter()
        .find(|(id, t)| t.as_str() == open.tab_id && id.as_str() != pane)
        .map(|(id, _)| id.clone())
        .with_context(|| format!("tab {tab_name} has no pane to place {pane} beside"))?;
    r.h.move_pane(pane, &open.tab_id, "right", &target, 0.5)
        .with_context(|| format!("move {pane} back to tab {tab_name}"))
}

/// If hiding focused the background tab, put focus back on a pane that stayed.
pub(crate) fn focus_away(r: &Running, origin: &str, away: &str) {
    let Ok(Some(tab)) = open_tab(r, origin) else {
        return;
    };
    let Ok(panes) = panes_in(r, &tab.workspace_id) else {
        return;
    };
    if let Some((id, _)) = panes
        .iter()
        .find(|(id, t)| t.as_str() == tab.tab_id && id.as_str() != away)
    {
        let _ = r.h.focus_pane(id);
    }
}

/// Who ran this command: the calling agent's id (`JG_AGENT`, set for
/// agents and passed on by their MCP server), else null for a human.
/// Event logs carry it as `by` on `agent.added` / `agent.stopped`, whose
/// `agent` is the agent added or stopped.
fn caller() -> Option<String> {
    std::env::var("JG_AGENT").ok().filter(|a| !a.is_empty())
}

#[path = "agentcmd/resume.rs"]
pub(crate) mod resume;
#[path = "agentcmd/revive.rs"]
mod revive;
pub(crate) use revive::record_pane_launch;
pub(crate) use revive::resumed_note;

#[cfg(test)]
#[path = "agentcmd/revive_tests.rs"]
mod revive_tests;

#[cfg(test)]
#[path = "agentcmd/fresh_tests.rs"]
mod fresh_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi as fc;
    use jg_proto::Role;
    use std::sync::{Arc, Mutex};

    fn agent(id: &str, name: &str, pane: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "pi".into(),
            pane_id: Some(pane.into()),
            status: "idle".into(),
            context_used: None,
            last_seen: crate::style::now(),
        }
    }

    /// Fake candi: `tabs` are (tab_id, workspace, label); `panes` are
    /// (pane_id, tab_id). `new_tab_fails` refuses a move to a new tab.
    fn serve(
        dir: &std::path::Path,
        tabs: Vec<(&str, &str, &str)>,
        panes: Vec<(&str, &str)>,
        new_tab_fails: bool,
    ) -> fc::FakeCandi {
        let tabs: Vec<(String, String, String)> = tabs
            .into_iter()
            .map(|(id, ws, label)| (id.into(), ws.into(), label.into()))
            .collect();
        let panes: Vec<(String, String)> = panes
            .into_iter()
            .map(|(id, tab)| (id.into(), tab.into()))
            .collect();
        let tabs = Arc::new(Mutex::new(tabs));
        let panes = Arc::new(Mutex::new(panes));
        let tabs_h = tabs.clone();
        let panes_h = panes.clone();
        fc::FakeCandi::start(dir, move |method, params| {
            let tabs = tabs_h.lock().unwrap();
            let mut panes = panes_h.lock().unwrap();
            Ok(match method {
                "ping" => json!({"type": "ok"}),
                "tab.list" => {
                    let ws = params["workspace_id"].as_str();
                    let rows: Vec<_> = tabs
                        .iter()
                        .filter(|(_, w, _)| ws.is_none_or(|id| id == w))
                        .map(|(id, w, label)| {
                            json!({"tab_id": id, "workspace_id": w, "label": label})
                        })
                        .collect();
                    json!({"tabs": rows})
                }
                "pane.list" => {
                    let ws = params["workspace_id"].as_str().unwrap_or("");
                    let rows: Vec<_> = panes
                        .iter()
                        .filter(|(_, tab)| tabs.iter().any(|(id, w, _)| id == tab && w == ws))
                        .map(|(id, tab)| json!({"pane_id": id, "tab_id": tab}))
                        .collect();
                    json!({"panes": rows})
                }
                "pane.move" => {
                    let pane = params["pane_id"].as_str().unwrap_or("").to_string();
                    let d = &params["destination"];
                    if d["type"] == "new_tab" {
                        if new_tab_fails {
                            return Err(("pane_move_failed", "refused".into()));
                        }
                        let id = format!("t-{}", tabs.len() + 1);
                        let ws = d["workspace_id"].as_str().unwrap_or("w1").to_string();
                        drop(tabs);
                        let mut tabs = tabs_h.lock().unwrap();
                        tabs.push((
                            id.clone(),
                            ws,
                            d["label"].as_str().unwrap_or("").to_string(),
                        ));
                        if let Some(row) = panes.iter_mut().find(|(id, _)| id == &pane) {
                            row.1 = id.clone();
                        }
                        return Ok(fc::pane_move(&pane, &id, Some(&id)));
                    }
                    let tid = d["tab_id"].as_str().unwrap_or("").to_string();
                    if let Some(row) = panes.iter_mut().find(|(id, _)| id == &pane) {
                        row.1 = tid.clone();
                    }
                    fc::pane_move(&pane, &tid, None)
                }
                "pane.focus" => json!({"type": "ok"}),
                _ => json!({"type": "ok"}),
            })
        })
    }

    fn project_with(dir: &std::path::Path, socket: &std::path::Path) -> Project {
        // Agents share the `team` tab (`placement: tab` is in placement's tests).
        std::fs::write(
            dir.join("jonggrang.yaml"),
            "placement: pane\ntabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n",
        )
        .unwrap();
        let p = crate::project::open_unchecked(dir).unwrap();
        std::fs::write(
            crate::link::runtime_file(dir),
            json!({
                "socket": socket,
                "workspace": "w1",
                "session": "test",
                "board_pane": "pboard"
            })
            .to_string(),
        )
        .unwrap();
        p
    }

    #[test]
    fn show_recreates_a_gone_home_tab() {
        let dir = tempfile::tempdir().unwrap();
        let c = serve(
            dir.path(),
            vec![("th", "w2", "hidden")],
            vec![("p9", "th"), ("pboard", "th")],
            false,
        );
        let p = project_with(dir.path(), &c.socket);
        p.ledger
            .register_agent(agent("a2", "worker-2", "p9"))
            .unwrap();
        p.ledger.set_home_tab("a2", "team").unwrap();
        p.ledger.hide_agent("a2", "team").unwrap();

        assert_eq!(
            show(
                &p,
                ShowArgs {
                    agent: Some("worker-2".into()),
                    all: false
                },
                true
            )
            .unwrap(),
            0
        );
        assert!(p.ledger.hidden_origin("a2").unwrap().is_none());
        let created = c.calls("pane.move");
        assert!(
            created.iter().any(|m| {
                m["params"]["destination"]["type"] == "new_tab"
                    && m["params"]["destination"]["label"] == "team"
                    && m["params"]["pane_id"] == "p9"
            }),
            "expected a new tab labelled team, got {created:?}"
        );
    }

    /// Another team's `team` tab in another workspace of the same session is
    /// never ours: show goes back to our own workspace's tab.
    #[test]
    fn show_never_uses_another_workspaces_tab() {
        let dir = tempfile::tempdir().unwrap();
        let c = serve(
            dir.path(),
            vec![
                ("th", "w1", "hidden"),
                ("tt", "w1", "team"),
                ("tb", "w2", "team"),
            ],
            vec![("p9", "th"), ("pboard", "tt"), ("pother", "tb")],
            false,
        );
        let p = project_with(dir.path(), &c.socket);
        p.ledger
            .register_agent(agent("a2", "worker-2", "p9"))
            .unwrap();
        p.ledger.hide_agent("a2", "team").unwrap();

        assert_eq!(
            show(
                &p,
                ShowArgs {
                    agent: Some("a2".into()),
                    all: false
                },
                true
            )
            .unwrap(),
            0
        );
        let moves = c.calls("pane.move");
        assert!(
            moves.iter().any(|m| {
                m["params"]["destination"]["tab_id"] == "tt" && m["params"]["pane_id"] == "p9"
            }),
            "{moves:?}"
        );
        assert!(
            !moves
                .iter()
                .any(|m| m["params"]["destination"]["tab_id"] == "tb"),
            "{moves:?}"
        );
        assert!(p.ledger.hidden_origin("a2").unwrap().is_none());
    }

    #[test]
    fn show_falls_back_to_agents_tab_when_recreate_fails() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("jonggrang.yaml"),
            "tabs:\n  - name: team\n    board: right\n  - name: side\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n",
        )
        .unwrap();
        let c = serve(
            dir.path(),
            vec![("th", "w2", "hidden"), ("tt", "w1", "team")],
            vec![("p9", "th"), ("pboard", "tt")],
            true,
        );
        let p = project_with(dir.path(), &c.socket);
        p.ledger
            .register_agent(agent("a2", "worker-2", "p9"))
            .unwrap();
        p.ledger.set_home_tab("a2", "side").unwrap();
        p.ledger.hide_agent("a2", "side").unwrap();

        assert_eq!(
            show(
                &p,
                ShowArgs {
                    agent: Some("worker-2".into()),
                    all: false
                },
                true
            )
            .unwrap(),
            0
        );
        assert_eq!(p.ledger.hidden_origin("a2").unwrap(), None);
        let moves = c.calls("pane.move");
        assert!(
            moves
                .iter()
                .any(|m| m["params"]["destination"]["tab_id"] == "tt"),
            "{moves:?}"
        );
    }

    /// The `hidden` tab is per workspace: another team's `hidden` tab (w2)
    /// is left alone; ours is opened in the team's workspace.
    #[test]
    fn hide_parks_in_its_own_workspaces_hidden_tab() {
        let dir = tempfile::tempdir().unwrap();
        let c = serve(
            dir.path(),
            vec![("tt", "w1", "team"), ("th", "w2", "hidden")],
            vec![("p9", "tt"), ("pboard", "tt"), ("ppark", "th")],
            false,
        );
        let p = project_with(dir.path(), &c.socket);
        p.ledger
            .register_agent(agent("a2", "worker-2", "p9"))
            .unwrap();
        p.ledger.set_home_tab("a2", "team").unwrap();

        assert_eq!(
            hide(
                &p,
                HideArgs {
                    agent: "worker-2".into()
                },
                true
            )
            .unwrap(),
            0
        );
        assert_eq!(
            p.ledger.hidden_origin("a2").unwrap().as_deref(),
            Some("team")
        );
        let moves = c.calls("pane.move");
        assert!(
            !moves
                .iter()
                .any(|m| m["params"]["destination"]["tab_id"] == "th"),
            "never into another workspace's hidden tab: {moves:?}"
        );
        assert!(
            moves.iter().any(|m| {
                m["params"]["pane_id"] == "p9"
                    && m["params"]["destination"]["type"] == "new_tab"
                    && m["params"]["destination"]["workspace_id"] == "w1"
                    && m["params"]["destination"]["label"] == "hidden"
            }),
            "{moves:?}"
        );
    }

    /// Two teams in two workspaces of one session, each with its own
    /// `worker-1`. `hide --all`, `compact on/off` and `show --all` in team A
    /// (w1) never move, list or open anything of team B (w2).
    #[test]
    fn two_teams_in_one_session_never_touch_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let c = serve(
            dir.path(),
            vec![
                ("ta", "w1", "team"),
                ("tb", "w2", "team"),
                ("hb", "w2", "hidden"),
            ],
            vec![
                ("w1:p1", "ta"),
                ("w1:p2", "ta"),
                ("w2:p1", "tb"),
                ("w2:p2", "tb"),
                ("w2:p3", "hb"),
            ],
            false,
        );
        let team_dir = |ws: &str, board: &str| {
            let d = tempfile::tempdir().unwrap();
            let p = crate::project::open_unchecked(d.path()).unwrap();
            std::fs::write(
                crate::link::runtime_file(d.path()),
                json!({"socket": c.socket, "workspace": ws, "session": "test",
                       "board_pane": board})
                .to_string(),
            )
            .unwrap();
            (d, p)
        };
        let (_da, a) = team_dir("w1", "w1:p1");
        let (_db, b) = team_dir("w2", "w2:p1");
        for (p, pane) in [(&a, "w1:p2"), (&b, "w2:p2")] {
            p.ledger
                .register_agent(agent("a2", "worker-1", pane))
                .unwrap();
            p.ledger.set_home_tab("a2", "team").unwrap();
        }

        assert_eq!(hide_all(&a, true).unwrap(), 0);
        assert_eq!(
            show(
                &a,
                ShowArgs {
                    agent: None,
                    all: true
                },
                true
            )
            .unwrap(),
            0
        );
        assert_eq!(crate::compact::run(&a, "on", true).unwrap(), 0);
        assert_eq!(crate::compact::run(&a, "off", true).unwrap(), 0);

        let reqs = c.requests.lock().unwrap().clone();
        assert!(!reqs.is_empty());
        for r in &reqs {
            let p = &r["params"];
            let text = p.to_string();
            assert!(
                !text.contains("w2"),
                "team A touched team B: {} {text}",
                r["method"]
            );
            assert!(
                !["tb", "hb"]
                    .iter()
                    .any(|t| p["destination"]["tab_id"] == *t || p["tab_id"] == *t),
                "{r}"
            );
        }
        assert!(
            c.calls("pane.move")
                .iter()
                .any(|m| m["params"]["pane_id"] == "w1:p2"),
            "team A's worker-1 was hidden"
        );
        assert!(b.ledger.hidden_agents().unwrap().is_empty());
    }
}
