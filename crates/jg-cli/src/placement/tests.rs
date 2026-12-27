//! Placement against a stateful fake candi: tabs in order (`tab.move` as
//! candi does it), panes per tab, a tab closed when its last pane leaves.
use super::*;
use crate::agentcmd::HIDDEN_TAB as HIDDEN_TAB_LABEL;
use crate::fakecandi as fc;
use serde_json::Value;
use std::sync::{Arc, Mutex};

type Tabs = Arc<Mutex<Vec<(String, String)>>>; // (tab id, label), in order
type Panes = Arc<Mutex<Vec<(String, String)>>>; // (pane id, tab id)

struct World {
    c: fc::FakeCandi,
    tabs: Tabs,
    panes: Panes,
}

impl World {
    fn labels(&self) -> Vec<String> {
        self.tabs
            .lock()
            .unwrap()
            .iter()
            .map(|t| t.1.clone())
            .collect()
    }

    /// The label of the tab `pane` is in.
    fn tab_of(&self, pane: &str) -> Option<String> {
        let panes = self.panes.lock().unwrap();
        let tid = panes.iter().find(|p| p.0 == pane)?.1.clone();
        self.tabs
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.0 == tid)
            .map(|t| t.1.clone())
    }
}

/// `tabs`: labels in order (ids t1, t2, …); `panes`: (pane, tab label).
fn world(dir: &std::path::Path, tabs: &[&str], panes: &[(&str, &str)]) -> World {
    let tabs: Tabs = Arc::new(Mutex::new(
        tabs.iter()
            .enumerate()
            .map(|(i, l)| (format!("t{}", i + 1), l.to_string()))
            .collect(),
    ));
    let panes: Panes = {
        let t = tabs.lock().unwrap();
        Arc::new(Mutex::new(
            panes
                .iter()
                .map(|(p, l)| {
                    let id = t.iter().find(|x| x.1 == *l).unwrap().0.clone();
                    (p.to_string(), id)
                })
                .collect(),
        ))
    };
    let (th, ph) = (tabs.clone(), panes.clone());
    let next = Arc::new(Mutex::new(100));
    let c = fc::FakeCandi::start(dir, move |method, params| {
        let mut tabs = th.lock().unwrap();
        let mut panes = ph.lock().unwrap();
        let fresh = || {
            let mut n = next.lock().unwrap();
            *n += 1;
            *n
        };
        let close_empty = |tabs: &mut Vec<(String, String)>, panes: &Vec<(String, String)>| {
            tabs.retain(|t| panes.iter().any(|p| p.1 == t.0));
        };
        Ok(match method {
            "tab.list" => {
                let rows: Vec<Value> = tabs
                    .iter()
                    .map(|(id, l)| json!({"tab_id": id, "workspace_id": "w1", "label": l}))
                    .collect();
                json!({"tabs": rows})
            }
            "pane.list" => {
                let rows: Vec<Value> = panes
                    .iter()
                    .map(|(id, t)| json!({"pane_id": id, "tab_id": t, "workspace_id": "w1"}))
                    .collect();
                json!({"panes": rows})
            }
            "pane.move" => {
                let pane = params["pane_id"].as_str().unwrap_or("").to_string();
                let d = &params["destination"];
                let tid = if d["type"] == "new_tab" {
                    let id = format!("t{}", fresh());
                    tabs.push((id.clone(), d["label"].as_str().unwrap_or("").into()));
                    id
                } else {
                    d["tab_id"].as_str().unwrap_or("").to_string()
                };
                if let Some(row) = panes.iter_mut().find(|p| p.0 == pane) {
                    row.1 = tid.clone();
                }
                close_empty(&mut tabs, &panes);
                let created = (d["type"] == "new_tab").then_some(tid.as_str());
                fc::pane_move(&pane, &tid, created)
            }
            "tab.move" => {
                let id = params["tab_id"].as_str().unwrap_or("");
                let at = params["insert_index"].as_u64().unwrap() as usize;
                let src = tabs.iter().position(|t| t.0 == id).unwrap();
                let to = if src < at { at - 1 } else { at }.min(tabs.len() - 1);
                let t = tabs.remove(src);
                tabs.insert(to, t);
                json!({"type": "tab_list", "tabs": []})
            }
            "tab.close" => {
                let id = params["tab_id"].as_str().unwrap_or("").to_string();
                panes.retain(|p| p.1 != id);
                tabs.retain(|t| t.0 != id);
                json!({"type": "ok"})
            }
            "pane.close" => {
                let id = params["pane_id"].as_str().unwrap_or("");
                panes.retain(|p| p.0 != id);
                close_empty(&mut tabs, &panes);
                json!({"type": "ok"})
            }
            "tab.create" => {
                let id = format!("t{}", fresh());
                let pane = format!("p{}", fresh());
                tabs.push((id.clone(), params["label"].as_str().unwrap_or("").into()));
                panes.push((pane.clone(), id.clone()));
                fc::tab_create(&id, &pane)
            }
            // The pane's tab as `first | pane` (right, 0.64) when it shares
            // the tab, as a board split off with show_board.
            "layout.export" => {
                let pane = params["pane_id"].as_str().unwrap_or("");
                let tid = panes.iter().find(|p| p.0 == pane).map(|p| p.1.clone());
                let other = panes
                    .iter()
                    .find(|p| Some(&p.1) == tid.as_ref() && p.0 != pane)
                    .map(|p| p.0.clone());
                match other {
                    Some(o) => json!({"type": "layout_export", "layout": {"root": {
                        "type": "split", "direction": "right", "ratio": 0.64,
                        "first": {"type": "pane", "pane_id": o},
                        "second": {"type": "pane", "pane_id": pane}}}}),
                    None => json!({"type": "layout_export", "layout": {"root":
                        {"type": "pane", "pane_id": pane}}}),
                }
            }
            "tab.rename" => {
                let id = params["tab_id"].as_str().unwrap_or("");
                if let Some(t) = tabs.iter_mut().find(|t| t.0 == id) {
                    t.1 = params["label"].as_str().unwrap_or("").into();
                }
                json!({"type": "ok"})
            }
            _ => json!({"type": "ok"}),
        })
    });
    World { c, tabs, panes }
}

const TEAM: &str = "\
max_agents: 8
tabs:
  - name: team
    layout: main-top
    board: right
  - name: files
    kind: files
  - name: git
    kind: git
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
";

fn agent(id: &str, name: &str, role: Role, pane: &str) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role,
        kind: "claude".into(),
        pane_id: Some(pane.into()),
        status: "idle".into(),
        context_used: None,
        last_seen: crate::style::now(),
    }
}

/// A project running in `w`: lead (pl), worker-1 (p1), worker-2 (p2),
/// reviewer (p4); the team file is [`TEAM`] with `placement` set.
fn project(dir: &std::path::Path, w: &World, placement: &str) -> Project {
    std::fs::write(
        dir.join("jonggrang.yaml"),
        TEAM.replace("tabs:", &format!("placement: {placement}\ntabs:")),
    )
    .unwrap();
    let p = crate::project::open_unchecked(dir).unwrap();
    std::fs::write(
        crate::link::runtime_file(dir),
        json!({"socket": w.c.socket, "workspace": "w1", "session": "test", "board_pane": "pb"})
            .to_string(),
    )
    .unwrap();
    for (id, name, role, pane) in [
        ("a1", "lead", Role::Lead, "pl"),
        ("a2", "worker-1", Role::Worker, "p1"),
        ("a3", "worker-2", Role::Worker, "p2"),
        ("a4", "reviewer", Role::Reviewer, "p4"),
    ] {
        p.ledger
            .register_agent(agent(id, name, role, pane))
            .unwrap();
        p.ledger.set_home_tab(id, "team").unwrap();
    }
    p
}

fn team_of(p: &Project) -> Team {
    live_team(p).unwrap()
}

#[test]
fn placement_parses_and_defaults_to_tab() {
    assert_eq!("role".parse::<Placement>(), Ok(Placement::Role));
    assert!("side"
        .parse::<Placement>()
        .unwrap_err()
        .contains("tab, role or pane"));
    let t = Team::parse(TEAM).unwrap();
    assert_eq!(t.placement, Placement::Tab);
    // Left out of the file while it is the default.
    assert!(!serde_yaml::to_string(&t.compacted())
        .unwrap()
        .contains("placement"));
    let t = Team::parse(&TEAM.replace("tabs:", "placement: pane\ntabs:")).unwrap();
    assert_eq!(t.placement, Placement::Pane);
    assert!(Team::parse(&TEAM.replace("tabs:", "placement: side\ntabs:")).is_err());
}

#[test]
fn tabs_go_main_workers_by_number_reviewers_then_files() {
    let t = Team::parse(TEAM).unwrap();
    let names = |t: &Team| t.tabs.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
    let a = |n: &str, r: Role, pl: Placement| (n.to_string(), r, pl);
    let got = with_tabs(
        &t,
        &[
            a("worker-10", Role::Worker, Placement::Tab),
            a("rev", Role::Reviewer, Placement::Tab),
            a("worker-2", Role::Worker, Placement::Tab),
            a("lead", Role::Lead, Placement::Tab),
            a("worker-3", Role::Worker, Placement::Role),
            a("rev-2", Role::Reviewer, Placement::Role),
            a("worker-4", Role::Worker, Placement::Pane),
        ],
        &[synthetic("duo", Preset::Columns)],
    );
    assert_eq!(
        names(&got),
        [
            "team",
            "worker-2",
            "worker-10",
            "workers",
            "rev",
            "reviewers",
            "duo",
            "files",
            "git"
        ]
    );
    assert!(got.tabs[1].synthetic && !got.tabs[0].synthetic);
    let workers = got.tabs.iter().find(|x| x.name == "workers").unwrap();
    assert_eq!(workers.layout, Preset::Grid);
    // Never written to the file.
    let yaml = serde_yaml::to_string(&got.compacted()).unwrap();
    assert!(
        !yaml.contains("worker-2") && !yaml.contains("duo"),
        "{yaml}"
    );
    // A `workers` tab of the team file is used, with its layout.
    let mut own = t.clone();
    own.tabs.insert(
        1,
        TabSpec {
            name: "workers".into(),
            layout: Preset::Rows,
            board: Board::None,
            kind: TabKind::Agents,
            synthetic: false,
        },
    );
    let got = with_tabs(&own, &[a("w", Role::Worker, Placement::Role)], &[]);
    assert_eq!(names(&got), ["team", "workers", "files", "git"]);
    assert_eq!(got.tabs[1].layout, Preset::Rows);
}

#[test]
fn home_tab_follows_the_placement() {
    let d = tempfile::tempdir().unwrap();
    let w = world(d.path(), &["team"], &[("pl", "team"), ("p1", "team")]);
    for (pl, worker, reviewer) in [
        ("tab", "worker-1", "reviewer"),
        ("role", "workers", "reviewers"),
        ("pane", "team", "team"),
    ] {
        let p = project(d.path(), &w, pl);
        let t = team_of(&p);
        let home = |id: &str| agentcmd::home_tab(&p, &t, &p.ledger.get_agent(id).unwrap());
        assert_eq!(home("a1").as_deref(), Some("team"), "{pl}: the lead stays");
        assert_eq!(home("a2").as_deref(), Some(worker), "{pl}");
        assert_eq!(home("a4").as_deref(), Some(reviewer), "{pl}");
        // Every home is a tab of the live team.
        for id in ["a1", "a2", "a3", "a4"] {
            assert!(
                agentcmd::team_tab_by_name(&t, &home(id).unwrap()).is_some(),
                "{pl} {id}"
            );
        }
    }
    // A run-time choice wins over the file.
    let p = project(d.path(), &w, "tab");
    set_agent_override(&p, "a2", Placement::Role).unwrap();
    let t = team_of(&p);
    assert_eq!(
        agentcmd::home_tab(&p, &t, &p.ledger.get_agent("a2").unwrap()).as_deref(),
        Some("workers")
    );
    clear_overrides(&p);
    assert_eq!(agent_override(&p, "a2"), None);
}

#[test]
fn sort_tabs_orders_and_puts_hidden_last() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &[
            "hidden", "files", "worker-2", "team", "other", "git", "worker-1",
        ],
        &[
            ("ph", "hidden"),
            ("pf", "files"),
            ("p2", "worker-2"),
            ("pl", "team"),
            ("po", "other"),
            ("pg", "git"),
            ("p1", "worker-1"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    let r = agentcmd::running(&p).unwrap();
    sort_tabs(&r, &team_of(&p)).unwrap();
    assert_eq!(
        w.labels(),
        ["team", "worker-1", "worker-2", "files", "git", "other", "hidden"]
    );
    // In order already: nothing moves.
    let before = w.c.calls("tab.move").len();
    sort_tabs(&r, &team_of(&p)).unwrap();
    assert_eq!(w.c.calls("tab.move").len(), before);
}

/// Agents sharing the team tab; the file switches to `tab` and `layout
/// apply` moves each to a tab of its own, in order.
#[test]
fn a_new_placement_moves_running_agents() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "files", "git"],
        &[
            ("pl", "team"),
            ("pb", "team"),
            ("p1", "team"),
            ("p2", "team"),
            ("p4", "team"),
            ("pf", "files"),
            ("pg", "git"),
        ],
    );
    let p = project(d.path(), &w, "pane");
    let r = agentcmd::running(&p).unwrap();
    assert!(
        apply(&p, &r, true).unwrap().is_empty(),
        "pane: all home already"
    );
    project(d.path(), &w, "tab");
    let moved = apply(&p, &r, true).unwrap();
    assert_eq!(moved.len(), 3, "{moved:?}");
    assert_eq!(
        w.labels(),
        ["team", "worker-1", "worker-2", "reviewer", "files", "git"]
    );
    assert_eq!(w.tab_of("p1").as_deref(), Some("worker-1"));
    assert_eq!(w.tab_of("pl").as_deref(), Some("team"));
    assert_eq!(w.tab_of("pb").as_deref(), Some("team"), "the board stays");
    // Then `role`: workers share a tab, the reviewer gets `reviewers`.
    project(d.path(), &w, "role");
    apply(&p, &r, true).unwrap();
    assert_eq!(w.labels(), ["team", "workers", "reviewers", "files", "git"]);
    assert_eq!(w.tab_of("p2").as_deref(), Some("workers"));
    // And back to `pane`.
    project(d.path(), &w, "pane");
    apply(&p, &r, true).unwrap();
    assert_eq!(w.labels(), ["team", "files", "git"]);
    assert_eq!(w.tab_of("p4").as_deref(), Some("team"));
}

#[test]
fn hide_and_show_round_trip_recreates_the_own_tab() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "worker-1", "files"],
        &[
            ("pl", "team"),
            ("pb", "team"),
            ("p1", "worker-1"),
            ("pf", "files"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    agentcmd::hide(
        &p,
        agentcmd::HideArgs {
            agent: "worker-1".into(),
        },
        true,
    )
    .unwrap();
    assert_eq!(w.tab_of("p1").as_deref(), Some("hidden"));
    assert_eq!(
        w.labels(),
        ["team", "files", "hidden"],
        "its own tab closed"
    );
    agentcmd::show(
        &p,
        agentcmd::ShowArgs {
            agent: Some("worker-1".into()),
            all: false,
        },
        true,
    )
    .unwrap();
    assert_eq!(w.tab_of("p1").as_deref(), Some("worker-1"));
    assert_eq!(
        w.labels(),
        ["team", "worker-1", "files"],
        "recreated in its place"
    );
}

#[test]
fn stop_closes_the_agents_own_tab() {
    let d = tempfile::tempdir().unwrap();
    // A shell the human split into worker-1's tab goes with it.
    let w = world(
        d.path(),
        &["team", "worker-1", "worker-2"],
        &[
            ("pl", "team"),
            ("p1", "worker-1"),
            ("px", "worker-1"),
            ("p2", "worker-2"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    agentcmd::stop(
        &p,
        agentcmd::StopArgs {
            agent: "worker-1".into(),
            force: false,
        },
        true,
    )
    .unwrap();
    assert_eq!(w.labels(), ["team", "worker-2"]);
    assert_eq!(w.c.calls("tab.close").len(), 1);
    // Pane placement: the shared tab stays.
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team"],
        &[("pl", "team"), ("p1", "team"), ("p2", "team")],
    );
    let p = project(d.path(), &w, "pane");
    agentcmd::stop(
        &p,
        agentcmd::StopArgs {
            agent: "worker-1".into(),
            force: false,
        },
        true,
    )
    .unwrap();
    assert_eq!(w.labels(), ["team"]);
    assert!(w.c.calls("tab.close").is_empty());
}

#[test]
fn agent_place_moves_now_and_saves() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "worker-1", "worker-2", "reviewer", "files"],
        &[
            ("pl", "team"),
            ("p1", "worker-1"),
            ("p2", "worker-2"),
            ("p4", "reviewer"),
            ("pf", "files"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    let args = PlaceArgs {
        agents: vec!["worker-1".into(), "worker-2".into()],
        to: "pane".into(),
        tab: Some("duo".into()),
        layout: Some("columns".into()),
        save: true,
    };
    assert_eq!(place_as_lead(&p, args, true).unwrap(), 0);
    assert_eq!(w.tab_of("p1").as_deref(), Some("duo"));
    assert_eq!(w.tab_of("p2").as_deref(), Some("duo"));
    assert_eq!(w.labels(), ["team", "reviewer", "duo", "files"]);
    let duo = runtime_tabs(&p);
    assert_eq!(duo.len(), 1);
    assert_eq!(duo[0].layout, Preset::Columns);
    // Saved: the tab and both agents (added to the file) placed in it.
    let file = Team::load_or_default(&p.root).unwrap();
    let tab = file
        .tabs
        .iter()
        .find(|t| t.name == "duo")
        .expect("duo saved");
    assert_eq!(tab.layout, Preset::Columns);
    for n in ["worker-1", "worker-2"] {
        let a = file.agents.iter().find(|a| a.name == n).expect(n);
        assert_eq!(
            (a.tab.as_str(), a.placement),
            ("duo", Some(Placement::Pane))
        );
    }
    let src = std::fs::read_to_string(d.path().join("jonggrang.yaml")).unwrap();
    assert!(src.contains("placement: tab"), "other keys stay: {src}");
    // Back to a tab each, for everyone.
    let args = PlaceArgs {
        agents: vec!["all".into()],
        to: "tab".into(),
        tab: None,
        layout: None,
        save: false,
    };
    place_as_lead(&p, args, true).unwrap();
    assert_eq!(
        w.labels(),
        ["team", "worker-1", "worker-2", "reviewer", "files"]
    );
    // Refused: the lead, --tab without pane.
    let bad = |agents: &[&str], to: &str, tab: Option<&str>| PlaceArgs {
        agents: agents.iter().map(|s| s.to_string()).collect(),
        to: to.into(),
        tab: tab.map(Into::into),
        layout: None,
        save: false,
    };
    assert!(place_as_lead(&p, bad(&["lead"], "tab", None), true).is_err());
    assert!(place_as_lead(&p, bad(&["worker-1"], "tab", Some("x")), true).is_err());
    assert!(place_as_lead(&p, bad(&["worker-1"], "pane", Some("files")), true).is_err());
    assert!(place_as_lead(&p, bad(&["worker-1"], "pane", Some("hidden")), true).is_err());
}

#[test]
fn compact_in_tab_placement_hides_nothing() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "worker-1"],
        &[("pl", "team"), ("pb", "team"), ("p1", "worker-1")],
    );
    let p = project(d.path(), &w, "tab");
    assert_eq!(crate::compact::run(&p, "on", true).unwrap(), 0);
    assert!(w.c.calls("pane.move").is_empty());
    assert!(p.ledger.hidden_agents().unwrap().is_empty());
    assert_eq!(w.labels(), ["team", "worker-1"]);
    // Pane placement keeps hiding workers.
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team"],
        &[("pl", "team"), ("pb", "team"), ("p1", "team")],
    );
    let p = project(d.path(), &w, "pane");
    crate::compact::run(&p, "on", true).unwrap();
    assert!(!p.ledger.hidden_agents().unwrap().is_empty());
}

#[test]
fn a_new_agents_tab_goes_in_the_live_team() {
    let mut t = Team::parse(TEAM).unwrap();
    let tab = ensure_tab(&mut t, &[], Placement::Tab, "worker-3", Role::Worker).unwrap();
    assert!(tab.synthetic && tab.name == "worker-3");
    assert_eq!(t.tabs[1].name, "worker-3");
    assert!(ensure_tab(&mut t, &[], Placement::Pane, "worker-4", Role::Worker).is_none());
    let r = ensure_tab(&mut t, &[], Placement::Role, "rev", Role::Reviewer).unwrap();
    assert_eq!(r.name, "reviewers");
}

/// e2e/05-placement-order: a second `agent add` put worker-2 before
/// worker-1 (ensure_tab inserted the new tab right after the main tab).
#[test]
fn a_tab_added_later_sorts_in_among_the_placed_ones() {
    let names = |t: &Team| t.tabs.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
    let a = |n: &str, r: Role| (n.to_string(), r, Placement::Tab);
    let file = Team::parse(TEAM).unwrap();
    // `up` placed the reviewer; worker-1 was added: the live team.
    let mut placed = vec![a("reviewer", Role::Reviewer), a("worker-1", Role::Worker)];
    let mut t = with_tabs(&file, &placed, &[]);
    assert_eq!(names(&t), ["team", "worker-1", "reviewer", "files", "git"]);
    // `agent add` of worker-2, then worker-10 and worker-9 (numeric order).
    for n in ["worker-2", "worker-10", "worker-9"] {
        let tab = ensure_tab(&mut t, &placed, Placement::Tab, n, Role::Worker).unwrap();
        assert_eq!(tab.name, n);
        placed.push(a(n, Role::Worker));
    }
    assert_eq!(
        names(&t),
        [
            "team",
            "worker-1",
            "worker-2",
            "worker-9",
            "worker-10",
            "reviewer",
            "files",
            "git"
        ]
    );
    // A second reviewer goes after the first, before the file's tabs.
    ensure_tab(
        &mut t,
        &placed,
        Placement::Tab,
        "reviewer-2",
        Role::Reviewer,
    )
    .unwrap();
    assert_eq!(
        names(&t),
        [
            "team",
            "worker-1",
            "worker-2",
            "worker-9",
            "worker-10",
            "reviewer",
            "reviewer-2",
            "files",
            "git"
        ]
    );
    // An already placed tab keeps its settings when it is re-sorted.
    let mut t = with_tabs(&file, &placed, &[]);
    t.tabs
        .iter_mut()
        .find(|x| x.name == "worker-2")
        .unwrap()
        .layout = Preset::Columns;
    let t = with_tabs(
        &t,
        &[a("worker-1", Role::Worker), a("worker-2", Role::Worker)],
        &[],
    );
    let w2 = t.tabs.iter().find(|x| x.name == "worker-2").unwrap();
    assert_eq!(w2.layout, Preset::Columns);
    assert_eq!(t.tabs.iter().filter(|x| x.name == "worker-2").count(), 1);
}

/// The calls that change the workspace.
fn changes(w: &World) -> usize {
    [
        "pane.move",
        "tab.create",
        "tab.move",
        "tab.close",
        "pane.close",
        "tab.rename",
    ]
    .iter()
    .map(|m| w.c.calls(m).len())
    .sum()
}

/// A workspace missing files and git, worker-1 moved into the team tab and
/// a shell the user split into it, another shell in a tab of their own.
fn messed_up(dir: &std::path::Path) -> (World, Project) {
    let w = world(
        dir,
        &["team", "worker-2", "reviewer", "notes"],
        &[
            ("pl", "team"),
            ("pb", "team"),
            ("p1", "team"),
            ("px", "team"),
            ("p2", "worker-2"),
            ("p4", "reviewer"),
            ("pn", "notes"),
        ],
    );
    let p = project(dir, &w, "tab");
    (w, p)
}

#[test]
fn layout_reset_plans_reopen_move_gather_and_keep() {
    let d = tempfile::tempdir().unwrap();
    let (w, p) = messed_up(d.path());
    let r = agentcmd::running(&p).unwrap();
    let team = team_of(&p);
    let plan = reset::plan(&team, &reset::survey(&p, &r, &team).unwrap());
    assert!(!plan.compact_off);
    assert_eq!(plan.reopen, ["files", "git"], "the board is there");
    assert_eq!(
        plan.moves,
        [reset::Move {
            name: "worker-1".into(),
            from: "team".into(),
            to: "worker-1".into()
        }]
    );
    assert_eq!(
        plan.gather
            .iter()
            .map(|u| u.pane.as_str())
            .collect::<Vec<_>>(),
        ["px"]
    );
    assert_eq!(
        plan.keep
            .iter()
            .map(|u| (u.pane.as_str(), u.tab.as_str()))
            .collect::<Vec<_>>(),
        [("pn", "notes")]
    );
    let lines = plan.lines();
    assert_eq!(
        lines,
        [
            "Reopen: files, git",
            "Move: worker-1 team → worker-1",
            "Gather: shell px (team) → tab extra",
            "Keep: shell pn in notes",
        ]
    );
    assert_eq!(changes(&w), 0, "planning changes nothing");
}

#[test]
fn layout_reset_knows_viewer_panes_the_team_file_does_not_list() {
    // A changes tab `jonggrang changes` opened (the file has none), an
    // issues viewer `tab new` recorded in a tab renamed "mine", and a shell
    // the user split off the changes viewer.
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "worker-2", "reviewer", "changes", "mine"],
        &[
            ("pl", "team"),
            ("pb", "team"),
            ("p1", "team"),
            ("p2", "worker-2"),
            ("p4", "reviewer"),
            ("pc", "changes"),
            ("ps", "changes"),
            ("pi", "mine"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    p.ledger
        .set_meta(
            "pane.launch:pi",
            r#"{"kind":"viewer","command":"x","title":"issues"}"#,
        )
        .unwrap();
    let r = agentcmd::running(&p).unwrap();
    let team = team_of(&p);
    let plan = reset::plan(&team, &reset::survey(&p, &r, &team).unwrap());
    assert_eq!(
        plan.keep
            .iter()
            .map(|u| u.pane.as_str())
            .collect::<Vec<_>>(),
        ["ps"],
        "the viewers are jonggrang's, the split shell the user's"
    );
}

#[test]
fn layout_reset_dry_run_changes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (w, p) = messed_up(d.path());
    p.ledger.set_meta("layout.live.team", "grid right").unwrap();
    let before = w.labels();
    reset::run(&p, true, true).unwrap();
    assert_eq!(changes(&w), 0);
    assert_eq!(w.labels(), before);
    assert_eq!(
        p.ledger.get_meta("layout.live.team").unwrap().as_deref(),
        Some("grid right")
    );
}

#[test]
fn layout_reset_restores_the_workspace_and_keeps_user_panes() {
    let d = tempfile::tempdir().unwrap();
    let (w, p) = messed_up(d.path());
    p.ledger.set_meta("layout.live.team", "grid right").unwrap();
    reset::run(&p, false, true).unwrap();
    assert_eq!(w.tab_of("p1").as_deref(), Some("worker-1"));
    assert_eq!(w.tab_of("pl").as_deref(), Some("team"));
    assert_eq!(w.tab_of("pb").as_deref(), Some("team"), "the board stays");
    assert_eq!(
        w.tab_of("px").as_deref(),
        Some("extra"),
        "the user's shell is gathered"
    );
    assert_eq!(
        w.tab_of("pn").as_deref(),
        Some("notes"),
        "a user tab is kept"
    );
    assert_eq!(
        w.labels(),
        ["team", "worker-1", "worker-2", "reviewer", "files", "git", "notes", "extra"]
    );
    assert!(w.c.calls("pane.close").is_empty() && w.c.calls("tab.close").is_empty());
    assert_eq!(
        p.ledger.get_meta("layout.live.team").unwrap(),
        None,
        "preset from the file"
    );
    // Done: a second run has nothing to change.
    let r = agentcmd::running(&p).unwrap();
    let team = team_of(&p);
    let again = reset::plan(&team, &reset::survey(&p, &r, &team).unwrap());
    assert!(!again.changes(), "{:?}", again.lines());
}

#[test]
fn layout_reset_turns_compact_off_shows_hidden_and_reopens_the_board() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "worker-1", "worker-2", "reviewer", "files", "git"],
        &[
            ("pl", "team"),
            ("p1", "worker-1"),
            ("p2", "worker-2"),
            ("p4", "reviewer"),
            ("pf", "files"),
            ("pg", "git"),
        ],
    );
    let p = project(d.path(), &w, "tab");
    agentcmd::hide(
        &p,
        agentcmd::HideArgs {
            agent: "worker-2".into(),
        },
        true,
    )
    .unwrap();
    p.ledger
        .set_meta("compact.state", r#"{"at":1,"hid":[],"board":null}"#)
        .unwrap();
    let r = agentcmd::running(&p).unwrap();
    let team = team_of(&p);
    let plan = reset::plan(&team, &reset::survey(&p, &r, &team).unwrap());
    assert!(plan.compact_off);
    assert_eq!(plan.reopen, ["board"], "pb is gone");
    assert_eq!(plan.show, ["worker-2"]);
    assert_eq!(
        &plan.lines()[..3],
        ["Compact: off", "Reopen: board", "Show: worker-2"]
    );
    reset::run(&p, false, true).unwrap();
    assert!(!crate::compact::is_on(&p), "compact is off");
    assert_eq!(w.tab_of("p2").as_deref(), Some("worker-2"), "shown again");
    let board = crate::link::board_pane(&p.root).unwrap();
    assert_ne!(board, "pb", "a new board pane is recorded");
    assert_eq!(
        w.tab_of(&board).as_deref(),
        Some("team"),
        "pulled into its tab"
    );
}

/// `board hide` parks the board pane in the `hidden` tab (it keeps
/// running) and runs its team tab with `board: none`; `board show` puts it
/// back and restores the tab's layout. Twice is a no-op either way.
#[test]
fn board_hide_and_show_in_a_team_tab() {
    let d = tempfile::tempdir().unwrap();
    let w = world(d.path(), &["team"], &[("pl", "team"), ("pb", "team")]);
    let p = project(d.path(), &w, "tab");
    let live = |p: &Project| p.ledger.get_meta("layout.live.team").unwrap();
    let st = board::hide(&p, true).unwrap().unwrap();
    assert_eq!(w.tab_of("pb").as_deref(), Some(HIDDEN_TAB_LABEL));
    assert_eq!(st.tab, "team");
    assert_eq!(st.place.as_deref(), Some("right"));
    assert_eq!(live(&p).as_deref(), Some("main-top none"));
    assert!(board::hidden(&p).is_some());
    assert!(board::hide(&p, true).unwrap().is_none(), "already hidden");
    assert!(
        w.c.calls("pane.close").is_empty(),
        "the board keeps running"
    );

    assert_eq!(board::show(&p, true).unwrap().as_deref(), Some("team"));
    assert_eq!(w.tab_of("pb").as_deref(), Some("team"));
    assert_eq!(live(&p), None, "the tab's layout is back");
    assert!(board::hidden(&p).is_none());
    assert!(board::show(&p, true).unwrap().is_none(), "already shown");
}

/// In a tab that does not place the board (split off by hand), it goes
/// back beside its old neighbour with the same direction and ratio; a tab
/// closed meanwhile is reopened.
#[test]
fn board_goes_back_beside_its_neighbour_or_into_a_reopened_tab() {
    let d = tempfile::tempdir().unwrap();
    let w = world(
        d.path(),
        &["team", "misc"],
        &[("pl", "team"), ("p9", "misc"), ("pb", "misc")],
    );
    let p = project(d.path(), &w, "tab");
    let st = board::hide(&p, true).unwrap().unwrap();
    assert_eq!(st.place, None);
    let slot = st.slot.unwrap();
    assert_eq!(
        (slot.beside.as_str(), slot.direction.as_str()),
        ("p9", "right")
    );
    assert_eq!(board::run(&p, "toggle", true).unwrap(), 0);
    assert_eq!(w.tab_of("pb").as_deref(), Some("misc"));
    let mv = w.c.calls("pane.move");
    let back = &mv.last().unwrap()["params"]["destination"];
    assert_eq!(back["target_pane_id"], "p9");
    assert_eq!(back["split"], "right");
    assert!((back["ratio"].as_f64().unwrap() - 0.64).abs() < 1e-6);

    // Hidden while its tab closes: `show` reopens the tab.
    board::hide(&p, true).unwrap().unwrap();
    w.panes.lock().unwrap().retain(|x| x.0 != "p9");
    w.tabs.lock().unwrap().retain(|t| t.1 != "misc");
    board::show(&p, true).unwrap();
    assert_eq!(w.tab_of("pb").as_deref(), Some("misc"));
}
