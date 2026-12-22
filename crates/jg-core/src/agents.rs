//! Agent lifecycle in the ledger: forgetting a gone agent (`agent forget`,
//! `agent prune`) and the id high-water mark that keeps a forgotten id from
//! being handed out again.
use crate::{tx_current, tx_emit, tx_get_agent, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::json;

/// `meta` key: the highest `a<N>` ever allocated to an agent that has since
/// been forgotten. `tx_new_agent_id` never goes at or below it, so old
/// tasks, events and messages that name a forgotten id never point at a
/// new agent.
pub const ID_HWM_META: &str = "agent_id_hwm";

/// Agent lifecycle schema: nothing beyond the core tables (the high-water
/// mark lives in `meta`).
pub(crate) fn migrate(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// The id high-water mark (0 when nothing was forgotten).
pub(crate) fn tx_id_hwm(tx: &Transaction) -> Result<u64> {
    let v: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![ID_HWM_META],
            |r| r.get(0),
        )
        .optional()
        .ctx("id hwm")?;
    Ok(v.and_then(|s| s.parse().ok()).unwrap_or(0))
}

impl SqliteLedger {
    /// Remove a gone agent with no current task: its row (so its name and
    /// aliases are free again) and its home-tab and hidden marks. Its id is
    /// never reused. Emits `agent.forgotten`.
    pub fn forget_agent(&self, who: &str) -> Result<AgentInfo> {
        self.write(|tx| {
            let a = tx_get_agent(tx, who)?;
            if a.status != "gone" {
                return Err(Error::Conflict(format!(
                    "{} is {}, not gone: stop it first (`jonggrang agent stop {}`)",
                    a.name, a.status, a.name
                )));
            }
            if let Some(t) = tx_current(tx, &a.id)? {
                return Err(Error::Conflict(format!(
                    "{} still holds task {} ({}): finish, block or retry it first",
                    a.name,
                    t.id,
                    t.status.as_str()
                )));
            }
            if is_agent_id_shaped(&a.id) {
                if let Ok(n) = a.id[1..].parse::<u64>() {
                    if n > tx_id_hwm(tx)? {
                        tx.execute(
                            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                            params![ID_HWM_META, n.to_string()],
                        )
                        .ctx("id hwm")?;
                    }
                }
            }
            tx.execute("DELETE FROM agents WHERE id = ?1", params![a.id])
                .ctx("forget agent")?;
            for prefix in [Self::HOME_TAB_META_PREFIX, Self::HIDDEN_META_PREFIX] {
                tx.execute(
                    "DELETE FROM meta WHERE key = ?1",
                    params![format!("{prefix}{}", a.id)],
                )
                .ctx("forget agent")?;
            }
            tx_emit(
                tx,
                "agent.forgotten",
                None,
                Some(&a.id),
                &json!({"name": a.name, "aliases": a.aliases}),
            )?;
            Ok(a)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(name: &str, status: &str) -> AgentInfo {
        AgentInfo {
            id: String::new(),
            name: name.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: status.into(),
            context_used: None,
            last_seen: 0,
        }
    }

    #[test]
    fn forget_frees_the_name_and_never_reuses_the_id() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("lead", "idle")).unwrap();
        l.register_agent(agent("worker-1", "gone")).unwrap();
        l.rename_agent("worker-1", "w-old").unwrap();
        let a = l.get_agent("w-old").unwrap();
        assert_eq!(a.id, "a2");
        l.set_home_tab("a2", "team").unwrap();
        l.hide_agent("a2", "team").unwrap();

        let f = l.forget_agent("worker-1").unwrap();
        assert_eq!(f.id, "a2");
        assert!(l.get_agent("a2").is_err());
        assert!(l.resolve_agent("worker-1").unwrap().is_none());
        assert!(l.home_tab("a2").unwrap().is_none());
        assert!(l.hidden_origin("a2").unwrap().is_none());
        let ev = l.events_since(0).unwrap();
        assert!(ev
            .iter()
            .any(|e| e.kind == "agent.forgotten" && e.agent.as_deref() == Some("a2")));

        // The name and the alias are free; the id is not.
        l.register_agent(agent("worker-1", "starting")).unwrap();
        assert_eq!(l.get_agent("worker-1").unwrap().id, "a3");
        l.register_agent(agent("w-old", "starting")).unwrap();
        assert_eq!(l.get_agent("w-old").unwrap().id, "a4");
    }

    #[test]
    fn forget_refuses_live_agents_and_task_holders() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(agent("worker-1", "idle")).unwrap();
        let e = l.forget_agent("worker-1").unwrap_err().to_string();
        assert!(e.contains("not gone"), "{e}");
        assert!(l.forget_agent("nobody").is_err());

        l.add_task(serde_json::from_value(json!({"title": "x", "paths": ["src/**"]})).unwrap())
            .unwrap();
        l.next_task("a1").unwrap().unwrap();
        l.register_agent(AgentInfo {
            id: "a1".into(),
            ..agent("worker-1", "gone")
        })
        .unwrap();
        let e = l.forget_agent("worker-1").unwrap_err().to_string();
        assert!(e.contains("still holds task t1"), "{e}");
        assert!(l.get_agent("a1").is_ok());
    }
}
