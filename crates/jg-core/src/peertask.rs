//! Tasks across servers (docs/peers.md "Phase 2: tasks across servers").
//!
//! One table, `peer_tasks`, holds both sides of a delegated task:
//!
//! - `out` rows live on the delegating server (B): the **proxy task**
//!   `id@peer`, whose status follows the `task_accept`, `task_refuse`,
//!   `task_event` and `task_result` envelopes from the peer. A proxy is not
//!   a row of `tasks` (nobody may claim it); [`SqliteLedger::peer_proxy_tasks`]
//!   shows proxies as [`Task`]s so `task_wait` and `task_get` work on them.
//! - `in` rows live on the receiving server (A): a `task_offer` waiting
//!   for a human or the lead ([`SqliteLedger::peer_task_accept`] /
//!   [`SqliteLedger::peer_task_refuse`]); once accepted it is a normal local
//!   task, and [`SqliteLedger::peer_task_sync`] sends its status changes and
//!   its result back.
//!
//! Every envelope goes through the project's `peer_outbox` (store and
//! forward, as messages do).
use crate::peermsg::{PeerQueue, PeerRef};
use crate::{tx_emit, valid_task_id, validate_new_task, Ctx, Ledger, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Offers a server may send one peer in an hour (the receiver enforces it
/// too).
pub const OFFERS_PER_HOUR: usize = 10;

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS peer_tasks (
            dir TEXT NOT NULL,
            peer TEXT NOT NULL,
            peer_name TEXT NOT NULL,
            task_id TEXT NOT NULL,
            local_id TEXT NOT NULL DEFAULT '',
            project TEXT NOT NULL DEFAULT '',
            offer TEXT NOT NULL,
            status TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            result TEXT NOT NULL DEFAULT '',
            last_sent TEXT NOT NULL DEFAULT '',
            by TEXT NOT NULL DEFAULT '',
            at INTEGER NOT NULL,
            updated INTEGER NOT NULL,
            PRIMARY KEY (dir, peer, task_id)
        );",
    )
}

/// What a `task_offer` carries (its body, JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub paths: Vec<String>,
    /// The gate command; it runs under `sh -c` on the receiving server once
    /// a human (or its lead) accepted the offer.
    #[serde(default)]
    pub accept: Option<String>,
    /// The project on the offering server: replies are addressed to it.
    #[serde(default)]
    pub from_project: String,
}

/// A memory node of the remote task, as sent back (never written into
/// local memory).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learning {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
}

/// What a `task_result` carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskResult {
    pub id: String,
    /// The remote task's final status (`done`, `cancelled`).
    pub status: String,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub files: Vec<String>,
    /// `passed`, `failed` or `none` (no gate).
    #[serde(default)]
    pub gate: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub learnings: Vec<Learning>,
}

/// One row of `peer_tasks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerTask {
    /// `out` (we delegated it: a proxy) or `in` (offered to us).
    pub dir: String,
    /// The peer's host id.
    pub peer: String,
    pub peer_name: String,
    /// The task id as offered.
    pub task_id: String,
    /// `in`: the local task once accepted. `out`: the id the peer gave it.
    pub local_id: String,
    /// The project on the receiving side (empty: its only one in scope).
    pub project: String,
    pub offer: Offer,
    /// `offered`, `accepted`, a task status (`queued` … `done`), `refused`,
    /// `revoked` or `expired` (the offer never reached the peer in time).
    pub status: String,
    pub reason: String,
    pub result: Option<TaskResult>,
    /// `in`: the last status sent back.
    pub last_sent: String,
    /// `out`: the local agent that offered it. `in`: the remote sender.
    pub by: String,
    pub at: i64,
    pub updated: i64,
}

impl PeerTask {
    /// The proxy id on the delegating side: `id@peer`.
    pub fn proxy_id(&self) -> String {
        format!("{}@{}", self.task_id, self.peer_name)
    }

    /// No more updates will change it.
    pub fn is_final(&self) -> bool {
        matches!(
            self.status.as_str(),
            "done" | "cancelled" | "refused" | "revoked" | "expired"
        )
    }

    /// The proxy's status as a local task status.
    pub fn task_status(&self) -> TaskStatus {
        match self.status.as_str() {
            "refused" | "revoked" | "expired" => TaskStatus::Blocked,
            s => TaskStatus::parse(s).unwrap_or(TaskStatus::Queued),
        }
    }

    /// The proxy as a [`Task`] (`task_get`, `task_wait`). Its note is the
    /// commit when done (as for local tasks), else the reason.
    pub fn as_task(&self) -> Task {
        let st = self.task_status();
        let note = match (&self.result, st) {
            (Some(r), TaskStatus::Done) => r.commit.clone(),
            _ if self.reason.is_empty() => None,
            _ => Some(match self.status.as_str() {
                "refused" => format!("refused by {}: {}", self.peer_name, self.reason),
                "revoked" => format!("revoked: {}", self.reason),
                _ => self.reason.clone(),
            }),
        };
        Task {
            id: self.proxy_id(),
            title: self.offer.title.clone(),
            goal: self.offer.goal.clone(),
            role: Role::Worker,
            paths: vec![],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: self.offer.accept.clone(),
            preview: None,
            reviews: None,
            status: st,
            assignee: None,
            note,
            created_at: self.at,
            updated_at: self.updated,
        }
    }

    /// A few lines for a resume prompt or `task_get`: status, commit and
    /// message, files, gate, learnings.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} on peer {}: {}",
            self.proxy_id(),
            self.peer_name,
            self.status
        );
        if !self.reason.is_empty() {
            s.push_str(&format!(" ({})", self.reason));
        }
        if let Some(r) = &self.result {
            if let Some(c) = &r.commit {
                let msg = r.message.lines().next().unwrap_or("");
                s.push_str(&format!("\ncommit {c} {msg}"));
            }
            if !r.files.is_empty() {
                s.push_str(&format!("\nfiles: {}", r.files.join(", ")));
            }
            if !r.gate.is_empty() {
                s.push_str(&format!("\ngate: {}", r.gate));
            }
            if !r.learnings.is_empty() {
                s.push_str(&format!(
                    "\nLearnings from {} (about the peer's code; not in local memory):",
                    self.peer_name
                ));
                for l in &r.learnings {
                    let body = l.body.lines().next().unwrap_or("");
                    s.push_str(&format!("\n- [{}] {}: {body}", l.kind, l.title));
                }
            }
        }
        s
    }
}

const COLS: &str = "dir, peer, peer_name, task_id, local_id, project, offer, status, reason, \
                    result, last_sent, by, at, updated";

fn row(r: &Row) -> rusqlite::Result<PeerTask> {
    let offer: String = r.get(6)?;
    let result: String = r.get(9)?;
    Ok(PeerTask {
        dir: r.get(0)?,
        peer: r.get(1)?,
        peer_name: r.get(2)?,
        task_id: r.get(3)?,
        local_id: r.get(4)?,
        project: r.get(5)?,
        offer: serde_json::from_str(&offer).unwrap_or_default(),
        status: r.get(7)?,
        reason: r.get(8)?,
        result: serde_json::from_str(&result).ok(),
        last_sent: r.get(10)?,
        by: r.get(11)?,
        at: r.get(12)?,
        updated: r.get(13)?,
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Splits a proxy id `id@peer` (`None`: a local id).
pub fn split_proxy(id: &str) -> Option<(&str, &str)> {
    let (t, p) = id.split_once('@')?;
    (!t.is_empty() && !p.is_empty()).then_some((t, p))
}

/// Cuts `s` to at most `max` bytes on a char boundary.
fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut i = max;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    s[..i].to_string()
}

/// `peer_tasks: auto` in `<root>/jonggrang.yaml`: offers are accepted
/// without asking (default `accept`: a human or the lead accepts each).
pub fn auto_accept(root: &std::path::Path) -> bool {
    let Ok(text) = std::fs::read_to_string(root.join("jonggrang.yaml")) else {
        return false;
    };
    serde_yaml::from_str::<serde_yaml::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("peer_tasks")
                .and_then(|m| m.as_str().map(str::to_string))
        })
        .is_some_and(|m| m.trim() == "auto")
}

/// Why a path (or glob) in a task offer may not become a local lease:
/// it is absolute, starts in a home directory (`~`), climbs out with a
/// `..` component, uses a Windows drive or `\\` separator, or names a
/// `.git` or `.jonggrang` directory (also inside `{a,b}` alternatives). `None`:
/// it stays inside the project. Checked on both sides: the offering server
/// refuses to send it, the receiving one refuses the offer (with a
/// `task_refuse` back to the sender), even under `--yes` or `peer_tasks: auto`.
pub fn unsafe_offer_path(path: &str) -> Option<&'static str> {
    let p = crate::glob::normalize(path);
    if p.contains('\\') {
        return Some("uses a `\\` separator");
    }
    if p.chars().any(char::is_control) {
        return Some("contains a control character");
    }
    // Every place a path can start: the glob itself and each `{a,b}`
    // alternative (`{/home/u,src}/**` is absolute too).
    let starts = std::iter::once(0).chain(
        p.char_indices()
            .filter(|(_, c)| matches!(c, '{' | ','))
            .map(|(i, _)| i + 1),
    );
    for i in starts {
        let rest = &p[i..];
        if rest.starts_with('/') {
            return Some("is absolute");
        }
        if rest.starts_with('~') {
            return Some("starts in a home directory (`~`)");
        }
        let b = rest.as_bytes();
        if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            return Some("names a drive");
        }
    }
    if p.split(['/', '{', '}', ',']).any(|c| c == "..") {
        return Some("climbs out of the project (`..`)");
    }
    if p.split(['/', '{', '}', ','])
        .any(|c| c == ".git" || c == ".jonggrang")
    {
        return Some("names the repository's `.git` or jonggrang's `.jonggrang` state");
    }
    None
}

/// The first unsafe path of `paths`, as a refusal reason.
fn offer_paths_refusal(paths: &[String]) -> Option<String> {
    paths.iter().find_map(|p| {
        unsafe_offer_path(p).map(|why| {
            format!(
                "path {:?} {why}: a task offer may only lease paths inside the project",
                cut(p, 120)
            )
        })
    })
}

/// A project name sent as `from_project` (where replies go): a plain name,
/// never a path.
fn valid_project_ref(p: &str) -> bool {
    p.len() <= 128
        && !p.contains(['/', '\\', '~'])
        && p != "."
        && p != ".."
        && !p.chars().any(char::is_control)
}

impl SqliteLedger {
    fn pt_get(&self, dir: &str, peer: &str, task_id: &str) -> Result<Option<PeerTask>> {
        self.read(|tx| {
            tx.query_row(
                &format!(
                    "SELECT {COLS} FROM peer_tasks WHERE dir = ?1 AND peer = ?2 AND task_id = ?3"
                ),
                params![dir, peer, task_id],
                row,
            )
            .optional()
            .ctx("peer task get")
        })
    }

    /// Rows of one direction (`out` or `in`), or both, newest first.
    pub fn peer_tasks(&self, dir: Option<&str>) -> Result<Vec<PeerTask>> {
        self.read(|tx| {
            let mut st = tx
                .prepare(&format!(
                    "SELECT {COLS} FROM peer_tasks WHERE ?1 IS NULL OR dir = ?1 ORDER BY at DESC, rowid DESC"
                ))
                .ctx("peer tasks")?;
            let rows = st.query_map([dir], row).ctx("peer tasks")?;
            rows.collect::<rusqlite::Result<_>>().ctx("peer tasks")
        })
    }

    fn pt_set(&self, t: &PeerTask, kind: &str) -> Result<()> {
        let result = t
            .result
            .as_ref()
            .map(|r| serde_json::to_string(r).unwrap_or_default())
            .unwrap_or_default();
        self.write(|tx| {
            tx.execute(
                "UPDATE peer_tasks SET local_id = ?4, status = ?5, reason = ?6, result = ?7,
                    last_sent = ?8, updated = ?9
                 WHERE dir = ?1 AND peer = ?2 AND task_id = ?3",
                params![
                    t.dir,
                    t.peer,
                    t.task_id,
                    t.local_id,
                    t.status,
                    t.reason,
                    result,
                    t.last_sent,
                    now()
                ],
            )
            .ctx("peer task set")?;
            let id = if t.dir == "out" {
                t.proxy_id()
            } else {
                t.local_id.clone()
            };
            tx_emit(
                tx,
                kind,
                (!id.is_empty()).then_some(id.as_str()),
                None,
                &json!({"peer": t.peer_name, "task": t.task_id, "dir": t.dir,
                        "status": t.status, "reason": t.reason}),
            )?;
            Ok(())
        })
    }

    fn pt_send(&self, t: &PeerTask, kind: &str, body: serde_json::Value) -> Result<()> {
        let peer = PeerRef {
            id: t.peer.clone(),
            name: t.peer_name.clone(),
            expires: None,
            revoked_by_peer: false,
            projects: vec![],
        };
        let project = (!t.offer.from_project.is_empty()).then_some(t.offer.from_project.as_str());
        let by = if t.by.is_empty() { "lead" } else { &t.by };
        self.peer_queue_kind(
            &PeerQueue {
                peer: &peer,
                sender: "jonggrang",
                recipient: by,
                project,
                body: &body.to_string(),
            },
            kind,
        )
        .map(|_| ())
    }

    // ---- the delegating side (out) ---------------------------------------------------

    /// Delegates `t` to `peer` (`task_add {board: "@peer"}`): checks it,
    /// queues a `task_offer` and records the proxy `id@peer`. `project`:
    /// the project there (None: its only one in scope); `from_project`:
    /// this project's name there, for the replies.
    pub fn peer_task_offer(
        &self,
        peer: &PeerRef,
        project: Option<&str>,
        from_project: &str,
        by: &str,
        t: &NewTask,
    ) -> Result<PeerTask> {
        let Some(id) = t.id.clone() else {
            return Err(Error::Invalid(
                "a task for a peer's board needs an `id` (it becomes `id@peer` here)".into(),
            ));
        };
        if !valid_task_id(&id) {
            return Err(Error::Invalid(format!("bad task id {id:?}")));
        }
        if !t.deps.is_empty() {
            return Err(Error::Invalid(
                "a task for a peer's board cannot have `deps` (they would name the peer's tasks)"
                    .into(),
            ));
        }
        let paths = validate_new_task(t)?;
        if let Some(why) = offer_paths_refusal(&paths) {
            return Err(Error::Invalid(why));
        }
        if !valid_project_ref(from_project) {
            return Err(Error::Invalid(format!(
                "bad project name {from_project:?} for the replies"
            )));
        }
        if let Some(old) = self.pt_get("out", &peer.id, &id)? {
            if !old.is_final() {
                return Err(Error::Conflict(format!(
                    "{} is already delegated ({})",
                    old.proxy_id(),
                    old.status
                )));
            }
        }
        let hour_ago = now() - 3600;
        let recent: i64 = self.read(|tx| {
            tx.query_row(
                "SELECT COUNT(*) FROM peer_tasks WHERE dir = 'out' AND peer = ?1 AND at > ?2",
                params![peer.id, hour_ago],
                |r| r.get(0),
            )
            .ctx("peer offers")
        })?;
        if recent as usize >= OFFERS_PER_HOUR {
            return Err(Error::Refused(format!(
                "rate limited: at most {OFFERS_PER_HOUR} task offers an hour to peer {}",
                peer.name
            )));
        }
        let offer = Offer {
            id: id.clone(),
            title: t.title.clone(),
            goal: jg_hook::security::redact(&t.goal).into_owned(),
            paths,
            accept: t.accept.clone(),
            from_project: from_project.to_string(),
        };
        let at = now();
        let pt = PeerTask {
            dir: "out".into(),
            peer: peer.id.clone(),
            peer_name: peer.name.clone(),
            task_id: id.clone(),
            local_id: String::new(),
            project: project.unwrap_or_default().to_string(),
            offer: offer.clone(),
            status: "offered".into(),
            reason: String::new(),
            result: None,
            last_sent: String::new(),
            by: by.to_string(),
            at,
            updated: at,
        };
        self.peer_queue_kind(
            &PeerQueue {
                peer,
                sender: by,
                recipient: "lead",
                project,
                body: &serde_json::to_string(&offer).unwrap_or_default(),
            },
            "task_offer",
        )?;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM peer_tasks WHERE dir = 'out' AND peer = ?1 AND task_id = ?2",
                params![peer.id, id],
            )
            .ctx("peer offer")?;
            tx.execute(
                &format!(
                    "INSERT INTO peer_tasks ({COLS}) VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, 'offered', '', '', '', ?7, ?8, ?8)"
                ),
                params![
                    "out",
                    peer.id,
                    peer.name,
                    id,
                    pt.project,
                    serde_json::to_string(&offer).unwrap_or_default(),
                    by,
                    at
                ],
            )
            .ctx("peer offer")?;
            tx_emit(
                tx,
                "peer.task_offered",
                Some(&pt.proxy_id()),
                Some(by),
                &json!({"peer": peer.name, "task": id}),
            )?;
            Ok(())
        })?;
        Ok(pt)
    }

    /// The proxy `id@peer` (by the peer's local name or host id).
    pub fn peer_task_get(&self, proxy: &str) -> Result<Option<PeerTask>> {
        let Some((id, peer)) = split_proxy(proxy) else {
            return Ok(None);
        };
        Ok(self
            .peer_tasks(Some("out"))?
            .into_iter()
            .find(|t| t.task_id == id && (t.peer_name == peer || t.peer == peer)))
    }

    /// Every proxy as a [`Task`].
    pub fn peer_proxy_tasks(&self) -> Result<Vec<Task>> {
        Ok(self
            .peer_tasks(Some("out"))?
            .iter()
            .map(PeerTask::as_task)
            .collect())
    }

    /// The peer answered an offer of ours (`task_accept`, `task_refuse`,
    /// `task_event`, `task_result`, body JSON with `id`). The proxy as
    /// updated; `None` when there is no such proxy for that peer (the
    /// peer may only touch its own).
    pub fn peer_task_update(&self, peer: &str, kind: &str, body: &str) -> Result<Option<PeerTask>> {
        let v: serde_json::Value = serde_json::from_str(body)
            .map_err(|e| Error::Invalid(format!("bad {kind} body: {e}")))?;
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let Some(mut t) = self.pt_get("out", peer, &s("id"))? else {
            return Ok(None);
        };
        if matches!(t.status.as_str(), "refused" | "revoked" | "expired") {
            return Ok(Some(t));
        }
        match kind {
            "task_accept" => {
                if t.status != "offered" {
                    return Ok(Some(t));
                }
                t.status = "accepted".into();
                t.local_id = cut(&s("local"), 128);
            }
            "task_refuse" => {
                if t.is_final() {
                    return Ok(Some(t));
                }
                t.status = "refused".into();
                t.reason = cut(&jg_hook::security::redact(&s("reason")), 1024);
            }
            "task_event" => {
                if t.is_final() {
                    return Ok(Some(t));
                }
                let st = s("status");
                let Some(st) = TaskStatus::parse(&st) else {
                    return Err(Error::Invalid(format!("bad task status {st:?}")));
                };
                t.status = st.as_str().into();
                t.reason = cut(&jg_hook::security::redact(&s("note")), 1024);
            }
            "task_result" => {
                let mut r: TaskResult = serde_json::from_value(v.clone())
                    .map_err(|e| Error::Invalid(format!("bad task_result: {e}")))?;
                r.message = cut(&jg_hook::security::redact(&r.message), 4096);
                r.note = cut(&jg_hook::security::redact(&r.note), 2048);
                r.files.truncate(200);
                r.learnings.truncate(10);
                for l in &mut r.learnings {
                    l.title = cut(&jg_hook::security::redact(&l.title), 200);
                    l.body = cut(&jg_hook::security::redact(&l.body), 1024);
                }
                if let Some(st) = TaskStatus::parse(&r.status) {
                    t.status = st.as_str().into();
                }
                if t.status != "done" && !r.note.is_empty() {
                    t.reason = r.note.clone();
                }
                t.result = Some(r);
            }
            other => return Err(Error::Invalid(format!("not a task envelope: {other}"))),
        }
        self.pt_set(&t, &format!("peer.task_{}", t.status))?;
        Ok(Some(t))
    }

    /// The peer is gone (removed here or it removed us): every unfinished
    /// proxy and offer for it ends as `revoked`. The rows ended.
    pub fn peer_tasks_revoke(&self, peer: &str, why: &str) -> Result<Vec<PeerTask>> {
        let mut out = Vec::new();
        for mut t in self.peer_tasks(None)? {
            if t.peer != peer || t.is_final() {
                continue;
            }
            t.status = "revoked".into();
            t.reason = why.to_string();
            self.pt_set(&t, "peer.task_revoked")?;
            out.push(t);
        }
        Ok(out)
    }

    /// Our offer was refused by the peer's ack (`mode`, `out_of_scope`,
    /// `rate_limited` …) before it reached its board.
    pub(crate) fn peer_offer_refused(&self, peer: &str, offer_body: &str, why: &str) {
        let Ok(o) = serde_json::from_str::<Offer>(offer_body) else {
            return;
        };
        if let Ok(Some(mut t)) = self.pt_get("out", peer, &o.id) {
            if t.status == "offered" {
                t.status = "refused".into();
                t.reason = why.to_string();
                let _ = self.pt_set(&t, "peer.task_refused");
            }
        }
    }

    /// Our offer sat undelivered in the outbox past `peers.outbox_expiry`
    /// (`peer_expire_with`): the proxy ends `expired` (a blocked task for
    /// `task_wait` and `task_get`) with `why` as its note.
    pub(crate) fn peer_offer_expired(&self, peer: &str, offer_body: &str, why: &str) {
        let Ok(o) = serde_json::from_str::<Offer>(offer_body) else {
            return;
        };
        if let Ok(Some(mut t)) = self.pt_get("out", peer, &o.id) {
            if t.status == "offered" {
                t.status = "expired".into();
                t.reason = why.to_string();
                let _ = self.pt_set(&t, "peer.task_expired");
            }
        }
    }

    // ---- the receiving side (in) --------------------------------------------------------

    /// A `task_offer` arrived from `peer` (sent by `from`): records it once
    /// (a resend returns the row as it is).
    pub fn peer_task_offered(
        &self,
        peer: &str,
        peer_name: &str,
        from: &str,
        body: &str,
    ) -> Result<PeerTask> {
        let mut o: Offer = serde_json::from_str(body)
            .map_err(|e| Error::Invalid(format!("bad task offer: {e}")))?;
        if !valid_task_id(&o.id) {
            return Err(Error::Invalid(format!("bad task id {:?}", o.id)));
        }
        o.title = cut(&jg_hook::security::redact(&o.title), 200);
        o.goal = jg_hook::security::redact(&o.goal).into_owned();
        if let Some(a) = &o.accept {
            o.accept = Some(jg_hook::security::redact(a).into_owned());
        }
        // Paths that would lease something outside the project (or a
        // project name that is a path) are refused back to the sender, not
        // just dropped: they never reach a human who might `--yes` them.
        let mut refusal = offer_paths_refusal(&o.paths);
        if refusal.is_none() && !valid_project_ref(&o.from_project) {
            refusal = Some(format!(
                "from_project {:?} is not a project name",
                cut(&o.from_project, 120)
            ));
        }
        if refusal.is_none() {
            // Any other check a local task gets (a bad glob, no title):
            // refused back with its message too, not dropped silently.
            refusal = validate_new_task(&NewTask {
                id: Some(o.id.clone()),
                title: o.title.clone(),
                goal: o.goal.clone(),
                role: Role::Worker,
                paths: o.paths.clone(),
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: o.accept.clone(),
                preview: None,
                reviews: None,
            })
            .err()
            .map(|e| cut(&e.to_string(), 300));
        }
        if refusal.is_some() && !valid_project_ref(&o.from_project) {
            // Not a usable reply address: the peer's only project gets it.
            o.from_project = String::new();
        }
        if let Some(old) = self.pt_get("in", peer, &o.id)? {
            if !old.is_final() {
                return Ok(old);
            }
        }
        let at = now();
        let from = cut(from, 64);
        self.write(|tx| {
            tx.execute(
                "DELETE FROM peer_tasks WHERE dir = 'in' AND peer = ?1 AND task_id = ?2",
                params![peer, o.id],
            )
            .ctx("peer offered")?;
            tx.execute(
                &format!(
                    "INSERT INTO peer_tasks ({COLS}) VALUES ('in', ?1, ?2, ?3, '', '', ?4, 'offered', '', '', '', ?5, ?6, ?6)"
                ),
                params![
                    peer,
                    peer_name,
                    o.id,
                    serde_json::to_string(&o).unwrap_or_default(),
                    from,
                    at
                ],
            )
            .ctx("peer offered")?;
            tx_emit(
                tx,
                "peer.task_received",
                None,
                None,
                &json!({"peer": peer_name, "task": o.id, "title": o.title, "accept": o.accept}),
            )?;
            Ok(())
        })?;
        let mut pt = self
            .pt_get("in", peer, &o.id)?
            .ok_or_else(|| Error::Other("offer not stored".into()))?;
        if let Some(reason) = refusal {
            pt.status = "refused".into();
            pt.reason = reason.clone();
            self.pt_send(
                &pt,
                "task_refuse",
                json!({"id": pt.task_id, "reason": reason}),
            )?;
            // The event log keeps it (`peer.task_refused`, with the reason).
            self.pt_set(&pt, "peer.task_refused")?;
        }
        Ok(pt)
    }

    /// The offer `query` names: `peer/id` (peer by name or host id), or a
    /// bare id when only one peer offered it.
    pub fn peer_offer_find(&self, query: &str) -> Result<PeerTask> {
        let (peer, id) = match query.split_once('/') {
            Some((p, i)) => (Some(p), i),
            None => (None, query),
        };
        let (id, peer) = match (peer, split_proxy(id)) {
            (None, Some((i, p))) => (i, Some(p)),
            _ => (id, peer),
        };
        let hits: Vec<PeerTask> = self
            .peer_tasks(Some("in"))?
            .into_iter()
            .filter(|t| t.task_id == id && peer.is_none_or(|p| p == t.peer_name || p == t.peer))
            .collect();
        match hits.len() {
            0 => Err(Error::NotFound(format!("no task offer {query}"))),
            1 => Ok(hits.into_iter().next().unwrap()),
            _ => Err(Error::Invalid(format!(
                "task offer {id} came from more than one peer: name it as peer/{id}"
            ))),
        }
    }

    /// Accepts an offer: adds it as a normal local task (its own id, or
    /// `id-<peer>` when that is taken) and tells the peer. `by`: the human
    /// or lead who accepted it, or `auto`.
    pub fn peer_task_accept(&self, query: &str, by: &str) -> Result<(PeerTask, Task)> {
        let mut pt = self.peer_offer_find(query)?;
        if pt.status != "offered" {
            return Err(Error::Refused(format!(
                "task offer {}/{} is {}, not waiting",
                pt.peer_name, pt.task_id, pt.status
            )));
        }
        let o = &pt.offer;
        let mut id = o.id.clone();
        if self.get_task(&id).is_ok() {
            id = format!("{}-{}", o.id, pt.peer_name);
            if !valid_task_id(&id) || self.get_task(&id).is_ok() {
                return Err(Error::Conflict(format!(
                    "task {} already exists here; refuse the offer or rename the local task",
                    o.id
                )));
            }
        }
        let goal = format!(
            "{}\n\n(Delegated by {}@{} (their task {}); accepted by {by}.)",
            o.goal, pt.by, pt.peer_name, o.id
        );
        let task = self.add_task_by(
            NewTask {
                id: Some(id.clone()),
                title: o.title.clone(),
                goal,
                role: Role::Worker,
                paths: o.paths.clone(),
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: o.accept.clone(),
                preview: None,
                reviews: None,
            },
            Some(by),
        )?;
        pt.status = "accepted".into();
        pt.local_id = id.clone();
        pt.last_sent = "queued".into();
        self.pt_send(&pt, "task_accept", json!({"id": pt.task_id, "local": id}))?;
        self.pt_set(&pt, "peer.task_accepted")?;
        Ok((pt, task))
    }

    /// Refuses an offer and tells the peer why.
    pub fn peer_task_refuse(&self, query: &str, by: &str, reason: &str) -> Result<PeerTask> {
        let mut pt = self.peer_offer_find(query)?;
        if pt.status != "offered" {
            return Err(Error::Refused(format!(
                "task offer {}/{} is {}, not waiting",
                pt.peer_name, pt.task_id, pt.status
            )));
        }
        let reason = if reason.trim().is_empty() {
            format!("refused by {by}")
        } else {
            reason.trim().to_string()
        };
        pt.status = "refused".into();
        pt.reason = reason.clone();
        self.pt_send(
            &pt,
            "task_refuse",
            json!({"id": pt.task_id, "reason": reason}),
        )?;
        self.pt_set(&pt, "peer.task_refused")?;
        Ok(pt)
    }

    /// Sends the status of every accepted offer back when it changed
    /// (`task_event`), and the result once it is done or cancelled
    /// (`task_result`). The number of envelopes queued.
    pub fn peer_task_sync(&self) -> Result<usize> {
        let mut n = 0;
        for mut pt in self.peer_tasks(Some("in"))? {
            if pt.is_final() || pt.local_id.is_empty() {
                continue;
            }
            let (status, note) = match self.get_task(&pt.local_id) {
                Ok(t) => (t.status, t.note.unwrap_or_default()),
                Err(_) => (TaskStatus::Cancelled, "the task was removed".to_string()),
            };
            if status.as_str() == pt.last_sent {
                continue;
            }
            let shown_note = match status {
                TaskStatus::Blocked | TaskStatus::Review | TaskStatus::Cancelled => {
                    cut(note.trim().lines().last().unwrap_or(""), 1024)
                }
                _ => String::new(),
            };
            self.pt_send(
                &pt,
                "task_event",
                json!({"id": pt.task_id, "status": status.as_str(), "note": shown_note}),
            )?;
            n += 1;
            pt.last_sent = status.as_str().into();
            if matches!(status, TaskStatus::Done | TaskStatus::Cancelled) {
                let r = self.peer_result(&pt, status, &note);
                self.pt_send(
                    &pt,
                    "task_result",
                    serde_json::to_value(&r).unwrap_or_default(),
                )?;
                n += 1;
                pt.status = status.as_str().into();
                pt.result = Some(r);
            }
            self.pt_set(&pt, "peer.task_synced")?;
        }
        Ok(n)
    }

    fn peer_result(&self, pt: &PeerTask, status: TaskStatus, note: &str) -> TaskResult {
        let done = status == TaskStatus::Done;
        let commit = done
            .then(|| note.trim().to_string())
            .filter(|c| !c.is_empty() && c.chars().all(|c| c.is_ascii_hexdigit()));
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&self.root)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        };
        let (message, files) = match &commit {
            Some(c) => (
                git(&["show", "-s", "--format=%B", c]).trim().to_string(),
                git(&["show", "--name-only", "--format=", c])
                    .lines()
                    .filter(|l| !l.trim().is_empty() && !l.starts_with(".jonggrang/"))
                    .map(str::to_string)
                    .collect(),
            ),
            None => (String::new(), vec![]),
        };
        let learnings = crate::memory::load_files(&crate::memory::scan(&self.root).1)
            .0
            .into_iter()
            .filter(|n| n.by.task.as_deref() == Some(pt.local_id.as_str()))
            .take(5)
            .map(|n| Learning {
                kind: n.kind,
                title: n.title,
                body: n.body,
            })
            .collect();
        let gate = match (done, &pt.offer.accept) {
            (_, None) => "none",
            (true, Some(_)) => "passed",
            (false, Some(_)) => "not run",
        };
        TaskResult {
            id: pt.task_id.clone(),
            status: status.as_str().into(),
            commit,
            message: cut(&message, 4096),
            files,
            gate: gate.into(),
            note: if done {
                String::new()
            } else {
                cut(note.trim(), 2048)
            },
            learnings,
        }
    }
}

#[cfg(test)]
mod tests;
