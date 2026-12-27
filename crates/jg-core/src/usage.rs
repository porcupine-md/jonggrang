//! Token and cost totals per agent and task, fed by the hook's usage reader
//! (`jg_hook::usage`). One row per (agent, task); `task_id` is '' for usage
//! while the agent held no task. A cursor per (agent, source file) records
//! where the reader stopped, so each hook call reads only what is new.
use crate::{Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension};

/// Bring this feature's schema up to date (idempotent).
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS usage (
            agent TEXT NOT NULL,
            task_id TEXT NOT NULL DEFAULT '',
            input INTEGER NOT NULL DEFAULT 0,
            output INTEGER NOT NULL DEFAULT 0,
            cache_read INTEGER NOT NULL DEFAULT 0,
            cache_write INTEGER NOT NULL DEFAULT 0,
            cost REAL,
            PRIMARY KEY (agent, task_id)
        );
        CREATE TABLE IF NOT EXISTS usage_cursors (
            agent TEXT NOT NULL,
            source TEXT NOT NULL,
            cursor TEXT NOT NULL,
            PRIMARY KEY (agent, source)
        );",
    )?;
    // When each source was last read: the newest is the agent's current
    // harness session (`agent restart --resume`).
    let has: bool = conn
        .prepare("SELECT 1 FROM pragma_table_info('usage_cursors') WHERE name = 'updated'")?
        .exists([])?;
    if !has {
        conn.execute_batch(
            "ALTER TABLE usage_cursors ADD COLUMN updated INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

/// Nanoseconds since the epoch: orders cursor writes within one second.
fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn n(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

impl SqliteLedger {
    pub(crate) fn usage_cursor_impl(&self, agent: &str, source: &str) -> Result<Option<String>> {
        self.lock()
            .query_row(
                "SELECT cursor FROM usage_cursors WHERE agent = ?1 AND source = ?2",
                params![agent, source],
                |r| r.get(0),
            )
            .optional()
            .ctx("usage cursor")
    }

    pub(crate) fn record_usage_impl(
        &self,
        agent: &str,
        task: Option<&str>,
        source: &str,
        expected: Option<&str>,
        cursor: &str,
        d: &Usage,
    ) -> Result<bool> {
        self.write(|tx| {
            // Compare-and-set: another hook moved the cursor first.
            let now: Option<String> = tx
                .query_row(
                    "SELECT cursor FROM usage_cursors WHERE agent = ?1 AND source = ?2",
                    params![agent, source],
                    |r| r.get(0),
                )
                .optional()
                .ctx("usage cursor")?;
            if now.as_deref() != expected {
                return Ok(false);
            }
            if !d.is_empty() {
                tx.execute(
                    "INSERT INTO usage (agent, task_id, input, output, cache_read, cache_write, cost)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (agent, task_id) DO UPDATE SET
                       input = input + excluded.input,
                       output = output + excluded.output,
                       cache_read = cache_read + excluded.cache_read,
                       cache_write = cache_write + excluded.cache_write,
                       cost = CASE WHEN cost IS NULL AND excluded.cost IS NULL THEN NULL
                              ELSE COALESCE(cost, 0) + COALESCE(excluded.cost, 0) END",
                    params![
                        agent,
                        task.unwrap_or(""),
                        n(d.input),
                        n(d.output),
                        n(d.cache_read),
                        n(d.cache_write),
                        d.cost_usd
                    ],
                )
                .ctx("record usage")?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO usage_cursors (agent, source, cursor, updated)
                 VALUES (?1, ?2, ?3, ?4)",
                params![agent, source, cursor, now_ns()],
            )
            .ctx("usage cursor")?;
            Ok(true)
        })
    }

    /// The session file (Claude: transcript) the hook read last for
    /// `agent`, if any: its current or latest harness session.
    pub fn latest_session_source(&self, agent: &str) -> Result<Option<String>> {
        self.lock()
            .query_row(
                "SELECT source FROM usage_cursors WHERE agent = ?1
                 ORDER BY updated DESC, rowid DESC LIMIT 1",
                params![agent],
                |r| r.get(0),
            )
            .optional()
            .ctx("latest session")
    }

    pub(crate) fn usage_totals_impl(&self) -> Result<Vec<UsageRow>> {
        let conn = self.lock();
        let mut st = conn
            .prepare(
                "SELECT agent, task_id, input, output, cache_read, cache_write, cost
                 FROM usage ORDER BY agent, task_id",
            )
            .ctx("usage totals")?;
        let rows = st
            .query_map([], |r| {
                let task: String = r.get(1)?;
                let u = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
                Ok(UsageRow {
                    agent: r.get(0)?,
                    task_id: (!task.is_empty()).then_some(task),
                    usage: Usage {
                        input: u(2)?,
                        output: u(3)?,
                        cache_read: u(4)?,
                        cache_write: u(5)?,
                        cost_usd: r.get(6)?,
                    },
                })
            })
            .ctx("usage totals")?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .ctx("usage totals")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(input: u64, output: u64, cost: Option<f64>) -> Usage {
        Usage {
            input,
            output,
            cost_usd: cost,
            ..Default::default()
        }
    }

    #[test]
    fn usage_sums_per_agent_and_task_and_keeps_the_cursor() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        assert_eq!(l.usage_cursor("a2", "/t.jsonl").unwrap(), None);
        let ok = |r: Result<bool>| assert!(r.unwrap(), "cursor moved");
        ok(l.record_usage("a2", Some("t1"), "/t.jsonl", None, "c1", &u(10, 5, None)));
        ok(l.record_usage(
            "a2",
            Some("t1"),
            "/t.jsonl",
            Some("c1"),
            "c2",
            &u(1, 1, Some(0.5)),
        ));
        ok(l.record_usage("a2", None, "/t.jsonl", Some("c2"), "c3", &u(3, 0, None)));
        // An empty delta only moves the cursor.
        ok(l.record_usage("a3", Some("t1"), "/p.jsonl", None, "p1", &Usage::default()));
        assert_eq!(
            l.usage_cursor("a2", "/t.jsonl").unwrap().as_deref(),
            Some("c3")
        );
        assert_eq!(
            l.usage_cursor("a3", "/p.jsonl").unwrap().as_deref(),
            Some("p1")
        );
        let rows = l.usage_totals().unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].task_id, None);
        assert_eq!(rows[0].usage, u(3, 0, None));
        assert_eq!(rows[1].task_id.as_deref(), Some("t1"));
        assert_eq!(rows[1].usage, u(11, 6, Some(0.5)));
    }

    #[test]
    fn latest_session_source_is_the_last_one_read() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        assert_eq!(l.latest_session_source("a2").unwrap(), None);
        let z = Usage::default();
        assert!(l
            .record_usage("a2", None, "/s1.jsonl", None, "c1", &z)
            .unwrap());
        assert!(l
            .record_usage("a2", None, "/s2.jsonl", None, "c1", &z)
            .unwrap());
        assert!(l
            .record_usage("a3", None, "/x.jsonl", None, "c1", &z)
            .unwrap());
        assert_eq!(
            l.latest_session_source("a2").unwrap().as_deref(),
            Some("/s2.jsonl")
        );
        assert!(l
            .record_usage("a2", None, "/s1.jsonl", Some("c1"), "c2", &z)
            .unwrap());
        assert_eq!(
            l.latest_session_source("a2").unwrap().as_deref(),
            Some("/s1.jsonl")
        );
    }

    /// Two hooks of one agent run at once (parallel tool calls): both read
    /// cursor c1 and the same new lines. Only the first counts them.
    #[test]
    fn usage_cursor_is_compare_and_set() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        assert!(l
            .record_usage("a2", Some("t1"), "/t", None, "c1", &u(1, 0, None))
            .unwrap());
        let delta = u(100, 10, Some(0.25));
        assert!(l
            .record_usage("a2", Some("t1"), "/t", Some("c1"), "c2", &delta)
            .unwrap());
        assert!(!l
            .record_usage("a2", Some("t1"), "/t", Some("c1"), "c2", &delta)
            .unwrap());
        // A first read raced the same way: the second one finds a cursor.
        assert!(!l
            .record_usage("a2", Some("t1"), "/t", None, "c9", &delta)
            .unwrap());
        assert_eq!(l.usage_cursor("a2", "/t").unwrap().as_deref(), Some("c2"));
        let rows = l.usage_totals().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].usage, u(101, 10, Some(0.25)));
    }
}
