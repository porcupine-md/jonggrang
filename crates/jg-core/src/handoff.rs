//! Task split and handoff.
//!
//! `split_task` narrows the assignee's current lease to `keep_paths` (refusing
//! when a touched file would fall outside) and queues the given parts.
//! `handoff_task` gives the task up without finishing it: the working tree and
//! the touched-file list stay, its leases are released in the same
//! transaction (a queued task holds none), the files it touched that are still
//! uncommitted get parked rows (`leases_park`, which never block the task
//! itself), and the note is stored so `next_task` shows it. A split also adds every new part to
//! the deps of each open task that depended on the split task
//! ([`tx_propagate_deps`]); a handoff creates no successor task (the same
//! task is queued again), so its dependents need no change. A named recipient is stored as the queued
//! task's assignee, which `review::reserved_for_other` already treats as a
//! reservation, so that agent is offered the task first.
use crate::{
    glob, leases_park, now, tx_current, tx_emit, tx_exists, tx_find_agent, tx_get_agent,
    tx_get_task, tx_insert_task, tx_leases, tx_next_id, tx_set, tx_shown, validate_new_task, Ctx,
    SqliteLedger,
};
use jg_proto::*;
use rusqlite::{params, Connection, Transaction};
use serde_json::json;
use std::path::Path;

/// No extra tables: a handoff note lives on `tasks.note` and a named
/// recipient on `tasks.assignee` while the task is queued. Its leases are
/// released; uncommitted touched files are parked.
pub(crate) fn migrate(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}

/// One part of a [`SqliteLedger::split_task`] call.
#[derive(Debug, Clone)]
pub struct SplitPart {
    pub title: String,
    pub goal: String,
    pub paths: Vec<String>,
    pub accept: String,
    pub deps: Vec<String>,
}

/// What [`SqliteLedger::split_task`] did.
#[derive(Debug, Clone)]
pub struct SplitResult {
    pub task: Task,
    pub added: Vec<Task>,
    /// Open tasks that depended on the split task and now also wait for
    /// every part: `(dependent id, part ids added to its deps)`.
    pub deps_added: Vec<(String, Vec<String>)>,
    /// One board-update line (no list prefix) for the lead.
    pub line: String,
}

/// What [`SqliteLedger::handoff_task`] did.
#[derive(Debug, Clone)]
pub struct HandoffResult {
    pub task: Task,
    /// The named recipient, when `to` was set.
    pub to: Option<AgentInfo>,
    pub from_name: String,
}

impl SqliteLedger {
    /// Narrow the current task of `who` to `keep` and queue `parts`.
    /// `who` must be that task's assignee. One transaction: a refusal adds
    /// nothing and leaves the lease as it was.
    pub fn split_task(
        &self,
        who: &str,
        keep: &[String],
        parts: &[SplitPart],
    ) -> Result<SplitResult> {
        self.write(|tx| tx_split(tx, who, keep, parts))
    }

    /// Give `who`'s current task up without finishing it. Uncommitted edits
    /// and the touched-file list are left alone. Every lease of the task is
    /// released atomically; the touched files that are still uncommitted are
    /// parked so no other task claims them meanwhile. `note` is stored on the
    /// task (shown by `next_task`). `to`, when set, reserves the task for
    /// that agent.
    pub fn handoff_task(&self, who: &str, note: &str, to: Option<&str>) -> Result<HandoffResult> {
        let root = self.root.clone();
        self.write(|tx| tx_handoff(tx, &root, who, note, to))
    }
}

/// Delete the held (not parked) lease rows of queued tasks (`only`: just
/// that task), which a queued task must never have, and emit one
/// `lease.healed` event per task with `why`. Returns `(task, glob, holder)`
/// of each row freed.
pub(crate) fn tx_heal_queued(
    tx: &Transaction,
    only: Option<&str>,
    why: &str,
) -> Result<Vec<(String, String, String)>> {
    let stale: Vec<Lease> = tx_leases(
        tx,
        "WHERE holder <> ?1 AND task_id IN (SELECT id FROM tasks WHERE status = 'queued')",
        &[&leases_park::PARKED],
    )?
    .into_iter()
    .filter(|l| only.is_none_or(|t| l.task_id == t))
    .collect();
    let mut tasks: Vec<&str> = stale.iter().map(|l| l.task_id.as_str()).collect();
    tasks.sort_unstable();
    tasks.dedup();
    for t in &tasks {
        leases_park::tx_release_unparked(tx, t)?;
        let rows: Vec<serde_json::Value> = stale
            .iter()
            .filter(|l| l.task_id == *t)
            .map(|l| json!({ "glob": l.glob, "holder": l.holder }))
            .collect();
        tx_emit(
            tx,
            "lease.healed",
            Some(t),
            None,
            &json!({ "leases": rows, "why": why }),
        )?;
    }
    Ok(stale
        .into_iter()
        .map(|l| (l.task_id, l.glob, l.holder))
        .collect())
}

impl SqliteLedger {
    /// Self-heal: release the leases queued tasks still hold (no claim holds
    /// a queued task, so no agent may own its paths). The board calls this
    /// every round; each freed task gets a `lease.healed` event. Returns
    /// `(task, glob, holder)` of each lease freed.
    pub fn heal_queued_leases(&self) -> Result<Vec<(String, String, String)>> {
        self.write(|tx| tx_heal_queued(tx, None, "queued task held leases"))
    }
}

/// True when some lease of another task overlaps `paths`. A task's own lease
/// rows never block its claim (its parked rows, or stale rows an older
/// jonggrang left on a handed-off task).
pub fn claim_blocked(task_id: &str, paths: &[String], leases: &[Lease]) -> bool {
    paths.iter().any(|g| {
        leases
            .iter()
            .any(|l| l.task_id != task_id && glob::overlap(g, &l.glob))
    })
}

/// Point the task's existing lease rows at `holder` and insert any path glob
/// that is not already leased (a claim inserts them; rows still there, such
/// as stale ones from an old ledger, are taken over).
pub(crate) fn tx_rebind_leases(
    tx: &Transaction,
    task_id: &str,
    paths: &[String],
    holder: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE leases SET holder = ?2 WHERE task_id = ?1",
        params![task_id, holder],
    )
    .ctx("rebind lease")?;
    let ts = now();
    for g in paths {
        tx.execute(
            "INSERT OR IGNORE INTO leases (task_id, glob, holder, acquired_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![task_id, g, holder, ts],
        )
        .ctx("acquire lease")?;
    }
    Ok(())
}

fn tx_split(
    tx: &Transaction,
    who: &str,
    keep: &[String],
    parts: &[SplitPart],
) -> Result<SplitResult> {
    let me = tx_get_agent(tx, who)?;
    let cur = current_of(tx, &me)?;
    let keep = normalize_globs(keep, "keep_paths")?;
    let touched = touched_paths(tx, &cur.id)?;
    let outside: Vec<&str> = touched
        .iter()
        .map(String::as_str)
        .filter(|p| !keep.iter().any(|g| glob::matches(g, p)))
        .collect();
    if !outside.is_empty() {
        let listed = outside
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Error::Refused(format!(
            "touched file(s) {listed} would fall outside keep_paths"
        )));
    }
    let built = build_parts(&cur, parts)?;
    for (part, paths) in &built {
        if let Some((a, b)) = first_overlap(&keep, paths) {
            return Err(Error::Conflict(format!(
                "part {:?} path `{a}` overlaps keep_paths `{b}`",
                part.title
            )));
        }
    }
    for i in 0..built.len() {
        for j in (i + 1)..built.len() {
            if let Some((a, b)) = first_overlap(&built[i].1, &built[j].1) {
                return Err(Error::Conflict(format!(
                    "part {:?} path `{a}` overlaps part {:?} path `{b}`",
                    built[i].0.title,
                    built[j].0.title,
                    a = a,
                    b = b
                )));
            }
        }
    }
    // Other tasks' leases only: this task's current globs are about to be
    // replaced, so a part may take a path we are giving up.
    let foreign = tx_leases(tx, "WHERE task_id <> ?1", &[&cur.id])?;
    if claim_blocked(&cur.id, &keep, &foreign) {
        return Err(Error::Conflict(
            "keep_paths overlaps a lease held by another task".into(),
        ));
    }
    for (part, paths) in &built {
        if claim_blocked(&cur.id, paths, &foreign) {
            return Err(Error::Conflict(format!(
                "part {:?} overlaps a lease held by another task",
                part.title
            )));
        }
        for d in &part.deps {
            if !tx_exists(tx, d)? {
                return Err(Error::Invalid(format!(
                    "part {:?}: dependency {d} does not exist",
                    part.title
                )));
            }
        }
    }
    tx.execute("DELETE FROM leases WHERE task_id = ?1", [&cur.id])
        .ctx("narrow lease")?;
    tx.execute(
        "UPDATE tasks SET paths = ?2, updated_at = ?3 WHERE id = ?1",
        params![cur.id, crate::to_json(&keep), now()],
    )
    .ctx("narrow lease")?;
    let holder = cur.assignee.clone().unwrap_or_default();
    tx_rebind_leases(tx, &cur.id, &keep, &holder)?;
    let mut added = Vec::with_capacity(built.len());
    for (part, paths) in &built {
        let id = tx_next_id(tx)?;
        added.push(tx_insert_task(tx, &id, part, paths)?);
    }
    let added_ids: Vec<String> = added.iter().map(|t| t.id.clone()).collect();
    let deps_added = tx_propagate_deps(tx, &cur.id, &added_ids, &me.id)?;
    let task = tx_get_task(tx, &cur.id)?;
    let line = split_line(&me.name, &task, &added, &deps_added);
    tx_emit(
        tx,
        "task.split",
        Some(&task.id),
        Some(&me.id),
        &json!({
            "keep_paths": keep,
            "added": added.iter().map(|t| json!({"id": t.id, "title": t.title})).collect::<Vec<_>>(),
            "deps_added": deps_added.iter().map(|(t, a)| json!({"task": t, "added": a})).collect::<Vec<_>>(),
            "line": line,
        }),
    )?;
    Ok(SplitResult {
        task,
        added,
        deps_added,
        line,
    })
}

/// Every task that depends on `parent` and is not done or cancelled also
/// waits for `new_ids` (the parts split off `parent`), so a dependent such
/// as a release task cannot start before the split-off work lands. The new
/// parts themselves are skipped (one may list `parent` as a dep). Emits one
/// `task.deps_added` event per changed task. Chained splits follow: a
/// dependent of a part gains the part's own later parts the same way.
pub(crate) fn tx_propagate_deps(
    tx: &Transaction,
    parent: &str,
    new_ids: &[String],
    agent: &str,
) -> Result<Vec<(String, Vec<String>)>> {
    if new_ids.is_empty() {
        return Ok(vec![]);
    }
    let rows: Vec<(String, String)> = {
        let mut st = tx
            .prepare(
                "SELECT id, deps FROM tasks \
                 WHERE status NOT IN ('done', 'cancelled') AND id <> ?1 ORDER BY created_at, id",
            )
            .ctx("dependents")?;
        let rows = st
            .query_map([parent], |r| Ok((r.get(0)?, r.get(1)?)))
            .ctx("dependents")?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .ctx("dependents")?
    };
    let mut out = Vec::new();
    for (id, deps) in rows {
        if new_ids.contains(&id) {
            continue;
        }
        let mut deps: Vec<String> = serde_json::from_str(&deps).unwrap_or_default();
        if !deps.iter().any(|d| d == parent) {
            continue;
        }
        let add: Vec<String> = new_ids
            .iter()
            .filter(|n| !deps.contains(n))
            .cloned()
            .collect();
        if add.is_empty() {
            continue;
        }
        deps.extend(add.iter().cloned());
        tx.execute(
            "UPDATE tasks SET deps = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, crate::to_json(&deps), now()],
        )
        .ctx("add deps")?;
        tx_emit(
            tx,
            "task.deps_added",
            Some(&id),
            Some(agent),
            &json!({
                "task": id,
                "added": add,
                "because": format!("split of {parent}"),
            }),
        )?;
        out.push((id, add));
    }
    Ok(out)
}

fn tx_handoff(
    tx: &Transaction,
    root: &Path,
    who: &str,
    note: &str,
    to: Option<&str>,
) -> Result<HandoffResult> {
    let me = tx_get_agent(tx, who)?;
    let cur = current_of(tx, &me)?;
    let note = note.trim();
    if note.is_empty() {
        return Err(Error::Invalid("handoff note is empty".into()));
    }
    let target = match to.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(name) => {
            let a =
                tx_find_agent(tx, name)?.ok_or_else(|| Error::NotFound(format!("agent {name}")))?;
            if a.id == me.id {
                return Err(Error::Refused(
                    "cannot hand a task to yourself; omit `to` to put it back on the queue".into(),
                ));
            }
            if a.role != cur.role {
                return Err(Error::Refused(format!(
                    "{} is a {}; task {} is for a {}",
                    a.name,
                    a.role.as_str(),
                    cur.id,
                    cur.role.as_str()
                )));
            }
            if cur.agent.as_deref().is_some_and(|k| k != a.kind) {
                return Err(Error::Refused(format!(
                    "{} is {}; task {} is routed to {}",
                    a.name,
                    a.kind,
                    cur.id,
                    cur.agent.as_deref().unwrap_or("?")
                )));
            }
            Some(a)
        }
    };
    let prefer = target.as_ref().map(|a| a.id.as_str());
    let released: Vec<String> = tx_leases(tx, "WHERE task_id = ?1", &[&cur.id])?
        .into_iter()
        .filter(|l| !leases_park::is_parked(l))
        .map(|l| l.glob)
        .collect();
    // Queued: tx_set releases every lease of the task. A named recipient
    // stays in assignee so next_task offers it to them first.
    tx_set(tx, &cur.id, TaskStatus::Queued, prefer, Some(note))?;
    // Uncommitted edits stay in the checkout: park those files so another
    // task cannot claim them and sweep them into its commit.
    let parked = leases_park::tx_park(tx, root, &cur.id, Some(&me.id))?;
    if !released.is_empty() {
        tx_emit(
            tx,
            "lease.released",
            Some(&cur.id),
            Some(&me.id),
            &json!({ "globs": released, "why": "handoff", "parked": parked }),
        )?;
    }
    // The giver restarts fresh before it claims again, and the task goes to
    // another free agent first (fresh.rs).
    let ctx = me
        .context_used
        .map(|c| format!(" at {:.0}% context", c * 100.0))
        .unwrap_or_default();
    crate::fresh::tx_mark(
        tx,
        &me.id,
        &format!("{} handed off {}{ctx}", me.name, cur.id),
    )?;
    crate::fresh::tx_handed(tx, &cur.id, prefer.is_none().then_some(me.id.as_str()))?;
    tx_emit(
        tx,
        "task.handed",
        Some(&cur.id),
        Some(&me.id),
        &json!({
            "to": prefer,
            "note": note,
        }),
    )?;
    Ok(HandoffResult {
        task: tx_get_task(tx, &cur.id)?,
        to: target,
        from_name: tx_shown(tx, &me.id),
    })
}

fn current_of(tx: &Transaction, me: &AgentInfo) -> Result<Task> {
    tx_current(tx, &me.id)?
        .ok_or_else(|| Error::Refused("you have no current task; call task_next first".into()))
}

fn build_parts(cur: &Task, parts: &[SplitPart]) -> Result<Vec<(NewTask, Vec<String>)>> {
    let mut out = Vec::with_capacity(parts.len());
    for (i, p) in parts.iter().enumerate() {
        if p.title.trim().is_empty() {
            return Err(Error::Invalid(format!("parts[{i}]: title is empty")));
        }
        if p.accept.trim().is_empty() {
            return Err(Error::Invalid(format!(
                "parts[{i}] ({:?}): accept is empty",
                p.title
            )));
        }
        let nt = NewTask {
            id: None,
            title: p.title.trim().to_string(),
            goal: p.goal.clone(),
            role: cur.role,
            paths: p.paths.clone(),
            deps: p.deps.clone(),
            agent: None,
            profile: None,
            graph: None,
            accept: Some(p.accept.clone()),
            preview: None,
            reviews: cur.reviews.clone(),
        };
        let paths = validate_new_task(&nt)?;
        out.push((nt, paths));
    }
    Ok(out)
}

fn normalize_globs(globs: &[String], what: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for p in globs {
        let p = glob::normalize(p);
        if p.is_empty() {
            return Err(Error::Invalid(format!("{what}: empty glob")));
        }
        if p.starts_with('/') || p.split('/').any(|c| c == "..") {
            return Err(Error::Invalid(format!(
                "{what}: path glob `{p}` must be relative to the project root (no leading `/`, no `..`)"
            )));
        }
        glob::validate(&p)?;
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out)
}

fn touched_paths(tx: &Transaction, id: &str) -> Result<Vec<String>> {
    let mut st = tx
        .prepare("SELECT path FROM bases WHERE task_id = ?1 ORDER BY seq")
        .ctx("touched")?;
    let rows = st.query_map([id], |r| r.get(0)).ctx("touched")?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ctx("touched")
}

fn first_overlap(a: &[String], b: &[String]) -> Option<(String, String)> {
    for x in a {
        for y in b {
            if glob::overlap(x, y) {
                return Some((x.clone(), y.clone()));
            }
        }
    }
    None
}

/// `"; r1 now also waits for t30, t31; r2 now also waits for t30"`, or "".
fn deps_added_text(deps_added: &[(String, Vec<String>)]) -> String {
    deps_added
        .iter()
        .map(|(t, a)| format!("; {t} now also waits for {}", a.join(", ")))
        .collect()
}

fn split_line(
    who: &str,
    task: &Task,
    added: &[Task],
    deps_added: &[(String, Vec<String>)],
) -> String {
    let kept = if task.paths.is_empty() {
        "nothing".to_string()
    } else {
        task.paths
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let added_s = if added.is_empty() {
        "no new tasks".to_string()
    } else {
        added
            .iter()
            .map(|t| format!("{} ({})", t.id, t.title))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "✂ {} split ({who}): kept {kept}; added {added_s}{}",
        task.id,
        deps_added_text(deps_added)
    )
}
