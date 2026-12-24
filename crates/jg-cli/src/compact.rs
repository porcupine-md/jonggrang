//! `jonggrang compact on|off|status`: compact mode for small screens.
//!
//! `on` hides every visible worker and reviewer (as `agent hide --all`,
//! never the lead), moves the board pane to its own `board` tab and lays
//! the tab it left out again, so the lead fills it. The ledger records
//! exactly what changed: each hidden agent carries a compact mark
//! ([`jg_core`]'s `compact.hid.<id>`, dropped when the agent is shown or
//! stopped by hand) and [`STATE_META`] holds where the board came from.
//! `off` undoes only that. Agents added or restarted while compact is on
//! start hidden (and marked), so `off` shows them too.
use crate::agentcmd::{self, Running};
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use crate::team::Team;
use anyhow::{bail, Context};
use jg_proto::*;
use jg_runtime::layout::Board;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Ledger key holding [`State`] while compact mode is on.
const STATE_META: &str = "compact.state";
/// The tab the board moves to.
const BOARD_TAB: &str = "board";

/// What `compact on` changed, besides the per-agent marks.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
struct State {
    /// When it was switched on (unix seconds).
    at: i64,
    /// Names of the agents `on` hid (for `status`; `off` goes by the marks).
    hid: Vec<String>,
    /// Where the board came from, if `on` moved it.
    board: Option<BoardMove>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct BoardMove {
    pane: String,
    /// Label of the tab the board was in.
    from_tab: String,
    /// Its side there (`right` | `bottom`), when that tab placed it.
    place: Option<String>,
    /// That tab's running-layout ledger value before `on` (None = unset).
    prev_live: Option<String>,
    /// `on` opened the `board` tab (it goes away once the board leaves).
    created_tab: bool,
}

fn state(p: &Project) -> anyhow::Result<Option<State>> {
    Ok(match p.ledger.get_meta(STATE_META)? {
        Some(s) => Some(serde_json::from_str(&s).context("compact state in the ledger")?),
        None => None,
    })
}

fn save(p: &Project, st: &State) -> anyhow::Result<()> {
    p.ledger.set_meta(STATE_META, &serde_json::to_string(st)?)?;
    Ok(())
}

/// `jonggrang compact <action>`.
pub fn run(p: &Project, action: &str, json: bool) -> anyhow::Result<i32> {
    match action {
        "on" => on(p, json),
        "off" => off(p, json),
        "status" => status(p, json),
        _ => bail!("unknown compact action {action:?}: use on, off or status"),
    }
}

fn live_key(tab: &str) -> String {
    format!("{}{tab}", crate::relayout::LIVE_LAYOUT_META)
}

/// Add `t` to `tabs` once.
fn touch(tabs: &mut Vec<String>, t: &str) {
    if !tabs.iter().any(|x| x == t) {
        tabs.push(t.to_string());
    }
}

fn relayout_all(r: &Running, p: &Project, team: &Team, tabs: &[String], json: bool) {
    for t in tabs {
        if let Some(tab) = agentcmd::team_tab_by_name(team, t) {
            agentcmd::relayout(r, p, team, &tab, json);
        }
    }
}

/// Hide workers and reviewers, move the board to its own tab.
fn on(p: &Project, json: bool) -> anyhow::Result<i32> {
    if let Some(st) = state(p)? {
        if json {
            print_json(&json!({"compact": true, "changed": false, "hid": st.hid,
                "board": st.board.as_ref().map(|_| BOARD_TAB)}));
        } else {
            println!("{} compact is already on", green("✔"));
        }
        return Ok(0);
    }
    let file = Team::load_or_default(&p.root)?;
    let tab_only = file.placement == crate::placement::Placement::Tab;
    // Without a candi to talk to, a team-file `tab` still answers.
    let r = match agentcmd::running(p) {
        Ok(r) => r,
        Err(_) if tab_only && !any_live_override(p) => return nothing_to_hide(json),
        Err(e) => return Err(e),
    };
    let team = crate::placement::augment(p, &file);
    let (hide, tabbed) = to_hide(p, &r, &team)?;
    if hide.is_empty() && (tabbed > 0 || team.placement == crate::placement::Placement::Tab) {
        // Every agent has a tab of its own and the board stays with the
        // lead: compact mode only collapses the sidebar (candi does that).
        return nothing_to_hide(json);
    }
    let mut st = State {
        at: now(),
        ..State::default()
    };
    let mut tabs: Vec<String> = Vec::new();
    // Record the board first: a later failure still leaves `off` able to undo it.
    st.board = move_board_out(p, &r, &team)?;
    if let Some(b) = &st.board {
        touch(&mut tabs, &b.from_tab);
    }
    save(p, &st)?;
    for info in hide {
        let (_pane, origin) = agentcmd::hide_one(p, &r, &team, &info)?;
        p.ledger.mark_compact_hidden(&info.id)?;
        st.hid.push(info.name.clone());
        touch(&mut tabs, &origin);
        save(p, &st)?;
    }
    relayout_all(&r, p, &team, &tabs, json);
    for t in &tabs {
        agentcmd::focus_away(&r, t, "");
    }
    let _ = p.ledger.emit(
        "compact.on",
        None,
        None,
        json!({"hid": st.hid, "board_tab": st.board.as_ref().map(|_| BOARD_TAB)}),
    );
    if json {
        print_json(&json!({"compact": true, "changed": true, "hid": st.hid,
            "board": st.board.as_ref().map(|_| BOARD_TAB)}));
    } else {
        println!("{} compact on: {}", green("✔"), on_summary(&st));
    }
    Ok(0)
}

fn nothing_to_hide(json: bool) -> anyhow::Result<i32> {
    if json {
        print_json(&json!({"compact": false, "changed": false, "hid": [],
            "board": null, "placement": "tab"}));
    } else {
        println!(
            "{} placement tab: agents keep their own tabs, nothing to hide",
            green("✔")
        );
    }
    Ok(0)
}

/// Whether some agent was placed at run time (`agent add --placement`,
/// `agent place`): then the team file alone does not say how agents sit.
fn any_live_override(p: &Project) -> bool {
    p.ledger
        .list_agents()
        .unwrap_or_default()
        .iter()
        .any(|a| crate::placement::agent_override(p, &a.id).is_some())
}

/// Whether compact mode leaves `info` where it is: the lead, and any agent
/// whose live placement (run-time choice, else team file) is `tab`.
fn keeps_tab(p: &Project, team: &Team, info: &AgentInfo) -> bool {
    info.role == Role::Lead
        || crate::placement::of(p, team, info) == crate::placement::Placement::Tab
}

/// The visible workers and reviewers with a live pane that compact hides,
/// and how many such agents it leaves in their own tabs.
fn to_hide(p: &Project, r: &Running, team: &Team) -> anyhow::Result<(Vec<AgentInfo>, usize)> {
    let hidden: std::collections::HashSet<String> = p
        .ledger
        .hidden_agents()?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let panes = agentcmd::panes_in(r, &r.ws)?;
    let mut hide = Vec::new();
    let mut tabbed = 0;
    for a in p.ledger.list_agents()? {
        if a.role == Role::Lead || a.status == "gone" || hidden.contains(&a.id) {
            continue;
        }
        if !a.pane_id.as_ref().is_some_and(|x| panes.contains_key(x)) {
            continue;
        }
        if keeps_tab(p, team, &a) {
            tabbed += 1;
        } else {
            hide.push(a);
        }
    }
    Ok((hide, tabbed))
}

fn on_summary(st: &State) -> String {
    let mut s = format!("hid {} agent(s)", st.hid.len());
    if let Some(b) = &st.board {
        s.push_str(&format!(", board → tab {BOARD_TAB} (from {})", b.from_tab));
    }
    s
}

/// Move the board pane out of its tab into [`BOARD_TAB`]. None when there
/// is no board pane, or it already has a tab to itself.
fn move_board_out(p: &Project, r: &Running, team: &Team) -> anyhow::Result<Option<BoardMove>> {
    let Some(board) = crate::link::board_pane(&p.root) else {
        return Ok(None);
    };
    let panes = agentcmd::panes_in(r, &r.ws)?;
    let Some(tid) = panes.get(&board).cloned() else {
        return Ok(None);
    };
    let tabs = agentcmd::all_tabs(r)?;
    let label = tabs
        .iter()
        .find(|t| t.tab_id == tid)
        .map(|t| t.label.clone())
        .unwrap_or_default();
    let alone = panes.values().filter(|t| **t == tid).count() == 1;
    if label == BOARD_TAB || alone {
        return Ok(None);
    }
    // The board's side in an agents tab that places it: that tab runs with
    // `board: none` until `off` (so no relayout pulls the board back).
    let mut place = None;
    let mut prev_live = None;
    if let Some(tab) = agentcmd::team_tab_by_name(team, &label) {
        let live = crate::relayout::live_tab(p, &tab);
        if live.board != Board::None {
            place = Some(live.board.to_string());
            prev_live = p.ledger.get_meta(&live_key(&label))?;
            p.ledger.set_meta(
                &live_key(&label),
                &format!("{} {}", live.layout, Board::None),
            )?;
        }
    }
    let created_tab = match agentcmd::open_tab(r, BOARD_TAB)? {
        Some(open) if agentcmd::move_beside(r, &board, &open, BOARD_TAB).is_ok() => false,
        _ => {
            r.h.new_tab(&board, Some(&r.ws), Some(BOARD_TAB))
                .context("move the board to its own tab")?;
            true
        }
    };
    Ok(Some(BoardMove {
        pane: board,
        from_tab: label,
        place,
        prev_live,
        created_tab,
    }))
}

/// Undo what `on` recorded.
/// What [`turn_off`] did.
pub(crate) struct Off {
    pub(crate) shown: Vec<String>,
    /// The tab the board went back to, if `on` had moved it.
    pub(crate) board_back: Option<String>,
    pub(crate) errors: Vec<String>,
}

/// Whether compact mode is on.
pub(crate) fn is_on(p: &Project) -> bool {
    matches!(state(p), Ok(Some(_)))
}

fn off(p: &Project, json: bool) -> anyhow::Result<i32> {
    let Some(o) = turn_off(p, json)? else {
        if json {
            print_json(&json!({"compact": false, "changed": false, "shown": []}));
        } else {
            println!("{} compact is already off", green("✔"));
        }
        return Ok(0);
    };
    if json {
        print_json(&json!({"compact": false, "changed": true, "shown": o.shown,
            "board_back": o.board_back, "errors": o.errors}));
    } else {
        print!(
            "{} compact off: showed {} agent(s)",
            green("✔"),
            o.shown.len()
        );
        if let Some(b) = &o.board_back {
            print!(", board back in tab {b}");
        }
        println!();
        for e in &o.errors {
            eprintln!("  {} {e}", yellow("!"));
        }
    }
    Ok(0)
}

/// Undo `compact on` (see the module doc) and print nothing; None when it
/// was off. `json` only silences relayout warnings.
pub(crate) fn turn_off(p: &Project, json: bool) -> anyhow::Result<Option<Off>> {
    let Some(st) = state(p)? else {
        return Ok(None);
    };
    let r = agentcmd::running(p)?;
    let team = crate::placement::live_team(p)?;
    let mut tabs: Vec<String> = Vec::new();
    let mut shown = Vec::new();
    let mut errors = Vec::new();
    for id in p.ledger.compact_hidden()? {
        let _ = p.ledger.take_compact_hidden(&id);
        let Ok(info) = p.ledger.get_agent(&id) else {
            continue;
        };
        // Shown, stopped or re-hidden by hand: the mark is gone already.
        // A gone agent (pane died) is not ours to bring back either.
        if info.status == "gone" || p.ledger.hidden_origin(&id)?.is_none() {
            continue;
        }
        match agentcmd::show_one(p, &r, &team, &info) {
            Ok((_, landed)) => {
                touch(&mut tabs, &landed);
                shown.push(info.name.clone());
            }
            Err(e) => errors.push(format!("{}: {e:#}", info.name)),
        }
    }
    if let Some(b) = &st.board {
        match &b.place {
            // Its tab placed it: restore that tab's running layout; the
            // relayout below pulls the board back to its side.
            Some(_) => {
                match &b.prev_live {
                    Some(v) => p.ledger.set_meta(&live_key(&b.from_tab), v)?,
                    None => {
                        let _ = p.ledger.take_meta(&live_key(&b.from_tab))?;
                    }
                }
                touch(&mut tabs, &b.from_tab);
            }
            None => {
                let back = agentcmd::open_tab(&r, &b.from_tab)?
                    .context("the board's old tab is gone")
                    .and_then(|o| agentcmd::move_beside(&r, &b.pane, &o, &b.from_tab));
                if let Err(e) = back {
                    errors.push(format!("board: {e:#}"));
                }
            }
        }
    }
    relayout_all(&r, p, &team, &tabs, json);
    // candi closes a tab when its last pane leaves, so a `board` tab `on`
    // opened is gone once the board is back. One still holding the board
    // (the move failed) stays: the board is never closed.
    p.ledger.take_meta(STATE_META)?;
    let _ = p
        .ledger
        .emit("compact.off", None, None, json!({"shown": shown}));
    Ok(Some(Off {
        shown,
        board_back: st.board.as_ref().map(|b| b.from_tab.clone()),
        errors,
    }))
}

fn status(p: &Project, json: bool) -> anyhow::Result<i32> {
    let st = state(p)?;
    let marked = p.ledger.compact_hidden()?;
    let names: Vec<String> = marked
        .iter()
        .map(|id| p.ledger.get_agent(id).map(|a| a.name).unwrap_or(id.clone()))
        .collect();
    if json {
        print_json(&json!({
            "compact": st.is_some(),
            "since": st.as_ref().map(|s| s.at),
            "hid": st.as_ref().map(|s| s.hid.clone()).unwrap_or_default(),
            "still_hidden": names,
            "board": st.as_ref().and_then(|s| s.board.as_ref()).map(|b| json!({
                "tab": BOARD_TAB, "from_tab": b.from_tab, "place": b.place,
                "created_tab": b.created_tab, "pane_id": b.pane})),
        }));
        return Ok(0);
    }
    let Some(st) = st else {
        println!("compact: off");
        return Ok(0);
    };
    println!("compact: on since {}", crate::orchestrate::clock(st.at));
    println!("  hid: {}", list_or_none(&st.hid));
    println!("  shown on off: {}", list_or_none(&names));
    match &st.board {
        Some(b) => println!(
            "  board: tab {BOARD_TAB} (from tab {}{})",
            b.from_tab,
            b.place
                .as_deref()
                .map(|s| format!(", {s}"))
                .unwrap_or_default()
        ),
        None => println!("  board: not moved"),
    }
    Ok(0)
}

fn list_or_none(v: &[String]) -> String {
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

/// Called right after `agent add` / a restart launched `id`: while compact
/// is on, a worker or reviewer starts hidden (and `off` shows it).
pub(crate) fn hide_new(p: &Project, r: &Running, team: &Team, id: &str) {
    let Ok(Some(mut st)) = state(p) else {
        return;
    };
    let Ok(info) = p.ledger.get_agent(id) else {
        return;
    };
    if keeps_tab(p, team, &info) {
        return;
    }
    if agentcmd::hide_one(p, r, team, &info).is_ok() {
        let _ = p.ledger.mark_compact_hidden(&info.id);
        if !st.hid.contains(&info.name) {
            st.hid.push(info.name.clone());
            let _ = save(p, &st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi as fc;
    use serde_json::Value;
    use std::sync::{Arc, Mutex};

    type Tabs = Arc<Mutex<Vec<(String, String, String)>>>;
    type Panes = Arc<Mutex<Vec<(String, String)>>>;

    /// A stateful fake candi: one workspace `w1`, tab `t1` labelled `team`
    /// holding `panes`. Moves change the layout; like candi, a tab whose
    /// last pane left is closed.
    fn serve(dir: &std::path::Path, panes: &[&str]) -> (fc::FakeCandi, Tabs, Panes) {
        let tabs: Tabs = Arc::new(Mutex::new(vec![("t1".into(), "w1".into(), "team".into())]));
        let panes: Panes = Arc::new(Mutex::new(
            panes.iter().map(|p| (p.to_string(), "t1".into())).collect(),
        ));
        let (th, ph) = (tabs.clone(), panes.clone());
        let next = Mutex::new(1);
        let c = fc::FakeCandi::start(dir, move |method, params| {
            let mut tabs = th.lock().unwrap();
            let mut panes = ph.lock().unwrap();
            Ok(match method {
                "tab.list" => {
                    let ws = params["workspace_id"].as_str();
                    let rows: Vec<Value> = tabs
                        .iter()
                        .filter(|(_, w, _)| ws.is_none_or(|x| x == w))
                        .map(|(id, w, l)| json!({"tab_id": id, "workspace_id": w, "label": l}))
                        .collect();
                    json!({ "tabs": rows })
                }
                "pane.list" => {
                    let rows: Vec<Value> = panes
                        .iter()
                        .map(|(id, t)| json!({"pane_id": id, "tab_id": t}))
                        .collect();
                    json!({ "panes": rows })
                }
                "pane.move" => {
                    let pane = params["pane_id"].as_str().unwrap().to_string();
                    let d = &params["destination"];
                    let (tid, created) = if d["type"] == "new_tab" {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        let id = format!("t{n}");
                        tabs.push((
                            id.clone(),
                            "w1".into(),
                            d["label"].as_str().unwrap_or("").into(),
                        ));
                        (id.clone(), Some(id))
                    } else {
                        (d["tab_id"].as_str().unwrap().to_string(), None)
                    };
                    if let Some(row) = panes.iter_mut().find(|(id, _)| *id == pane) {
                        row.1 = tid.clone();
                    }
                    let used: Vec<String> = panes.iter().map(|(_, t)| t.clone()).collect();
                    tabs.retain(|(id, _, _)| used.contains(id));
                    fc::pane_move(&pane, &tid, created.as_deref())
                }
                _ => json!({"type": "ok"}),
            })
        });
        (c, tabs, panes)
    }

    fn agent(id: &str, name: &str, role: Role, pane: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: name.into(),
            aliases: vec![],
            role,
            kind: "pi".into(),
            pane_id: Some(pane.into()),
            status: "idle".into(),
            context_used: None,
            last_seen: now(),
        }
    }

    /// Lead a1 (p1) and `workers` (a2… on p2…) in tab `team` with the board
    /// on the right.
    fn project(dir: &std::path::Path, socket: &std::path::Path, workers: usize) -> Project {
        std::fs::write(
            dir.join("jonggrang.yaml"),
            // Agents share the team tab (in `tab` placement compact hides nothing).
            "placement: pane\ntabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n",
        )
        .unwrap();
        let p = crate::project::open_unchecked(dir).unwrap();
        std::fs::write(
            crate::link::runtime_file(dir),
            json!({"socket": socket, "workspace": "w1", "session": "test", "board_pane": "pboard"})
                .to_string(),
        )
        .unwrap();
        p.ledger
            .register_agent(agent("a1", "lead", Role::Lead, "p1"))
            .unwrap();
        for i in 0..workers {
            let n = i + 2;
            p.ledger
                .register_agent(agent(
                    &format!("a{n}"),
                    &format!("worker-{}", i + 1),
                    Role::Worker,
                    &format!("p{n}"),
                ))
                .unwrap();
        }
        p
    }

    /// pane → tab label, sorted by pane.
    fn layout(tabs: &Tabs, panes: &Panes) -> Vec<(String, String)> {
        let tabs = tabs.lock().unwrap();
        let mut v: Vec<(String, String)> = panes
            .lock()
            .unwrap()
            .iter()
            .map(|(p, t)| {
                let l = tabs.iter().find(|x| &x.0 == t).map(|x| x.2.clone());
                (p.clone(), l.unwrap_or_else(|| format!("?{t}")))
            })
            .collect();
        v.sort();
        v
    }

    fn labels(tabs: &Tabs) -> Vec<String> {
        let mut v: Vec<String> = tabs.lock().unwrap().iter().map(|t| t.2.clone()).collect();
        v.sort();
        v
    }

    fn all_in(tab: &str, panes: &[&str]) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = panes
            .iter()
            .map(|p| (p.to_string(), tab.to_string()))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn on_then_off_restores_the_layout() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "p3", "pboard"]);
        let p = project(dir.path(), &c.socket, 2);
        let before = layout(&tabs, &panes);

        run(&p, "on", true).unwrap();
        let mut want = vec![
            ("p1".to_string(), "team".to_string()),
            ("p2".into(), "hidden".into()),
            ("p3".into(), "hidden".into()),
            ("pboard".into(), "board".into()),
        ];
        want.sort();
        assert_eq!(layout(&tabs, &panes), want);
        assert_eq!(p.ledger.compact_hidden().unwrap(), vec!["a2", "a3"]);
        // The team tab runs without the board until `off`.
        assert_eq!(
            p.ledger.get_meta("layout.live.team").unwrap().as_deref(),
            Some("main-top none")
        );
        let st = state(&p).unwrap().unwrap();
        let b = st.board.unwrap();
        assert_eq!(
            (b.from_tab.as_str(), b.place.as_deref(), b.created_tab),
            ("team", Some("right"), true)
        );
        assert_eq!(st.hid, vec!["worker-1", "worker-2"]);
        let ev: Vec<String> = p
            .ledger
            .events_since(0)
            .unwrap()
            .iter()
            .filter(|e| e.kind.starts_with("compact."))
            .filter_map(crate::engine::lead_line)
            .collect();
        assert_eq!(ev, vec!["▭ compact on (hid 2 agents, board → tab board)"]);

        run(&p, "off", true).unwrap();
        assert_eq!(layout(&tabs, &panes), before);
        assert_eq!(
            labels(&tabs),
            vec!["team"],
            "hidden and board tabs are gone"
        );
        assert!(p.ledger.get_meta("layout.live.team").unwrap().is_none());
        assert!(p.ledger.hidden_agents().unwrap().is_empty());
        assert!(state(&p).unwrap().is_none());
        // A second `off` is a no-op.
        let moves = c.calls("pane.move").len();
        run(&p, "off", true).unwrap();
        assert_eq!(c.calls("pane.move").len(), moves);
    }

    #[test]
    fn hand_shown_or_rehidden_agents_are_left_alone_on_off() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "p3", "p4", "pboard"]);
        let p = project(dir.path(), &c.socket, 3);
        run(&p, "on", true).unwrap();
        let show = |a: &str| {
            agentcmd::show(
                &p,
                agentcmd::ShowArgs {
                    agent: Some(a.into()),
                    all: false,
                },
                true,
            )
            .unwrap()
        };
        show("worker-1");
        show("worker-2");
        agentcmd::hide(
            &p,
            agentcmd::HideArgs {
                agent: "worker-1".into(),
            },
            true,
        )
        .unwrap();
        assert_eq!(p.ledger.compact_hidden().unwrap(), vec!["a4"]);

        run(&p, "off", true).unwrap();
        let mut want = all_in("team", &["p1", "p3", "p4", "pboard"]);
        want.push(("p2".into(), "hidden".into()));
        want.sort();
        assert_eq!(
            layout(&tabs, &panes),
            want,
            "worker-1 was re-hidden by hand"
        );
        assert_eq!(
            p.ledger.hidden_agents().unwrap(),
            vec![("a2".to_string(), "team".to_string())]
        );
    }

    #[test]
    fn a_second_on_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "pboard"]);
        let p = project(dir.path(), &c.socket, 1);
        run(&p, "on", true).unwrap();
        let after = layout(&tabs, &panes);
        let raw = p.ledger.get_meta(STATE_META).unwrap();
        let moves = c.calls("pane.move").len();
        run(&p, "on", true).unwrap();
        assert_eq!(c.calls("pane.move").len(), moves);
        assert_eq!(layout(&tabs, &panes), after);
        assert_eq!(p.ledger.get_meta(STATE_META).unwrap(), raw);
        assert_eq!(
            p.ledger
                .events_since(0)
                .unwrap()
                .iter()
                .filter(|e| e.kind == "compact.on")
                .count(),
            1
        );
    }

    #[test]
    fn a_new_agent_during_compact_starts_hidden_and_is_shown_on_off() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "pboard"]);
        let p = project(dir.path(), &c.socket, 1);
        run(&p, "on", true).unwrap();
        // As `agent add` does once the new pane is up.
        panes.lock().unwrap().push(("p3".into(), "t1".into()));
        p.ledger
            .register_agent(agent("a3", "worker-2", Role::Worker, "p3"))
            .unwrap();
        let r = agentcmd::running(&p).unwrap();
        let team = Team::load_or_default(&p.root).unwrap();
        hide_new(&p, &r, &team, "a3");
        hide_new(&p, &r, &team, "a1");
        assert!(
            p.ledger.hidden_origin("a1").unwrap().is_none(),
            "never the lead"
        );
        assert_eq!(p.ledger.compact_hidden().unwrap(), vec!["a2", "a3"]);
        run(&p, "off", true).unwrap();
        assert_eq!(
            layout(&tabs, &panes),
            all_in("team", &["p1", "p2", "p3", "pboard"])
        );
        // Off: a new agent is not hidden.
        hide_new(&p, &r, &team, "a3");
        assert!(p.ledger.hidden_origin("a3").unwrap().is_none());
    }

    #[test]
    fn agents_placed_in_their_own_tabs_at_run_time_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "p3", "pboard"]);
        let p = project(dir.path(), &c.socket, 2);
        // As `agent place all --to tab` records it (the file still says pane).
        for id in ["a2", "a3"] {
            crate::placement::set_agent_override(&p, id, crate::placement::Placement::Tab)
                .unwrap();
        }
        let before = layout(&tabs, &panes);
        run(&p, "on", true).unwrap();
        assert_eq!(layout(&tabs, &panes), before, "nothing hidden, board stays");
        assert!(state(&p).unwrap().is_none(), "compact stays off");
        assert!(p.ledger.compact_hidden().unwrap().is_empty());
        assert!(c.calls("pane.move").is_empty());
    }

    #[test]
    fn a_mixed_team_hides_only_the_agents_without_a_tab_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let (c, tabs, panes) = serve(dir.path(), &["p1", "p2", "p3", "pboard"]);
        let p = project(dir.path(), &c.socket, 2);
        crate::placement::set_agent_override(&p, "a3", crate::placement::Placement::Tab).unwrap();
        run(&p, "on", true).unwrap();
        assert_eq!(p.ledger.compact_hidden().unwrap(), vec!["a2"]);
        let got = layout(&tabs, &panes);
        assert!(got.contains(&("p2".into(), "hidden".into())));
        assert!(got.contains(&("p3".into(), "team".into())));
        // A tab-placed agent added while compact is on is not hidden either.
        let r = agentcmd::running(&p).unwrap();
        let team = Team::load_or_default(&p.root).unwrap();
        hide_new(&p, &r, &team, "a3");
        assert!(p.ledger.hidden_origin("a3").unwrap().is_none());
    }
}
