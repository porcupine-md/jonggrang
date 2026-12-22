//! `jonggrang layout <tab> [preset] [--board right|bottom|none] [--save]`.
//!
//! Rearranges the panes of a running tab into a preset without restarting
//! their processes: park every pane but the first, then move them back in
//! member order following [`jg_runtime::layout::plan`]. Pane ids stay the
//! same, so the ledger is not updated. Focus returns to the pane that had it.
use crate::link::candi_at;
use crate::project::Project;
use crate::team::{AgentSpec, TabSpec, Team};
use anyhow::{bail, Context};
use jg_proto::Ledger;
use jg_runtime::layout::{Board, Preset};
use serde_json::{json, Value};

/// Print `tab`'s preset (`preset` empty), or rearrange its panes into `preset`.
///
/// `board` is `right` | `bottom` | `none`, or `None` to keep the file's placement.
pub fn run_with(
    p: &Project,
    tab: &str,
    preset: &str,
    board: Option<&str>,
    save: bool,
    json_out: bool,
) -> anyhow::Result<i32> {
    let mut team = Team::load_or_default(&p.root)?;
    let idx = team
        .tabs
        .iter()
        .position(|t| t.name == tab)
        .with_context(|| format!("no tab {tab:?} in jonggrang.yaml"))?;
    if team.tabs[idx].kind != crate::team::TabKind::Agents {
        bail!("tab {tab:?} is not an agents tab");
    }
    let Some(preset) = Some(preset).filter(|s| !s.is_empty()) else {
        if save || board.is_some() {
            bail!("pass a preset to rearrange the tab (`jonggrang layout {tab} <preset>`)");
        }
        let t = &team.tabs[idx];
        if json_out {
            println!(
                "{}",
                json!({"tab": t.name, "layout": t.layout.to_string(), "board": t.board.to_string()})
            );
        } else {
            println!("{}", t.layout);
        }
        return Ok(0);
    };
    let layout: Preset = preset
        .parse()
        .map_err(|e: String| anyhow::anyhow!("unknown preset {preset:?}: {e}"))?;
    let board_place = match board {
        Some(b) => b
            .parse::<Board>()
            .map_err(|e: String| anyhow::anyhow!("unknown board placement {b:?}: {e}"))?,
        None => team.tabs[idx].board,
    };
    team.tabs[idx].layout = layout;
    team.tabs[idx].board = board_place;
    if board_place != Board::None {
        for (i, t) in team.tabs.iter_mut().enumerate() {
            if i != idx {
                t.board = Board::None;
            }
        }
    }
    if save {
        team.save(&p.root)?;
    } else if team.tabs.iter().filter(|t| t.board != Board::None).count() != 1 {
        // Live rearrange may drop the board; saving that would be invalid.
        // The running layout does not have to match a savable file.
    }

    let h = candi_at(&p.root)
        .context("candi is not running for this project: start the team with `jonggrang up`")?;
    let tabs = h.tab_list(None).context("tab.list")?;
    let live = tabs
        .iter()
        .find(|t| t.label == tab)
        .with_context(|| format!("no running tab labelled {tab:?}"))?;
    let listed = h
        .call("pane.list", json!({ "workspace_id": live.workspace_id }))
        .context("pane.list")?;
    let panes = panes_in_tab(&listed, &live.tab_id);
    let focused = panes.iter().find(|p| p.focused).map(|p| p.id.clone());
    let agents: Vec<&AgentSpec> = team.agents.iter().filter(|a| a.tab == tab).collect();
    let ledger = p.ledger.list_agents().unwrap_or_default();
    let hidden: std::collections::HashSet<String> = p
        .ledger
        .hidden_agents()
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut members = Vec::new();
    for a in &agents {
        if ledger.iter().any(|g| {
            hidden.contains(g.id.as_str()) && (g.name.as_str() == a.name || g.id.as_str() == a.name)
        }) {
            continue;
        }
        let pane = ledger
            .iter()
            .find(|g| g.name.as_str() == a.name || g.id.as_str() == a.name)
            .and_then(|g| g.pane_id.as_deref())
            .filter(|id| panes.iter().any(|p| p.id == *id))
            .map(str::to_string)
            .or_else(|| {
                panes.iter().find_map(|p| {
                    (p.label.as_deref() == Some(a.name.as_str())
                        || p.title.as_deref().is_some_and(|t| {
                            t == a.name
                                || t.starts_with(&format!("{} ", a.name))
                                || t.starts_with(&format!("{} ·", a.name))
                        }))
                    .then(|| p.id.clone())
                })
            })
            .with_context(|| format!("no pane in tab {tab:?} for agent {}", a.name))?;
        members.push(pane);
    }
    let member_set: std::collections::HashSet<&str> = members.iter().map(String::as_str).collect();
    let board_pane = board_pane_id(
        &panes,
        &member_set,
        crate::link::board_pane(&p.root).as_deref(),
    );
    if board_place == Board::None {
        if let Some(b) = board_pane.as_deref() {
            h.new_tab(b, Some(&live.workspace_id), Some("jonggrang-relayout"))
                .context("park the board pane")?;
        }
    }
    let spec = TabSpec {
        name: tab.to_string(),
        layout,
        board: board_place,
        kind: crate::team::TabKind::Agents,
    };
    crate::orchestrate::apply_tab_layout(
        &h,
        &live.workspace_id,
        &live.tab_id,
        &spec,
        &members,
        board_pane.as_deref().filter(|_| board_place != Board::None),
    )?;
    if let Some(id) = &focused {
        let _ = h.focus_pane(id);
    }
    if json_out {
        println!(
            "{}",
            json!({
                "tab": tab,
                "layout": layout.to_string(),
                "board": board_place.to_string(),
                "panes": members,
            })
        );
    } else {
        println!("{tab}: {layout} (board {board_place})");
    }
    Ok(0)
}

struct LivePane {
    id: String,
    label: Option<String>,
    title: Option<String>,
    focused: bool,
}

fn panes_in_tab(listed: &Value, tab_id: &str) -> Vec<LivePane> {
    listed
        .get("panes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| p.get("tab_id").and_then(Value::as_str) == Some(tab_id))
        .filter_map(|p| {
            Some(LivePane {
                id: p.get("pane_id")?.as_str()?.to_string(),
                label: p.get("label").and_then(Value::as_str).map(str::to_string),
                title: p
                    .get("title")
                    .or_else(|| p.get("terminal_title"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                focused: p.get("focused").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

fn board_pane_id(
    panes: &[LivePane],
    members: &std::collections::HashSet<&str>,
    recorded: Option<&str>,
) -> Option<String> {
    if let Some(id) = recorded {
        if panes.iter().any(|p| p.id == id) && !members.contains(id) {
            return Some(id.to_string());
        }
    }
    if let Some(p) = panes.iter().find(|p| {
        !members.contains(p.id.as_str())
            && (p.label.as_deref() == Some("board")
                || p.title
                    .as_deref()
                    .is_some_and(|t| t == "board" || t.starts_with("board ")))
    }) {
        return Some(p.id.clone());
    }
    let rest: Vec<&LivePane> = panes
        .iter()
        .filter(|p| !members.contains(p.id.as_str()))
        .collect();
    (rest.len() == 1).then(|| rest[0].id.clone())
}
