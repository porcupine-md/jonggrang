//! Task cancellation (lead only; the callers check the role).
//!
//! A cancelled task is terminal like `done`, but nothing was delivered: its
//! leases are released, its wait ends, its assignee goes back to idle, and
//! every queued task that depends on it becomes `blocked` with the note
//! "dep <id> cancelled". Who cancelled it, why and when live in `cancels`;
//! the reason is also the task note. Sending the link message to the
//! assignee is the caller's job (CLI or MCP); the lead's board update comes
//! from the `task.cancelled` / `task.blocked` events.
use crate::{now, tx_emit, tx_get_task, tx_release, tx_set, tx_shown, tx_tasks, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use serde_json::json;

/// Bring this feature's schema up to date (idempotent).
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS cancels (
            task_id TEXT PRIMARY KEY,
            by TEXT NOT NULL,
            reason TEXT NOT NULL,
            at INTEGER NOT NULL
        );",
    )?;
    // The task that replaces a cancelled one (its memory goes there).
    let has: bool = conn
        .prepare("SELECT 1 FROM pragma_table_info('cancels') WHERE name = 'replaced_by'")?
        .exists([])?;
    if !has {
        conn.execute_batch("ALTER TABLE cancels ADD COLUMN replaced_by TEXT;")?;
    }
    Ok(())
}

/// Who cancelled a task, why and when (unix seconds).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CancelInfo {
    pub task_id: TaskId,
    /// Agent id, or a non-agent name such as "human" for the CLI.
    pub by: String,
    pub reason: String,
    pub at: i64,
    /// The task that replaces it, from `--replaced-by` or the reason.
    pub replaced_by: Option<TaskId>,
}

/// What [`SqliteLedger::cancel_task`] did.
#[derive(Debug, Clone)]
pub struct CancelResult {
    pub task: Task,
    /// Status before the cancel.
    pub from: TaskStatus,
    /// The agent that held the task (now idle), when it had one.
    pub assignee: Option<AgentInfo>,
    /// Queued dependents that became blocked.
    pub blocked: Vec<TaskId>,
    /// Lease rows released.
    pub released: usize,
    /// The task that replaces it (named by `--replaced-by` or the reason):
    /// it commits the kept memory nodes when it is done.
    pub replaced_by: Option<TaskId>,
    /// Ids of the task's uncommitted memory nodes. They are kept: pending
    /// memory, committed by [`CancelResult::replaced_by`] or else by the next
    /// task whose paths they are about ([`SqliteLedger::adopt_pending_memory`]),
    /// or dropped with `jonggrang memory drop`.
    pub kept_memory: Vec<String>,
    /// Files the task touched that are still uncommitted: the cancel leaves
    /// them in the checkout (and frees any parked lease on them). Someone
    /// must commit, move or revert them.
    pub left_dirty: Vec<String>,
}

/// Statuses a task may be cancelled from.
pub fn cancellable(s: TaskStatus) -> bool {
    matches!(
        s,
        TaskStatus::Queued
            | TaskStatus::Claimed
            | TaskStatus::Running
            | TaskStatus::Waiting
            | TaskStatus::Blocked
            | TaskStatus::Review
    )
}

/// Link message for the agent whose active task was cancelled by `by_name`.
pub fn assignee_notice(task: &Task, by_name: &str) -> String {
    format!(
        "Your task {} was cancelled by {by_name}: {}. Stop working on it: its leases \
         are released and you are idle (uncommitted edits stay in the checkout; do not \
         commit them). Call task_next for other work.",
        task.id,
        task.note.as_deref().unwrap_or("no reason")
    )
}

/// What the cancel did with the task's uncommitted memory nodes, for the
/// CLI and MCP output; `None` when it had none.
pub fn kept_memory_line(r: &CancelResult) -> Option<String> {
    if r.kept_memory.is_empty() {
        return None;
    }
    let ids = r.kept_memory.join(", ");
    Some(match &r.replaced_by {
        Some(t) => format!("kept its uncommitted memory node(s) {ids}: committed with {t} when it is done"),
        None => format!(
            "kept its uncommitted memory node(s) {ids} as pending memory: committed by the next task \
             about their paths (or with --replaced-by); drop one: jonggrang memory drop <id>"
        ),
    })
}

/// Note and cancel reason of a task whose commits were reverted.
pub const REVERTED: &str = "reverted";

/// Note a dependent gets when `dep` is cancelled.
pub fn dep_note(dep: &str) -> String {
    format!("dep {dep} cancelled")
}

impl SqliteLedger {
    /// Cancel task `id` for `reason`, done by `by` (an agent id or name, or a
    /// label like "human"). Refused for done, approval and cancelled tasks
    /// and for an empty reason. One transaction.
    /// Its uncommitted memory nodes are kept as pending memory (listed in
    /// [`CancelResult::kept_memory`]). The replacement is the task id the
    /// reason names, if exactly one live task is named.
    pub fn cancel_task(&self, id: &str, by: &str, reason: &str) -> Result<CancelResult> {
        self.cancel_task_with(id, by, reason, None)
    }

    /// [`SqliteLedger::cancel_task`] with an explicit replacement task
    /// (`--replaced-by`). It may not be on the board yet; it must not be the
    /// task itself, nor a done or cancelled task.
    pub fn cancel_task_with(
        &self,
        id: &str,
        by: &str,
        reason: &str,
        replaced_by: Option<&str>,
    ) -> Result<CancelResult> {
        let root = self.root.clone();
        let mut r = self.write(|tx| tx_cancel(tx, &root, id, by, reason, replaced_by))?;
        r.kept_memory = self
            .pending_memory()?
            .into_iter()
            .filter(|(_, t, _)| t == id)
            .map(|(n, _, _)| n)
            .collect();
        if !r.kept_memory.is_empty() {
            self.emit(
                "memory.kept",
                Some(id),
                None,
                json!({ "ids": r.kept_memory, "replaced_by": r.replaced_by }),
            )?;
        }
        Ok(r)
    }

    /// Pending memory: uncommitted node files written for cancelled tasks,
    /// as (node id, cancelled task, its replacement), sorted by node id.
    pub fn pending_memory(&self) -> Result<Vec<(String, TaskId, Option<TaskId>)>> {
        let graph = self.memory_graph()?;
        let mut infos: std::collections::HashMap<String, Option<CancelInfo>> = Default::default();
        let mut picked: Vec<(String, TaskId, Option<TaskId>, String)> = Vec::new();
        for n in graph.nodes.values() {
            let Some(t) = n.by.task.as_deref() else {
                continue;
            };
            if !infos.contains_key(t) {
                let cancelled = self
                    .read(|tx| tx_get_task(tx, t))
                    .is_ok_and(|x| x.status == TaskStatus::Cancelled);
                let info = if cancelled {
                    // A task cancelled before `cancels` existed has no row.
                    Some(self.cancel_info(t)?.unwrap_or(CancelInfo {
                        task_id: t.to_string(),
                        by: String::new(),
                        reason: String::new(),
                        at: 0,
                        replaced_by: None,
                    }))
                } else {
                    None
                };
                infos.insert(t.to_string(), info);
            }
            if let Some(Some(info)) = infos.get(t) {
                let rel = crate::memory::node_rel(&n.id);
                picked.push((n.id.clone(), t.to_string(), info.replaced_by.clone(), rel));
            }
        }
        let rels: Vec<String> = picked.iter().map(|p| p.3.clone()).collect();
        let tracked = crate::gate::tracked_paths(&self.root, &rels);
        let mut out: Vec<_> = picked
            .into_iter()
            .filter(|p| !tracked.contains(&p.3) && self.root.join(&p.3).exists())
            .map(|(n, t, r, _)| (n, t, r))
            .collect();
        out.sort();
        Ok(out)
    }

    /// Give task `task` the pending memory that belongs to it, so its commit
    /// takes the node files along: nodes of a cancelled task that names
    /// `task` as its replacement, and nodes whose `about` globs (or, without
    /// any, whose cancelled task's paths) overlap `task`'s paths or leases.
    /// Called when its gate passed; returns the adopted ids.
    pub fn adopt_pending_memory(&self, task: &str) -> Result<Vec<String>> {
        let pending = self.pending_memory()?;
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let mut mine: Vec<String> = self.get_task(task)?.paths;
        mine.extend(
            self.read(|tx| crate::tx_leases(tx, "WHERE task_id = ?1", &[&task]))?
                .into_iter()
                .map(|l| l.glob),
        );
        let graph = self.memory_graph()?;
        let overlaps = |globs: &[String]| {
            globs
                .iter()
                .any(|g| mine.iter().any(|m| crate::glob::overlap(g, m)))
        };
        let mut adopted = Vec::new();
        for (nid, from, repl) in pending {
            let about = graph.get(&nid).map(|n| n.about.clone()).unwrap_or_default();
            let matched = repl.as_deref() == Some(task)
                || if about.is_empty() {
                    self.get_task(&from).is_ok_and(|t| overlaps(&t.paths))
                } else {
                    overlaps(&about)
                };
            if matched {
                self.record_base(task, &crate::memory::node_rel(&nid), None)?;
                adopted.push(nid);
            }
        }
        if !adopted.is_empty() {
            self.emit(
                "memory.adopted",
                Some(task),
                None,
                json!({ "ids": adopted }),
            )?;
        }
        Ok(adopted)
    }

    /// Remove pending memory node `id` (a unique prefix will do): an
    /// uncommitted node of a cancelled task. Refused for any other node.
    /// Returns the full id.
    pub fn drop_pending_memory(&self, id: &str) -> Result<String> {
        let graph = self.memory_graph()?;
        let n = graph.resolve(id)?.clone();
        if !self.pending_memory()?.iter().any(|(p, _, _)| *p == n.id) {
            return Err(Error::Refused(format!(
                "memory node {} is not pending (an uncommitted node of a cancelled task): \
                 supersede or retract it instead",
                n.id
            )));
        }
        let rel = crate::memory::node_rel(&n.id);
        std::fs::remove_file(self.root.join(&rel))
            .map_err(|e| Error::Other(format!("remove {rel}: {e}")))?;
        self.emit(
            "memory.dropped",
            n.by.task.as_deref(),
            None,
            json!({ "ids": [n.id] }),
        )?;
        self.mem_sync()?;
        Ok(n.id)
    }

    /// Record that done task `id` was reverted by `by` in revert commit
    /// `commit` (`jonggrang task revert`). The task becomes `cancelled`
    /// with the note and reason [`REVERTED`]. Refused unless it is done.
    pub fn mark_reverted(&self, id: &str, by: &str, commit: &str) -> Result<CancelResult> {
        self.write(|tx| tx_mark_reverted(tx, id, by, commit))
    }

    /// Remove the memory nodes that a cancelled task wrote and git does not
    /// track yet (pending memory): `task` only, or every cancelled task.
    /// Only on request (`memory doctor --prune`): a cancel keeps them for
    /// its replacement. Committed nodes, and nodes of tasks that are not
    /// cancelled, are never touched. Returns the removed ids.
    pub fn prune_cancelled_memory(&self, task: Option<&str>) -> Result<Vec<String>> {
        let graph = self.memory_graph()?;
        let mut cancelled: std::collections::HashMap<String, bool> = Default::default();
        let mut picked: Vec<(String, String)> = Vec::new();
        for n in graph.nodes.values() {
            let Some(t) = n.by.task.as_deref() else {
                continue;
            };
            if task.is_some_and(|want| want != t) {
                continue;
            }
            let is_cancelled = match cancelled.get(t) {
                Some(c) => *c,
                None => {
                    let c = self
                        .read(|tx| tx_get_task(tx, t))
                        .is_ok_and(|x| x.status == TaskStatus::Cancelled);
                    cancelled.insert(t.to_string(), c);
                    c
                }
            };
            if is_cancelled {
                let rel = format!("{}/{}.md", crate::memory::NODES_DIR, n.id);
                picked.push((n.id.clone(), rel));
            }
        }
        let rels: Vec<String> = picked.iter().map(|(_, r)| r.clone()).collect();
        let tracked = crate::gate::tracked_paths(&self.root, &rels);
        let mut removed = Vec::new();
        for (id, rel) in picked {
            if tracked.contains(&rel) {
                continue;
            }
            match std::fs::remove_file(self.root.join(&rel)) {
                Ok(()) => removed.push(id),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::Other(format!("remove {rel}: {e}"))),
            }
        }
        removed.sort();
        if !removed.is_empty() {
            self.emit(
                "memory.pruned",
                task,
                None,
                json!({ "ids": removed, "reason": "task cancelled" }),
            )?;
            self.mem_sync()?;
        }
        Ok(removed)
    }

    /// Who cancelled `id`, why and when; `None` when it was not cancelled.
    pub fn cancel_info(&self, id: &str) -> Result<Option<CancelInfo>> {
        self.read(|tx| {
            tx.query_row(
                "SELECT task_id, by, reason, at, replaced_by FROM cancels WHERE task_id = ?1",
                [id],
                |r| {
                    Ok(CancelInfo {
                        task_id: r.get(0)?,
                        by: r.get(1)?,
                        reason: r.get(2)?,
                        at: r.get(3)?,
                        replaced_by: r.get(4)?,
                    })
                },
            )
            .optional()
            .ctx("cancel info")
        })
    }
}

fn tx_cancel(
    tx: &Transaction,
    root: &std::path::Path,
    id: &str,
    by: &str,
    reason: &str,
    replaced_by: Option<&str>,
) -> Result<CancelResult> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(Error::Invalid(format!(
            "cancelling {id} needs a reason (shown to the lead and on the board)"
        )));
    }
    let t = tx_get_task(tx, id)?;
    if !cancellable(t.status) {
        let why = match t.status {
            TaskStatus::Cancelled => "it is already cancelled",
            TaskStatus::Approval => "its commit is made and awaits review: approve or reject it",
            _ => "its work is committed",
        };
        return Err(Error::Refused(format!(
            "task {id} is {}: {why}",
            t.status.as_str()
        )));
    }
    let replaced_by = match replaced_by.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => {
            if r == id {
                return Err(Error::Invalid(format!("task {id} cannot replace itself")));
            }
            if let Ok(rt) = tx_get_task(tx, r) {
                if matches!(rt.status, TaskStatus::Done | TaskStatus::Cancelled) {
                    return Err(Error::Invalid(format!(
                        "replacement {r} is {}: name a task that will still commit",
                        rt.status.as_str()
                    )));
                }
            }
            Some(r.to_string())
        }
        None => replacement_in(tx, id, reason),
    };
    let by_id = crate::tx_find_agent(tx, by)?
        .map(|a| a.id)
        .unwrap_or_else(|| by.to_string());
    // Before the release: what the cancel leaves dirty in the checkout.
    // Memory nodes are kept as pending memory, not left dirty.
    let mut left_dirty = crate::leases_park::tx_dirty_touched(tx, root, id)?;
    left_dirty.retain(|p| !crate::memory::is_memory_path(p));
    let released = tx_release(tx, id)?;
    // Not active any more: tx_set also clears the task's own wait.
    tx_set(tx, id, TaskStatus::Cancelled, None, Some(reason))?;
    let at = now();
    tx.execute(
        "INSERT OR REPLACE INTO cancels (task_id, by, reason, at, replaced_by) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, by_id, reason, at, replaced_by],
    )
    .ctx("record cancel")?;
    // The assignee of an active task is free now. A queued task's assignee
    // is only a reservation (rejected review, handoff): no agent to reset.
    let assignee = match t.assignee.as_deref().filter(|_| t.status.is_active()) {
        Some(a) => {
            tx.execute(
                "UPDATE agents SET status = 'idle', last_seen = ?2 WHERE id = ?1",
                params![a, at],
            )
            .ctx("agent idle")?;
            crate::tx_find_agent(tx, a)?
        }
        None => None,
    };
    tx_emit(
        tx,
        "task.cancelled",
        Some(id),
        Some(&by_id),
        &json!({
            "from": t.status.as_str(),
            "reason": reason,
            "by": tx_shown(tx, &by_id),
            "assignee": t.assignee,
            "left_dirty": left_dirty,
            "replaced_by": replaced_by,
        }),
    )?;
    let blocked = tx_block_dependents(tx, id, &by_id)?;
    Ok(CancelResult {
        task: tx_get_task(tx, id)?,
        from: t.status,
        assignee,
        blocked,
        released,
        replaced_by,
        kept_memory: Vec::new(),
        left_dirty,
    })
}

/// The replacement a cancel reason names: the one live task (not done or
/// cancelled, not `id` itself) whose id appears in it as a word.
fn replacement_in(tx: &Transaction, id: &str, reason: &str) -> Option<TaskId> {
    let mut found: Option<String> = None;
    let words = reason.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')));
    for w in words.map(|w| w.trim_matches('.')).filter(|w| !w.is_empty()) {
        if w == id || found.as_deref() == Some(w) {
            continue;
        }
        let Ok(t) = tx_get_task(tx, w) else {
            continue;
        };
        if matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled) {
            continue;
        }
        if found.is_some() {
            return None; // ambiguous
        }
        found = Some(t.id);
    }
    found
}

/// Block every queued task that depends on `id`, with [`dep_note`].
fn tx_block_dependents(tx: &Transaction, id: &str, by_id: &str) -> Result<Vec<TaskId>> {
    let note = dep_note(id);
    let mut blocked = Vec::new();
    for d in tx_tasks(tx, "WHERE status = 'queued'", &[])? {
        if !d.deps.iter().any(|x| x == id) {
            continue;
        }
        tx_set(
            tx,
            &d.id,
            TaskStatus::Blocked,
            d.assignee.as_deref(),
            Some(&note),
        )?;
        tx_emit(
            tx,
            "task.blocked",
            Some(&d.id),
            Some(by_id),
            &json!({ "from": "queued", "note": note }),
        )?;
        blocked.push(d.id);
    }
    Ok(blocked)
}

/// Mark done task `id` as reverted, after its commits were reverted in git:
/// status `cancelled`, note and cancel reason [`REVERTED`], event
/// `task.reverted`. Queued dependents become blocked, as on a cancel.
fn tx_mark_reverted(tx: &Transaction, id: &str, by: &str, commit: &str) -> Result<CancelResult> {
    let t = tx_get_task(tx, id)?;
    if t.status != TaskStatus::Done {
        return Err(Error::Refused(format!(
            "task {id} is {}: only a done task can be reverted",
            t.status.as_str()
        )));
    }
    let by_id = crate::tx_find_agent(tx, by)?
        .map(|a| a.id)
        .unwrap_or_else(|| by.to_string());
    let released = tx_release(tx, id)?;
    tx_set(tx, id, TaskStatus::Cancelled, None, Some(REVERTED))?;
    tx.execute(
        "INSERT OR REPLACE INTO cancels (task_id, by, reason, at) VALUES (?1, ?2, ?3, ?4)",
        params![id, by_id, REVERTED, now()],
    )
    .ctx("record revert")?;
    tx_emit(
        tx,
        "task.reverted",
        Some(id),
        Some(&by_id),
        &json!({ "by": tx_shown(tx, &by_id), "commit": commit }),
    )?;
    let blocked = tx_block_dependents(tx, id, &by_id)?;
    Ok(CancelResult {
        task: tx_get_task(tx, id)?,
        from: t.status,
        assignee: None,
        blocked,
        released,
        replaced_by: None,
        kept_memory: Vec::new(),
        left_dirty: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nt(id: &str, paths: &[&str], deps: &[&str]) -> NewTask {
        NewTask {
            id: Some(id.into()),
            title: format!("task {id}"),
            goal: String::new(),
            role: Role::Worker,
            paths: paths.iter().map(|s| s.to_string()).collect(),
            deps: deps.iter().map(|s| s.to_string()).collect(),
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        }
    }

    fn setup() -> (tempfile::TempDir, SqliteLedger) {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        for (id, role) in [("w1", Role::Worker), ("lead", Role::Lead)] {
            l.register_agent(AgentInfo {
                id: id.into(),
                name: id.into(),
                aliases: vec![],
                role,
                kind: "claude".into(),
                pane_id: None,
                status: "idle".into(),
                context_used: None,
                last_seen: 0,
            })
            .unwrap();
        }
        (d, l)
    }

    #[test]
    fn running_task_releases_leases_and_frees_its_agent() {
        let (_d, l) = setup();
        l.add_task(nt("a", &["src/a/**"], &[])).unwrap();
        l.next_task("w1").unwrap().unwrap();
        l.mark_running("a").unwrap();
        l.heartbeat("w1", Some("working"), None).unwrap();
        assert_eq!(l.leases().unwrap().len(), 1);

        let r = l.cancel_task("a", "lead", "  replaced by b ").unwrap();
        assert_eq!(r.from, TaskStatus::Running);
        assert_eq!(r.released, 1);
        assert_eq!(r.assignee.as_ref().map(|a| a.id.as_str()), Some("w1"));
        assert_eq!(r.assignee.unwrap().status, "idle");
        assert_eq!(r.task.status, TaskStatus::Cancelled);
        assert_eq!(r.task.assignee, None);
        assert_eq!(r.task.note.as_deref(), Some("replaced by b"));
        assert!(l.leases().unwrap().is_empty());
        assert_eq!(l.current_task("w1").unwrap(), None);
        let info = l.cancel_info("a").unwrap().unwrap();
        assert_eq!(
            (info.by.as_str(), info.reason.as_str()),
            ("lead", "replaced by b")
        );
        assert!(info.at > 0);
        assert_eq!(l.cancel_info("zz").unwrap(), None);
        let ev = l.events_since(0).unwrap();
        let e = ev.iter().find(|e| e.kind == "task.cancelled").unwrap();
        assert_eq!(e.data["reason"], "replaced by b");
        assert_eq!(e.data["from"], "running");
    }

    #[test]
    fn waiting_task_loses_its_wait() {
        let (_d, l) = setup();
        l.add_task(nt("a", &["src/a/**"], &[])).unwrap();
        l.add_task(nt("b", &["src/b/**"], &[])).unwrap();
        l.next_task("w1").unwrap().unwrap();
        l.wait_task("w1", Some("b"), None, "needs b").unwrap();
        assert_eq!(l.waits().unwrap().len(), 1);
        l.cancel_task("a", "lead", "not needed").unwrap();
        assert!(l.waits().unwrap().is_empty());
    }

    #[test]
    fn allowed_and_refused_statuses() {
        let (_d, l) = setup();
        for st in [TaskStatus::Queued, TaskStatus::Blocked, TaskStatus::Review] {
            let id = format!("ok-{}", st.as_str());
            l.add_task(nt(&id, &[], &[])).unwrap();
            if st != TaskStatus::Queued {
                l.set_status(&id, st, Some("x")).unwrap();
            }
            assert_eq!(
                l.cancel_task(&id, "lead", "drop").unwrap().from,
                st,
                "{st:?} is cancellable"
            );
        }
        for st in [TaskStatus::Done, TaskStatus::Approval] {
            let id = format!("no-{}", st.as_str());
            l.add_task(nt(&id, &[], &[])).unwrap();
            l.set_status(&id, st, None).unwrap();
            let e = l.cancel_task(&id, "lead", "drop").unwrap_err();
            assert!(matches!(e, Error::Refused(_)), "{st:?}: {e}");
            assert_eq!(l.get_task(&id).unwrap().status, st);
        }
        let e = l.cancel_task("ok-queued", "lead", "again").unwrap_err();
        assert!(e.to_string().contains("already cancelled"), "{e}");
        l.add_task(nt("r", &[], &[])).unwrap();
        assert!(matches!(
            l.cancel_task("r", "lead", "  "),
            Err(Error::Invalid(_))
        ));
        assert_eq!(l.get_task("r").unwrap().status, TaskStatus::Queued);
        assert!(matches!(
            l.cancel_task("nope", "lead", "x"),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn dependents_become_blocked_and_the_id_stays_taken() {
        let (_d, l) = setup();
        l.add_task(nt("a", &[], &[])).unwrap();
        l.add_task(nt("b", &[], &["a"])).unwrap();
        l.add_task(nt("c", &[], &["a", "b"])).unwrap();
        l.add_task(nt("d", &[], &[])).unwrap();
        let r = l.cancel_task("a", "lead", "superseded").unwrap();
        assert_eq!(r.blocked, vec!["b".to_string(), "c".to_string()]);
        for id in ["b", "c"] {
            let t = l.get_task(id).unwrap();
            assert_eq!(t.status, TaskStatus::Blocked);
            assert_eq!(t.note.as_deref(), Some("dep a cancelled"));
        }
        assert_eq!(l.get_task("d").unwrap().status, TaskStatus::Queued);
        let blocked = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "task.blocked")
            .count();
        assert_eq!(blocked, 2);
        assert!(matches!(
            l.add_task(nt("a", &[], &[])),
            Err(Error::Conflict(_))
        ));
        // A cancelled dep never makes a task ready.
        assert!(l.ready_tasks().unwrap().iter().all(|t| t.id == "d"));
    }

    #[test]
    fn the_replacement_comes_from_the_flag_or_one_live_task_in_the_reason() {
        let (_d, l) = setup();
        for id in ["a", "b", "c", "d", "e", "a-2", "gone"] {
            l.add_task(nt(id, &[], &[])).unwrap();
        }
        l.set_status("gone", TaskStatus::Done, None).unwrap();
        let r = l.cancel_task("a", "lead", "replaced by a-2.").unwrap();
        assert_eq!(r.replaced_by.as_deref(), Some("a-2"));
        assert_eq!(
            l.cancel_info("a").unwrap().unwrap().replaced_by.as_deref(),
            Some("a-2")
        );
        // Two live tasks named: ambiguous; a done one never counts.
        let r = l.cancel_task("b", "lead", "see c and d").unwrap();
        assert_eq!(r.replaced_by, None);
        let r = l.cancel_task("c", "lead", "like gone, use e").unwrap();
        assert_eq!(r.replaced_by.as_deref(), Some("e"));
        // The flag wins; it may name a task not added yet, but not itself
        // or a finished task.
        assert!(matches!(
            l.cancel_task_with("d", "lead", "x", Some("d")),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            l.cancel_task_with("d", "lead", "x", Some("gone")),
            Err(Error::Invalid(_))
        ));
        let r = l
            .cancel_task_with("d", "lead", "use e", Some("later"))
            .unwrap();
        assert_eq!(r.replaced_by.as_deref(), Some("later"));
    }

    #[test]
    fn mark_reverted_turns_a_done_task_into_cancelled() {
        let (_d, l) = setup();
        l.add_task(nt("a", &[], &[])).unwrap();
        l.add_task(nt("b", &[], &["a"])).unwrap();
        let e = l.mark_reverted("a", "lead", "abc").unwrap_err();
        assert!(matches!(e, Error::Refused(_)), "{e}");
        l.set_status("a", TaskStatus::Done, None).unwrap();
        let r = l.mark_reverted("a", "lead", "abc1234").unwrap();
        assert_eq!(r.from, TaskStatus::Done);
        assert_eq!(r.task.status, TaskStatus::Cancelled);
        assert_eq!(r.task.note.as_deref(), Some(REVERTED));
        assert_eq!(r.blocked, vec!["b".to_string()]);
        let info = l.cancel_info("a").unwrap().unwrap();
        assert_eq!(info.reason, REVERTED);
        let ev = l.events_since(0).unwrap();
        let e = ev.iter().find(|e| e.kind == "task.reverted").unwrap();
        assert_eq!(e.data["commit"], "abc1234");
        assert!(l.mark_reverted("a", "lead", "x").is_err());
    }
}
