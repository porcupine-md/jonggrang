//! The board's PEERS view (`p`, docs/board.md "Peers"): one row per paired
//! server, the proxy tasks delegated to or from peers and the last lines of
//! `jonggrang peer log`. Read-only: pairing, mode, scope and revoke stay
//! with `jonggrang peer`.
//!
//! The rows are `jonggrang peer list`'s ([`crate::peer::rows`], its scope
//! and online columns included), the queued/expired counts are `link_list`'s
//! ([`jg_core::SqliteLedger::peer_counts`]) and shared agents are read the
//! way `link_list` reads them ([`jg_core::peermsg::peer_agents`]). That last
//! read waits on the peer, so [`collector`] gathers everything on its own
//! thread and the board only copies the last [`PeersData`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jg_core::peertask::PeerTask;
use jg_core::SqliteLedger;
use jg_tunnel::peer::peers_path;
use jg_tunnel::store::TunnelDir;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::{ago, dim, padr, theme};

/// How many `peer log` lines the view shows.
pub const LOG_LINES: usize = 12;
/// How many proxy tasks (newest first) the view shows.
pub const TASK_ROWS: usize = 30;
/// How often the collector reads peers again.
const EVERY: Duration = Duration::from_secs(5);

/// One paired (or being removed) server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeerRow {
    pub name: String,
    /// What it may do here / what it lets us do there (empty: removing).
    pub granted: String,
    pub received: String,
    /// `peer list`'s SCOPE text.
    pub scope: String,
    pub transport: String,
    /// `peer list`'s ONLINE text (`yes/iroh`, `no`, `daemon?`).
    pub online: String,
    /// `active`, `removing (revoke pending)`, `revoked by peer`, `expired`.
    pub state: String,
    /// Envelopes from this project waiting for it / dropped undelivered.
    pub queued: u64,
    pub expired: u64,
    /// Its agents when it shares them (`None`: not shared): names, or
    /// `unavailable: …`, or `not read yet` until the view has been open.
    pub agents: Option<String>,
}

/// Everything the PEERS view shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeersData {
    pub rows: Vec<PeerRow>,
    /// Proxy tasks, both directions, newest first.
    pub tasks: Vec<PeerTask>,
    /// The last `peer log` lines: (unix seconds, text without the time).
    pub log: Vec<(i64, String)>,
}

/// The view's data, or `None` when this server has no peer (the board then
/// hides the view and its key). `agents`: also read shared agents (one
/// board read per sharing, online peer; only while the view is open).
pub fn collect(dir: &TunnelDir, ledger: &SqliteLedger, agents: bool) -> Option<PeersData> {
    let file = peers_path(dir);
    if !file.exists() {
        return None;
    }
    let rows = crate::peer::rows(dir).ok()?;
    if rows.is_empty() {
        return None;
    }
    let counts = ledger.peer_counts().unwrap_or_default();
    let refs = jg_core::peermsg::load_peers(&file);
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let rows = rows
        .iter()
        .map(|r| {
            let id = r["id"].as_str().unwrap_or_default();
            let c = counts.iter().find(|c| c.peer == id);
            let shared = r["received_agents"] == true;
            let agents = match refs.iter().find(|p| p.id == id) {
                _ if !shared => None,
                Some(p) if agents && r["state"] == "active" && r["online"].is_string() => {
                    Some(agents_text(&jg_core::peermsg::peer_agents(&file, p)))
                }
                _ if !r["online"].is_string() => Some("unavailable: offline".into()),
                _ => Some("not read yet".into()),
            };
            PeerRow {
                name: s(&r["name"]),
                granted: s(&r["granted"]),
                received: s(&r["received"]),
                scope: crate::peer::scope_text(r),
                transport: s(&r["transport"]),
                online: crate::peer::online_text(r),
                state: s(&r["state"]),
                queued: c.map_or(0, |c| c.queued),
                expired: c.map_or(0, |c| c.expired),
                agents,
            }
        })
        .collect();
    let mut tasks = ledger.peer_tasks(None).unwrap_or_default();
    tasks.sort_by_key(|t| std::cmp::Reverse(t.updated));
    tasks.truncate(TASK_ROWS);
    let log = crate::peer::log(dir, LOG_LINES)
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let line = crate::tunnel::log_line(e);
            let text = line
                .strip_prefix(&e.ts.to_string())
                .unwrap_or(&line)
                .trim()
                .to_string();
            (e.ts as i64, text)
        })
        .collect();
    Some(PeersData { rows, tasks, log })
}

/// `peer_agents`' answer as one line: names with role and status.
fn agents_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) if a.is_empty() => "none".into(),
        Value::Array(a) => a
            .iter()
            .map(|r| {
                let name = r["address"].as_str().or(r["name"].as_str()).unwrap_or("?");
                let what: Vec<&str> = [r["role"].as_str(), r["status"].as_str()]
                    .into_iter()
                    .flatten()
                    .collect();
                if what.is_empty() {
                    name.to_string()
                } else {
                    format!("{name} ({})", what.join(", "))
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => "none".into(),
    }
}

/// What the board thread and the collector share.
#[derive(Default)]
pub struct Shared {
    pub data: Mutex<Option<Arc<PeersData>>>,
    /// The PEERS view is open: read shared agents too, and at once.
    pub open: AtomicBool,
    /// Read again now (the view was just opened).
    pub poke: AtomicBool,
    pub stop: AtomicBool,
}

impl Shared {
    pub fn get(&self) -> Option<Arc<PeersData>> {
        self.data.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the PEERS view is open now; opening it reads at once (with
    /// shared agents).
    pub fn opened(&self, open: bool) {
        if open && !self.open.swap(true, Ordering::Relaxed) {
            self.poke.store(true, Ordering::Relaxed);
        } else if !open {
            self.open.store(false, Ordering::Relaxed);
        }
    }
}

/// The collector loop (its own thread): every few seconds, or at once when
/// poked, until `stop`. No tunnel dir (no HOME): nothing to show.
pub fn collector(ledger: &SqliteLedger, shared: &Shared) {
    let Ok(dir) = crate::tunnel::dir() else {
        return;
    };
    let mut next = Instant::now();
    while !shared.stop.load(Ordering::Relaxed) {
        if Instant::now() >= next || shared.poke.swap(false, Ordering::Relaxed) {
            let d = collect(&dir, ledger, shared.open.load(Ordering::Relaxed));
            *shared.data.lock().unwrap_or_else(|e| e.into_inner()) = d.map(Arc::new);
            next = Instant::now() + EVERY;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn status_color(st: &str) -> ratatui::style::Color {
    match st {
        "done" => theme::ok(),
        "running" | "claimed" | "accepted" => theme::info(),
        "waiting" | "approval" | "offered" => theme::warn(),
        "review" | "blocked" | "refused" | "revoked" | "expired" => theme::error(),
        _ => theme::muted(),
    }
}

/// The view's body lines (the pager adds the title and hints).
pub fn body(d: &PeersData, now: i64, width: u16) -> Vec<Line<'static>> {
    let mut b: Vec<Line<'static>> = Vec::new();
    let head = |t: &str| Line::styled(format!(" {t}"), Style::new().fg(theme::accent()).bold());
    b.push(Line::styled(
        format!(
            " {:<14} {:<21} {:<9} {:<9} {:>6} {:>7}  STATE",
            "NAME", "MODE here / there", "TRANSPORT", "ONLINE", "QUEUED", "EXPIRED"
        ),
        dim(),
    ));
    for r in &d.rows {
        let mode = if r.granted.is_empty() {
            "-".to_string()
        } else {
            format!("{} / {}", r.granted, r.received)
        };
        let online_c = if r.online.starts_with("yes") {
            theme::ok()
        } else {
            theme::warn()
        };
        let state_c = if r.state == "active" {
            theme::ok()
        } else {
            theme::error()
        };
        let n = |v: u64, w: usize, warn: bool| {
            let c = if v > 0 && warn {
                theme::warn()
            } else {
                theme::muted()
            };
            Span::styled(format!("{v:>w$}"), Style::new().fg(c))
        };
        b.push(Line::from(vec![
            Span::styled(
                format!(" {} ", padr(&format!("@{}", r.name), 14)),
                Style::new().bold(),
            ),
            Span::raw(format!("{} ", padr(&mode, 21))),
            Span::raw(format!("{} ", padr(&r.transport, 9))),
            Span::styled(
                format!("{} ", padr(&r.online, 9)),
                Style::new().fg(online_c),
            ),
            n(r.queued, 6, true),
            Span::raw(" "),
            n(r.expired, 7, true),
            Span::styled(format!("  {}", r.state), Style::new().fg(state_c)),
        ]));
        b.push(Line::from(vec![
            Span::styled("     scope ", dim()),
            Span::raw(r.scope.clone()),
        ]));
        if let Some(a) = &r.agents {
            let w = (width as usize).saturating_sub(13).max(20);
            b.push(Line::from(vec![
                Span::styled("     agents ", dim()),
                Span::raw(crate::style::trunc(a, w)),
            ]));
        }
    }
    b.push(Line::raw(""));
    b.push(head("PROXY TASKS"));
    if d.tasks.is_empty() {
        b.push(Line::styled(
            "   none delegated to or from a peer (`task_add {board: \"@peer\"}`)",
            dim(),
        ));
    }
    for t in &d.tasks {
        let dir = if t.dir == "out" { "to" } else { "from" };
        let id = t.proxy_id();
        let mut spans = vec![
            Span::styled(format!(" {:>4} ", ago(now, t.updated)), dim()),
            Span::styled(format!("{:<4} ", dir), dim()),
            Span::styled(format!("{} ", padr(&id, 24)), Style::new().bold()),
            Span::styled(
                format!("{} ", padr(&t.status, 9)),
                Style::new().fg(status_color(&t.status)),
            ),
            Span::raw(t.offer.title.clone()),
        ];
        if t.dir == "in" && !t.local_id.is_empty() {
            spans.push(Span::styled(format!("  → {}", t.local_id), dim()));
        }
        if !t.reason.is_empty() {
            spans.push(Span::styled(format!("  ({})", t.reason), dim()));
        }
        b.push(Line::from(spans));
    }
    b.push(Line::raw(""));
    b.push(head(&format!("PEER LOG (last {LOG_LINES})")));
    if d.log.is_empty() {
        b.push(Line::styled("   no peer events yet", dim()));
    }
    for (ts, text) in &d.log {
        b.push(Line::from(vec![
            Span::styled(format!(" {:>4} ", ago(now, *ts)), dim()),
            Span::raw(text.clone()),
        ]));
    }
    b
}

/// The view's title line.
pub fn title(d: &PeersData) -> Line<'static> {
    Line::from(vec![
        Span::styled(" PEERS ", theme::on(theme::accent()).bold()),
        Span::styled(
            format!(
                "  {} peer(s) · read-only: pair, scope and revoke with `jonggrang peer`",
                d.rows.len()
            ),
            dim(),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_text_lists_names_or_the_reason() {
        assert_eq!(agents_text(&Value::from("not shared")), "not shared");
        assert_eq!(agents_text(&serde_json::json!([])), "none");
        let v = serde_json::json!([
            {"name": "lead", "address": "lead@bob", "role": "lead", "status": "idle"},
            {"name": "w1", "address": "w1@bob"},
        ]);
        assert_eq!(agents_text(&v), "lead@bob (lead, idle), w1@bob");
    }

    /// No peers file, or an empty one: no view. A paired peer becomes a
    /// row with `peer list`'s scope and online text (no daemon here), its
    /// shared agents unavailable while offline, and its log lines.
    #[test]
    fn collect_reads_peer_list_rows_and_the_peer_log() {
        use jg_tunnel::peer::{Peer, PeerMode, PeerStore};
        let tmp = tempfile::tempdir().unwrap();
        let proj = crate::project::open_unchecked(tmp.path()).unwrap();
        let dir = TunnelDir::new(tmp.path().join("tunnel"));
        assert_eq!(collect(&dir, &proj.ledger, false), None);
        let file = peers_path(&dir);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        PeerStore::default().save(&file).unwrap();
        assert_eq!(collect(&dir, &proj.ledger, false), None);
        let id = "b".repeat(64);
        let mut store = PeerStore::default();
        store.peers.push(Peer {
            id: id.clone(),
            name: "bob".into(),
            iroh: None,
            lite: vec![],
            transport: None,
            granted: PeerMode::ReadOnly,
            received: PeerMode::Control,
            projects: vec!["api".into()],
            added: 0,
            expires: None,
            revoked_by_peer: false,
            received_projects: Some(vec!["web".into()]),
            agents: true,
            received_agents: true,
        });
        store.save(&file).unwrap();
        let mut e = jg_tunnel::store::Event::new("connect");
        e.device = Some(id);
        e.name = Some("bob".into());
        jg_tunnel::store::log_event(&dir.log(), &e.kind("peer")).unwrap();
        let d = collect(&dir, &proj.ledger, true).unwrap();
        let r = &d.rows[0];
        assert_eq!(r.name, "bob");
        assert_eq!(
            (r.granted.as_str(), r.received.as_str()),
            ("read-only", "control")
        );
        assert_eq!(r.scope, "api +agents / there: web +agents");
        assert_eq!(r.online, "daemon?");
        assert_eq!(r.state, "active");
        assert_eq!(r.agents.as_deref(), Some("unavailable: offline"));
        assert!(d.tasks.is_empty());
        assert_eq!(d.log.len(), 1);
        assert!(d.log[0].1.starts_with("connect"), "{:?}", d.log);
        assert!(d.log[0].1.contains("bob"), "{:?}", d.log);
    }
}
