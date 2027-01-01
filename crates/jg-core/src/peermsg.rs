//! Messages to agents on paired servers (docs/peers.md "Messages across
//! servers"): `name@peer` addresses and the project's `peer_outbox`, the
//! durable store-and-forward queue behind the tunnel daemon's peer outbox.
//!
//! A row goes `queued` (written by `link_send`) → `sent` (numbered for the
//! peer link by the daemon) → `delivered` (the peer acked it into its
//! ledger), `refused` (a final refusal code, or the peer was removed) or
//! `expired` (still undelivered after `peers.outbox_expiry`, default 7d:
//! [`SqliteLedger::peer_expire_with`]). Rows survive restarts; the daemon
//! reads every project's queue.
use crate::{tx_emit, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};

/// Largest message body to a peer, after redaction (64 KiB, as the peer
/// stream allows).
pub const PEER_MAX_BODY: usize = 64 * 1024;

/// How long an envelope may wait undelivered before it expires, unless
/// `peers.outbox_expiry` in jonggrang.yaml says otherwise (7 days).
pub const OUTBOX_EXPIRY_DEFAULT: i64 = 7 * 86_400;

/// A `peers.outbox_expiry` value as seconds: `7d`, `12h`, `90m`, `45s`,
/// `2w` or a sum such as `1h30m`; a bare number is seconds. `0` or `never`:
/// `Ok(None)`, envelopes never expire.
pub fn parse_expiry(text: &str) -> std::result::Result<Option<i64>, String> {
    let t = text.trim();
    if t == "never" || (!t.is_empty() && t.chars().all(|c| c == '0')) {
        return Ok(None);
    }
    let bad = || format!("bad duration {t:?} (e.g. 7d, 12h, 90m, 0 for never)");
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        return t.parse::<i64>().map(Some).map_err(|_| bad());
    }
    let (mut total, mut num) = (0i64, String::new());
    for c in t.chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            'w' => 7 * 86_400,
            _ => return Err(bad()),
        };
        let n: i64 = num.parse().map_err(|_| bad())?;
        total = n
            .checked_mul(unit)
            .and_then(|v| total.checked_add(v))
            .ok_or_else(bad)?;
        num.clear();
    }
    if !num.is_empty() || t.is_empty() {
        return Err(bad());
    }
    Ok((total > 0).then_some(total))
}

/// `peers.outbox_expiry` in `<root>/jonggrang.yaml` as seconds (`None`:
/// never). Missing, or a value that does not parse: 7 days.
pub fn outbox_expiry(root: &Path) -> Option<i64> {
    let v = std::fs::read_to_string(root.join("jonggrang.yaml"))
        .ok()
        .and_then(|t| serde_yaml::from_str::<serde_yaml::Value>(&t).ok())
        .and_then(|v| v.get("peers")?.get("outbox_expiry").cloned());
    let text = match v {
        Some(serde_yaml::Value::String(s)) => s,
        Some(serde_yaml::Value::Number(n)) => n.to_string(),
        _ => return Some(OUTBOX_EXPIRY_DEFAULT),
    };
    parse_expiry(&text).unwrap_or(Some(OUTBOX_EXPIRY_DEFAULT))
}

/// Seconds in the largest whole unit: `7d`, `36h`, `90m`, `45s`.
pub fn fmt_age(secs: i64) -> String {
    for (u, n) in [("d", 86_400), ("h", 3600), ("m", 60)] {
        if secs >= n && secs % n == 0 {
            return format!("{}{u}", secs / n);
        }
    }
    format!("{secs}s")
}

/// Bring this feature's schema up to date (idempotent).
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS peer_outbox (
            id TEXT PRIMARY KEY,
            peer TEXT NOT NULL,
            peer_name TEXT NOT NULL,
            sender TEXT NOT NULL,
            recipient TEXT NOT NULL,
            project TEXT NOT NULL DEFAULT '',
            body TEXT NOT NULL,
            at INTEGER NOT NULL,
            seq INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL DEFAULT 'queued',
            reason TEXT NOT NULL DEFAULT '',
            updated INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS peer_outbox_peer_status ON peer_outbox(peer, status);",
    )?;
    // Envelope type: `msg`, or a phase 2 task envelope (`task_offer` …).
    let has: bool = conn
        .prepare("SELECT 1 FROM pragma_table_info('peer_outbox') WHERE name = 'kind'")?
        .exists([])?;
    if !has {
        conn.execute_batch("ALTER TABLE peer_outbox ADD COLUMN kind TEXT NOT NULL DEFAULT 'msg';")?;
    }
    crate::peertask::migrate(conn)
}

// ---- addresses -------------------------------------------------------------------

/// `name@peer` or `name@peer/project` (`*@peer`: every agent there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerAddr {
    /// The agent there (name or id), or `*`.
    pub name: String,
    /// The peer's local name (or id).
    pub peer: String,
    /// The project there; `None`: the peer picks its only project in scope.
    pub project: Option<String>,
}

impl std::fmt::Display for PeerAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{}", self.name, self.peer)?;
        if let Some(p) = &self.project {
            write!(f, "/{p}")?;
        }
        Ok(())
    }
}

/// A part of an address: not empty, no `..`, no blanks or control
/// characters, none of `/ \ @`, at most 128 bytes.
fn clean_part(s: &str, what: &str, star: bool) -> Result<()> {
    let bad = |why: &str| {
        Err(Error::Invalid(format!(
            "bad {what} {s:?} in address: {why}"
        )))
    };
    if s.is_empty() {
        return bad("empty");
    }
    if s.len() > 128 {
        return bad("too long");
    }
    if s.contains("..") || s == "." {
        return bad("no `.` or `..`");
    }
    if s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '@'))
    {
        return bad("no blanks, `/`, `\\` or `@`");
    }
    if s.contains('*') && !(star && s == "*") {
        return bad("`*` only alone, as the agent");
    }
    Ok(())
}

/// Parses `to`: `None` for a local address (no `@`), else the peer
/// address or why it is malformed.
pub fn parse_peer_addr(to: &str) -> Option<Result<PeerAddr>> {
    let to = to.trim();
    let (name, rest) = to.split_once('@')?;
    Some((|| {
        let (peer, project) = match rest.split_once('/') {
            Some((p, proj)) => (p, Some(proj)),
            None => (rest, None),
        };
        clean_part(name, "agent", true)?;
        clean_part(peer, "peer", false)?;
        if let Some(p) = project {
            clean_part(p, "project", false)?;
        }
        Ok(PeerAddr {
            name: name.to_string(),
            peer: peer.to_string(),
            project: project.map(str::to_string),
        })
    })())
}

// ---- peers.json (read side) -------------------------------------------------------------

/// The part of a `peers.json` row the messages layer needs (the tunnel
/// daemon owns the file: `jg_tunnel::peer::PeerStore`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub expires: Option<u64>,
    #[serde(default)]
    pub revoked_by_peer: bool,
    /// Projects here it may see (not where we may write there).
    #[serde(default)]
    pub projects: Vec<String>,
}

impl PeerRef {
    pub fn active(&self, now: u64) -> bool {
        !self.revoked_by_peer && !self.expires.is_some_and(|e| e <= now)
    }
}

/// How long `link_list` waits for a peer's agents (its board) over the
/// tunnel daemon.
pub const PEER_AGENTS_WAIT_SECS: u64 = 3;

/// The `agents` value of a peer's `link_list` row: `"not shared"` unless
/// it shares them (`peer scope --agents on` there), else its agents read
/// live over the tunnel daemon (`peers_file`'s dir holds `ctl.sock`) as
/// `<agent>@peer` rows ([`peer_agent_rows`]), or `"unavailable: <why>"`
/// (offline, no daemon here, rate limited). Each read is one board read
/// on the peer, inside its per-peer limit (30 a minute).
pub fn peer_agents(peers_file: &Path, p: &PeerRef) -> serde_json::Value {
    if !received_agents(peers_file, &p.id) {
        return json!("not shared");
    }
    let sock = peers_file.with_file_name("ctl.sock");
    match ctl_board(&sock, &p.id) {
        Ok(board) => json!(peer_agent_rows(&p.name, &board)),
        Err(why) => json!(format!("unavailable: {why}")),
    }
}

/// Whether peer `id`'s row in `peers_file` says it shares its agents
/// with us (`received_agents`, set from its hello or `mode` envelope).
pub fn received_agents(peers_file: &Path, id: &str) -> bool {
    let Some(v) = std::fs::read(peers_file)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return false;
    };
    v["peers"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["id"] == id))
        .is_some_and(|p| p["received_agents"] == true)
}

/// One `peer_board` request to the tunnel daemon at `sock`: the board, or
/// why there is none.
fn ctl_board(sock: &Path, peer: &str) -> std::result::Result<serde_json::Value, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let mut c = UnixStream::connect(sock)
        .map_err(|_| "the tunnel daemon is not running here".to_string())?;
    let wait = std::time::Duration::from_secs(PEER_AGENTS_WAIT_SECS + 2);
    let _ = c.set_read_timeout(Some(wait));
    let _ = c.set_write_timeout(Some(wait));
    let req = json!({"op": "peer_board", "peer": peer, "project": "",
                     "wait": PEER_AGENTS_WAIT_SECS});
    let mut line = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    line.push(b'\n');
    c.write_all(&line).map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(c)
        .read_line(&mut answer)
        .map_err(|_| "no answer from the tunnel daemon".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&answer)
        .map_err(|_| "no answer from the tunnel daemon".to_string())?;
    if let Some(e) = v["unavailable"].as_str().or(v["error"].as_str()) {
        return Err(e.to_string());
    }
    Ok(v["board"].clone())
}

/// The agents in a peer's board answer (`{"boards":[…]}` or one board),
/// as `link_list` rows: `name`, `address` (`name@peer`, or
/// `name@peer/project` when it shares more than one project), `project`,
/// `role`, `status` and `task` (the current task id, or null).
pub fn peer_agent_rows(peer: &str, board: &serde_json::Value) -> Vec<serde_json::Value> {
    let boards: Vec<&serde_json::Value> = match board["boards"].as_array() {
        Some(a) => a.iter().collect(),
        None if board.is_object() => vec![board],
        None => vec![],
    };
    let several = boards.iter().filter(|b| b["error"].is_null()).count() > 1;
    let mut rows = Vec::new();
    for b in boards {
        let project = b["project"].as_str().unwrap_or_default();
        for a in b["agents"].as_array().into_iter().flatten() {
            let Some(name) = a["name"].as_str() else {
                continue;
            };
            let address = if several && !project.is_empty() {
                format!("{name}@{peer}/{project}")
            } else {
                format!("{name}@{peer}")
            };
            rows.push(json!({
                "name": name,
                "address": address,
                "project": project,
                "role": a["role"],
                "status": a["status"],
                "task": a["task"],
            }));
        }
    }
    rows
}

#[derive(Deserialize)]
struct PeersFile {
    #[serde(default)]
    peers: Vec<PeerRef>,
}

/// `peers.json` in the tunnel dir: `$XDG_CONFIG_HOME/jonggrang/tunnel`, else
/// `$HOME/.config/jonggrang/tunnel` (as `jg_tunnel::TunnelDir::default_dir`).
pub fn default_peers_file() -> Option<PathBuf> {
    let nonempty = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let base = nonempty("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| nonempty("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("jonggrang").join("tunnel").join("peers.json"))
}

/// The peers in `path` (none when it is missing or unreadable).
pub fn load_peers(path: &Path) -> Vec<PeerRef> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<PeersFile>(&b).ok())
        .map(|f| f.peers)
        .unwrap_or_default()
}

/// The peer `query` names: its id, its name, or a unique id prefix.
pub fn find_peer<'a>(peers: &'a [PeerRef], query: &str) -> Result<&'a PeerRef> {
    if let Some(p) = peers
        .iter()
        .find(|p| p.id == query)
        .or_else(|| peers.iter().find(|p| p.name == query))
    {
        return Ok(p);
    }
    let pre: Vec<&PeerRef> = if query.len() >= 4 {
        peers.iter().filter(|p| p.id.starts_with(query)).collect()
    } else {
        vec![]
    };
    match pre.as_slice() {
        [p] => Ok(p),
        [] => Err(Error::Invalid(format!(
            "unknown peer {query:?} (see `jonggrang peer list`)"
        ))),
        _ => Err(Error::Invalid(format!("peer {query:?} is ambiguous"))),
    }
}

// ---- the outbox -----------------------------------------------------------------------

/// One row of `peer_outbox`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerOut {
    /// A ULID: the envelope id (the peer dedupes on it).
    pub id: String,
    /// The peer's host id.
    pub peer: String,
    /// The peer's local name when it was queued.
    pub peer_name: String,
    /// The local sender (agent id).
    pub sender: String,
    /// The agent there (`*`: each).
    pub recipient: String,
    /// The project there (empty: its only project in scope).
    pub project: String,
    pub body: String,
    pub at: i64,
    /// Per peer, given when the daemon numbers it (0: not yet).
    pub seq: u64,
    /// `queued`, `sent`, `delivered`, `refused` or `expired`.
    pub status: String,
    /// A refusal code or why it was dropped.
    pub reason: String,
    /// The envelope type: `msg`, `task_offer`, `task_accept`, `task_refuse`,
    /// `task_event` or `task_result`.
    pub kind: String,
}

/// Per-peer totals for `link_list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerCount {
    pub peer: String,
    pub peer_name: String,
    /// `queued` or `sent` (waiting for an ack).
    pub queued: u64,
    pub delivered: u64,
    pub refused: u64,
    /// Dropped undelivered after `peers.outbox_expiry`, or past it and
    /// waiting for the next sweep.
    #[serde(default)]
    pub expired: u64,
}

const COLS: &str =
    "id, peer, peer_name, sender, recipient, project, body, at, seq, status, reason, kind";

fn row(r: &Row) -> rusqlite::Result<PeerOut> {
    Ok(PeerOut {
        id: r.get(0)?,
        peer: r.get(1)?,
        peer_name: r.get(2)?,
        sender: r.get(3)?,
        recipient: r.get(4)?,
        project: r.get(5)?,
        body: r.get(6)?,
        at: r.get(7)?,
        seq: u64::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
        status: r.get(9)?,
        reason: r.get(10)?,
        kind: r.get(11)?,
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A new ULID (48 bits of milliseconds, 80 random bits, Crockford base32).
pub fn new_ulid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    const A: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
        & ((1 << 48) - 1);
    // RandomState is seeded from the OS per process; mix in a counter.
    let rnd = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(N.fetch_add(1, Ordering::Relaxed));
        h.write_u64(salt);
        h.write_u32(std::process::id());
        h.finish()
    };
    let r = ((rnd(ms) as u128) << 16) ^ (rnd(!ms) as u128);
    let v = ((ms as u128) << 80) | (r & ((1u128 << 80) - 1));
    (0..26)
        .map(|i| {
            let shift: i32 = 125 - 5 * i;
            let c = if shift >= 0 { (v >> shift) & 31 } else { 0 };
            A[c as usize] as char
        })
        .collect()
}

/// What `link_send` queues for a peer.
#[derive(Debug, Clone)]
pub struct PeerQueue<'a> {
    pub peer: &'a PeerRef,
    /// The local sender (agent id).
    pub sender: &'a str,
    pub recipient: &'a str,
    pub project: Option<&'a str>,
    pub body: &'a str,
}

impl SqliteLedger {
    /// Queues a message for a peer: redacts the body, refuses it over
    /// [`PEER_MAX_BODY`], and records `peer.queued`.
    pub fn peer_queue(&self, q: &PeerQueue) -> Result<PeerOut> {
        self.peer_queue_kind(q, "msg")
    }

    /// [`SqliteLedger::peer_queue`] for an envelope of type `kind`.
    pub fn peer_queue_kind(&self, q: &PeerQueue, kind: &str) -> Result<PeerOut> {
        if q.body.trim().is_empty() {
            return Err(Error::Invalid("message body is empty".into()));
        }
        let body = jg_hook::security::redact(q.body).into_owned();
        if body.len() > PEER_MAX_BODY {
            return Err(Error::Invalid(format!(
                "message of {} bytes is over the {} KiB limit for peers",
                body.len(),
                PEER_MAX_BODY / 1024
            )));
        }
        let out = PeerOut {
            id: new_ulid(),
            peer: q.peer.id.clone(),
            peer_name: q.peer.name.clone(),
            sender: q.sender.to_string(),
            recipient: q.recipient.to_string(),
            project: q.project.unwrap_or_default().to_string(),
            body,
            at: now(),
            seq: 0,
            status: "queued".into(),
            reason: String::new(),
            kind: kind.to_string(),
        };
        self.write(|tx| {
            tx.execute(
                "INSERT INTO peer_outbox (id, peer, peer_name, sender, recipient, project, body, at, updated, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
                params![
                    out.id,
                    out.peer,
                    out.peer_name,
                    out.sender,
                    out.recipient,
                    out.project,
                    out.body,
                    out.at,
                    out.kind
                ],
            )
            .ctx("peer queue")?;
            tx_emit(
                tx,
                "peer.queued",
                None,
                Some(&out.sender),
                &json!({"id": out.id, "peer": out.peer_name, "to": out.recipient, "kind": out.kind}),
            )?;
            Ok(())
        })?;
        Ok(out)
    }

    /// One row by envelope id.
    pub fn peer_get(&self, id: &str) -> Result<Option<PeerOut>> {
        self.read(|tx| {
            tx.query_row(
                &format!("SELECT {COLS} FROM peer_outbox WHERE id = ?1"),
                [id],
                row,
            )
            .optional()
            .ctx("peer get")
        })
    }

    /// The rows for `peer` still waiting for an ack (`queued`, `sent`):
    /// numbered ones by seq first, then the rest oldest first.
    pub fn peer_pending(&self, peer: &str) -> Result<Vec<PeerOut>> {
        self.read(|tx| {
            let mut st = tx
                .prepare(&format!(
                    "SELECT {COLS} FROM peer_outbox
                     WHERE peer = ?1 AND status IN ('queued', 'sent')
                     ORDER BY seq = 0, seq, at, rowid"
                ))
                .ctx("peer pending")?;
            let rows = st.query_map([peer], row).ctx("peer pending")?;
            rows.collect::<rusqlite::Result<_>>().ctx("peer pending")
        })
    }

    /// Every peer with a waiting row (the daemon dials those).
    pub fn peer_waiting(&self) -> Result<Vec<String>> {
        self.read(|tx| {
            let mut st = tx
                .prepare("SELECT DISTINCT peer FROM peer_outbox WHERE status IN ('queued', 'sent')")
                .ctx("peer waiting")?;
            let rows = st.query_map([], |r| r.get(0)).ctx("peer waiting")?;
            rows.collect::<rusqlite::Result<_>>().ctx("peer waiting")
        })
    }

    /// The highest seq ever given to a row for `peer` (0: none).
    pub fn peer_max_seq(&self, peer: &str) -> Result<u64> {
        self.read(|tx| {
            tx.query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM peer_outbox WHERE peer = ?1",
                [peer],
                |r| r.get::<_, i64>(0),
            )
            .ctx("peer max seq")
        })
        .map(|v| u64::try_from(v).unwrap_or(0))
    }

    /// Numbers a queued row for the link (`sent`). False when it is not
    /// queued any more.
    pub fn peer_number(&self, id: &str, seq: u64) -> Result<bool> {
        let seq = i64::try_from(seq).unwrap_or(i64::MAX);
        self.write(|tx| {
            tx.execute(
                "UPDATE peer_outbox SET seq = ?2, status = 'sent', updated = ?3
                 WHERE id = ?1 AND status = 'queued'",
                params![id, seq, now()],
            )
            .ctx("peer number")
            .map(|n| n > 0)
        })
    }

    /// The peer answered `status` (`delivered` or a refusal code) for
    /// envelope `id`: settles a waiting row and records `peer.delivered` or
    /// `peer.refused`. The row as settled; `None` when it was not waiting.
    pub fn peer_settle(&self, peer: &str, id: &str, status: &str) -> Result<Option<PeerOut>> {
        self.peer_settle_with(peer, id, status, &|_, _| {})
    }

    /// [`Self::peer_settle`], running `then` on the settled row inside the
    /// same write transaction: whatever `then` writes to this db (the link
    /// bus's refusal notice) commits together with the status, so a reader
    /// that sees `refused` also sees the notice. `then` must not fail the
    /// settle: it reports nothing back.
    pub fn peer_settle_with(
        &self,
        peer: &str,
        id: &str,
        status: &str,
        then: &dyn Fn(&Connection, &PeerOut),
    ) -> Result<Option<PeerOut>> {
        let delivered = status == "delivered";
        let (st, reason) = if delivered {
            ("delivered", "")
        } else {
            ("refused", status)
        };
        let r = self
            .settle(peer, Some(id), st, reason, then)
            .map(|mut v| v.pop())?;
        if let Some(r) = r.as_ref().filter(|r| r.kind == "task_offer" && !delivered) {
            self.peer_offer_refused(peer, &r.body, status);
        }
        Ok(r)
    }

    /// The peer is gone (removed here, or it removed us): refuses every
    /// waiting row with `why`. The rows refused.
    pub fn peer_drop(&self, peer: &str, why: &str) -> Result<Vec<PeerOut>> {
        self.peer_drop_with(peer, why, &|_, _| {})
    }

    /// [`Self::peer_drop`], running `then` on each refused row inside the
    /// same write transaction (see [`Self::peer_settle_with`]).
    pub fn peer_drop_with(
        &self,
        peer: &str,
        why: &str,
        then: &dyn Fn(&Connection, &PeerOut),
    ) -> Result<Vec<PeerOut>> {
        self.settle(peer, None, "refused", why, then)
    }

    fn settle(
        &self,
        peer: &str,
        id: Option<&str>,
        status: &str,
        reason: &str,
        then: &dyn Fn(&Connection, &PeerOut),
    ) -> Result<Vec<PeerOut>> {
        self.write(|tx| {
            let mut rows: Vec<PeerOut> = {
                let mut st = tx
                    .prepare(&format!(
                        "SELECT {COLS} FROM peer_outbox
                         WHERE peer = ?1 AND (?2 IS NULL OR id = ?2)
                           AND status IN ('queued', 'sent')
                         ORDER BY rowid"
                    ))
                    .ctx("peer settle")?;
                let r = st.query_map(params![peer, id], row).ctx("peer settle")?;
                r.collect::<rusqlite::Result<_>>().ctx("peer settle")?
            };
            let kind = if status == "delivered" {
                "peer.delivered"
            } else {
                "peer.refused"
            };
            for r in &mut rows {
                tx.execute(
                    "UPDATE peer_outbox SET status = ?2, reason = ?3, updated = ?4 WHERE id = ?1",
                    params![r.id, status, reason, now()],
                )
                .ctx("peer settle")?;
                r.status = status.into();
                r.reason = reason.into();
                let mut data = json!({"id": r.id, "peer": r.peer_name, "to": r.recipient});
                if !reason.is_empty() {
                    data["reason"] = reason.into();
                }
                tx_emit(tx, kind, None, Some(&r.sender), &data)?;
                then(tx, r);
            }
            Ok(rows)
        })
    }

    /// Queued (waiting), delivered, refused and expired counts per peer.
    /// A waiting row already past `peers.outbox_expiry` counts as expired
    /// though no sweep has marked it yet.
    pub fn peer_counts(&self) -> Result<Vec<PeerCount>> {
        use jg_proto::Ledger as _;
        self.peer_counts_at(now(), outbox_expiry(self.root()))
    }

    /// [`Self::peer_counts`] at time `now` with expiry `max_age` (seconds;
    /// `None`: never).
    pub fn peer_counts_at(&self, now: i64, max_age: Option<i64>) -> Result<Vec<PeerCount>> {
        let cutoff = max_age.map_or(i64::MIN, |a| now.saturating_sub(a));
        self.read(|tx| {
            let mut st = tx
                .prepare(
                    "SELECT peer, MAX(peer_name),
                        SUM(status IN ('queued', 'sent') AND at > ?1),
                        SUM(status = 'delivered'),
                        SUM(status = 'refused'),
                        SUM(status = 'expired' OR (status IN ('queued', 'sent') AND at <= ?1))
                     FROM peer_outbox GROUP BY peer ORDER BY MAX(peer_name)",
                )
                .ctx("peer counts")?;
            let n = |v: i64| u64::try_from(v).unwrap_or(0);
            let rows = st
                .query_map([cutoff], |r| {
                    Ok(PeerCount {
                        peer: r.get(0)?,
                        peer_name: r.get(1)?,
                        queued: n(r.get(2)?),
                        delivered: n(r.get(3)?),
                        refused: n(r.get(4)?),
                        expired: n(r.get(5)?),
                    })
                })
                .ctx("peer counts")?;
            rows.collect::<rusqlite::Result<_>>().ctx("peer counts")
        })
    }

    /// Expires the waiting rows older than `peers.outbox_expiry` (see
    /// [`Self::peer_expire_with`]); nothing when it is `0`/`never`.
    pub fn peer_expire(
        &self,
        now: i64,
        then: &dyn Fn(&Connection, &PeerOut),
    ) -> Result<Vec<PeerOut>> {
        use jg_proto::Ledger as _;
        match outbox_expiry(self.root()) {
            Some(age) => self.peer_expire_with(now, age, then),
            None => Ok(vec![]),
        }
    }

    /// Drops every row still waiting (`queued` or `sent`) that was queued
    /// at or before `now - max_age`: it becomes `expired` with the reason
    /// `undelivered after <age>`, and `peer.expired` is recorded. `then`
    /// runs on each inside the same write transaction (the sender's
    /// notice, see [`Self::peer_settle_with`]). A delegated task offer's
    /// proxy becomes blocked with `offer expired: <peer> was unreachable
    /// for <age>`. The rows expired.
    pub fn peer_expire_with(
        &self,
        now: i64,
        max_age: i64,
        then: &dyn Fn(&Connection, &PeerOut),
    ) -> Result<Vec<PeerOut>> {
        let cutoff = now.saturating_sub(max_age.max(0));
        let age = fmt_age(max_age);
        let reason = format!("undelivered after {age}");
        let rows = self.write(|tx| {
            let mut rows: Vec<PeerOut> = {
                let mut st = tx
                    .prepare(&format!(
                        "SELECT {COLS} FROM peer_outbox
                         WHERE status IN ('queued', 'sent') AND at <= ?1
                         ORDER BY rowid"
                    ))
                    .ctx("peer expire")?;
                let r = st.query_map([cutoff], row).ctx("peer expire")?;
                r.collect::<rusqlite::Result<_>>().ctx("peer expire")?
            };
            for r in &mut rows {
                tx.execute(
                    "UPDATE peer_outbox SET status = 'expired', reason = ?2, updated = ?3 WHERE id = ?1",
                    params![r.id, reason, now],
                )
                .ctx("peer expire")?;
                r.status = "expired".into();
                r.reason = reason.clone();
                tx_emit(
                    tx,
                    "peer.expired",
                    None,
                    Some(&r.sender),
                    &json!({"id": r.id, "peer": r.peer_name, "to": r.recipient,
                            "kind": r.kind, "reason": reason}),
                )?;
                then(tx, r);
            }
            Ok(rows)
        })?;
        for r in rows.iter().filter(|r| r.kind == "task_offer") {
            self.peer_offer_expired(
                &r.peer,
                &r.body,
                &format!("offer expired: {} was unreachable for {age}", r.peer_name),
            );
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> Result<PeerAddr> {
        parse_peer_addr(s).expect("has @")
    }

    #[test]
    fn addresses_parse_strictly() {
        assert!(parse_peer_addr("lead").is_none());
        assert!(parse_peer_addr("*").is_none());
        let a = addr("lead@a").unwrap();
        assert_eq!(
            (a.name.as_str(), a.peer.as_str(), a.project),
            ("lead", "a", None)
        );
        let a = addr("*@lab/api").unwrap();
        assert_eq!(
            (a.name.as_str(), a.peer.as_str(), a.project.as_deref()),
            ("*", "lab", Some("api"))
        );
        assert_eq!(a.to_string(), "*@lab/api");
        for bad in [
            "@a",
            "lead@",
            "lead@a/",
            "lead@/api",
            "le ad@a",
            "lead@a@b",
            "lead@a/x/y",
            "lead@../x",
            "lead@a/..",
            "..@a",
            "w*@a",
            "lead@*",
            "lead@a/*",
            "lead@a\\b",
        ] {
            assert!(addr(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn peers_resolve_by_id_name_or_prefix() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("peers.json");
        assert!(load_peers(&f).is_empty());
        std::fs::write(
            &f,
            r#"{"peers":[
              {"id":"abcdef01","name":"lab","granted":"read-only","received":"control","added":1},
              {"id":"abcdff02","name":"ci","added":1,"revoked_by_peer":true},
              {"id":"99990000","name":"old","added":1,"expires":5}]}"#,
        )
        .unwrap();
        let p = load_peers(&f);
        assert_eq!(find_peer(&p, "lab").unwrap().id, "abcdef01");
        assert_eq!(find_peer(&p, "abcdff02").unwrap().name, "ci");
        assert_eq!(find_peer(&p, "abcde").unwrap().name, "lab");
        assert!(find_peer(&p, "abcd").is_err(), "ambiguous prefix");
        assert!(find_peer(&p, "nobody").is_err());
        assert!(find_peer(&p, "lab").unwrap().active(10));
        assert!(!find_peer(&p, "ci").unwrap().active(10));
        assert!(!find_peer(&p, "old").unwrap().active(10));
    }

    #[test]
    fn outbox_lifecycle_and_counts() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        let p = PeerRef {
            id: "host-a".into(),
            name: "a".into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let q = |to: &str| {
            l.peer_queue(&PeerQueue {
                peer: &p,
                sender: "worker-2",
                recipient: to,
                project: None,
                body: "hi",
            })
            .unwrap()
        };
        let (m1, m2, m3) = (q("lead"), q("ghost"), q("lead"));
        assert_ne!(m1.id, m2.id);
        assert_eq!(l.peer_waiting().unwrap(), ["host-a"]);
        assert!(l.peer_number(&m1.id, 1).unwrap());
        assert!(!l.peer_number(&m1.id, 7).unwrap(), "numbered once");
        assert_eq!(l.peer_max_seq("host-a").unwrap(), 1);
        let ids: Vec<String> = l
            .peer_pending("host-a")
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, [m1.id.clone(), m2.id.clone(), m3.id.clone()]);
        assert_eq!(
            l.peer_settle("host-a", &m1.id, "delivered")
                .unwrap()
                .unwrap()
                .status,
            "delivered"
        );
        assert!(
            l.peer_settle("host-a", &m1.id, "delivered")
                .unwrap()
                .is_none(),
            "acks are final"
        );
        let r = l
            .peer_settle("host-a", &m2.id, "unknown_agent")
            .unwrap()
            .unwrap();
        assert_eq!(
            (r.status.as_str(), r.reason.as_str()),
            ("refused", "unknown_agent")
        );
        assert_eq!(l.peer_drop("host-a", "peer removed").unwrap().len(), 1);
        let c = l.peer_counts().unwrap();
        assert_eq!(
            (
                c[0].peer_name.as_str(),
                c[0].queued,
                c[0].delivered,
                c[0].refused
            ),
            ("a", 0, 1, 2)
        );
        assert!(l.peer_waiting().unwrap().is_empty());
    }

    #[test]
    fn peer_expiry_parses_and_reads_config() {
        assert_eq!(parse_expiry("7d"), Ok(Some(7 * 86_400)));
        assert_eq!(parse_expiry("1h30m"), Ok(Some(5400)));
        assert_eq!(parse_expiry("2w"), Ok(Some(14 * 86_400)));
        assert_eq!(parse_expiry("45"), Ok(Some(45)));
        assert_eq!(parse_expiry("0"), Ok(None));
        assert_eq!(parse_expiry("never"), Ok(None));
        for bad in ["", "7x", "d", "7d3", "-1d"] {
            assert!(parse_expiry(bad).is_err(), "{bad} should be refused");
        }
        assert_eq!(fmt_age(7 * 86_400), "7d");
        assert_eq!(fmt_age(5400), "90m");
        assert_eq!(fmt_age(3600), "1h");
        assert_eq!(fmt_age(61), "61s");
        let d = tempfile::tempdir().unwrap();
        assert_eq!(outbox_expiry(d.path()), Some(OUTBOX_EXPIRY_DEFAULT));
        let y = d.path().join("jonggrang.yaml");
        for (text, want) in [
            ("peers:\n  outbox_expiry: 1h\n", Some(3600)),
            ("peers:\n  outbox_expiry: 0\n", None),
            ("peers:\n  outbox_expiry: never\n", None),
            (
                "peers:\n  outbox_expiry: soon\n",
                Some(OUTBOX_EXPIRY_DEFAULT),
            ),
            ("peer_tasks: auto\n", Some(OUTBOX_EXPIRY_DEFAULT)),
        ] {
            std::fs::write(&y, text).unwrap();
            assert_eq!(outbox_expiry(d.path()), want, "{text}");
        }
    }

    #[test]
    fn peer_outbox_expires_with_notice_and_blocks_the_offer_proxy() {
        use jg_proto::Ledger as _;
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        let p = PeerRef {
            id: "host-a".into(),
            name: "a".into(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let q = |body: &str| {
            l.peer_queue(&PeerQueue {
                peer: &p,
                sender: "worker-2",
                recipient: "lead",
                project: None,
                body,
            })
            .unwrap()
        };
        let (m1, m2, m3) = (q("one"), q("two"), q("three"));
        assert!(l.peer_number(&m2.id, 1).unwrap(), "sent rows expire too");
        l.peer_settle("host-a", &m3.id, "delivered").unwrap();
        let offer = l
            .peer_task_offer(
                &p,
                None,
                "web",
                "lead",
                &NewTask {
                    id: Some("schema".into()),
                    title: "schema".into(),
                    goal: "add it".into(),
                    role: Role::Worker,
                    paths: vec!["api/**".into()],
                    deps: vec![],
                    agent: None,
                    profile: None,
                    graph: None,
                    accept: Some("true".into()),
                    preview: None,
                    reviews: None,
                },
            )
            .unwrap();
        let week = 7 * 86_400;
        let t0 = m1.at;
        // Past the limit on read, before any sweep: counted as expired.
        let c = l.peer_counts_at(t0 + week + 5, Some(week)).unwrap();
        assert_eq!((c[0].queued, c[0].delivered, c[0].expired), (0, 1, 3));
        let c = l.peer_counts_at(t0 + week + 5, None).unwrap();
        assert_eq!((c[0].queued, c[0].expired), (3, 0), "0 = never");

        let told = std::cell::RefCell::new(Vec::<String>::new());
        let tell = |_: &Connection, r: &PeerOut| told.borrow_mut().push(r.id.clone());
        assert!(l
            .peer_expire_with(t0 + week - 5, week, &tell)
            .unwrap()
            .is_empty());
        let gone = l.peer_expire_with(t0 + week + 5, week, &tell).unwrap();
        assert_eq!(gone.len(), 3);
        assert_eq!(told.borrow().len(), 3);
        for r in &gone {
            assert_eq!(
                (r.status.as_str(), r.reason.as_str()),
                ("expired", "undelivered after 7d")
            );
        }
        assert_eq!(l.peer_get(&m3.id).unwrap().unwrap().status, "delivered");
        assert!(l.peer_waiting().unwrap().is_empty());
        assert!(l
            .peer_settle("host-a", &m1.id, "delivered")
            .unwrap()
            .is_none());
        let c = l.peer_counts_at(t0 + week + 5, Some(week)).unwrap();
        assert_eq!((c[0].queued, c[0].expired), (0, 3));
        let ev = l.events_since(0).unwrap();
        assert_eq!(ev.iter().filter(|e| e.kind == "peer.expired").count(), 3);

        let pt = l.peer_task_get("schema@a").unwrap().unwrap();
        assert_eq!(pt.status, "expired");
        let t = pt.as_task();
        assert_eq!(t.status, TaskStatus::Blocked);
        assert_eq!(
            t.note.as_deref(),
            Some("offer expired: a was unreachable for 7d")
        );
        assert_eq!(offer.proxy_id(), "schema@a");
        assert!(l
            .peer_task_update("host-a", "task_accept", r#"{"id":"schema"}"#)
            .unwrap()
            .is_some_and(|t| t.status == "expired"));
    }

    #[test]
    fn ulids_are_unique_and_sortable() {
        let a: Vec<String> = (0..200).map(|_| new_ulid()).collect();
        let mut s = a.clone();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), 200);
        assert!(a.iter().all(|u| u.len() == 26));
    }
}
