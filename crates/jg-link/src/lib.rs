//! Durable link bus on `.jonggrang/state.db`. See docs/architecture.md "Link bus".
use jg_proto::*;
use rusqlite::{params, Connection, Row};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// pi-link batch cap: messages per batch.
pub const BATCH_MAX_MSGS: usize = 20;
/// pi-link batch cap: total body chars per batch (also the max single body).
pub const BATCH_MAX_CHARS: usize = 16000;

#[cfg(feature = "peer")]
pub mod peer;

pub struct SqliteInbox {
    conn: Mutex<Connection>,
}

fn db(e: rusqlite::Error) -> Error {
    Error::Other(format!("sqlite: {e}"))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn row_to_msg(r: &Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: r.get(0)?,
        from: r.get(1)?,
        to: r.get(2)?,
        body: r.get(3)?,
        at: r.get(4)?,
        read: r.get::<_, i64>(5)? != 0,
    })
}

const COLS: &str = "id, sender, recipient, body, at, read";

/// The ledger's agents (same db): `(id, name, aliases)`. Empty when the
/// ledger has not created its table (an inbox opened on its own, in tests).
fn agents(conn: &Connection) -> Vec<(String, String, Vec<String>)> {
    let q = || -> rusqlite::Result<Vec<(String, String, Vec<String>)>> {
        let mut st = conn.prepare("SELECT id, name, aliases FROM agents ORDER BY name")?;
        let rows = st.query_map([], |r| {
            let aliases: String = r.get(2)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                serde_json::from_str(&aliases).unwrap_or_default(),
            ))
        })?;
        rows.collect()
    };
    q().unwrap_or_default()
}

/// The id `who` (id, name or alias) resolves to, else `who` unchanged.
fn resolve(all: &[(String, String, Vec<String>)], who: &str) -> String {
    all.iter()
        .find(|a| a.0 == who)
        .or_else(|| all.iter().find(|a| a.1 == who))
        .or_else(|| all.iter().find(|a| a.2.iter().any(|x| x == who)))
        .map(|a| a.0.clone())
        .unwrap_or_else(|| who.to_string())
}

/// Messages store ids; callers see the agents' current names.
fn shown(all: &[(String, String, Vec<String>)], mut m: Message) -> Message {
    let name = |id: &str| {
        all.iter()
            .find(|a| a.0 == id)
            .map(|a| a.1.clone())
            .unwrap_or_else(|| id.to_string())
    };
    m.from = name(&m.from);
    m.to = name(&m.to);
    m
}

/// Writes one message from `from` to `to` (id, name or alias) on `conn`,
/// inside whatever transaction the caller holds: the peer outbox writes a
/// refusal notice in the same transaction that marks the row refused
/// (`SqliteLedger::peer_settle_with` in jg-core). The `messages` table must
/// exist ([`SqliteInbox::open`] creates it). No broadcast, no body checks.
pub fn send_in(conn: &Connection, from: &str, to: &str, body: &str) -> Result<i64> {
    let all = agents(conn);
    conn.execute(
        "INSERT INTO messages(sender, recipient, body, at, read) VALUES (?1, ?2, ?3, ?4, 0)",
        params![resolve(&all, from), resolve(&all, to), body, now()],
    )
    .map_err(db)?;
    Ok(conn.last_insert_rowid())
}

impl SqliteInbox {
    /// Open `<root>/.jonggrang/state.db` (creating it and the `messages` table).
    pub fn open(root: &Path) -> Result<Self> {
        let dir = root.join(".jonggrang");
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::Other(format!("create {}: {e}", dir.display())))?;
        let conn = Connection::open(dir.join("state.db")).map_err(db)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db)?;
        // Switching a fresh db to WAL can return SQLITE_BUSY without going
        // through the busy handler when several processes open it at once,
        // so retry the init for up to ~5s.
        let init = |c: &Connection| -> rusqlite::Result<()> {
            c.pragma_update(None, "journal_mode", "WAL")?;
            c.execute_batch(
                "CREATE TABLE IF NOT EXISTS messages(
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    sender TEXT, recipient TEXT, body TEXT, at INTEGER,
                    read INTEGER DEFAULT 0);
                 CREATE INDEX IF NOT EXISTS messages_recipient_read
                    ON messages(recipient, read);
                 CREATE TABLE IF NOT EXISTS peer_seen(
                    id TEXT PRIMARY KEY, at INTEGER NOT NULL);",
            )
        };
        let mut tries = 0;
        loop {
            match init(&conn) {
                Ok(()) => break,
                Err(rusqlite::Error::SqliteFailure(e, _))
                    if e.code == rusqlite::ErrorCode::DatabaseBusy && tries < 250 =>
                {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(db(e)),
            }
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Inbox for SqliteInbox {
    fn send(&self, from: &str, to: &str, body: &str) -> Result<Message> {
        if to.trim().is_empty() {
            return Err(Error::Invalid("recipient is empty".into()));
        }
        if body.trim().is_empty() {
            return Err(Error::Invalid("message body is empty".into()));
        }
        let n = body.chars().count();
        if n > BATCH_MAX_CHARS {
            return Err(Error::Invalid(format!(
                "message body is {n} chars; max is {BATCH_MAX_CHARS}"
            )));
        }
        let at = now();
        let mut conn = self.conn();
        let all = agents(&conn);
        let from_id = resolve(&all, from);
        let to_ids: Vec<String> = if to == BROADCAST {
            let ids: Vec<String> = all
                .iter()
                .map(|a| a.0.clone())
                .filter(|id| *id != from_id)
                .collect();
            if ids.is_empty() {
                return Err(Error::Invalid(
                    "broadcast: no other registered agents".into(),
                ));
            }
            ids
        } else {
            vec![resolve(&all, to)]
        };
        let tx = conn.transaction().map_err(db)?;
        let mut first = None;
        for to_id in &to_ids {
            tx.execute(
                "INSERT INTO messages(sender, recipient, body, at, read) VALUES (?1, ?2, ?3, ?4, 0)",
                params![from_id, to_id, body, at],
            )
            .map_err(db)?;
            first.get_or_insert(tx.last_insert_rowid());
        }
        tx.commit().map_err(db)?;
        let m = Message {
            id: first.unwrap_or_default(),
            from: from_id,
            to: to_ids[0].clone(),
            body: body.into(),
            at,
            read: false,
        };
        let mut m = shown(&all, m);
        if to == BROADCAST {
            m.to = BROADCAST.into();
        }
        Ok(m)
    }

    fn unread(&self, to: &str) -> Result<Vec<Message>> {
        let conn = self.conn();
        let all = agents(&conn);
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM messages WHERE recipient = ?1 AND read = 0 ORDER BY id"
            ))
            .map_err(db)?;
        let rows = st.query_map([resolve(&all, to)], row_to_msg).map_err(db)?;
        let v: Vec<Message> = rows.collect::<rusqlite::Result<_>>().map_err(db)?;
        Ok(v.into_iter().map(|m| shown(&all, m)).collect())
    }

    fn ack(&self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut conn = self.conn();
        let tx = conn.transaction().map_err(db)?;
        {
            let mut st = tx
                .prepare("UPDATE messages SET read = 1 WHERE id = ?1")
                .map_err(db)?;
            for id in ids {
                st.execute([id]).map_err(db)?;
            }
        }
        tx.commit().map_err(db)
    }

    fn history(&self, agent: &str, limit: usize) -> Result<Vec<Message>> {
        let conn = self.conn();
        let all = agents(&conn);
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM messages WHERE sender = ?1 OR recipient = ?1
                 ORDER BY id DESC LIMIT ?2"
            ))
            .map_err(db)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = st
            .query_map(params![resolve(&all, agent), limit], row_to_msg)
            .map_err(db)?;
        let mut v: Vec<Message> = rows.collect::<rusqlite::Result<_>>().map_err(db)?;
        v.reverse();
        Ok(v.into_iter().map(|m| shown(&all, m)).collect())
    }
}

impl SqliteInbox {
    /// The last `limit` messages between anyone, oldest first (for boards).
    pub fn recent(&self, limit: usize) -> Result<Vec<Message>> {
        let conn = self.conn();
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM messages ORDER BY id DESC LIMIT ?1"
            ))
            .map_err(db)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = st.query_map([limit], row_to_msg).map_err(db)?;
        let mut v: Vec<Message> = rows.collect::<rusqlite::Result<_>>().map_err(db)?;
        v.reverse();
        Ok(v)
    }
}

/// What [`SqliteInbox::deliver_peer`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerDelivery {
    /// Stored for these message ids (`dup`: this envelope id was stored
    /// before, nothing new written).
    Delivered { ids: Vec<i64>, dup: bool },
    /// No agent here by that name (or no agent at all for `*`).
    UnknownAgent,
}

/// How long a delivered envelope id is remembered (the peer stream's
/// 7-day dedupe window).
pub const PEER_SEEN_SECS: i64 = 7 * 86_400;

impl SqliteInbox {
    /// Writes a message that came from a paired server: `from` is
    /// `name@peer`, `to` an agent here (id, name or alias) or `*` (each
    /// agent). Idempotent on `envelope_id`, across restarts.
    pub fn deliver_peer(
        &self,
        envelope_id: &str,
        from: &str,
        to: &str,
        body: &str,
    ) -> Result<PeerDelivery> {
        let at = now();
        let mut conn = self.conn();
        let all = agents(&conn);
        let tx = conn.transaction().map_err(db)?;
        tx.execute("DELETE FROM peer_seen WHERE at < ?1", [at - PEER_SEEN_SECS])
            .map_err(db)?;
        let seen: bool = tx
            .prepare("SELECT 1 FROM peer_seen WHERE id = ?1")
            .and_then(|mut s| s.exists([envelope_id]))
            .map_err(db)?;
        if seen {
            return Ok(PeerDelivery::Delivered {
                ids: vec![],
                dup: true,
            });
        }
        let to_ids: Vec<String> = if to == BROADCAST {
            all.iter().map(|a| a.0.clone()).collect()
        } else {
            let id = resolve(&all, to);
            all.iter()
                .filter(|a| a.0 == id)
                .map(|a| a.0.clone())
                .collect()
        };
        if to_ids.is_empty() {
            return Ok(PeerDelivery::UnknownAgent);
        }
        let mut ids = Vec::new();
        for to_id in &to_ids {
            tx.execute(
                "INSERT INTO messages(sender, recipient, body, at, read) VALUES (?1, ?2, ?3, ?4, 0)",
                params![from, to_id, body, at],
            )
            .map_err(db)?;
            ids.push(tx.last_insert_rowid());
        }
        tx.execute(
            "INSERT INTO peer_seen(id, at) VALUES (?1, ?2)",
            params![envelope_id, at],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(PeerDelivery::Delivered { ids, dup: false })
    }
}

/// Take the next pi-link batch for `to`: oldest unread first, at most
/// `max_msgs` messages and `max_chars` total body chars (a single oversized
/// first message is still taken alone). Acks exactly the taken messages and
/// returns their `format_batch` text; `None` when nothing is unread.
pub fn take_batch(
    inbox: &dyn Inbox,
    to: &str,
    max_msgs: usize,
    max_chars: usize,
) -> Result<Option<String>> {
    let unread = inbox.unread(to)?;
    let mut taken = Vec::new();
    let mut chars = 0usize;
    for m in unread {
        let n = m.body.chars().count();
        if !taken.is_empty() && (taken.len() >= max_msgs || chars + n > max_chars) {
            break;
        }
        chars += n;
        taken.push(m);
    }
    if taken.is_empty() {
        return Ok(None);
    }
    let ids: Vec<i64> = taken.iter().map(|m| m.id).collect();
    inbox.ack(&ids)?;
    Ok(Some(format_batch(&taken)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn inbox() -> (tempfile::TempDir, SqliteInbox) {
        let d = tempfile::tempdir().unwrap();
        let i = SqliteInbox::open(d.path()).unwrap();
        (d, i)
    }

    /// An inbox next to a ledger-like agents table: a1 lead, a2 worker-1
    /// (formerly w1), a3 worker-2.
    fn inbox_with_agents() -> (tempfile::TempDir, SqliteInbox) {
        let (d, i) = inbox();
        i.conn()
            .execute_batch(
                r#"CREATE TABLE agents (id TEXT PRIMARY KEY, name TEXT NOT NULL,
                       aliases TEXT NOT NULL DEFAULT '[]');
                   INSERT INTO agents VALUES ('a1', 'lead', '[]');
                   INSERT INTO agents VALUES ('a2', 'worker-1', '["w1"]');
                   INSERT INTO agents VALUES ('a3', 'worker-2', '[]');"#,
            )
            .unwrap();
        (d, i)
    }

    #[test]
    fn messages_store_ids_and_show_names() {
        let (_d, i) = inbox_with_agents();
        // To by alias, from by name: stored as ids.
        let m = i.send("lead", "w1", "hi").unwrap();
        assert_eq!((m.from.as_str(), m.to.as_str()), ("lead", "worker-1"));
        let stored: (String, String) = i
            .conn()
            .query_row(
                "SELECT sender, recipient FROM messages WHERE id = ?1",
                [m.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, ("a1".into(), "a2".into()));
        // Any of id, name or alias reads the same inbox.
        for who in ["a2", "worker-1", "w1"] {
            let u = i.unread(who).unwrap();
            assert_eq!(u.len(), 1, "{who}");
            assert_eq!(u[0].from, "lead");
        }
        assert_eq!(i.history("a1", 10).unwrap().len(), 1);
    }

    #[test]
    fn broadcast_reaches_everyone_but_the_sender() {
        let (_d, i) = inbox_with_agents();
        let m = i.send("worker-1", BROADCAST, "rebasing main").unwrap();
        assert_eq!(m.to, "*");
        assert_eq!(m.from, "worker-1");
        assert!(i.unread("worker-1").unwrap().is_empty());
        for who in ["lead", "worker-2"] {
            let u = i.unread(who).unwrap();
            assert_eq!(u.len(), 1, "{who}");
            assert_eq!(
                (u[0].from.as_str(), u[0].body.as_str()),
                ("worker-1", "rebasing main")
            );
            assert_eq!(u[0].to, who);
        }
        // Without other agents there is nobody to broadcast to.
        let (_d2, lone) = inbox();
        assert!(lone.send("human", BROADCAST, "x").is_err());
    }

    #[test]
    fn send_unread_ack_roundtrip() {
        let (_d, i) = inbox();
        let m = i.send("lead", "worker-1", "hello").unwrap();
        assert_eq!(
            (m.from.as_str(), m.to.as_str(), m.read),
            ("lead", "worker-1", false)
        );
        let u = i.unread("worker-1").unwrap();
        assert_eq!(u, vec![m.clone()]);
        assert!(i.unread("lead").unwrap().is_empty());
        i.ack(&[m.id, 9999]).unwrap();
        assert!(i.unread("worker-1").unwrap().is_empty());
        assert!(i.history("worker-1", 10).unwrap()[0].read);
    }

    #[test]
    fn validation() {
        let (_d, i) = inbox();
        assert!(matches!(i.send("a", "", "x"), Err(Error::Invalid(_))));
        assert!(matches!(i.send("a", "b", "  "), Err(Error::Invalid(_))));
        let big = "x".repeat(BATCH_MAX_CHARS + 1);
        assert!(matches!(i.send("a", "b", &big), Err(Error::Invalid(_))));
        i.send("a", "b", &"x".repeat(BATCH_MAX_CHARS)).unwrap();
        let g = i.send("a", "rev@team", "hi").unwrap();
        assert_eq!(i.unread("rev@team").unwrap(), vec![g]);
    }

    #[test]
    fn unread_oldest_first() {
        let (_d, i) = inbox();
        for n in 0..5 {
            i.send("lead", "w", &format!("m{n}")).unwrap();
        }
        let bodies: Vec<_> = i.unread("w").unwrap().into_iter().map(|m| m.body).collect();
        assert_eq!(bodies, ["m0", "m1", "m2", "m3", "m4"]);
    }

    #[test]
    fn recent_across_agents() {
        let (_d, i) = inbox();
        i.send("a", "b", "1").unwrap();
        i.send("x", "y", "2").unwrap();
        i.send("b", "a", "3").unwrap();
        let v: Vec<_> = i.recent(2).unwrap().into_iter().map(|m| m.body).collect();
        assert_eq!(v, ["2", "3"]);
    }

    #[test]
    fn history_limit_and_order() {
        let (_d, i) = inbox();
        i.send("lead", "w", "1").unwrap();
        i.send("w", "lead", "2").unwrap();
        i.send("x", "y", "noise").unwrap();
        i.send("lead", "w", "3").unwrap();
        i.send("w", "x", "4").unwrap();
        let all: Vec<_> = i
            .history("w", 10)
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect();
        assert_eq!(all, ["1", "2", "3", "4"]);
        let last: Vec<_> = i
            .history("w", 2)
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect();
        assert_eq!(last, ["3", "4"]);
        assert!(i.history("w", 0).unwrap().is_empty());
    }

    #[test]
    fn take_batch_limits() {
        let (_d, i) = inbox();
        assert_eq!(
            take_batch(&i, "w", BATCH_MAX_MSGS, BATCH_MAX_CHARS).unwrap(),
            None
        );
        for n in 0..5 {
            i.send("lead", "w", &format!("msg{n}")).unwrap();
        }
        // msg count cap
        let b = take_batch(&i, "w", 2, 1000).unwrap().unwrap();
        assert!(b.starts_with("[Link: 2 message(s) received]\n"));
        assert!(b.contains("From \"lead\":\nmsg0\n") && b.contains("msg1"));
        assert_eq!(i.unread("w").unwrap().len(), 3);
        // char cap: 4 + 4 fits in 9, third does not
        let b = take_batch(&i, "w", 20, 9).unwrap().unwrap();
        assert!(b.starts_with("[Link: 2 message(s) received]"));
        assert!(b.contains("msg2") && b.contains("msg3") && !b.contains("msg4"));
        let rest = i.unread("w").unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].body, "msg4");
        // oversized first message is still taken alone
        i.send("lead", "w", "a longer message").unwrap();
        let b = take_batch(&i, "w", 20, 2).unwrap().unwrap();
        assert!(b.starts_with("[Link: 1 message(s) received]") && b.contains("msg4"));
        let b = take_batch(&i, "w", 20, 2).unwrap().unwrap();
        assert!(b.contains("a longer message"));
        assert_eq!(take_batch(&i, "w", 20, 2).unwrap(), None);
    }

    #[test]
    fn two_instances_share_state() {
        let d = tempfile::tempdir().unwrap();
        let a = SqliteInbox::open(d.path()).unwrap();
        let b = SqliteInbox::open(d.path()).unwrap();
        let m = a.send("lead", "w", "ping").unwrap();
        assert_eq!(b.unread("w").unwrap(), vec![m.clone()]);
        b.ack(&[m.id]).unwrap();
        assert!(a.unread("w").unwrap().is_empty());
        assert!(d.path().join(".jonggrang/state.db").exists());
    }

    #[test]
    fn concurrent_sends() {
        let d = Arc::new(tempfile::tempdir().unwrap());
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let d = d.clone();
                std::thread::spawn(move || {
                    let i = SqliteInbox::open(d.path()).unwrap();
                    for n in 0..25 {
                        i.send(&format!("w{t}"), "lead", &format!("{t}-{n}"))
                            .unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let i = SqliteInbox::open(d.path()).unwrap();
        assert_eq!(i.unread("lead").unwrap().len(), 200);
    }
}
