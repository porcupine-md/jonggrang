//! Where agents' panes go: `placement: tab | role | pane` (team file, per
//! agent, `agent add --placement`, the lead's `agent_place`).
//!
//! - `tab` (default): every worker and reviewer has a candi tab of its own,
//!   named after it; the lead and the board stay in the main tab.
//! - `role`: one `workers` tab and one `reviewers` tab, laid out with that
//!   tab's preset (a team-file tab of that name, else grid).
//! - `pane`: agents share the team-file tab their entry (or `agent add
//!   --tab`, or `agent_place --tab`) names, laid out by its preset.
//!
//! The tabs `tab` and `role` make, and the tabs `agent_place` opens, are
//! not in the team file: [`live_team`] adds them to a copy of it (marked
//! [`TabSpec::synthetic`], never saved), so the code that lays out, hides
//! and shows agents by their home tab works on them unchanged. The lead is
//! always placed by its team-file tab. Tabs run in this order: the main
//! tab, workers by number, reviewers, the team file's other tabs (files,
//! git…), `hidden` last ([`sort_tabs`]).
use crate::agentcmd::{self, Running};
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use crate::team::{AgentSpec, TabKind, TabSpec, Team};
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use jg_runtime::layout::{Board, Preset};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) mod board;
pub(crate) mod reset;

/// How agents are placed in tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    /// A tab per agent, named after it.
    #[default]
    Tab,
    /// A `workers` tab and a `reviewers` tab.
    Role,
    /// The named tab, shared, laid out by its preset.
    Pane,
}

impl Placement {
    pub fn as_str(self) -> &'static str {
        match self {
            Placement::Tab => "tab",
            Placement::Role => "role",
            Placement::Pane => "pane",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Placement::Tab
    }
}

impl std::str::FromStr for Placement {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.trim() {
            "tab" => Ok(Placement::Tab),
            "role" => Ok(Placement::Role),
            "pane" => Ok(Placement::Pane),
            o => Err(format!("{o:?}: use tab, role or pane")),
        }
    }
}

impl std::fmt::Display for Placement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The tab of `role` placement for workers.
pub const WORKERS_TAB: &str = "workers";
/// The tab of `role` placement for reviewers.
pub const REVIEWERS_TAB: &str = "reviewers";
/// Ledger key prefix: an agent's placement set by `agent add
/// --placement/--tab` or `agent place` (until the next `up`).
const AGENT_META: &str = "placement.agent.";
/// Ledger key: the tabs `agent place --to pane --tab T` opened that the
/// team file does not have (a JSON list of tab specs).
const TABS_META: &str = "placement.tabs";

fn role_tab(role: Role) -> &'static str {
    if role == Role::Reviewer {
        REVIEWERS_TAB
    } else {
        WORKERS_TAB
    }
}

/// The tab `pl` gives agent `name` of `role`; None for `pane` (its
/// team-file or recorded tab) and for the lead.
pub fn placed_tab(pl: Placement, name: &str, role: Role) -> Option<String> {
    if role == Role::Lead {
        return None;
    }
    match pl {
        Placement::Tab => Some(name.to_string()),
        Placement::Role => Some(role_tab(role).to_string()),
        Placement::Pane => None,
    }
}

/// `info`'s team-file entry (by name or a former name).
pub(crate) fn spec_of<'a>(team: &'a Team, info: &AgentInfo) -> Option<&'a AgentSpec> {
    team.agents
        .iter()
        .find(|s| s.name == info.name || info.aliases.iter().any(|a| a == &s.name))
}

/// The placement set for agent `id` at run time, if any.
pub(crate) fn agent_override(p: &Project, id: &str) -> Option<Placement> {
    p.ledger
        .get_meta(&format!("{AGENT_META}{id}"))
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok())
}

pub(crate) fn set_agent_override(p: &Project, id: &str, pl: Placement) -> anyhow::Result<()> {
    p.ledger
        .set_meta(&format!("{AGENT_META}{id}"), pl.as_str())?;
    Ok(())
}

/// Forget every run-time placement (a fresh `up`).
pub(crate) fn clear_overrides(p: &Project) {
    for k in p.ledger.meta_keys(AGENT_META).unwrap_or_default() {
        let _ = p.ledger.take_meta(&k);
    }
    let _ = p.ledger.take_meta(TABS_META);
}

/// How `info` is placed: run-time choice, else its team-file entry, else
/// the team's. The lead: always `pane` (its team-file tab).
pub(crate) fn of(p: &Project, team: &Team, info: &AgentInfo) -> Placement {
    if info.role == Role::Lead {
        return Placement::Pane;
    }
    agent_override(p, &info.id)
        .or_else(|| spec_of(team, info).and_then(|s| s.placement))
        .unwrap_or(team.placement)
}

/// The tabs `agent place` opened (not in the team file).
pub(crate) fn runtime_tabs(p: &Project) -> Vec<TabSpec> {
    p.ledger
        .get_meta(TABS_META)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Vec<TabSpec>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|mut t| {
            t.synthetic = true;
            t
        })
        .collect()
}

fn save_runtime_tabs(p: &Project, tabs: &[TabSpec]) -> anyhow::Result<()> {
    p.ledger
        .set_meta(TABS_META, &serde_json::to_string(tabs)?)?;
    Ok(())
}

/// A tab placement makes (not in the team file).
fn synthetic(name: &str, layout: Preset) -> TabSpec {
    TabSpec {
        name: name.to_string(),
        layout,
        board: Board::None,
        kind: TabKind::Agents,
        synthetic: true,
    }
}

/// Index of the main tab: the lead's, else the board's agents tab.
fn main_idx(team: &Team) -> Option<usize> {
    let lead_tab = team
        .agents
        .iter()
        .find(|a| a.role() == Role::Lead)
        .map(|a| a.tab.as_str());
    team.tabs
        .iter()
        .position(|t| Some(t.name.as_str()) == lead_tab)
        .or_else(|| {
            let main = team.agents_tab()?.name.clone();
            team.tabs.iter().position(|t| t.name == main)
        })
}

/// Number at the end of a name (`worker-12` → 12), for ordering. A name
/// without one counts as 1: `reviewer` (the first reviewer's default
/// name) before `reviewer-2`; ties go by name.
fn number(name: &str) -> u64 {
    let digits: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().unwrap_or(1)
}

/// `team` with the tabs placement needs for `agents` (name, role,
/// placement) and the run-time tabs `extra`, in tab order right after the
/// main tab: workers by number (numerically: worker-10 after worker-9),
/// `workers`, reviewers, `reviewers`, then `extra`. Placement tabs `team`
/// already has (synthetic ones, from an earlier call) are sorted in with
/// the new ones, so a tab added later still lands in its place. A tab the
/// team file has is used as it is, where it is.
pub(crate) fn with_tabs(
    team: &Team,
    agents: &[(String, Role, Placement)],
    extra: &[TabSpec],
) -> Team {
    let mut t = team.clone();
    let mut add: Vec<((u8, u64, String), TabSpec)> = Vec::new();
    let mut want = |key: (u8, u64, String), spec: TabSpec| {
        if add.iter().any(|(_, x)| x.name == spec.name) {
            return;
        }
        match t.tabs.iter().position(|x| x.name == spec.name) {
            // The team file's own tab: kept as it is.
            Some(i) if !t.tabs[i].synthetic => {}
            // Placed before: re-sorted with its settings.
            Some(i) => add.push((key, t.tabs.remove(i))),
            None => add.push((key, spec)),
        }
    };
    for (name, role, pl) in agents {
        let rev = *role == Role::Reviewer;
        match (pl, role) {
            (_, Role::Lead) | (Placement::Pane, _) => {}
            (Placement::Tab, _) => want(
                (if rev { 2 } else { 0 }, number(name), name.clone()),
                synthetic(name, Preset::Rows),
            ),
            (Placement::Role, _) => {
                let n = role_tab(*role);
                want(
                    (if rev { 3 } else { 1 }, 0, n.into()),
                    synthetic(n, Preset::Grid),
                );
            }
        }
    }
    for x in extra {
        want((4, 0, x.name.clone()), x.clone());
    }
    add.sort_by(|a, b| a.0.cmp(&b.0));
    let at = main_idx(&t).map_or(t.tabs.len(), |i| i + 1);
    let new: Vec<TabSpec> = add.into_iter().map(|(_, s)| s).collect();
    t.tabs.splice(at..at, new);
    t
}

/// The running team's non-lead agents with their placement, as
/// [`with_tabs`] and [`ensure_tab`] take them.
pub(crate) fn placed_agents(p: &Project, team: &Team) -> Vec<(String, Role, Placement)> {
    p.ledger
        .list_agents()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.role != Role::Lead)
        .map(|a| {
            let pl = of(p, team, &a);
            (a.name, a.role, pl)
        })
        .collect()
}

/// `up`: point each member of `spec` (team order) at the tab its
/// placement gives it; returns `spec` with those tabs.
pub(crate) fn place_members(spec: &Team, members: &mut [crate::orchestrate::Member]) -> Team {
    let placed: Vec<(String, Role, Placement)> = members
        .iter_mut()
        .zip(&spec.agents)
        .map(|(m, s)| {
            let pl = s.placement.unwrap_or(spec.placement);
            if let Some(t) = placed_tab(pl, &m.name, m.role) {
                m.tab = t;
            }
            (m.name.clone(), m.role, pl)
        })
        .collect();
    with_tabs(spec, &placed, &[])
}

/// The team file plus the tabs of the running team's placement (see the
/// module doc). Every command that places agents by home tab uses this.
pub(crate) fn live_team(p: &Project) -> anyhow::Result<Team> {
    Ok(augment(p, &Team::load_or_default(&p.root)?))
}

/// [`live_team`] over an already loaded `team`.
pub(crate) fn augment(p: &Project, team: &Team) -> Team {
    with_tabs(team, &placed_agents(p, team), &runtime_tabs(p))
}

/// Make sure `team` has the tab `pl` gives a new agent `name` of `role`;
/// returns it (None: `pane`). `others`: the agents already placed
/// ([`placed_agents`]), so the new tab is sorted in among theirs rather
/// than put first.
pub(crate) fn ensure_tab(
    team: &mut Team,
    others: &[(String, Role, Placement)],
    pl: Placement,
    name: &str,
    role: Role,
) -> Option<TabSpec> {
    let tab = placed_tab(pl, name, role)?;
    if !team.tabs.iter().any(|t| t.name == tab) {
        let mut all = others.to_vec();
        all.push((name.to_string(), role, pl));
        *team = with_tabs(team, &all, &[]);
    }
    team.tabs.iter().find(|t| t.name == tab).cloned()
}

/// Order the team workspace's tabs: the team's tabs in [`live_team`] order
/// (agents tabs first, then files/git), other tabs after them in their
/// order, `hidden` last. Moves only what is out of place.
pub(crate) fn sort_tabs(r: &Running, team: &Team) -> anyhow::Result<()> {
    let rank = |label: &str| -> usize {
        if label == agentcmd::HIDDEN_TAB {
            return 30_000;
        }
        match team.tabs.iter().position(|t| t.name == label) {
            Some(i)
                if matches!(
                    team.tabs[i].kind,
                    TabKind::Files | TabKind::Changes | TabKind::Git | TabKind::Issues
                ) =>
            {
                10_000 + i
            }
            Some(i) => i,
            None => 20_000,
        }
    };
    let n = agentcmd::all_tabs(r)?.len();
    for k in 0..n {
        let tabs = agentcmd::all_tabs(r)?;
        let Some((j, _)) = tabs
            .iter()
            .enumerate()
            .skip(k)
            .min_by_key(|(j, t)| (rank(&t.label), *j))
        else {
            break;
        };
        if j != k {
            r.h.call(
                "tab.move",
                json!({"tab_id": tabs[j].tab_id, "insert_index": k}),
            )
            .with_context(|| format!("move tab {}", tabs[j].label))?;
        }
    }
    Ok(())
}

/// [`sort_tabs`], a failure only a warning.
pub(crate) fn sort_tabs_or_warn(r: &Running, team: &Team, json: bool) {
    if let Err(e) = sort_tabs(r, team) {
        if !json {
            eprintln!("  {} tab order: {e:#}", yellow("!"));
        }
    }
}

/// An agent `apply` moved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Moved {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// Move every visible agent of the running team whose pane is not in its
/// home tab there (its tab is opened when missing), lay out the tabs that
/// changed and sort the tabs. Hidden agents go back to their new home
/// when shown.
pub(crate) fn apply(p: &Project, r: &Running, json: bool) -> anyhow::Result<Vec<Moved>> {
    let team = live_team(p)?;
    let label_of = |tid: &str| -> anyhow::Result<String> {
        Ok(agentcmd::all_tabs(r)?
            .into_iter()
            .find(|t| t.tab_id == tid)
            .map(|t| t.label)
            .unwrap_or_default())
    };
    let mut moved = Vec::new();
    let mut touched: Vec<String> = Vec::new();
    let touch = |v: &mut Vec<String>, t: &str| {
        if !t.is_empty() && !v.iter().any(|x| x == t) {
            v.push(t.to_string());
        }
    };
    for info in p.ledger.list_agents()? {
        if info.status == "gone" || p.ledger.hidden_origin(&info.id)?.is_some() {
            continue;
        }
        let Some(pane) = info.pane_id.clone() else {
            continue;
        };
        let panes = agentcmd::panes_in(r, &r.ws)?;
        let Some(tid) = panes.get(&pane).cloned() else {
            continue;
        };
        let Some(home) = agentcmd::home_tab(p, &team, &info) else {
            continue;
        };
        let now = label_of(&tid)?;
        if now == home {
            touch(&mut touched, &home);
            continue;
        }
        match agentcmd::open_tab(r, &home)? {
            Some(open) => agentcmd::move_beside(r, &pane, &open, &home)?,
            None => {
                r.h.new_tab(&pane, Some(&r.ws), Some(&home))
                    .with_context(|| format!("open tab {home} for {}", info.name))?;
            }
        }
        touch(&mut touched, &now);
        touch(&mut touched, &home);
        moved.push(Moved {
            name: info.name.clone(),
            from: now,
            to: home,
        });
    }
    for t in &touched {
        if let Some(spec) = agentcmd::team_tab_by_name(&team, t) {
            agentcmd::relayout(r, p, &team, &spec, json);
        }
    }
    sort_tabs_or_warn(r, &team, json);
    if !moved.is_empty() {
        let _ = p
            .ledger
            .emit("placement.applied", None, None, json!({"moved": moved}));
    }
    Ok(moved)
}

/// After the team file at `path` changed placement: when it is the file
/// the project at `root` runs and its team is running, [`apply`] it. None
/// when nothing ran (no project, another file, no running team, an error).
pub(crate) fn reapply(root: &std::path::Path, path: &std::path::Path) -> Option<Vec<Moved>> {
    if Team::active_path(root).as_deref() != Some(path) || !crate::project::is_initialised(root) {
        return None;
    }
    let p = crate::project::open(root).ok()?;
    let r = agentcmd::running(&p).ok()?;
    match apply(&p, &r, true) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!(
                "  {} placement not applied to the running team: {e:#}",
                yellow("!")
            );
            None
        }
    }
}

/// `jonggrang layout apply`: [`apply`] for the running team.
pub fn apply_cmd(p: &Project, json: bool) -> anyhow::Result<i32> {
    let r = agentcmd::running(p)?;
    let moved = apply(p, &r, json)?;
    if json {
        print_json(&json!({"moved": moved}));
    } else if moved.is_empty() {
        println!("{} every agent is in its tab", green("✔"));
    } else {
        for m in &moved {
            println!(
                "{} {} → tab {} (from {})",
                green("✔"),
                bold(&m.name),
                m.to,
                m.from
            );
        }
    }
    Ok(0)
}

/// `jonggrang agent place`.
#[derive(Args, Debug, Clone)]
pub struct PlaceArgs {
    /// Agents (name, id or former name), or `all` for every worker and
    /// reviewer.
    #[arg(required = true)]
    pub agents: Vec<String>,
    /// tab (a tab each) | role (workers / reviewers tabs) | pane (share --tab).
    #[arg(long)]
    pub to: String,
    /// With `--to pane`: the tab to share (a team-file agents tab, or a new
    /// one); default the main tab.
    #[arg(long)]
    pub tab: Option<String>,
    /// With `--to pane`: that tab's layout: rows | columns | grid | main-top
    /// | main-left (default: the tab's own, grid for a new tab).
    #[arg(long)]
    pub layout: Option<String>,
    /// Also write it to jonggrang.yaml.
    #[arg(long)]
    pub save: bool,
}

/// `agent place`: move live agents to a placement now (lead only).
pub fn place(p: &Project, a: PlaceArgs, json: bool) -> anyhow::Result<i32> {
    let caller = crate::pane::Caller::from_env(p)?;
    if caller.role != Role::Lead {
        bail!(
            "only the lead places agents ({} is a {})",
            caller.name,
            caller.role.as_str()
        );
    }
    place_as_lead(p, a, json)
}

/// [`place`] once the caller is known to be the lead.
fn place_as_lead(p: &Project, a: PlaceArgs, json: bool) -> anyhow::Result<i32> {
    let to: Placement =
        a.to.parse()
            .map_err(|e: String| anyhow::anyhow!("--to {e}"))?;
    if to != Placement::Pane && (a.tab.is_some() || a.layout.is_some()) {
        bail!("--tab and --layout are for --to pane");
    }
    let layout = a
        .layout
        .as_deref()
        .map(|l| {
            l.parse::<Preset>()
                .map_err(|e| anyhow::anyhow!("--layout {l:?}: {e}"))
        })
        .transpose()?;
    let file = Team::load_or_default(&p.root)?;
    let team = augment(p, &file);
    // Who.
    let mut who: Vec<AgentInfo> = Vec::new();
    for x in &a.agents {
        if x == "all" {
            for i in p.ledger.list_agents()? {
                if i.role != Role::Lead && i.status != "gone" && !who.iter().any(|w| w.id == i.id) {
                    who.push(i);
                }
            }
            continue;
        }
        let i = p
            .ledger
            .get_agent(x)
            .with_context(|| format!("no agent {x:?}"))?;
        if i.role == Role::Lead {
            bail!("{} is the lead: it stays in the main tab", i.name);
        }
        if !who.iter().any(|w| w.id == i.id) {
            who.push(i);
        }
    }
    if who.is_empty() {
        bail!("no agents to place");
    }
    // Where (pane): the tab, opened at run time when the file lacks it.
    let pane_tab = if to == Placement::Pane {
        let main = team
            .agents_tab()
            .map(|t| t.name.clone())
            .context("the team has no agents tab")?;
        let name = a.tab.clone().unwrap_or(main);
        if !crate::team::valid_name(&name) || name == agentcmd::HIDDEN_TAB {
            bail!("--tab {name:?}: use lowercase letters, digits and '-'");
        }
        match file.tabs.iter().find(|t| t.name == name) {
            Some(t) if t.kind != TabKind::Agents => bail!("tab {name:?} is not an agents tab"),
            Some(t) => {
                if let Some(l) = layout {
                    let _ = p.ledger.set_meta(
                        &format!("{}{name}", crate::relayout::LIVE_LAYOUT_META),
                        &format!("{l} {}", t.board),
                    );
                }
            }
            None => {
                let mut extra = runtime_tabs(p);
                match extra.iter_mut().find(|t| t.name == name) {
                    Some(t) => {
                        if let Some(l) = layout {
                            t.layout = l;
                        }
                    }
                    None => extra.push(synthetic(&name, layout.unwrap_or(Preset::Grid))),
                }
                save_runtime_tabs(p, &extra)?;
            }
        }
        Some(name)
    } else {
        None
    };
    for i in &who {
        set_agent_override(p, &i.id, to)?;
        if let Some(t) = &pane_tab {
            p.ledger.set_home_tab(&i.id, t)?;
        }
    }
    let _ = p.ledger.emit(
        "agent.placed",
        None,
        None,
        json!({"agents": who.iter().map(|i| &i.name).collect::<Vec<_>>(),
               "to": to.as_str(), "tab": pane_tab, "layout": layout.map(|l| l.to_string())}),
    );
    let moved = match agentcmd::running(p) {
        Ok(r) => apply(p, &r, json)?,
        Err(_) => vec![],
    };
    let saved = if a.save {
        Some(save_placement(p, &who, to, pane_tab.as_deref(), layout)?)
    } else {
        None
    };
    let names: Vec<&str> = who.iter().map(|i| i.name.as_str()).collect();
    if json {
        print_json(&json!({"agents": names, "to": to.as_str(), "tab": pane_tab,
            "moved": moved, "saved": saved}));
    } else {
        let whr = match &pane_tab {
            Some(t) => format!("pane in tab {t}"),
            None => to.as_str().to_string(),
        };
        println!(
            "{} {} placed: {whr} ({} moved)",
            green("✔"),
            names.join(", "),
            moved.len()
        );
        if let Some(path) = &saved {
            println!("  saved to {path}");
        }
    }
    Ok(0)
}

/// Write `who`'s placement into the active team file (through the team
/// wizard's editor, so other keys and comments stay). An agent the file
/// does not list is added to it. Returns the file's path.
fn save_placement(
    p: &Project,
    who: &[AgentInfo],
    to: Placement,
    tab: Option<&str>,
    layout: Option<Preset>,
) -> anyhow::Result<String> {
    let path = Team::active_path(&p.root).unwrap_or_else(|| crate::team::path(&p.root));
    let target = crate::wizard::Target::at(&path);
    let l = crate::wizard::load(&target)?;
    if let Some(e) = &l.broken {
        bail!("{} does not parse: {e}", path.display());
    }
    let mut t = l.team.clone();
    if let Some(name) = tab {
        match t.tabs.iter_mut().find(|x| x.name == name) {
            Some(x) => {
                if let Some(l) = layout {
                    x.layout = l;
                }
            }
            None => {
                let at = t
                    .tabs
                    .iter()
                    .rposition(|x| x.kind == TabKind::Agents)
                    .map_or(t.tabs.len(), |i| i + 1);
                t.tabs.insert(
                    at,
                    TabSpec {
                        name: name.to_string(),
                        layout: layout.unwrap_or(Preset::Grid),
                        board: Board::None,
                        kind: TabKind::Agents,
                        synthetic: false,
                    },
                );
            }
        }
    }
    let main = t
        .agents_tab()
        .map(|x| x.name.clone())
        .context("the team has no agents tab")?;
    for i in who {
        let home = tab.unwrap_or(&main).to_string();
        let pl = (to != t.placement).then_some(to);
        match t
            .agents
            .iter_mut()
            .find(|s| s.name == i.name || i.aliases.iter().any(|a| a == &s.name))
        {
            Some(s) => {
                s.placement = pl;
                if to == Placement::Pane {
                    s.tab = home;
                }
            }
            None => {
                let m = p.ledger.agent_model(&i.id)?;
                t.agents.push(AgentSpec {
                    name: i.name.clone(),
                    role: i.role.as_str().into(),
                    harness: i.kind.clone(),
                    tab: home,
                    model: m.model,
                    effort: m.effort,
                    profile: m.profile,
                    focus: m.focus,
                    placement: pl,
                });
            }
        }
    }
    t.max_agents = t.max_agents.max(t.agents.len());
    let plan = crate::wizard::plan_team(&path, &l, &t)?;
    if plan.changed() {
        plan.write()?;
    }
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests;
