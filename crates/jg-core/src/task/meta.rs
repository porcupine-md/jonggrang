//! Per-task facts the `tasks` row does not hold, read from the event log
//! and the touched list: when the task was last claimed, its last gate run
//! and the commit a passed gate made, and how many files it touched.
//!
//! The gate run is the newest `task.done` / `task.approval` / `task.review`
//! event whose data carries `gate_run` (only task_done writes it: an
//! approval or a reviewer's reject does not count as a gate run). Tasks
//! from before an event existed have none.

use crate::SqliteLedger;
use jg_proto::{Result, TaskId};
use rusqlite::Transaction;
use serde::Serialize;
use std::collections::HashMap;

/// The last gate run of a task.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GateRun {
    pub passed: bool,
    /// Unix seconds.
    pub at: i64,
}

/// What [`SqliteLedger::task_metas`] knows about one task.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct TaskMeta {
    /// Unix seconds of the newest `task.claimed`.
    pub claimed_at: Option<i64>,
    /// The commit the newest passed gate made (none when it committed
    /// nothing). Kept when the task is rejected and queued again.
    pub commit: Option<String>,
    /// Files the task touched (its changeset), partial commits excluded.
    pub files: usize,
    pub gate: Option<GateRun>,
}

fn ctx<T>(r: rusqlite::Result<T>) -> Result<T> {
    r.map_err(|e| jg_proto::Error::Other(format!("task meta: {e}")))
}

fn tx_metas(tx: &Transaction, one: Option<&str>) -> Result<HashMap<TaskId, TaskMeta>> {
    let mut out: HashMap<TaskId, TaskMeta> = HashMap::new();
    let filter = if one.is_some() {
        " AND task_id = ?1"
    } else {
        ""
    };
    let args: Vec<&dyn rusqlite::ToSql> = match &one {
        Some(id) => vec![id],
        None => vec![],
    };
    {
        let mut st = ctx(tx.prepare(&format!(
            "SELECT task_id, kind, at, data FROM events WHERE task_id IS NOT NULL \
             AND kind IN ('task.claimed', 'task.done', 'task.approval', 'task.review'){filter} \
             ORDER BY seq"
        )))?;
        let rows = ctx(st.query_map(args.as_slice(), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        }))?;
        for row in rows {
            let (task, kind, at, data) = ctx(row)?;
            let m = out.entry(task).or_default();
            if kind == "task.claimed" {
                m.claimed_at = Some(at);
                continue;
            }
            let Ok(d) = serde_json::from_str::<serde_json::Value>(&data) else {
                continue;
            };
            if d.get("gate_run").is_none() {
                continue;
            }
            let passed = kind != "task.review";
            m.gate = Some(GateRun { passed, at });
            if passed {
                if let Some(c) = d.get("commit").and_then(|c| c.as_str()) {
                    m.commit = Some(c.to_string());
                }
            }
        }
    }
    let mut st = ctx(tx.prepare(&format!(
        "SELECT task_id, COUNT(*) FROM bases WHERE 1 = 1{filter} GROUP BY task_id"
    )))?;
    let rows = ctx(st.query_map(args.as_slice(), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    }))?;
    for row in rows {
        let (task, n) = ctx(row)?;
        out.entry(task).or_default().files = n.max(0) as usize;
    }
    Ok(out)
}

impl SqliteLedger {
    /// [`TaskMeta`] of every task that has any (a task missing from the map
    /// has none: never claimed, no gate run, nothing touched).
    pub fn task_metas(&self) -> Result<HashMap<TaskId, TaskMeta>> {
        self.read(|tx| tx_metas(tx, None))
    }

    /// [`TaskMeta`] of task `id` (default when it has none).
    pub fn task_meta(&self, id: &str) -> Result<TaskMeta> {
        self.read(|tx| Ok(tx_metas(tx, Some(id))?.remove(id).unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteLedger;
    use jg_proto::*;
    use serde_json::json;

    #[test]
    fn claim_gate_commit_and_files() {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        l.register_agent(AgentInfo {
            id: "a1".into(),
            name: "w1".into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
        l.add_task(NewTask {
            id: Some("t1".into()),
            title: "t1".into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec!["src/**".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
        assert_eq!(l.task_meta("t1").unwrap(), Default::default());
        l.next_task("a1").unwrap().unwrap();
        l.record_base("t1", "src/a.rs", None).unwrap();
        l.record_base("t1", "src/b.rs", None).unwrap();
        l.emit(
            "task.review",
            Some("t1"),
            Some("a1"),
            json!({"gate": "failed", "gate_run": "shared"}),
        )
        .unwrap();
        // A reviewer's reject carries no gate_run: not a gate run.
        l.emit(
            "task.review",
            Some("t1"),
            Some("a1"),
            json!({"lane": "code"}),
        )
        .unwrap();
        let m = l.task_meta("t1").unwrap();
        assert!(m.claimed_at.is_some());
        assert_eq!(m.files, 2);
        assert_eq!(m.gate.as_ref().map(|g| g.passed), Some(false));
        assert_eq!(m.commit, None);
        l.emit(
            "task.done",
            Some("t1"),
            Some("a1"),
            json!({"commit": "abc123", "gate_run": "isolated"}),
        )
        .unwrap();
        let all = l.task_metas().unwrap();
        let m = &all["t1"];
        assert_eq!(m.gate.as_ref().map(|g| g.passed), Some(true));
        assert_eq!(m.commit.as_deref(), Some("abc123"));
    }
}
