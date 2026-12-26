//! Stray changes: files a task changed outside its leases.
//!
//! `task_done` commits only the task's own files (touched, or changed under
//! its leases), but the gate runs on the shared tree. A file changed through
//! a Bash command that never named it, or by a code generator, is neither
//! touched nor leased: the gate passes with it and the commit leaves it out,
//! which can leave HEAD broken.
//!
//! When a task is claimed, the paths git shows as changed are recorded with
//! a fingerprint of their content (`meta` key [`snapshot_key`]). Before the
//! gate, [`SqliteLedger::stray`] lists the paths changed now that were not
//! changed at claim (or whose content changed since), that no lease covers
//! (this task's or another's) and that the task did not touch. `task_done`
//! refuses while there are any, unless `allow_stray` gives a reason (event
//! [`ALLOWED_EVENT`]). A task claimed before this existed has no snapshot
//! and is never refused.

use crate::{gate, glob, tx_leases, SqliteLedger};
use jg_proto::{Error, Ledger, Result};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::BTreeMap;
use std::path::Path;

/// Event kind of a refused `task_done`.
pub const REFUSED_EVENT: &str = "task.stray_refused";
/// Event kind of a `task_done` that went on with `allow_stray`.
pub const ALLOWED_EVENT: &str = "task.stray_allowed";

/// `meta` key holding the claim-time snapshot of task `id`.
pub fn snapshot_key(id: &str) -> String {
    format!("claim.dirty.{id}")
}

/// Paths under `.jonggrang/` are jonggrang's runtime state (ledger, gate
/// logs, memory), never stray.
fn ignored(path: &str) -> bool {
    path == ".jonggrang" || path.starts_with(".jonggrang/")
}

/// FNV-1a 64 of the file's bytes, `-` when it is gone. Stable across builds,
/// unlike std's hasher.
fn fingerprint(root: &Path, path: &str) -> String {
    match std::fs::read(root.join(path)) {
        Ok(bytes) => {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            format!("{h:016x}")
        }
        Err(_) => "-".to_string(),
    }
}

/// Every changed path in `root` ([`gate::changed_paths`], minus
/// `.jonggrang/`) with its content fingerprint. Empty outside a work tree.
pub fn snapshot(root: &Path) -> BTreeMap<String, String> {
    if !gate::is_work_tree(root) {
        return BTreeMap::new();
    }
    gate::changed_paths(root)
        .into_iter()
        .filter(|p| !ignored(p))
        .map(|p| {
            let f = fingerprint(root, &p);
            (p, f)
        })
        .collect()
}

/// Store `snap` as task `id`'s claim-time snapshot (replacing an older one).
pub(crate) fn tx_store(tx: &Transaction, id: &str, snap: &BTreeMap<String, String>) -> Result<()> {
    let v = serde_json::to_string(snap).map_err(|e| Error::Other(format!("snapshot: {e}")))?;
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        params![snapshot_key(id), v],
    )
    .map_err(|e| Error::Other(format!("snapshot: {e}")))?;
    Ok(())
}

impl SqliteLedger {
    /// The claim-time snapshot of task `id`, or None when it has none.
    fn claim_snapshot(&self, id: &str) -> Result<Option<BTreeMap<String, String>>> {
        let raw: Option<String> = self.read(|tx| {
            tx.query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [snapshot_key(id)],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| Error::Other(format!("snapshot: {e}")))
        })?;
        Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
    }

    /// Stray paths of task `id` (see the module docs), sorted.
    pub fn stray(&self, id: &str) -> Result<Vec<String>> {
        let Some(at_claim) = self.claim_snapshot(id)? else {
            return Ok(Vec::new());
        };
        if !gate::is_work_tree(&self.root) {
            return Ok(Vec::new());
        }
        let leases = self.read(|tx| tx_leases(tx, "", &[]))?;
        let touched: Vec<String> = self.touched(id)?.into_iter().map(|t| t.path).collect();
        let changed = gate::changed_paths(&self.root);
        // Cargo writes Cargo.lock for a changed Cargo.toml; the commit takes
        // it along ([`gate::cargo_locks`]).
        let own: Vec<String> = changed
            .iter()
            .filter(|p| {
                touched.contains(p)
                    || leases
                        .iter()
                        .any(|l| l.task_id == id && glob::matches(&l.glob, p))
            })
            .cloned()
            .chain(touched.iter().cloned())
            .collect();
        let locks = gate::cargo_locks(&self.root, &own);
        let mut out: Vec<String> = changed
            .into_iter()
            .filter(|p| {
                !ignored(p)
                    && !touched.contains(p)
                    && !locks.contains(p)
                    && !leases.iter().any(|l| glob::matches(&l.glob, p))
                    && at_claim
                        .get(p)
                        .is_none_or(|f| *f != fingerprint(&self.root, p))
            })
            .collect();
        out.sort();
        Ok(out)
    }

    /// Refuse to finish task `id` while it has stray paths, unless
    /// `allow_stray` holds a non-blank reason (then the paths and the reason
    /// go to the event log). Both outcomes are recorded as events.
    pub(crate) fn check_stray(
        &self,
        id: &str,
        agent: &str,
        allow_stray: Option<&str>,
    ) -> Result<()> {
        let stray = self.stray(id)?;
        if stray.is_empty() {
            return Ok(());
        }
        if let Some(reason) = allow_stray.map(str::trim).filter(|r| !r.is_empty()) {
            let _ = self.emit(
                ALLOWED_EVENT,
                Some(id),
                Some(agent),
                serde_json::json!({ "paths": stray, "reason": reason }),
            );
            return Ok(());
        }
        let _ = self.emit(
            REFUSED_EVENT,
            Some(id),
            Some(agent),
            serde_json::json!({ "paths": stray }),
        );
        Err(Error::Refused(refusal(id, &stray)))
    }
}

/// The refusal text for task `id` with `stray` paths.
pub fn refusal(id: &str, stray: &[String]) -> String {
    format!(
        "task {id}: {n} file(s) changed since it was claimed lie outside every lease, so its \
         commit would leave them out (the gate would pass on the shared tree while HEAD \
         misses them): {list}. lease_extend each one that is part of this task (changed \
         through Bash or a generator) so it is committed with it; revert the ones that are \
         not. If another agent or the human changed them, finish with allow_stray and a \
         reason (CLI: --allow-stray <reason>); the reason is recorded in the event log.",
        n = stray.len(),
        list = stray.join(", ")
    )
}

#[cfg(test)]
#[path = "stray/tests.rs"]
mod tests;
