//! `jonggrang layout <tab> [preset] [--board right|bottom|none] [--save]`.
//!
//! Rearranges the panes of a running tab into a preset without restarting
//! their processes: park every pane but the first, then move them back in
//! member order following [`jg_runtime::layout::plan`]. Members are the
//! agents whose home tab this is (ledger + team file). Pane ids stay the
//! same, so the ledger is not updated. Focus returns to the pane that had it.
use crate::link::candi_at;
use crate::project::Project;
use crate::team::TabSpec;
use anyhow::{bail, Context};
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
    // The placement tabs (`workers`, an agent's own…) count too.
    let mut team = crate::placement::live_team(p)?;
    for t in team.tabs.iter_mut() {
        *t = live_tab(p, t);
    }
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
        // Saving a placement tab's preset puts that tab in the file.
        team.tabs[idx].synthetic = false;
        team.save(&p.root)?;
    }

    let h = candi_at(&p.root)
        .context("candi is not running for this project: start the team with `jonggrang up`")?;
    // Only the team's own workspace: another team in this session may have
    // a tab with the same label.
    let ws = crate::link::team_workspace(&p.root);
    let tabs = h.tab_list(ws.as_deref()).context("tab.list")?;
    let live = tabs
        .iter()
        .find(|t| t.label == tab && ws.as_deref().is_none_or(|w| t.workspace_id == w))
        .with_context(|| format!("no running tab labelled {tab:?}"))?;
    let listed = h
        .call("pane.list", json!({ "workspace_id": live.workspace_id }))
        .context("pane.list")?;
    let all = live_panes(&listed);
    let focused = all
        .iter()
        .find(|p| p.focused && p.tab_id == live.tab_id)
        .map(|p| p.id.clone());
    let where_now: std::collections::HashMap<String, String> = all
        .iter()
        .map(|p| (p.id.clone(), p.tab_id.clone()))
        .collect();
    // Members come from the ledger and team file (home tab = this tab, not
    // hidden), wherever their panes are now: a failed earlier layout may
    // have scattered them over other tabs.
    let members: Vec<String> = crate::agentcmd::tab_members(p, &team, &where_now, tab)?
        .into_iter()
        .filter_map(|a| a.pane_id)
        .collect();
    let member_set: std::collections::HashSet<&str> = members.iter().map(String::as_str).collect();
    let board_pane = board_pane_id(
        &all,
        &member_set,
        crate::link::board_pane(&p.root).as_deref(),
    );
    if board_place == Board::None {
        if let Some(b) = board_pane.as_deref() {
            if where_now.get(b) == Some(&live.tab_id) {
                h.new_tab(b, Some(&live.workspace_id), Some("board"))
                    .context("move the board pane to a tab of its own")?;
            }
        }
    }
    let spec = TabSpec {
        name: tab.to_string(),
        layout,
        board: board_place,
        kind: crate::team::TabKind::Agents,
        synthetic: false,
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
    // Remember the running preset: `layout <tab>` prints it and later
    // relayouts (agent add/stop/hide/show) keep it, saved or not.
    let _ = p.ledger.set_meta(
        &format!("{LIVE_LAYOUT_META}{tab}"),
        &format!("{layout} {board_place}"),
    );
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

/// Ledger key prefix for a tab's running `<preset> <board>` (`layout`
/// without `--save` changes only the running team).
pub(crate) const LIVE_LAYOUT_META: &str = "layout.live.";

/// `tab` with the preset and board placement it runs with now: the last
/// `jonggrang layout` of this team, else the team file's.
pub(crate) fn live_tab(p: &Project, tab: &TabSpec) -> TabSpec {
    let mut t = tab.clone();
    if let Some(v) = p
        .ledger
        .get_meta(&format!("{LIVE_LAYOUT_META}{}", tab.name))
        .ok()
        .flatten()
    {
        let mut it = v.split_whitespace();
        if let Some(Ok(l)) = it.next().map(str::parse::<Preset>) {
            t.layout = l;
        }
        if let Some(Ok(b)) = it.next().map(str::parse::<Board>) {
            t.board = b;
        }
    }
    t
}

struct LivePane {
    id: String,
    tab_id: String,
    label: Option<String>,
    title: Option<String>,
    focused: bool,
}

/// Every pane of a `pane.list` result.
fn live_panes(listed: &Value) -> Vec<LivePane> {
    listed
        .get("panes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some(LivePane {
                id: p.get("pane_id")?.as_str()?.to_string(),
                tab_id: p.get("tab_id")?.as_str()?.to_string(),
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

/// The board pane: the one `up` recorded, if it still exists, else a pane
/// labelled or titled `board` (anywhere in the workspace).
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
    panes
        .iter()
        .find(|p| {
            !members.contains(p.id.as_str())
                && (p.label.as_deref() == Some("board")
                    || p.title
                        .as_deref()
                        .is_some_and(|t| t == "board" || t.starts_with("board ")))
        })
        .map(|p| p.id.clone())
}
