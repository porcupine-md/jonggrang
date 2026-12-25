//! `jonggrang team apply`: make the running team match the team file.
//!
//! The file is the one the running team uses ([`Team::active_path`]: what
//! `up` recorded, else the project's `jonggrang.yaml`, else the global
//! one). Each agent of the file is matched with the ledger agent of the same
//! name:
//!
//! - **Restart**: its harness, model, effort, role or review focus changed.
//!   It is stopped and started again with the new spec (same id and name).
//!   Its task and leases stay its own; the new process gets the kickoff.
//! - **Later (busy)**: the same, but it holds a task or is working. The
//!   change is queued and the board applies it when the agent is idle
//!   ([`crate::restale`]), unless `--now`.
//! - **Add**: in the file but not running (never started, or gone).
//! - **Stop**: running but no longer in the file. Workers added at runtime
//!   (autoscale, `agent add`, the lead's tools) are kept while the team stays
//!   within `max_agents` (**Keep**).
//! - **Lead**: a changed lead is never restarted (it may be the caller);
//!   the plan says so.
//! - **Move**: placement is applied last (`layout apply`).
//!
//! [`plan`] is pure; [`run`] reads the ledger and candi and applies it.
use crate::agentcmd;
use crate::project::Project;
use crate::style::*;
use crate::team::Team;
use jg_core::AgentModel;
use jg_proto::{AgentInfo, Ledger, Role, DEFAULT_LANE};
use serde::Serialize;
use serde_json::json;

/// `meta` key: a change the board applies when the agent is idle.
pub fn pending_key(id: &str) -> String {
    format!("team.apply.pending.{id}")
}

/// `meta` prefix of [`pending_key`].
pub const PENDING_PREFIX: &str = "team.apply.pending.";

#[derive(clap::Args, Debug, Default)]
pub struct ApplyArgs {
    /// Print the plan and change nothing (`--json`: structured, with `lines`).
    #[arg(long)]
    pub dry_run: bool,
    /// Also restart busy agents now: they lose their current context (their
    /// task and leases stay theirs; they get the kickoff again).
    #[arg(long)]
    pub now: bool,
    /// Apply only this agent's change (the board uses it for a deferred one).
    #[arg(long, hide = true, value_name = "AGENT")]
    pub only: Option<String>,
}

/// One agent as the file asks for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub name: String,
    pub role: Role,
    pub kind: String,
    pub model: AgentModel,
}

/// One agent of the ledger.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub kind: String,
    pub model: AgentModel,
    /// Holds a task or is working.
    pub busy: bool,
    pub gone: bool,
    /// Added at runtime (`agent add`: autoscale, the lead, the board).
    pub added: bool,
}

/// One line of the plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// A `later` entry that stops the agent (it left the file) instead of
    /// restarting it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
}

/// What `team apply` does.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub restart: Vec<Change>,
    pub add: Vec<Change>,
    pub stop: Vec<Change>,
    /// Busy agents: applied when idle (or now with `--now`).
    pub later: Vec<Change>,
    pub keep: Vec<Change>,
    /// A changed lead: never restarted.
    pub lead: Vec<Change>,
    /// Agents not in their placement's tab.
    pub moves: Vec<Change>,
}

impl Plan {
    /// Whether applying it changes anything now or later.
    pub fn changes(&self) -> bool {
        !(self.restart.is_empty()
            && self.add.is_empty()
            && self.stop.is_empty()
            && self.later.is_empty()
            && self.moves.is_empty())
    }

    /// The plan as text lines (the menu's confirmation shows them).
    pub fn lines(&self) -> Vec<String> {
        let arrow = |c: &Change| match (&c.from, &c.to) {
            (Some(f), Some(t)) => format!("{} {f} → {t}", c.name),
            (None, Some(t)) => format!("{} ({t})", c.name),
            _ => c.name.clone(),
        };
        let mut out = Vec::new();
        for c in &self.restart {
            out.push(format!("Restart: {}", arrow(c)));
        }
        for c in &self.add {
            out.push(format!("Add: {}", arrow(c)));
        }
        for c in &self.stop {
            out.push(format!("Stop: {}", c.name));
        }
        for c in &self.later {
            if c.stop {
                out.push(format!("Later (busy): {} → stop", c.name));
            } else {
                out.push(format!("Later (busy): {}", arrow(c)));
            }
        }
        for c in &self.moves {
            out.push(format!("Move: {}", arrow(c)));
        }
        for c in &self.keep {
            out.push(format!(
                "Keep: {}{}",
                c.name,
                c.why
                    .as_deref()
                    .map(|w| format!(" ({w})"))
                    .unwrap_or_default()
            ));
        }
        for c in &self.lead {
            out.push(format!(
                "Lead: {} (not restarted: restart it yourself)",
                arrow(c)
            ));
        }
        if out.is_empty() {
            out.push("Nothing to change: the running team matches the team file".into());
        }
        out
    }
}

/// `claude:opus@high`, `pi`, `claude [security]`.
pub fn spec_label(kind: &str, m: &AgentModel) -> String {
    let mut s = kind.to_string();
    if let Some(model) = m.model.as_deref().filter(|x| !x.is_empty()) {
        s.push(':');
        s.push_str(model);
    }
    if let Some(e) = m.effort.as_deref().filter(|x| !x.is_empty()) {
        s.push('@');
        s.push_str(e);
    }
    if let Some(f) = m.focus.as_deref().filter(|f| *f != DEFAULT_LANE) {
        s.push_str(&format!(" [{f}]"));
    }
    s
}

fn label(role: Role, kind: &str, m: &AgentModel, other_role: Role) -> String {
    let base = spec_label(kind, m);
    if role == other_role {
        base
    } else {
        format!("{} {base}", role.as_str())
    }
}

/// The review lane, `code` when unset (only reviewers have one).
fn lane(role: Role, m: &AgentModel) -> Option<String> {
    (role == Role::Reviewer).then(|| {
        m.focus
            .clone()
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| DEFAULT_LANE.into())
    })
}

fn opt(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|x| !x.is_empty())
}

/// Whether `l` already runs what `w` asks for.
fn same(w: &Want, l: &Live) -> bool {
    w.kind == l.kind
        && w.role == l.role
        && opt(&w.model.model) == opt(&l.model.model)
        && opt(&w.model.effort) == opt(&l.model.effort)
        && lane(w.role, &w.model) == lane(l.role, &l.model)
}

/// The plan, pure. `now`: busy agents are restarted too.
pub fn plan(wants: &[Want], lives: &[Live], max_agents: usize, now: bool) -> Plan {
    let mut p = Plan::default();
    for w in wants {
        let to = label(w.role, &w.kind, &w.model, w.role);
        match lives.iter().find(|l| l.name == w.name) {
            Some(l) if !l.gone => {
                if same(w, l) {
                    continue;
                }
                let c = Change {
                    name: w.name.clone(),
                    id: Some(l.id.clone()),
                    from: Some(label(l.role, &l.kind, &l.model, w.role)),
                    to: Some(label(w.role, &w.kind, &w.model, l.role)),
                    why: None,
                    stop: false,
                };
                if l.role == Role::Lead || w.role == Role::Lead {
                    p.lead.push(c);
                } else if l.busy && !now {
                    p.later.push(c);
                } else {
                    p.restart.push(c);
                }
            }
            gone => p.add.push(Change {
                name: w.name.clone(),
                id: gone.map(|l| l.id.clone()),
                from: None,
                to: Some(to),
                why: None,
                stop: false,
            }),
        }
    }
    let mut count = wants.len();
    let mut extra: Vec<&Live> = lives
        .iter()
        .filter(|l| !l.gone && !wants.iter().any(|w| w.name == l.name))
        .collect();
    extra.sort_by(|a, b| a.name.cmp(&b.name));
    for l in extra {
        let c = |why: Option<String>| Change {
            name: l.name.clone(),
            id: Some(l.id.clone()),
            from: None,
            to: None,
            why,
            stop: false,
        };
        if l.role == Role::Lead {
            p.keep
                .push(c(Some("the lead; not in the team file".into())));
        } else if l.role == Role::Worker && l.added && count < max_agents {
            count += 1;
            p.keep.push(c(Some(format!(
                "extra worker added at runtime, within max_agents {max_agents}"
            ))));
        } else if l.busy && !now {
            // Not interrupted: stopped by the board once it is idle.
            p.later.push(Change {
                stop: true,
                ..c(Some("no longer in the team file".into()))
            });
        } else {
            p.stop.push(c(None));
        }
    }
    p
}

/// The file's agents as [`Want`]s.
pub fn wants_of(team: &Team) -> Vec<Want> {
    team.agents
        .iter()
        .map(|a| {
            let mut model = a.model();
            // `code` is the default lane: the ledger leaves it unset.
            if model.focus.as_deref() == Some(DEFAULT_LANE) {
                model.focus = None;
            }
            Want {
                name: a.name.clone(),
                role: a.role(),
                kind: a.harness.clone(),
                model,
            }
        })
        .collect()
}

/// The ledger's agents as [`Live`]s.
pub fn lives_of(p: &Project) -> anyhow::Result<Vec<Live>> {
    let added: std::collections::HashSet<String> = p
        .ledger
        .events_since(0)?
        .into_iter()
        .filter(|e| e.kind == "agent.added")
        .filter_map(|e| e.agent)
        .collect();
    let mut out = Vec::new();
    for a in p.ledger.list_agents()? {
        let busy = p.ledger.current_task(&a.id)?.is_some() || a.status == "working";
        out.push(Live {
            model: p.ledger.agent_model(&a.id)?,
            busy,
            gone: a.status == "gone" || a.pane_id.is_none(),
            added: added.contains(&a.id),
            id: a.id,
            name: a.name,
            role: a.role,
            kind: a.kind,
        });
    }
    Ok(out)
}

/// Agents of the running team whose pane is not in their home tab.
fn misplaced(p: &Project, r: &agentcmd::Running, team: &Team) -> anyhow::Result<Vec<Change>> {
    let tabs = agentcmd::all_tabs(r)?;
    let panes = agentcmd::panes_in(r, &r.ws)?;
    let mut out = Vec::new();
    for info in p.ledger.list_agents()? {
        if info.status == "gone" || p.ledger.hidden_origin(&info.id)?.is_some() {
            continue;
        }
        let Some(tid) = info.pane_id.as_ref().and_then(|x| panes.get(x)) else {
            continue;
        };
        let Some(home) = agentcmd::home_tab(p, team, &info) else {
            continue;
        };
        let now = tabs
            .iter()
            .find(|t| &t.tab_id == tid)
            .map(|t| t.label.clone())
            .unwrap_or_default();
        if now != home {
            out.push(Change {
                name: info.name.clone(),
                id: Some(info.id.clone()),
                from: Some(format!("tab {now}")),
                to: Some(format!("tab {home}")),
                why: None,
                stop: false,
            });
        }
    }
    Ok(out)
}

/// Keep only `name`'s restart/add/stop/later (for `--only`: the board
/// applies a deferred change, a restart or a stop, once its agent is idle).
fn only(mut plan: Plan, name: &str) -> Plan {
    let keep = |v: &mut Vec<Change>| v.retain(|c| c.name == name || c.id.as_deref() == Some(name));
    keep(&mut plan.restart);
    keep(&mut plan.add);
    keep(&mut plan.stop);
    keep(&mut plan.later);
    plan.keep.clear();
    plan.lead.clear();
    plan.moves.clear();
    plan
}

fn print_plan(plan: &Plan, json_out: bool, applied: bool) {
    if json_out {
        crate::task::print_json(&json!({
            "lines": plan.lines(),
            "changes": plan.changes(),
            "applied": applied,
            "restart": plan.restart,
            "add": plan.add,
            "stop": plan.stop,
            "later": plan.later,
            "keep": plan.keep,
            "lead": plan.lead,
            "moves": plan.moves,
        }));
    } else {
        for l in plan.lines() {
            println!("  {l}");
        }
    }
}

/// Restart (or start again) `info` with `w`'s spec: close its pane, record
/// the new harness, role and model, and relaunch it with the same id and
/// name. Its task stays its own.
fn respawn(
    p: &Project,
    r: &agentcmd::Running,
    info: &AgentInfo,
    w: &Want,
    json_out: bool,
) -> anyhow::Result<()> {
    if let Some(pane) = info.pane_id.as_deref() {
        let _ = r.h.close_pane(pane);
    }
    let updated = AgentInfo {
        pane_id: None,
        status: "gone".into(),
        kind: w.kind.clone(),
        role: w.role,
        ..info.clone()
    };
    p.ledger.register_agent(updated.clone())?;
    p.ledger.set_agent_model(&info.id, &w.model)?;
    let team = crate::placement::live_team(p)?;
    agentcmd::relaunch(p, r, &team, &updated, json_out)?;
    Ok(())
}

/// Start an agent of the file that never ran.
fn add_new(
    p: &Project,
    r: &agentcmd::Running,
    file: &Team,
    w: &Want,
    json_out: bool,
) -> anyhow::Result<()> {
    let spec = file
        .agents
        .iter()
        .find(|a| a.name == w.name)
        .expect("wants come from the file");
    let mut team = crate::placement::augment(p, file);
    let pl = spec.placement.unwrap_or(file.placement);
    let others = crate::placement::placed_agents(p, file);
    let tab = match crate::placement::ensure_tab(&mut team, &others, pl, &w.name, w.role) {
        Some(t) => t,
        None => match agentcmd::team_tab_by_name(&team, &spec.tab) {
            Some(t) => t,
            None => agentcmd::team_tab(&team, None)?.clone(),
        },
    };
    let mut m = crate::orchestrate::Member {
        id: String::new(),
        name: w.name.clone(),
        role: w.role,
        kind: w.kind.clone(),
        tab: tab.name.clone(),
        model: w.model.clone(),
    };
    crate::orchestrate::assign_ids(p, std::slice::from_mut(&mut m))?;
    let kickoff = crate::orchestrate::kickoff_text(&m);
    let (pane, _) = agentcmd::launch(p, r, &team, &tab, &m, &kickoff)?;
    crate::compact::hide_new(p, r, &team, &m.id);
    // Not `agent.added`: that marks a runtime extra (see `lives_of`).
    let _ = p.ledger.emit(
        "agent.applied",
        None,
        Some(&m.id),
        json!({"name": m.name, "role": m.role.as_str(), "harness": m.kind, "tab": tab.name,
               "pane": pane}),
    );
    agentcmd::relayout(r, p, &team, &tab, json_out);
    crate::placement::sort_tabs_or_warn(r, &team, json_out);
    agentcmd::announce(
        p,
        &format!(
            "{} joined as {} ({})",
            m.name,
            m.role.as_str(),
            spec_label(&m.kind, &m.model)
        ),
    );
    Ok(())
}

/// `jonggrang team apply [--dry-run] [--now]`.
pub fn run(p: &Project, a: ApplyArgs, json_out: bool) -> anyhow::Result<i32> {
    let file = Team::load_or_default(&p.root)?;
    let wants = wants_of(&file);
    let lives = lives_of(p)?;
    let mut plan = plan(&wants, &lives, file.max_agents, a.now);
    let r = agentcmd::running(p);
    if let Ok(r) = &r {
        plan.moves = misplaced(p, r, &crate::placement::augment(p, &file)).unwrap_or_default();
    }
    if let Some(name) = a.only.as_deref() {
        plan = only(plan, name);
    }
    if a.dry_run || !plan.changes() {
        if !json_out && !a.dry_run {
            println!(
                "{} nothing to change: the running team matches the team file",
                green("✔")
            );
            for l in plan
                .lines()
                .iter()
                .filter(|l| l.starts_with("Keep") || l.starts_with("Lead"))
            {
                println!("  {l}");
            }
            return Ok(0);
        }
        print_plan(&plan, json_out, false);
        return Ok(0);
    }
    let r = r?;
    let mut failed = Vec::new();
    let want = |name: &str| wants.iter().find(|w| w.name == name).cloned();
    for c in &plan.restart {
        let (Some(w), Some(id)) = (want(&c.name), c.id.as_deref()) else {
            continue;
        };
        let info = p.ledger.get_agent(id)?;
        let _ = p.ledger.take_meta(&pending_key(id));
        if let Err(e) = respawn(p, &r, &info, &w, json_out) {
            failed.push(format!("restart {}: {e:#}", c.name));
        }
    }
    for c in &plan.add {
        let Some(w) = want(&c.name) else { continue };
        let res = match c.id.as_deref() {
            Some(id) => p
                .ledger
                .get_agent(id)
                .map_err(anyhow::Error::from)
                .and_then(|info| respawn(p, &r, &info, &w, json_out)),
            None => add_new(p, &r, &file, &w, json_out),
        };
        if let Err(e) = res {
            failed.push(format!("add {}: {e:#}", c.name));
        }
    }
    for c in &plan.stop {
        let Some(id) = c.id.as_deref() else { continue };
        let _ = p.ledger.take_meta(&pending_key(id));
        let res = p
            .ledger
            .get_agent(id)
            .map_err(anyhow::Error::from)
            .and_then(|info| agentcmd::stop_agent(p, &info, json_out).map(|_| ()));
        if let Err(e) = res {
            failed.push(format!("stop {}: {e:#}", c.name));
        }
    }
    for c in &plan.later {
        if let Some(id) = c.id.as_deref() {
            // The board re-plans with `--only` when it is idle: a restart or a stop.
            p.ledger
                .set_meta(&pending_key(id), if c.stop { "stop" } else { "restart" })?;
        }
    }
    if let Err(e) = crate::placement::apply(p, &r, json_out) {
        failed.push(format!("placement: {e:#}"));
    }
    let _ = p.ledger.emit(
        "team.applied",
        None,
        None,
        json!({"restart": plan.restart.len(), "add": plan.add.len(), "stop": plan.stop.len(),
               "later": plan.later.len(), "failed": failed}),
    );
    if json_out {
        print_plan(&plan, true, true);
    } else {
        println!("{} team applied:", green("✔"));
        print_plan(&plan, false, true);
        if !plan.later.is_empty() {
            println!(
                "  {} busy agents are restarted or stopped when they are idle (`team apply --now` does it now)",
                dim("·")
            );
        }
    }
    if failed.is_empty() {
        Ok(0)
    } else {
        for f in &failed {
            eprintln!("  {} {f}", yellow("!"));
        }
        Ok(1)
    }
}

#[cfg(test)]
mod tests;
