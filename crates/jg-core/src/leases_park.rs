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

// ───────────────────────── hand off a touched file ─────────────────────────
//
// `lease_release {glob, commit: true}`: a task gives up a file it already
// touched before its own task_done, so another task can edit it (a shared
// hot file such as main.rs). The task's change to those files is committed
// first, as a partial task commit, and the files leave its touched list.
// Leases are exclusive, so the file's change since the task's recorded base
// is the task's alone; the commit is refused when that base differs from
// HEAD (someone's change was there before the task touched the file).

/// What [`SqliteLedger::release_lease_commit`] did.
#[derive(Debug)]
pub struct Handed {
    pub released: crate::leasereq::Released,
    /// The partial commit, when there was a change to commit.
    pub commit: Option<String>,
    /// The files in that commit.
    pub paths: Vec<String>,
}

/// The `Jonggrang-Partial` trailer of a partial task commit.
pub const PARTIAL_TRAILER: &str = "Jonggrang-Partial: true";

/// The file at HEAD as text; `None` when HEAD has no such file.
fn head_text(root: &Path, path: &str) -> Option<String> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &format!("HEAD:./{path}")])
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The message of a partial commit: `<id> (partial): <title>`, a line on
/// what it holds, and the task commit's trailers plus [`PARTIAL_TRAILER`].
pub fn partial_message(task: &Task, paths: &[String]) -> String {
    let full = crate::task_commit_message_with(task, &CommitFields::default());
    let trailers = full
        .find("\nJonggrang-Task:")
        .map(|i| &full[i + 1..])
        .unwrap_or("");
    let task_line = format!("Jonggrang-Task: {}\n", task.id);
    let trailers = trailers.replacen(&task_line, &format!("{task_line}{PARTIAL_TRAILER}\n"), 1);
    let list: Vec<String> = paths.iter().map(|p| format!("- {p}")).collect();
    format!(
        "{} (partial): {}\n\nPartial commit: the task's change to the files below, committed\n\
         before task_done so another task can edit them. The rest of the task\n\
         comes in its own commit.\n\n{}\n\n{trailers}",
        task.id,
        task.title,
        list.join("\n")
    )
}

impl SqliteLedger {
    /// `lease_release {glob, commit: true}`: commit what `agent`'s current
    /// task changed in the touched files under the lease globs `glob`
    /// covers (one partial commit, [`PARTIAL_TRAILER`]), drop them from its
    /// touched list, then release those globs. Refused, changing nothing,
    /// when a touched file's base differs from HEAD.
    pub fn release_lease_commit(&self, agent: &str, glob_: &str) -> Result<Handed> {
        let g = crate::glob::normalize(glob_.trim());
        let me = self.read(|tx| crate::tx_canon(tx, agent))?;
        let Some(task) = self.current_task(&me)? else {
            return Err(Error::Refused(
                "you have no current task; call task_next first".into(),
            ));
        };
        let mine = self.read(|tx| tx_leases(tx, "WHERE task_id = ?1", &[&task.id]))?;
        let targets: Vec<String> = mine
            .iter()
            .filter(|l| l.glob == g || crate::glob::matches(&g, &l.glob))
            .map(|l| l.glob.clone())
            .collect();
        let under = |p: &str| targets.iter().any(|t| crate::glob::matches(t, p));
        let touched: Vec<Touched> = self
            .touched(&task.id)?
            .into_iter()
            .filter(|t| under(&t.path))
            .collect();
        if targets.is_empty() || touched.is_empty() {
            // Nothing to hand off: the plain release says what is wrong, if anything.
            let released = self.release_lease(&me, glob_)?;
            return Ok(Handed {
                released,
                commit: None,
                paths: vec![],
            });
        }
        let root = self.root.clone();
        let mixed: Vec<String> = touched
            .iter()
            .filter(|t| head_text(&root, &t.path) != t.base)
            .map(|t| format!("`{}`", t.path))
            .collect();
        if !mixed.is_empty() {
            return Err(Error::Refused(format!(
                "not released: {} changed between HEAD and the moment your task {} first \
                 touched it, so its commit would carry a change that is not yours. Keep the \
                 lease until task_done, or ask the lead",
                mixed.join(", "),
                task.id
            )));
        }
        let changed: Vec<String> = gate::changed_paths(&root);
        let mut paths: Vec<String> = changed.iter().filter(|p| under(p)).cloned().collect();
        paths.sort();
        paths.dedup();
        let mut commit = None;
        if !paths.is_empty() && gate::is_work_tree(&root) {
            let mut shown = task.clone();
            if let Some(a) = &task.assignee {
                shown.assignee = Some(self.get_agent(a).map(|x| x.name).unwrap_or(a.clone()));
            }
            commit = gate::commit_paths(&root, &paths, &partial_message(&shown, &paths))?;
        }
        let forget: Vec<String> = touched.iter().map(|t| t.path.clone()).collect();
        self.write(|tx| {
            for p in &forget {
                tx.execute(
                    "DELETE FROM bases WHERE task_id = ?1 AND path = ?2",
                    params![task.id, p],
                )
                .ctx("forget touched")?;
            }
            tx_emit(
                tx,
                "task.commit_partial",
                Some(&task.id),
                Some(&me),
                &json!({ "commit": commit, "paths": paths, "globs": targets }),
            )?;
            Ok(())
        })?;
        let released = self.release_lease(&me, glob_)?;
        Ok(Handed {
            released,
            commit,
            paths,
        })
    }
}
