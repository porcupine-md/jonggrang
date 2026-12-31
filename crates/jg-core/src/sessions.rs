//! Each agent's own harness session (automatic resume, `agent restart
//! --resume`): one row per agent, written by its hooks, forgotten when
//! jonggrang starts it fresh (a NULL value), so a later restart never
//! brings back a conversation the agent had already left.
use crate::{Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension};

/// Bring this feature's schema up to date (idempotent).
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_sessions (
            agent TEXT PRIMARY KEY,
            harness TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL DEFAULT 'id',
            value TEXT,
            root TEXT NOT NULL DEFAULT '',
            updated INTEGER NOT NULL DEFAULT 0
        );",
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl SqliteLedger {
    pub(crate) fn record_agent_session_impl(&self, agent: &str, s: &AgentSession) -> Result<()> {
        let conn = self.lock();
        let same: bool = conn
            .query_row(
                "SELECT 1 FROM agent_sessions WHERE agent = ?1 AND harness = ?2
                 AND kind = ?3 AND value = ?4 AND root = ?5",
                params![agent, s.harness, s.kind, s.value, s.root],
                |_| Ok(()),
            )
            .optional()
            .ctx("agent session")?
            .is_some();
        if same {
            return Ok(());
        }
        conn.execute(
            "INSERT OR REPLACE INTO agent_sessions (agent, harness, kind, value, root, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![agent, s.harness, s.kind, s.value, s.root, now()],
        )
        .ctx("record agent session")?;
        Ok(())
    }

    /// `None` for no row; `Some(None)` for a forgotten one.
    pub(crate) fn agent_session_row(&self, agent: &str) -> Result<Option<Option<AgentSession>>> {
        self.lock()
            .query_row(
                "SELECT harness, kind, value, root FROM agent_sessions WHERE agent = ?1",
                params![agent],
                |r| {
                    let value: Option<String> = r.get(2)?;
                    Ok(value.map(|value| AgentSession {
                        harness: r.get(0).unwrap_or_default(),
                        kind: r.get(1).unwrap_or_default(),
                        value,
                        root: r.get(3).unwrap_or_default(),
                    }))
                },
            )
            .optional()
            .ctx("agent session")
    }

    pub(crate) fn agent_session_impl(&self, agent: &str) -> Result<Option<AgentSession>> {
        match self.agent_session_row(agent)? {
            Some(row) => Ok(row),
            // Recorded before this table: a Claude agent's newest transcript.
            None => Ok(self.latest_session_source(agent)?.map(|src| AgentSession {
                harness: "claude".into(),
                kind: "path".into(),
                value: src,
                root: self.root().display().to_string(),
            })),
        }
    }

    /// Forget `agent`'s session: it starts fresh, so the old one must not
    /// come back on a later restart.
    pub fn forget_agent_session(&self, agent: &str) -> Result<()> {
        self.lock()
            .execute(
                "INSERT OR REPLACE INTO agent_sessions (agent, harness, kind, value, root, updated)
                 VALUES (?1, '', 'id', NULL, '', ?2)",
                params![agent, now()],
            )
            .ctx("forget agent session")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> AgentSession {
        AgentSession {
            harness: "codex".into(),
            kind: "id".into(),
            value: v.into(),
            root: "/p".into(),
        }
    }

    #[test]
    fn agent_session_records_replaces_and_forgets() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        assert_eq!(l.agent_session("a2").unwrap(), None);
        l.record_agent_session("a2", &s("one")).unwrap();
        l.record_agent_session("a2", &s("two")).unwrap();
        l.record_agent_session("a3", &s("three")).unwrap();
        assert_eq!(l.agent_session("a2").unwrap(), Some(s("two")));
        l.forget_agent_session("a2").unwrap();
        assert_eq!(l.agent_session("a2").unwrap(), None);
        assert_eq!(l.agent_session("a3").unwrap(), Some(s("three")));
        l.record_agent_session("a2", &s("four")).unwrap();
        assert_eq!(l.agent_session("a2").unwrap(), Some(s("four")));
    }
}
