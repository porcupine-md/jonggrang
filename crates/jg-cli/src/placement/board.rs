//! `jonggrang board hide | show | toggle | status`: take the board pane out
//! of the layout and put it back, like `agent hide` for an agent pane (the
//! candi key `toggle_board`, default `prefix+shift+a`, runs `toggle`).
//!
//! Hidden, the board pane is parked in the `hidden` tab: its process keeps
//! running, so orchestration, notifications, auto-restart and lead updates go
//! on. Where it was is kept in ledger meta [`META`], so `show` puts it back
//! at the same place and size, also after a detach/attach or from another
//! client:
//!
//! - a team tab that places the board (`board: right|bottom`) runs with
//!   `board: none` while it is hidden (so no relayout pulls it back), and
//!   gets its layout back on `show`, like `compact on|off`;
//! - any other tab: the board goes back beside the pane it sat next to, in
//!   the same split direction and ratio (exact when that neighbour was a
//!   single pane, as for a board split off with `show_board`).
//!
//! While it is hidden, every board round publishes a one-line team summary
//! for the space's sidebar ([`summary`], `jonggrang_team` token).
use crate::agentcmd::{self, Running, HIDDEN_TAB};
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use jg_proto::*;
use jg_runtime::layout::Board;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Ledger meta: where the hidden board came from ([`Hidden`], JSON).
pub(crate) const META: &str = "board.hidden";

/// The candi sidebar token the team summary is published under.
pub(crate) const SUMMARY_TOKEN: &str = "jonggrang_team";

/// Where a hidden board goes back to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Hidden {
    pub(crate) pane: String,
    /// Label of the tab it was in.
    pub(crate) tab: String,
    /// Its side when that team tab placed it (`right` / `bottom`).
    #[serde(default)]
    pub(crate) place: Option<String>,
    /// That tab's running layout before (`layout.live.<tab>` meta).
    #[serde(default)]
    pub(crate) prev_live: Option<String>,
    /// The pane it sat beside, its split direction and ratio.
    #[serde(default)]
    pub(crate) slot: Option<Slot>,
}

/// The board's place in its tab's split tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Slot {
    pub(crate) beside: String,
    /// `right` or `down`.
    pub(crate) direction: String,
    /// The neighbour's share of the split (candi's ratio: first child).
    pub(crate) ratio: f32,
}

/// Is the board hidden?
pub(crate) fn hidden(p: &Project) -> Option<Hidden> {
    let raw = p.ledger.get_meta(META).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

/// `jonggrang board <action>` (the TUI itself when no action is given).
pub fn run(p: &Project, action: &str, json: bool) -> anyhow::Result<i32> {
    let act = match action {
        "toggle" if hidden(p).is_some() => "show",
        "toggle" => "hide",
        a => a,
    };
    match act {
        "hide" => {
            let changed = hide(p, json)?;
            report(json, true, changed.as_ref().map(|h| h.tab.as_str()));
        }
        "show" => {
            let back = show(p, json)?;
            report(json, false, back.as_deref());
        }
        "status" => {
            let h = hidden(p);
            if json {
                print_json(&json!({"hidden": h.is_some(), "from_tab": h.map(|h| h.tab)}));
            } else {
                match h {
                    Some(h) => println!("board hidden (from tab {})", h.tab),
                    None => println!("board shown"),
                }
            }
        }
        _ => bail!("unknown board action {action:?}: use hide, show, toggle or status"),
    }
    Ok(0)
}

fn report(json: bool, hide: bool, tab: Option<&str>) {
    if json {
        print_json(&json!({"hidden": hide, "changed": tab.is_some(), "tab": tab}));
        return;
    }
    match (hide, tab) {
        (true, Some(t)) => println!(
            "{} board hidden (from tab {t}); it keeps running",
            green("✔")
        ),
        (true, None) => println!("{} the board is already hidden", green("✔")),
        (false, Some(t)) => println!("{} board back in tab {t}", green("✔")),
        (false, None) => println!("{} the board is already shown", green("✔")),
    }
}

/// Park the board pane in the `hidden` tab. None when it already is.
pub(crate) fn hide(p: &Project, json: bool) -> anyhow::Result<Option<Hidden>> {
    let board = crate::link::board_pane(&p.root)
        .context("this team has no board pane (`jonggrang up` makes one)")?;
    let r = agentcmd::running(p)?;
    let panes = agentcmd::panes_in(&r, &r.ws)?;
    let tid = panes
        .get(&board)
        .cloned()
        .with_context(|| format!("the board pane {board} is gone"))?;
    let tabs = agentcmd::all_tabs(&r)?;
    let label = tabs
        .iter()
        .find(|t| t.tab_id == tid)
        .map(|t| t.label.clone())
        .unwrap_or_default();
    if label == HIDDEN_TAB {
        return Ok(None);
    }
    let slot =
        r.h.call("layout.export", json!({ "pane_id": board }))
            .ok()
            .and_then(|v| find_slot(&v["layout"]["root"], &board));
    let team = crate::placement::live_team(p)?;
    let mut place = None;
    let mut prev_live = None;
    let tab = agentcmd::team_tab_by_name(&team, &label);
    if let Some(tab) = &tab {
        let live = crate::relayout::live_tab(p, tab);
        if live.board != Board::None {
            place = Some(live.board.to_string());
            prev_live = p.ledger.get_meta(&live_key(&label))?;
            p.ledger.set_meta(
                &live_key(&label),
                &format!("{} {}", live.layout, Board::None),
            )?;
        }
    }
    let st = Hidden {
        pane: board.clone(),
        tab: label.clone(),
        place,
        prev_live,
        slot,
    };
    if let Err(e) = agentcmd::park_hidden(&r, &board) {
        restore_live(p, &st)?;
        return Err(e);
    }
    p.ledger.set_meta(META, &serde_json::to_string(&st)?)?;
    if let (Some(tab), Some(_)) = (&tab, &st.place) {
        agentcmd::relayout(&r, p, &team, tab, json);
    }
    agentcmd::focus_away(&r, &label, &board);
    let _ = p.ledger.emit(
        "board.hidden",
        None,
        None,
        json!({"pane": board, "tab": label}),
    );
    Ok(Some(st))
}

/// Put the hidden board back. Returns the tab it went back to; None when
/// it was not hidden.
pub(crate) fn show(p: &Project, json: bool) -> anyhow::Result<Option<String>> {
    let Some(st) = hidden(p) else {
        return Ok(None);
    };
    let r = agentcmd::running(p)?;
    let panes = agentcmd::panes_in(&r, &r.ws)?;
    if !panes.contains_key(&st.pane) {
        // The pane died: nothing to bring back.
        p.ledger.take_meta(META)?;
        bail!("the board pane {} is gone", st.pane);
    }
    let team = crate::placement::live_team(p)?;
    restore_live(p, &st)?;
    place_back(&r, &st, &panes)?;
    if st.place.is_some() {
        if let Some(tab) = agentcmd::team_tab_by_name(&team, &st.tab) {
            agentcmd::relayout(&r, p, &team, &tab, json);
        }
    }
    p.ledger.take_meta(META)?;
    let _ = p.ledger.emit(
        "board.shown",
        None,
        None,
        json!({"pane": st.pane, "tab": st.tab}),
    );
    Ok(Some(st.tab))
}

/// Give the board's old team tab its running layout back.
fn restore_live(p: &Project, st: &Hidden) -> anyhow::Result<()> {
    if st.place.is_none() {
        return Ok(());
    }
    match &st.prev_live {
        Some(v) => p.ledger.set_meta(&live_key(&st.tab), v)?,
        None => {
            let _ = p.ledger.take_meta(&live_key(&st.tab))?;
        }
    }
    Ok(())
}

/// Move the board pane back into its tab: beside its old neighbour when
/// that pane is still there, else beside any pane of the tab, else into a
/// recreated tab of that name (candi closed it when its last pane left).
fn place_back(
    r: &Running,
    st: &Hidden,
    panes: &std::collections::HashMap<String, String>,
) -> anyhow::Result<()> {
    let Some(open) = agentcmd::open_tab(r, &st.tab)? else {
        r.h.new_tab(&st.pane, Some(&r.ws), Some(&st.tab))
            .with_context(|| format!("reopen tab {} for the board", st.tab))?;
        return Ok(());
    };
    if let Some(s) = &st.slot {
        if panes.get(&s.beside) == Some(&open.tab_id) && s.beside != st.pane {
            return r
                .h
                .move_pane(&st.pane, &open.tab_id, &s.direction, &s.beside, s.ratio)
                .with_context(|| format!("move the board back to tab {}", st.tab));
        }
    }
    agentcmd::move_beside(r, &st.pane, &open, &st.tab)
}

fn live_key(tab: &str) -> String {
    format!("{}{tab}", crate::relayout::LIVE_LAYOUT_META)
}

/// The board's slot in a `layout.export` tree: the pane next to it, the
/// split direction and the neighbour's ratio. A board that was the first
/// child (left or top) comes back on the right or bottom: candi's
/// `pane.move` only splits right or down.
pub(crate) fn find_slot(node: &Value, board: &str) -> Option<Slot> {
    if node["type"] != "split" {
        return None;
    }
    let (first, second) = (&node["first"], &node["second"]);
    let direction = node["direction"].as_str().unwrap_or("right").to_string();
    let ratio = node["ratio"].as_f64().unwrap_or(0.5) as f32;
    let is_board = |n: &Value| n["type"] == "pane" && n["pane_id"] == board;
    if is_board(second) {
        return Some(Slot {
            beside: edge_leaf(first, true)?,
            direction,
            ratio,
        });
    }
    if is_board(first) {
        return Some(Slot {
            beside: edge_leaf(second, false)?,
            direction,
            ratio: 1.0 - ratio,
        });
    }
    find_slot(first, board).or_else(|| find_slot(second, board))
}

/// The leaf of `node` nearest to its last (`last`) or first edge.
fn edge_leaf(node: &Value, last: bool) -> Option<String> {
    match node["type"].as_str()? {
        "pane" => node["pane_id"].as_str().map(str::to_string),
        _ => edge_leaf(
            if last {
                &node["second"]
            } else {
                &node["first"]
            },
            last,
        ),
    }
}

/// One line for the sidebar: `5/6 done · 1 approval · 1 blocked`.
/// Cancelled tasks are left out.
pub(crate) fn summary(statuses: &[TaskStatus]) -> String {
    let count = |s: TaskStatus| statuses.iter().filter(|t| **t == s).count();
    let total = statuses.len() - count(TaskStatus::Cancelled);
    let mut parts = vec![format!("{}/{total} done", count(TaskStatus::Done))];
    let active = statuses.iter().filter(|t| t.is_active()).count();
    for (n, what) in [
        (active, "running"),
        (count(TaskStatus::Approval), "approval"),
        (count(TaskStatus::Review), "review"),
        (count(TaskStatus::Blocked), "blocked"),
    ] {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    parts.join(" · ")
}

/// Board round: while the board is hidden, publish the team summary to the
/// space's sidebar; once shown, clear it. `last` is what this process
/// published (None: nothing), so an unchanged line is not re-sent.
pub(crate) fn publish_summary(
    p: &Project,
    h: &jg_runtime::Candi,
    last: &mut Option<String>,
) -> anyhow::Result<()> {
    let want = if hidden(p).is_some() {
        let tasks = p.ledger.list_tasks(None)?;
        Some(summary(&tasks.iter().map(|t| t.status).collect::<Vec<_>>()))
    } else {
        None
    };
    if *last == want {
        return Ok(());
    }
    let Some(ws) = crate::link::team_workspace(&p.root) else {
        return Ok(());
    };
    // null removes the token: the sidebar row is dropped.
    let value = want.clone().map_or(Value::Null, Value::String);
    h.call(
        "workspace.report_metadata",
        json!({"workspace_id": ws, "source": "jonggrang",
            "tokens": {SUMMARY_TOKEN: value}}),
    )?;
    *last = want;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(id: &str) -> Value {
        json!({"type": "pane", "pane_id": id})
    }

    fn split(dir: &str, ratio: f64, a: Value, b: Value) -> Value {
        json!({"type": "split", "direction": dir, "ratio": ratio, "first": a, "second": b})
    }

    #[test]
    fn slot_is_the_neighbour_direction_and_ratio() {
        // lead | board, split off with show_board (0.64).
        let t = split("right", 0.64, leaf("pl"), leaf("pb"));
        let s = find_slot(&t, "pb").unwrap();
        assert_eq!((s.beside.as_str(), s.direction.as_str()), ("pl", "right"));
        assert!((s.ratio - 0.64).abs() < 1e-6);
        // Nested: (a / (b | board)); the nearest leaf of the other side.
        let t = split(
            "down",
            0.5,
            leaf("a"),
            split(
                "right",
                0.7,
                split("down", 0.5, leaf("b"), leaf("c")),
                leaf("pb"),
            ),
        );
        let s = find_slot(&t, "pb").unwrap();
        assert_eq!(s.beside, "c");
        assert_eq!(s.direction, "right");
        // A first child comes back on the far side with the mirrored ratio.
        let t = split("down", 0.3, leaf("pb"), leaf("x"));
        let s = find_slot(&t, "pb").unwrap();
        assert_eq!((s.beside.as_str(), s.direction.as_str()), ("x", "down"));
        assert!((s.ratio - 0.7).abs() < 1e-6);
        // Alone in its tab, or absent: no slot.
        assert!(find_slot(&leaf("pb"), "pb").is_none());
        assert!(find_slot(&t, "zz").is_none());
    }

    #[test]
    fn summary_counts_done_and_what_needs_attention() {
        use TaskStatus::*;
        let tasks = [Done, Done, Approval, Blocked, Running, Queued, Cancelled];
        assert_eq!(
            summary(&tasks),
            "2/6 done · 1 running · 1 approval · 1 blocked"
        );
        assert_eq!(summary(&[]), "0/0 done");
    }
}
