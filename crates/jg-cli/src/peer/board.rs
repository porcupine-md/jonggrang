//! `jonggrang status --peers`: the local board plus each peer's board as
//! far as the scope it gives us allows (docs/peers.md "Combined board").
//!
//! A peer's board is read over its live link through the tunnel daemon
//! (control op `peer_board`; on the wire `board_get` / `board`, cut to our
//! scope on the peer's side by `jg_tunnel::peer::board_view`). What this
//! side knows on its own is added per peer: the proxy tasks we delegated to
//! it, its offers waiting here, and the messages queued for it. An offline
//! peer shows "offline, last seen …" from `tunnel.log`.

use std::path::Path;

use anyhow::Result;
use jg_core::peertask::PeerTask;
use jg_core::SqliteLedger;
use jg_tunnel::ctl;
use jg_tunnel::peer::peers_path;
use jg_tunnel::store::{self, TunnelDir};
use serde_json::{json, Value};

use crate::style::{bold, error, info, muted, ok, warn};

/// One peer as `status --peers` shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeerBoard {
    pub name: String,
    pub id: String,
    /// What it may do here / what it lets us do there.
    pub granted: String,
    pub received: String,
    /// The live transport (`iroh`, `lite`); `None`: offline.
    pub online: Option<String>,
    /// The tunnel daemon runs here.
    pub daemon: bool,
    /// `active`, `expired`, `revoked by peer`.
    pub state: String,
    /// Unix seconds of its last link event in `tunnel.log`.
    pub last_seen: Option<u64>,
    /// Envelopes from this project waiting for it.
    pub queued: usize,
    /// Its boards in our scope there (each already cut to that scope).
    pub boards: Vec<Value>,
    /// Why there is no board (offline, older peer, no answer).
    pub unavailable: Option<String>,
    /// Tasks this project delegated to it (proxy tasks).
    pub proxies: Vec<PeerTask>,
    /// Its task offers waiting here.
    pub offers: Vec<PeerTask>,
}

/// Every paired peer with its board (read over the daemon when it runs).
pub fn collect(dir: &TunnelDir, ledger: &SqliteLedger) -> Result<Vec<PeerBoard>> {
    let rows = super::rows(dir)?;
    let log = store::read_log(&dir.log(), None).unwrap_or_default();
    let tasks = ledger.peer_tasks(None).unwrap_or_default();
    let sock = dir.ctl_socket();
    Ok(rows
        .iter()
        .map(|r| {
            let id = r["id"].as_str().unwrap_or_default().to_string();
            let mut pb = PeerBoard {
                name: r["name"].as_str().unwrap_or_default().into(),
                granted: r["granted"].as_str().unwrap_or_default().into(),
                received: r["received"].as_str().unwrap_or_default().into(),
                online: r["online"].as_str().map(str::to_string),
                daemon: r["daemon"].as_bool().unwrap_or(false),
                state: r["state"].as_str().unwrap_or_default().into(),
                last_seen: log
                    .iter()
                    .filter(|e| {
                        e.kind.as_deref() == Some("peer") && e.device.as_deref() == Some(&id)
                    })
                    .filter(|e| {
                        matches!(
                            e.event.as_str(),
                            "connect" | "disconnect" | "msg_in" | "board_in"
                        )
                    })
                    .map(|e| e.ts)
                    .max(),
                queued: ledger.peer_pending(&id).map(|q| q.len()).unwrap_or(0),
                proxies: tasks
                    .iter()
                    .filter(|t| t.dir == "out" && t.peer == id)
                    .cloned()
                    .collect(),
                offers: tasks
                    .iter()
                    .filter(|t| t.dir == "in" && t.peer == id && t.status == "offered")
                    .cloned()
                    .collect(),
                id,
                ..PeerBoard::default()
            };
            let (boards, why) = read_board(&sock, &pb);
            pb.boards = boards;
            pb.unavailable = why;
            pb
        })
        .collect())
}

fn read_board(sock: &Path, pb: &PeerBoard) -> (Vec<Value>, Option<String>) {
    if !pb.daemon {
        return (vec![], Some("the tunnel daemon is not running here".into()));
    }
    if pb.online.is_none() {
        return (vec![], Some("offline".into()));
    }
    let req = json!({"op": "peer_board", "peer": pb.id, "project": ""});
    match ctl::request(sock, &req) {
        Ok(v) => match (&v["board"], v["unavailable"].as_str()) {
            (_, Some(why)) => (vec![], Some(why.to_string())),
            (b, None) => (boards_of(b), None),
        },
        Err(e) => (vec![], Some(format!("{e:#}"))),
    }
}

/// The boards in an answer: `{"boards":[…]}` or one board.
pub fn boards_of(b: &Value) -> Vec<Value> {
    match b["boards"].as_array() {
        Some(a) => a.clone(),
        None if b.is_object() => vec![b.clone()],
        None => vec![],
    }
}

fn pt_json(t: &PeerTask) -> Value {
    json!({
        "id": t.task_id,
        "title": t.offer.title,
        "status": t.status,
        "reason": t.reason,
        "local": t.local_id,
        "by": t.by,
    })
}

/// `status --peers --json`: the `peers` array.
pub fn peers_json(peers: &[PeerBoard]) -> Value {
    json!(peers
        .iter()
        .map(|p| json!({
            "name": p.name,
            "id": p.id,
            "granted": p.granted,
            "received": p.received,
            "online": p.online,
            "daemon": p.daemon,
            "state": p.state,
            "last_seen": p.last_seen,
            "queued": p.queued,
            "boards": p.boards,
            "unavailable": p.unavailable,
            "proxies": p.proxies.iter().map(pt_json).collect::<Vec<_>>(),
            "offers": p.offers.iter().map(pt_json).collect::<Vec<_>>(),
        }))
        .collect::<Vec<_>>())
}

/// "3m ago", "2h ago", "4d ago".
pub fn ago(now: u64, then: u64) -> String {
    let s = now.saturating_sub(then);
    match s {
        0..=59 => format!("{s}s ago"),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86_399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86_400),
    }
}

fn status_mark(st: &str) -> String {
    match st {
        "done" => ok("✔"),
        "running" | "claimed" => info("●"),
        "waiting" => warn("◔"),
        "review" | "blocked" | "refused" | "revoked" => error("◆"),
        "approval" => warn("◇"),
        "cancelled" => muted("⊘"),
        _ => muted("○"),
    }
}

/// The PEERS section of `status --peers` (`now`: unix seconds).
pub fn peers_text(peers: &[PeerBoard], now: u64) -> String {
    let mut o = String::new();
    o.push_str(&format!("\n {}\n", bold("PEERS")));
    if peers.is_empty() {
        o.push_str(&format!(
            "   {}\n",
            muted("no peers (`jonggrang peer invite` on one server, `peer add` on the other)")
        ));
        return o;
    }
    for p in peers {
        let link = match (&p.online, p.state.as_str()) {
            (_, st) if st != "active" => error(st),
            (Some(t), _) => ok(&format!("online/{t}")),
            (None, _) => {
                let seen = p
                    .last_seen
                    .map(|t| format!("last seen {}", ago(now, t)))
                    .unwrap_or_else(|| "never seen".into());
                warn(&format!("offline, {seen}"))
            }
        };
        let mut head = vec![
            link,
            muted(&format!("{} here, {} there", p.granted, p.received)),
        ];
        if p.queued > 0 {
            head.push(warn(&format!("{} queued", p.queued)));
        }
        o.push_str(&format!(
            "   {}  {}\n",
            bold(&format!("@{}", p.name)),
            head.join(&muted(" · "))
        ));
        if let Some(why) = &p.unavailable {
            if p.online.is_some() || !p.daemon {
                o.push_str(&format!("     {}\n", muted(&format!("board: {why}"))));
            }
        }
        for b in &p.boards {
            board_text(&mut o, b);
        }
        if !p.proxies.is_empty() {
            o.push_str(&format!("     {}\n", muted("delegated from here:")));
            for t in &p.proxies {
                let mut line = format!(
                    "       {} {}@{}  {}  {}",
                    status_mark(&t.status),
                    t.task_id,
                    p.name,
                    t.status,
                    t.offer.title
                );
                if !t.reason.is_empty() {
                    line.push_str(&format!("  ({})", t.reason));
                }
                o.push_str(&line);
                o.push('\n');
            }
        }
        if !p.offers.is_empty() {
            o.push_str(&format!(
                "     {}\n",
                warn(&format!(
                    "{} task offer(s) waiting here: jonggrang peer offers",
                    p.offers.len()
                ))
            ));
        }
    }
    o
}

fn board_text(o: &mut String, b: &Value) {
    let project = b["project"].as_str().unwrap_or("?");
    if let Some(e) = b["error"].as_str() {
        o.push_str(&format!("     {}  {}\n", bold(project), muted(e)));
        return;
    }
    let tasks = b["tasks"].as_array().cloned().unwrap_or_default();
    let mut counts: Vec<(String, u64)> = b["counts"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default();
    counts.sort();
    let counts = counts
        .iter()
        .map(|(k, n)| format!("{n} {k}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut head = format!("{} tasks", tasks.len());
    if !counts.is_empty() {
        head.push_str(&format!(" · {counts}"));
    }
    if b["trimmed"] == true {
        head.push_str(" · finished tasks left out");
    }
    o.push_str(&format!("     {}  {}\n", bold(project), muted(&head)));
    let id_w = tasks
        .iter()
        .filter_map(|t| t["id"].as_str())
        .map(|s| s.chars().count())
        .max()
        .unwrap_or(2)
        .min(24);
    for t in &tasks {
        let st = t["status"].as_str().unwrap_or("?");
        let mut line = format!(
            "       {} {:<id_w$}  {:<9} {}",
            status_mark(st),
            t["id"].as_str().unwrap_or(""),
            st,
            t["title"].as_str().unwrap_or("")
        );
        if let Some(a) = t["assignee"].as_str() {
            line.push_str(&format!("  {}", muted(a)));
        }
        o.push_str(line.trim_end());
        o.push('\n');
    }
    for a in b["approvals"].as_array().into_iter().flatten() {
        let lanes = a["lanes"]
            .as_array()
            .map(|ls| {
                ls.iter()
                    .map(|l| {
                        let mark = if l["approved"] == true { "✔" } else { "…" };
                        format!("{} {mark}", l["lane"].as_str().unwrap_or("?"))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        o.push_str(&format!(
            "       {} {}  {}\n",
            warn("approval"),
            a["id"].as_str().unwrap_or(""),
            muted(&lanes)
        ));
    }
    match b["agents"].as_array() {
        Some(ags) => {
            let names = ags
                .iter()
                .map(|a| {
                    let mut what = vec![a["role"].as_str(), a["status"].as_str()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(", ");
                    if let Some(t) = a["task"].as_str() {
                        what.push_str(&format!(" {t}"));
                    }
                    format!("{} ({what})", a["name"].as_str().unwrap_or("?"))
                })
                .collect::<Vec<_>>()
                .join(", ");
            let names = if names.is_empty() {
                "none".into()
            } else {
                names
            };
            o.push_str(&format!("       {}\n", muted(&format!("agents: {names}"))));
        }
        None => o.push_str(&format!("       {}\n", muted("agents: not shared"))),
    }
}

/// Reads the tunnel dir and this project's ledger for `status --peers`.
pub fn collect_here(ledger: &SqliteLedger) -> Result<Vec<PeerBoard>> {
    let dir = crate::tunnel::dir()?;
    if !peers_path(&dir).exists() {
        return Ok(vec![]);
    }
    collect(&dir, ledger)
}

#[cfg(test)]
#[path = "board_test.rs"]
mod board_test;
