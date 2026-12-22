//! Durable link bus on `.jonggrang/state.db`. See ARCHITECTURE.md "Link bus".
use jg_proto::*;
use rusqlite::{params, Connection, Row};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// pi-link batch cap: messages per batch.
pub const BATCH_MAX_MSGS: usize = 20;
/// pi-link batch cap: total body chars per batch (also the max single body).
pub const BATCH_MAX_CHARS: usize = 16000;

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
                    ON messages(recipient, read);",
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
        let conn = self.conn();
        conn.execute(
            "INSERT INTO messages(sender, recipient, body, at, read) VALUES (?1, ?2, ?3, ?4, 0)",
            params![from, to, body, at],
        )
        .map_err(db)?;
        Ok(Message {
            id: conn.last_insert_rowid(),
            from: from.into(),
            to: to.into(),
            body: body.into(),
            at,
            read: false,
        })
    }

    fn unread(&self, to: &str) -> Result<Vec<Message>> {
        let conn = self.conn();
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM messages WHERE recipient = ?1 AND read = 0 ORDER BY id"
            ))
            .map_err(db)?;
        let rows = st.query_map([to], row_to_msg).map_err(db)?;
        rows.collect::<rusqlite::Result<_>>().map_err(db)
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
        let mut st = conn
            .prepare(&format!(
                "SELECT {COLS} FROM messages WHERE sender = ?1 OR recipient = ?1
                 ORDER BY id DESC LIMIT ?2"
            ))
            .map_err(db)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = st
            .query_map(params![agent, limit], row_to_msg)
            .map_err(db)?;
        let mut v: Vec<Message> = rows.collect::<rusqlite::Result<_>>().map_err(db)?;
        v.reverse();
        Ok(v)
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
