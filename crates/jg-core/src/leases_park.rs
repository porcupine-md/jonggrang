//! Parked leases: a task that leaves `claimed`/`running` for `review` or
//! `blocked` keeps a lease on the exact files it touched that are still
//! uncommitted. Without it another task could claim those paths, edit on top
//! of the work and sweep it into its own commit, and the first task could not
//! be claimed again.
//!
//! A parked lease is an ordinary row of `leases` with holder [`PARKED`] and a
//! plain file path as glob, so every lease check (claims, the lease guard,
//! `lease list`, the board) sees it. It does not block its own task. It ends
//! when the task is claimed again (after `task retry`), when it is cancelled
//! or done, when the file is back at HEAD ([`SqliteLedger::prune_parked`]), or
//! when the lead frees it (`jonggrang lease release --task <id>`).
use crate::{gate, now, tx_emit, tx_leases, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Transaction};
use serde_json::json;
use std::collections::HashSet;
use std::path::Path;

/// The holder of a parked lease row.
pub const PARKED: &str = "(parked)";

/// True for a parked lease row.
pub fn is_parked(l: &Lease) -> bool {
    l.holder == PARKED
}

/// Delete the task's lease rows except the parked ones (a retry keeps them
/// until the task is claimed).
pub(crate) fn tx_release_unparked(tx: &Transaction, task_id: &str) -> Result<usize> {
    tx.execute(
        "DELETE FROM leases WHERE task_id = ?1 AND holder != ?2",
        params![task_id, PARKED],
    )
    .ctx("release leases")
}

/// Delete the task's parked rows; the paths they held.
pub(crate) fn tx_unpark(tx: &Transaction, task_id: &str) -> Result<Vec<String>> {
    let paths = tx_parked_paths(tx, task_id)?;
    tx.execute(
        "DELETE FROM leases WHERE task_id = ?1 AND holder = ?2",
        params![task_id, PARKED],
    )
    .ctx("unpark leases")?;
    Ok(paths)
}

pub(crate) fn tx_parked_paths(tx: &Transaction, task_id: &str) -> Result<Vec<String>> {
    Ok(tx_leases(
        tx,
        "WHERE task_id = ?1 AND holder = ?2",
        &[&task_id, &PARKED],
    )?
    .into_iter()
    .map(|l| l.glob)
    .collect())
}

/// The files `task_id` touched that are still uncommitted in `root`, minus
/// those another task leases now (they are that task's to commit).
pub(crate) fn tx_dirty_touched(
    tx: &Transaction,
    root: &Path,
    task_id: &str,
) -> Result<Vec<String>> {
    let mut st = tx
        .prepare("SELECT DISTINCT path FROM bases WHERE task_id = ?1 ORDER BY seq")
        .ctx("touched")?;
    let touched: Vec<String> = st
        .query_map([task_id], |r| r.get::<_, String>(0))
        .ctx("touched")?
        .collect::<rusqlite::Result<_>>()
        .ctx("touched")?;
    if touched.is_empty() {
        return Ok(Vec::new());
    }
    let changed: HashSet<String> = gate::changed_paths(root).into_iter().collect();
    let others = tx_leases(tx, "WHERE task_id != ?1", &[&task_id])?;
    let mut out: Vec<String> = touched
        .into_iter()
        .filter(|p| changed.contains(p))
        .filter(|p| !others.iter().any(|l| crate::glob::matches(&l.glob, p)))
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// Park the uncommitted touched files of `task_id` (call after its normal
/// lease rows are released). Returns the parked paths.
pub(crate) fn tx_park(
    tx: &Transaction,
    root: &Path,
    task_id: &str,
    agent: Option<&str>,
) -> Result<Vec<String>> {
    let paths = tx_dirty_touched(tx, root, task_id)?;
    let ts = now();
    for p in &paths {
        tx.execute(
            "INSERT OR IGNORE INTO leases (task_id, glob, holder, acquired_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![task_id, p, PARKED, ts],
        )
        .ctx("park lease")?;
    }
    if !paths.is_empty() {
        tx_emit(
            tx,
            "lease.parked",
            Some(task_id),
            agent,
            &json!({ "paths": paths }),
        )?;
    }
    Ok(paths)
}

/// Drop parked rows whose file is back at HEAD (committed, reverted or
/// removed). Returns (task, path) of the rows dropped.
pub(crate) fn tx_prune(tx: &Transaction, root: &Path) -> Result<Vec<(String, String)>> {
    let parked: Vec<Lease> = tx_leases(tx, "WHERE holder = ?1", &[&PARKED])?;
    if parked.is_empty() {
        return Ok(Vec::new());
    }
    let changed: HashSet<String> = gate::changed_paths(root).into_iter().collect();
    let mut dropped = Vec::new();
    for l in parked {
        if changed.contains(&l.glob) {
            continue;
        }
        tx.execute(
            "DELETE FROM leases WHERE task_id = ?1 AND glob = ?2 AND holder = ?3",
            params![l.task_id, l.glob, PARKED],
        )
        .ctx("unpark lease")?;
        tx_emit(
            tx,
            "lease.unparked",
            Some(&l.task_id),
            None,
            &json!({ "paths": [l.glob], "why": "back at HEAD" }),
        )?;
        dropped.push((l.task_id, l.glob));
    }
    Ok(dropped)
}

impl SqliteLedger {
    /// Drop parked leases whose file is back at HEAD. Cheap when nothing is
    /// parked (no git call).
    pub fn prune_parked(&self) -> Result<Vec<(String, String)>> {
        let root = self.root.clone();
        let any =
            self.read(|tx| Ok(!tx_leases(tx, "WHERE holder = ?1", &[&PARKED])?.is_empty()))?;
        if !any {
            return Ok(Vec::new());
        }
        self.write(|tx| tx_prune(tx, &root))
    }

    /// The parked lease rows.
    pub fn parked_leases(&self) -> Result<Vec<Lease>> {
        self.read(|tx| tx_leases(tx, "WHERE holder = ?1", &[&PARKED]))
    }
}
