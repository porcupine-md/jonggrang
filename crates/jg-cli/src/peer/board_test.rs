use super::*;
use jg_core::peertask::Offer;
use jg_tunnel::peer::{board_view, serve_board, AckStatus, Envelope, Inbox, Peer, PeerMode};

fn full_board() -> Value {
    json!({
        "tasks": [
            {"id": "api-schema", "title": "Users schema", "status": "done", "assignee": "worker-1",
             "goal": "secret goal", "paths": ["src/**"], "accept": "cargo test"},
            {"id": "api-routes", "title": "Routes", "status": "running", "assignee": "worker-2",
             "deps": ["api-schema"]},
            {"id": "api-docs", "title": "Docs", "status": "approval", "assignee": "worker-1"},
        ],
        "approvals": [{"id": "api-docs", "title": "Docs", "assignee": "worker-1",
                       "lanes": [{"lane": "code", "approved": true}, {"lane": "security", "approved": false}]}],
        "agents": [{"name": "worker-1", "role": "worker", "status": "busy", "task": "api-docs"}],
        "leases": [{"glob": "src/**", "task": "api-routes", "holder": "worker-2"}],
        "events": [{"kind": "x"}],
    })
}

fn peer(projects: &[&str]) -> Peer {
    Peer {
        id: "b".repeat(64),
        name: "b".into(),
        iroh: None,
        lite: vec![],
        transport: None,
        granted: PeerMode::ReadOnly,
        received: PeerMode::Control,
        projects: projects.iter().map(|p| p.to_string()).collect(),
        added: 0,
        expires: None,
        revoked_by_peer: false,
        received_projects: None,
        agents: false,
        received_agents: false,
    }
}

struct FakeBoards;

impl Inbox for FakeBoards {
    fn deliver(&self, _: &Peer, _: &Envelope) -> AckStatus {
        AckStatus::UnknownAgent
    }
    fn board(&self, _: &Peer, project: &str) -> Result<Value, String> {
        match project {
            "api" => Ok(full_board()),
            _ => Err("out_of_scope".into()),
        }
    }
}

#[test]
fn peer_board_view_keeps_only_what_the_scope_allows() {
    let v = board_view(&full_board(), "api", false);
    let text = v.to_string();
    for hidden in [
        "worker-1",
        "worker-2",
        "secret goal",
        "src/**",
        "cargo test",
        "leases",
        "events",
    ] {
        assert!(!text.contains(hidden), "{hidden} leaked: {text}");
    }
    assert_eq!(v["project"], "api");
    assert_eq!(v["agents_shared"], false);
    assert!(v.get("agents").is_none());
    assert_eq!(v["tasks"].as_array().unwrap().len(), 3);
    assert_eq!(v["tasks"][1]["deps"], json!(["api-schema"]));
    assert_eq!(v["counts"]["running"], 1);
    assert_eq!(v["approvals"][0]["lanes"][1]["lane"], "security");

    let shared = board_view(&full_board(), "api", true);
    assert_eq!(shared["agents"][0]["name"], "worker-1");
    assert_eq!(shared["tasks"][0]["assignee"], "worker-1");
    assert!(!shared.to_string().contains("src/**"));
}

#[test]
fn peer_board_is_served_only_for_projects_in_scope() {
    let p = peer(&["api"]);
    assert_eq!(
        serve_board(&p, &FakeBoards, "api").unwrap()["project"],
        "api"
    );
    assert_eq!(
        serve_board(&p, &FakeBoards, "other").unwrap_err(),
        "out_of_scope"
    );
    assert_eq!(
        serve_board(&p, &FakeBoards, "../api").unwrap_err(),
        "out_of_scope"
    );
    // Empty: every project in scope; one not readable shows its error.
    let p = peer(&["api", "web"]);
    let all = serve_board(&p, &FakeBoards, "").unwrap();
    let bs = boards_of(&all);
    assert_eq!(bs.len(), 2);
    assert_eq!(bs[0]["project"], "api");
    assert_eq!(bs[1]["error"], "out_of_scope");
    // No scope: nothing.
    let none = serve_board(&peer(&[]), &FakeBoards, "").unwrap();
    assert!(boards_of(&none).is_empty());
}

/// Agents leave only for a peer we share them with (`peer scope
/// --agents on`): name, role, status and task id, never more.
#[test]
fn peer_board_carries_agents_only_when_shared() {
    let mut p = peer(&["api"]);
    let off = serve_board(&p, &FakeBoards, "api").unwrap();
    assert_eq!(off["agents_shared"], false);
    assert!(off.get("agents").is_none());
    assert!(!off.to_string().contains("worker-1"));
    p.agents = true;
    let on = serve_board(&p, &FakeBoards, "").unwrap();
    let b = &boards_of(&on)[0];
    assert_eq!(b["agents_shared"], true);
    assert_eq!(
        b["agents"],
        json!([{"name": "worker-1", "role": "worker", "status": "busy", "task": "api-docs"}])
    );
    assert!(!on.to_string().contains("src/**"));
    // What link_list on the other side makes of it.
    let rows = jg_core::peermsg::peer_agent_rows("b", &on);
    assert_eq!(rows[0]["address"], "worker-1@b");
    assert_eq!(rows[0]["task"], "api-docs");
    let both = json!({"boards": [b, {"project": "web", "agents": [{"name": "lead"}]}]});
    let rows = jg_core::peermsg::peer_agent_rows("b", &both);
    assert_eq!(rows[0]["address"], "worker-1@b/api");
    assert_eq!(rows[1]["address"], "lead@b/web");
}

#[test]
fn status_peers_text_shows_shared_agents() {
    let mut s = sample();
    s[0].boards = vec![board_view(&full_board(), "api", true)];
    let got = peers_text(&s, 20_000);
    assert!(
        got.contains("agents: worker-1 (worker, busy api-docs)"),
        "{got}"
    );
    assert!(!got.contains("agents: not shared"), "{got}");
}

fn proxy(id: &str, status: &str, reason: &str) -> PeerTask {
    PeerTask {
        dir: "out".into(),
        peer: "a".repeat(64),
        peer_name: "a".into(),
        task_id: id.into(),
        local_id: String::new(),
        project: String::new(),
        offer: Offer {
            title: "Users schema".into(),
            ..Offer::default()
        },
        status: status.into(),
        reason: reason.into(),
        result: None,
        last_sent: String::new(),
        by: "lead".into(),
        at: 0,
        updated: 0,
    }
}

fn sample() -> Vec<PeerBoard> {
    let online = PeerBoard {
        name: "a".into(),
        id: "a".repeat(64),
        granted: "read-only".into(),
        received: "control".into(),
        online: Some("iroh".into()),
        daemon: true,
        state: "active".into(),
        last_seen: Some(19_990),
        queued: 0,
        boards: vec![board_view(&full_board(), "api", false)],
        unavailable: None,
        proxies: vec![proxy("users-schema", "running", "")],
        offers: vec![],
    };
    let offline = PeerBoard {
        name: "c".into(),
        id: "c".repeat(64),
        granted: "control".into(),
        received: "read-only".into(),
        online: None,
        daemon: true,
        state: "active".into(),
        last_seen: Some(20_000 - 3 * 3600),
        queued: 2,
        unavailable: Some("offline".into()),
        proxies: vec![proxy("ci-fix", "blocked", "needs a token")],
        offers: vec![proxy("lint", "offered", "")],
        ..PeerBoard::default()
    };
    vec![online, offline]
}

/// The PEERS section as text (no colors: stdout is not a terminal in tests).
#[test]
fn status_peers_text_snapshot() {
    let got = peers_text(&sample(), 20_000);
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/snapshots/status_peers.txt");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(got, want, "UPDATE_SNAPSHOTS=1 to accept");
    assert!(got.contains("offline, last seen 3h ago"), "{got}");
    assert!(got.contains("2 queued"), "{got}");
    assert!(got.contains("agents: not shared"), "{got}");
    assert!(!got.contains("worker-1"), "{got}");
}

#[test]
fn status_peers_text_without_peers() {
    let got = peers_text(&[], 0);
    assert!(got.contains("no peers"), "{got}");
}

#[test]
fn status_peers_json_shape() {
    let v = peers_json(&sample());
    assert_eq!(v[0]["online"], "iroh");
    assert_eq!(v[0]["boards"][0]["project"], "api");
    assert_eq!(v[0]["proxies"][0]["id"], "users-schema");
    assert_eq!(v[1]["online"], Value::Null);
    assert_eq!(v[1]["queued"], 2);
    assert_eq!(v[1]["unavailable"], "offline");
    assert_eq!(v[1]["offers"][0]["id"], "lint");
}

#[test]
fn peer_last_seen_ago() {
    assert_eq!(ago(100, 70), "30s ago");
    assert_eq!(ago(4000, 400), "1h ago");
    assert_eq!(ago(10, 100), "0s ago");
    assert_eq!(ago(3 * 86_400, 0), "3d ago");
}
