//! `jonggrang layout reset [--dry-run]`: put the running team's workspace
//! back to what `jonggrang.yaml` and `up` build.
//!
//! In order: compact mode off ([`crate::compact::turn_off`]), a hidden board
//! shown ([`super::board::show`]), each tab's
//! running layout override dropped (its preset from the file again), every
//! hidden agent shown, the user's own panes that sit in a team tab gathered
//! into one [`EXTRA_TAB`], the board and the viewer tabs (files, git) the
//! file asks for reopened, every agent moved to the tab its placement gives
//! it ([`super::apply`]), every agents tab laid out and the tabs sorted.
//!
//! It never stops an agent, never closes a pane and never touches tasks or
//! leases. A pane that is no agent, no board and no viewer is the user's:
//! it stays where it is unless its tab is one jonggrang lays out.
//!
//! [`survey`] reads the workspace, [`plan`] (pure) says what would change;
//! `--dry-run` prints that plan and changes nothing.
use crate::agentcmd::{self, Running};
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use crate::team::{TabKind, Team};
use anyhow::Context;
use jg_proto::Ledger;
use jg_runtime::layout::Board;
use serde::Serialize;
use serde_json::{json, Value};

/// The tab the user's own panes are gathered into.
pub(crate) const EXTRA_TAB: &str = "extra";

/// A live pane of the team workspace.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LivePane {
    pub id: String,
    /// Label of the tab it is in.
    pub tab: String,
    pub label: Option<String>,
    pub title: Option<String>,
}

/// A registered agent (not gone) with a pane in the workspace.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveAgent {
    pub name: String,
    pub pane: String,
    /// The tab its placement gives it.
    pub home: Option<String>,
    pub hidden: bool,
}

/// What [`plan`] looks at.
#[derive(Debug, Clone, Default)]
pub(crate) struct Survey {
    /// Tab labels, in order.
    pub tabs: Vec<String>,
    pub panes: Vec<LivePane>,
    pub agents: Vec<LiveAgent>,
    /// The live board pane, if any.
    pub board: Option<String>,
    /// Viewer panes outside the team file's viewer tabs ([`viewer_panes`]).
    pub viewers: Vec<String>,
    pub compact: bool,
    /// Team tabs with a running layout override (`layout <tab> <preset>`).
    pub overrides: Vec<String>,
}

/// An agent going back to its tab.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Move {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// One of the user's own panes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct UserPane {
    pub pane: String,
    /// Its label or title, else "shell".
    pub name: String,
    /// The tab it is in now.
    pub tab: String,
}

/// What `layout reset` changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(crate) struct Plan {
    pub compact_off: bool,
    /// Tabs reopened: `board`, `files`, `git`.
    pub reopen: Vec<String>,
    /// Hidden agents shown again.
    pub show: Vec<String>,
    pub moves: Vec<Move>,
    /// Tabs whose preset comes back from the file: (tab, preset).
    pub layouts: Vec<(String, String)>,
    /// User panes moved out of team tabs into [`EXTRA_TAB`].
    pub gather: Vec<UserPane>,
    /// User panes left where they are.
    pub keep: Vec<UserPane>,
}

impl Plan {
    /// Whether anything changes (kept panes change nothing).
    pub fn changes(&self) -> bool {
        self.compact_off
            || !self.reopen.is_empty()
            || !self.show.is_empty()
            || !self.moves.is_empty()
            || !self.layouts.is_empty()
            || !self.gather.is_empty()
    }

    /// One line per kind of change, as the CLI and the menu show it.
    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.compact_off {
            v.push("Compact: off".to_string());
        }
        let list = |items: Vec<String>| items.join(", ");
        if !self.reopen.is_empty() {
            v.push(format!("Reopen: {}", self.reopen.join(", ")));
        }
        if !self.show.is_empty() {
            v.push(format!("Show: {}", self.show.join(", ")));
        }
        if !self.moves.is_empty() {
            v.push(format!(
                "Move: {}",
                list(
                    self.moves
                        .iter()
                        .map(|m| format!("{} {} → {}", m.name, m.from, m.to))
                        .collect()
                )
            ));
        }
        if !self.layouts.is_empty() {
            v.push(format!(
                "Layout: {}",
                list(
                    self.layouts
                        .iter()
                        .map(|(t, p)| format!("{t} {p}"))
                        .collect()
                )
            ));
        }
        if !self.gather.is_empty() {
            v.push(format!(
                "Gather: {} → tab {EXTRA_TAB}",
                list(
                    self.gather
                        .iter()
                        .map(|u| format!("{} ({})", u.name, u.tab))
                        .collect()
                )
            ));
        }
        if !self.keep.is_empty() {
            v.push(format!(
                "Keep: {}",
                list(
                    self.keep
                        .iter()
                        .map(|u| format!("{} in {}", u.name, u.tab))
                        .collect()
                )
            ));
        }
        if !self.changes() {
            v.insert(
                0,
                "Nothing to change: the workspace matches jonggrang.yaml".to_string(),
            );
        }
        v
    }
}

/// The tab of `team` that holds the board: a `kind: board` tab, else the
/// agents tab that places it.
fn board_tab(team: &Team) -> Option<String> {
    team.tabs
        .iter()
        .find(|t| t.kind == TabKind::Board)
        .or_else(|| {
            team.tabs
                .iter()
                .find(|t| t.kind == TabKind::Agents && t.board != Board::None)
        })
        .map(|t| t.name.clone())
}

/// Tabs jonggrang lays out: a user pane in one of them is gathered.
fn team_tabs(team: &Team) -> Vec<String> {
    let mut v: Vec<String> = team
        .tabs
        .iter()
        .filter(|t| matches!(t.kind, TabKind::Agents | TabKind::Board))
        .map(|t| t.name.clone())
        .collect();
    v.push(crate::orchestrate::RELAYOUT_TAB.to_string());
    v.push(agentcmd::HIDDEN_TAB.to_string());
    v
}

/// The viewer tab labels of `team`'s `files` / `changes` / `git` tabs.
fn viewer_tabs(team: &Team) -> Vec<(TabKind, String)> {
    team.tabs
        .iter()
        .filter_map(|t| match t.kind {
            TabKind::Files => Some((
                TabKind::Files,
                crate::files::view_label(None, crate::files::View::Files),
            )),
            TabKind::Git => Some((
                TabKind::Git,
                crate::files::view_label(None, crate::files::View::Git),
            )),
            TabKind::Changes => Some((
                TabKind::Changes,
                crate::files::view_label(None, crate::files::View::Changes),
            )),
            TabKind::Issues => Some((
                TabKind::Issues,
                crate::files::view_label(None, crate::files::View::Issues),
            )),
            _ => None,
        })
        .collect()
}

/// What `layout reset` would change in `s` for `team` (the live team:
/// the file plus its placement tabs).
pub(crate) fn plan(team: &Team, s: &Survey) -> Plan {
    let mut p = Plan {
        compact_off: s.compact,
        ..Plan::default()
    };
    if s.board.is_none() && board_tab(team).is_some() {
        p.reopen.push("board".into());
    }
    let viewers = viewer_tabs(team);
    for (_, label) in &viewers {
        if !s.tabs.contains(label) && !p.reopen.contains(label) {
            p.reopen.push(label.clone());
        }
    }
    for a in &s.agents {
        if a.hidden {
            p.show.push(a.name.clone());
            continue;
        }
        let Some(home) = &a.home else { continue };
        let Some(now) = s.panes.iter().find(|x| x.id == a.pane) else {
            continue;
        };
        if &now.tab != home {
            p.moves.push(Move {
                name: a.name.clone(),
                from: now.tab.clone(),
                to: home.clone(),
            });
        }
    }
    for t in &s.overrides {
        if let Some(spec) = team.tabs.iter().find(|x| &x.name == t) {
            p.layouts.push((t.clone(), spec.layout.to_string()));
        }
    }
    let ours = team_tabs(team);
    let is_agent = |id: &str| s.agents.iter().any(|a| a.pane == id);
    for x in &s.panes {
        let jonggrang = is_agent(&x.id)
            || s.board.as_deref() == Some(x.id.as_str())
            || viewers.iter().any(|(_, l)| *l == x.tab)
            || s.viewers.contains(&x.id);
        if jonggrang {
            continue;
        }
        let u = UserPane {
            pane: x.id.clone(),
            name: x
                .label
                .clone()
                .or_else(|| x.title.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| format!("shell {}", x.id)),
            tab: x.tab.clone(),
        };
        if ours.contains(&x.tab) {
            p.gather.push(u);
        } else {
            p.keep.push(u);
        }
    }
    p
}

/// Every pane of a `pane.list` result, with its tab's label.
fn live_panes(listed: &Value, labels: &std::collections::HashMap<String, String>) -> Vec<LivePane> {
    listed["panes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let tab_id = p["tab_id"].as_str()?;
            Some(LivePane {
                id: p["pane_id"].as_str()?.to_string(),
                tab: labels.get(tab_id).cloned().unwrap_or_default(),
                label: p["label"].as_str().map(str::to_string),
                title: p
                    .get("title")
                    .or_else(|| p.get("terminal_title"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect()
}

/// Panes jonggrang started a viewer in that the team file may not list
/// (`tab new`, `jonggrang changes`, a team file changed since `up`): a
/// recorded launch (`launched`), or the first pane, in list order, of a tab
/// named like a viewer tab (files, git, changes, issues). A shell split off
/// a viewer later is not its tab's first pane, so it stays the user's.
pub(crate) fn viewer_panes(panes: &[LivePane], launched: impl Fn(&str) -> bool) -> Vec<String> {
    use crate::files::{CHANGES_TAB, FILES_TAB, GIT_TAB, ISSUES_TAB};
    let viewer_tab = |t: &str| matches!(t, FILES_TAB | GIT_TAB | CHANGES_TAB | ISSUES_TAB);
    panes
        .iter()
        .enumerate()
        .filter(|(i, x)| {
            launched(&x.id) || (viewer_tab(&x.tab) && !panes[..*i].iter().any(|y| y.tab == x.tab))
        })
        .map(|(_, x)| x.id.clone())
        .collect()
}

fn live_key(tab: &str) -> String {
    format!("{}{tab}", crate::relayout::LIVE_LAYOUT_META)
}

/// Read the running team's workspace for [`plan`].
pub(crate) fn survey(p: &Project, r: &Running, team: &Team) -> anyhow::Result<Survey> {
    let tabs = agentcmd::all_tabs(r)?;
    let labels: std::collections::HashMap<String, String> = tabs
        .iter()
        .map(|t| (t.tab_id.clone(), t.label.clone()))
        .collect();
    let listed = r.h.call("pane.list", json!({ "workspace_id": r.ws }))?;
    let panes = live_panes(&listed, &labels);
    let mut agents = Vec::new();
    for info in p.ledger.list_agents()? {
        if info.status == "gone" {
            continue;
        }
        let Some(pane) = info
            .pane_id
            .clone()
            .filter(|x| panes.iter().any(|y| &y.id == x))
        else {
            continue;
        };
        agents.push(LiveAgent {
            home: agentcmd::home_tab(p, team, &info),
            hidden: p.ledger.hidden_origin(&info.id)?.is_some(),
            name: info.name,
            pane,
        });
    }
    let recorded = crate::link::board_pane(&p.root).filter(|b| panes.iter().any(|x| &x.id == b));
    let board = recorded.or_else(|| {
        panes
            .iter()
            .find(|x| {
                !agents.iter().any(|a| a.pane == x.id)
                    && (x.label.as_deref() == Some(crate::engine::BOARD_TITLE)
                        || x.title.as_deref() == Some(crate::engine::BOARD_TITLE))
            })
            .map(|x| x.id.clone())
    });
    // `pane.launch:<pane>`: the key `agent restart --pane` reads.
    let viewers = viewer_panes(&panes, |id| {
        matches!(p.ledger.get_meta(&format!("pane.launch:{id}")), Ok(Some(_)))
    })
    .into_iter()
    .filter(|id| !agents.iter().any(|a| &a.pane == id) && board.as_ref() != Some(id))
    .collect();
    let mut overrides = Vec::new();
    for t in &team.tabs {
        if p.ledger.get_meta(&live_key(&t.name))?.is_some() {
            overrides.push(t.name.clone());
        }
    }
    Ok(Survey {
        tabs: tabs.into_iter().map(|t| t.label).collect(),
        panes,
        agents,
        board,
        viewers,
        compact: crate::compact::is_on(p),
        overrides,
    })
}

/// Open a board pane where the file puts it and record it in runtime.json.
fn reopen_board(p: &Project, r: &Running, team: &Team) -> anyhow::Result<()> {
    let tab = board_tab(team).context("the team file places no board")?;
    let runtime: Value = std::fs::read_to_string(crate::link::runtime_file(&p.root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    let spec = crate::orchestrate::board_spec(p, runtime["session"].as_str(), r.h.socket_path());
    // A `kind: board` tab is the board alone; otherwise the pane opens in a
    // tab of its own and the relayout of its agents tab pulls it in.
    let kind_board = team
        .tabs
        .iter()
        .any(|t| t.name == tab && t.kind == TabKind::Board);
    let label = if kind_board {
        tab.as_str()
    } else {
        crate::engine::BOARD_TITLE
    };
    let (_, pane) = crate::orchestrate::tab_with_env(&r.h, &r.ws, label, &spec)?;
    let mut runtime = runtime;
    runtime["board_pane"] = json!(pane);
    std::fs::write(
        crate::link::runtime_file(&p.root),
        serde_json::to_string_pretty(&runtime)?,
    )?;
    let exe = crate::files::self_exe().display().to_string();
    r.h.run_in_pane(
        &pane,
        &format!("exec {} board", crate::orchestrate::sh_quote(&exe)),
    )?;
    let _ = r.h.set_title(&pane, crate::engine::BOARD_TITLE);
    Ok(())
}

/// Move the user's panes of `plan.gather` into [`EXTRA_TAB`].
fn gather(r: &Running, plan: &Plan) -> anyhow::Result<()> {
    for u in &plan.gather {
        match agentcmd::open_tab(r, EXTRA_TAB)? {
            Some(open) => agentcmd::move_beside(r, &u.pane, &open, EXTRA_TAB)?,
            None => {
                r.h.new_tab(&u.pane, Some(&r.ws), Some(EXTRA_TAB))
                    .with_context(|| format!("open tab {EXTRA_TAB}"))?;
            }
        }
    }
    Ok(())
}

/// Carry out `layout reset`. Errors of single steps are collected: the
/// rest still runs.
fn reset(p: &Project, r: &Running, plan: &Plan) -> anyhow::Result<Vec<String>> {
    let mut errors = Vec::new();
    let mut note = |what: &str, e: anyhow::Error| errors.push(format!("{what}: {e:#}"));
    if plan.compact_off {
        match crate::compact::turn_off(p, true) {
            Ok(Some(o)) => {
                for e in o.errors {
                    note("compact off", anyhow::anyhow!(e));
                }
            }
            Ok(None) => {}
            Err(e) => note("compact off", e),
        }
    }
    // A hidden board comes back first (it restores its tab's layout).
    if super::board::hidden(p).is_some() {
        if let Err(e) = super::board::show(p, true) {
            note("show board", e);
        }
    }
    let team = super::live_team(p)?;
    for t in &team.tabs {
        let _ = p.ledger.take_meta(&live_key(&t.name));
    }
    for info in p.ledger.list_agents()? {
        if info.status == "gone" || p.ledger.hidden_origin(&info.id)?.is_none() {
            continue;
        }
        if let Err(e) = agentcmd::show_one(p, r, &team, &info) {
            note(&format!("show {}", info.name), e);
        }
    }
    if let Err(e) = gather(r, plan) {
        note("gather", e);
    }
    if plan.reopen.iter().any(|t| t == "board") {
        if let Err(e) = reopen_board(p, r, &team) {
            note("board", e);
        }
    }
    for (kind, label) in viewer_tabs(&team) {
        if !plan.reopen.contains(&label) {
            continue;
        }
        let view = match kind {
            TabKind::Git => crate::files::View::Git,
            TabKind::Changes => crate::files::View::Changes,
            TabKind::Issues => crate::files::View::Issues,
            _ => crate::files::View::Files,
        };
        let exe = crate::files::self_exe();
        if let Err(e) =
            crate::files::open_view_tab(&r.h, &r.ws, &p.root, &exe, None, view, &p.root, false)
        {
            note(&label, e);
        }
    }
    if let Err(e) = super::apply(p, r, true) {
        note("placement", e);
    }
    let team = super::live_team(p)?;
    for t in team.tabs.iter().filter(|t| t.kind == TabKind::Agents) {
        agentcmd::relayout(r, p, &team, t, true);
    }
    if let Err(e) = super::sort_tabs(r, &team) {
        note("tab order", e);
    }
    let _ = p
        .ledger
        .emit("layout.reset", None, None, json!({"plan": plan}));
    Ok(errors)
}

/// `jonggrang layout reset [--dry-run]`.
pub fn run(p: &Project, dry_run: bool, json: bool) -> anyhow::Result<i32> {
    let r = agentcmd::running(p)?;
    let team = super::live_team(p)?;
    let plan = plan(&team, &survey(p, &r, &team)?);
    let lines = plan.lines();
    let errors = if dry_run || !plan.changes() {
        Vec::new()
    } else {
        reset(p, &r, &plan)?
    };
    if json {
        print_json(
            &json!({"dry_run": dry_run, "changes": plan.changes(), "plan": plan,
            "lines": lines, "errors": errors}),
        );
        return Ok(0);
    }
    if dry_run {
        println!("{} layout reset would change:", bold("plan"));
    } else if plan.changes() {
        println!("{} layout reset", green("✔"));
    }
    for l in &lines {
        println!("  {l}");
    }
    for e in &errors {
        eprintln!("  {} {e}", yellow("!"));
    }
    Ok(0)
}
