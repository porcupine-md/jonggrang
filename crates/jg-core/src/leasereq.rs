//! Lease requests in the ledger (asking a holder to release a leased path).
//!
//! An agent whose edit is blocked by another task's lease records a request
//! against the holding task ([`SqliteLedger::request_lease`]). The holder may
//! give up whole globs of its own lease ([`SqliteLedger::release_lease`]),
//! except globs covering files its task already touched (they are part of
//! its changeset). Releasing answers the open requests whose path the task
//! no longer leases. A request whose holder's lease ended some other way
//! (task done, blocked, …) is closed the next time requests are listed.
//! Sending the link messages is the caller's job (the MCP tools).
use crate::{glob, now, tx_canon, tx_current, tx_emit, tx_get_task, tx_leases, Ctx, SqliteLedger};
use jg_proto::*;
use rusqlite::{params, Connection, Row, Transaction};
use serde::Serialize;
use serde_json::json;

/// Bring this feature's schema up to date. Called by `SqliteLedger::open`
/// inside the schema transaction, after the core schema and migration;
/// idempotent.
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS lease_requests (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            from_agent TEXT NOT NULL,
            from_task TEXT NOT NULL,
            to_task TEXT NOT NULL,
            to_agent TEXT NOT NULL,
            glob TEXT NOT NULL,
            status TEXT NOT NULL,
            answer TEXT,
            created_at INTEGER NOT NULL,
            answered_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS lease_requests_status ON lease_requests(status);",
    )
}

/// `open`: waiting for the holder. `granted`: the holder released the path.
/// `closed`: the holder's lease on the path ended otherwise. `kept`: the
/// user declined it for the holder (operator `lease_keep`).
pub const REQ_OPEN: &str = "open";
pub const REQ_GRANTED: &str = "granted";
pub const REQ_CLOSED: &str = "closed";
pub const REQ_KEPT: &str = "kept";

/// One request to release a leased path. Agents are stored as ids.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeaseRequest {
    pub id: i64,
    /// Root-relative path the requester wants to edit.
    pub path: String,
    pub reason: String,
    pub from_agent: AgentName,
    pub from_task: TaskId,
    pub to_task: TaskId,
    /// The holder of `to_task`'s lease.
    pub to_agent: AgentName,
    /// The holder's lease glob that covered `path` when asked.
    pub glob: String,
    /// [`REQ_OPEN`], [`REQ_GRANTED`] or [`REQ_CLOSED`].
    pub status: String,
    pub answer: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
}

/// What [`SqliteLedger::request_lease`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Requested {
    pub request: LeaseRequest,
    /// False when an identical open request already existed (it is returned
    /// and nothing new is recorded, so the holder is not asked twice).
    pub new: bool,
}

/// What [`SqliteLedger::release_lease`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Released {
    pub task_id: TaskId,
    /// The lease globs removed.
    pub globs: Vec<String>,
    /// Open requests this release answered (now `granted`).
    pub answered: Vec<LeaseRequest>,
}

/// Open requests addressed to and sent by one agent.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RequestList {
    pub to_me: Vec<LeaseRequest>,
    pub from_me: Vec<LeaseRequest>,
}

const COLS: &str = "id, path, reason, from_agent, from_task, to_task, to_agent, glob, status, \
                    answer, created_at, answered_at";

fn row_req(r: &Row) -> rusqlite::Result<LeaseRequest> {
    Ok(LeaseRequest {
        id: r.get(0)?,
        path: r.get(1)?,
        reason: r.get(2)?,
        from_agent: r.get(3)?,
        from_task: r.get(4)?,
        to_task: r.get(5)?,
        to_agent: r.get(6)?,
        glob: r.get(7)?,
        status: r.get(8)?,
        answer: r.get(9)?,
        created_at: r.get(10)?,
        answered_at: r.get(11)?,
    })
}

fn tx_reqs(
    tx: &Transaction,
    where_: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<LeaseRequest>> {
    let mut st = tx
        .prepare(&format!(
            "SELECT {COLS} FROM lease_requests {where_} ORDER BY id"
        ))
        .ctx("lease requests")?;
    let rows = st.query_map(p, row_req).ctx("lease requests")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("lease requests")
}

fn tx_answer(tx: &Transaction, id: i64, status: &str, answer: &str) -> Result<()> {
    tx.execute(
        "UPDATE lease_requests SET status = ?2, answer = ?3, answered_at = ?4 WHERE id = ?1",
        params![id, status, answer, now()],
    )
    .ctx("answer lease request")?;
    Ok(())
}

/// Does `outer` (a glob) cover every path the glob `inner` can match? Exact
/// for equal globs and literal paths; otherwise `inner` is matched as if it
/// were a path, which holds for the usual `dir/**` and `dir/*.rs` shapes.
fn covers(outer: &str, inner: &str) -> bool {
    outer == inner || glob::matches(outer, inner)
}

/// The status of task `id`, or None when the ledger has no such task.
fn tx_task_status(tx: &Transaction, id: &str) -> Result<Option<TaskStatus>> {
    match tx_get_task(tx, id) {
        Ok(t) => Ok(Some(t.status)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Close open requests whose task no longer leases their path (it finished,
/// was blocked, or released it outside `release_lease`).
fn tx_close_stale(tx: &Transaction) -> Result<()> {
    let open = tx_reqs(tx, "WHERE status = ?1", &[&REQ_OPEN])?;
    if open.is_empty() {
        return Ok(());
    }
    let leases = tx_leases(tx, "", &[])?;
    for r in open {
        let held = leases
            .iter()
            .any(|l| l.task_id == r.to_task && glob::matches(&l.glob, &r.path));
        if !held {
            tx_answer(
                tx,
                r.id,
                REQ_CLOSED,
                &format!("task {} no longer leases it", r.to_task),
            )?;
        }
    }
    Ok(())
}

impl SqliteLedger {
    /// Record that `agent` (id, name or alias), working on its current
    /// task, asks the task leasing `path` to release it. Refused when the
    /// agent has no active task, already leases `path`, or nobody leases it.
    /// An identical open request is returned instead of a new one.
    pub fn request_lease(&self, agent: &str, path: &str, reason: &str) -> Result<Requested> {
        let path = self.rel(path);
        if path.is_empty() {
            return Err(Error::Other("lease_request needs a path".into()));
        }
        self.write(|tx| {
            let me = tx_canon(tx, agent)?;
            let cur = tx_current(tx, &me)?.ok_or_else(|| {
                Error::Refused("you have no current task; call task_next first".into())
            })?;
            let leases = tx_leases(tx, "", &[])?;
            if let Some(l) = leases
                .iter()
                .find(|l| l.task_id == cur.id && glob::matches(&l.glob, &path))
            {
                return Err(Error::Refused(format!(
                    "your task {} already leases `{path}` (as `{}`): just edit it",
                    cur.id, l.glob
                )));
            }
            let Some(l) = leases.iter().find(|l| glob::matches(&l.glob, &path)) else {
                return Err(Error::Refused(format!(
                    "no task leases `{path}`: just edit it (your lease extends on the first edit)"
                )));
            };
            // A parked lease has no live holder to ask.
            if crate::leases_park::is_parked(l) {
                return Err(Error::Refused(format!(
                    "`{path}` holds uncommitted work of task {t}, which is not running (parked \
                     lease). Nobody can release it from a pane: ask the lead to retry {t} (its \
                     assignee finishes it) or to free it with `jonggrang lease release --task {t}`, \
                     or task_wait {{path}} until it is free.",
                    t = l.task_id
                )));
            }
            if let Some(r) = tx_reqs(
                tx,
                "WHERE status = ?1 AND from_task = ?2 AND to_task = ?3 AND path = ?4",
                &[&REQ_OPEN, &cur.id, &l.task_id, &path],
            )?
            .into_iter()
            .next()
            {
                return Ok(Requested {
                    request: r,
                    new: false,
                });
            }
            tx.execute(
                "INSERT INTO lease_requests (path, reason, from_agent, from_task, to_task, \
                 to_agent, glob, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    path,
                    reason,
                    me,
                    cur.id,
                    l.task_id,
                    l.holder,
                    l.glob,
                    REQ_OPEN,
                    now()
                ],
            )
            .ctx("lease request")?;
            let id = tx.last_insert_rowid();
            tx_emit(
                tx,
                "lease.requested",
                Some(&cur.id),
                Some(&me),
                &json!({"request": id, "path": path, "to_task": l.task_id, "glob": l.glob}),
            )?;
            let request = tx_reqs(tx, "WHERE id = ?1", &[&id])?
                .into_iter()
                .next()
                .ok_or_else(|| Error::Other("lease request vanished".into()))?;
            Ok(Requested { request, new: true })
        })
    }

    /// `agent`'s current task gives up every lease glob that `glob` covers
    /// (whole globs: a glob inside a broader lease glob is refused, naming
    /// it). Refused, releasing nothing, when the task already touched a file
    /// under one of those globs (named). Open requests whose path the task
    /// no longer leases become `granted` and are returned.
    pub fn release_lease(&self, agent: &str, glob_: &str) -> Result<Released> {
        let g = glob::normalize(glob_.trim());
        if g.is_empty() {
            return Err(Error::Other("lease_release needs a glob".into()));
        }
        glob::validate(&g)?;
        let touched: Vec<String> = {
            let me = self.read(|tx| tx_canon(tx, agent))?;
            match self.current_task(&me)? {
                Some(t) => self.touched(&t.id)?.into_iter().map(|t| t.path).collect(),
                None => vec![],
            }
        };
        self.write(|tx| {
            let me = tx_canon(tx, agent)?;
            let cur = tx_current(tx, &me)?.ok_or_else(|| {
                Error::Refused("you have no current task; call task_next first".into())
            })?;
            let mine = tx_leases(tx, "WHERE task_id = ?1", &[&cur.id])?;
            let targets: Vec<String> = mine
                .iter()
                .filter(|l| covers(&g, &l.glob))
                .map(|l| l.glob.clone())
                .collect();
            if targets.is_empty() {
                if let Some(l) = mine.iter().find(|l| covers(&l.glob, &g)) {
                    return Err(Error::Refused(format!(
                        "`{g}` is part of your lease `{}`; lease_release gives up whole lease \
                         globs only: release `{}` (if your task touched nothing under it), or \
                         make the change for the requester yourself",
                        l.glob, l.glob
                    )));
                }
                let have: Vec<String> = mine.iter().map(|l| format!("`{}`", l.glob)).collect();
                return Err(Error::Refused(format!(
                    "your task {} leases nothing matching `{g}`; its leases: {}",
                    cur.id,
                    if have.is_empty() {
                        "none".into()
                    } else {
                        have.join(", ")
                    }
                )));
            }
            let hit: Vec<&String> = touched
                .iter()
                .filter(|p| targets.iter().any(|t| glob::matches(t, p)))
                .collect();
            if !hit.is_empty() {
                let list: Vec<String> = hit.iter().map(|p| format!("`{p}`")).collect();
                return Err(Error::Refused(format!(
                    "not released: your task {} already touched {} under `{g}`; touched files \
                     stay leased until the task is done (they are part of its commit). To hand \
                     them off now, call lease_release {{glob, commit: true}}: your change to them \
                     is committed first as a partial commit. Or release a narrower lease glob \
                     that holds none of them, or tell the requester when you will be done",
                    cur.id,
                    list.join(", ")
                )));
            }
            for t in &targets {
                tx.execute(
                    "DELETE FROM leases WHERE task_id = ?1 AND glob = ?2",
                    params![cur.id, t],
                )
                .ctx("release lease")?;
            }
            tx_emit(
                tx,
                "lease.released",
                Some(&cur.id),
                Some(&me),
                &json!({ "globs": targets }),
            )?;
            let left = tx_leases(tx, "WHERE task_id = ?1", &[&cur.id])?;
            let mut answered = Vec::new();
            for mut r in tx_reqs(
                tx,
                "WHERE status = ?1 AND to_task = ?2",
                &[&REQ_OPEN, &cur.id],
            )? {
                if left.iter().any(|l| glob::matches(&l.glob, &r.path)) {
                    continue;
                }
                let Some(t) = targets.iter().find(|t| glob::matches(t, &r.path)) else {
                    continue;
                };
                let answer = format!("released `{t}`");
                tx_answer(tx, r.id, REQ_GRANTED, &answer)?;
                r.status = REQ_GRANTED.into();
                r.answer = Some(answer);
                answered.push(r);
            }
            Ok(Released {
                task_id: cur.id,
                globs: targets,
                answered,
            })
        })
    }

    /// Free leases of any task, for the lead or a human (`jonggrang lease
    /// release`). Selects every lease whose glob `glob` covers and/or that
    /// `task` holds (at least one of the two). The task may be missing from
    /// the ledger. Refused, freeing nothing, when nothing matches, or when a
    /// matching lease belongs to a claimed, running or waiting task and
    /// `force` is off. `dry_run` returns the selection and changes nothing.
    /// Open requests for the freed paths are closed. `actor` is recorded in
    /// the `lease.freed` event (None: a human).
    pub fn free_leases(
        &self,
        glob_: Option<&str>,
        task: Option<&str>,
        force: bool,
        dry_run: bool,
        actor: Option<&str>,
    ) -> Result<Vec<Lease>> {
        let g = match glob_.map(|g| glob::normalize(g.trim())) {
            Some(g) if g.is_empty() => return Err(Error::Other("empty glob".into())),
            Some(g) => {
                glob::validate(&g)?;
                Some(g)
            }
            None => None,
        };
        let task = task.map(str::trim).filter(|t| !t.is_empty());
        if g.is_none() && task.is_none() {
            return Err(Error::Other("give a glob, a task, or both".into()));
        }
        self.write(|tx| {
            let all = tx_leases(tx, "", &[])?;
            let picked: Vec<Lease> = all
                .iter()
                .filter(|l| task.is_none_or(|t| l.task_id == t))
                .filter(|l| g.as_deref().is_none_or(|g| covers(g, &l.glob)))
                .cloned()
                .collect();
            if picked.is_empty() {
                let what = match (&g, task) {
                    (Some(g), Some(t)) => format!("task {t} holds no lease matching `{g}`"),
                    (Some(g), None) => match all.iter().find(|l| covers(&l.glob, g)) {
                        Some(l) => format!(
                            "`{g}` is part of lease `{}` (task {}); free whole lease globs: \
                             give `{}`",
                            l.glob, l.task_id, l.glob
                        ),
                        None => format!("no lease matches `{g}`"),
                    },
                    (None, Some(t)) => format!("task {t} holds no leases"),
                    (None, None) => unreachable!("checked above"),
                };
                return Err(Error::Refused(what));
            }
            let mut tasks: Vec<&str> = picked.iter().map(|l| l.task_id.as_str()).collect();
            tasks.dedup();
            let mut active = Vec::new();
            for t in &tasks {
                if let Some(s) = tx_task_status(tx, t)? {
                    if matches!(
                        s,
                        TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting
                    ) {
                        active.push(format!("{t} ({})", s.as_str()));
                    }
                }
            }
            if !active.is_empty() && !force {
                return Err(Error::Refused(format!(
                    "{} still running: its agent may be editing those files. Restart or \
                     cancel the task instead, or pass --force",
                    active.join(", ")
                )));
            }
            if dry_run {
                return Ok(picked);
            }
            for l in &picked {
                tx.execute(
                    "DELETE FROM leases WHERE task_id = ?1 AND glob = ?2",
                    params![l.task_id, l.glob],
                )
                .ctx("free lease")?;
            }
            for t in &tasks {
                let globs: Vec<&str> = picked
                    .iter()
                    .filter(|l| l.task_id == *t)
                    .map(|l| l.glob.as_str())
                    .collect();
                tx_emit(
                    tx,
                    "lease.freed",
                    Some(t),
                    actor,
                    &json!({ "globs": globs, "forced": force && !active.is_empty() }),
                )?;
            }
            tx_close_stale(tx)?;
            Ok(picked)
        })
    }

    /// Open requests to and from `agent` (id, name or alias), oldest first.
    /// Requests whose holder no longer leases the path are closed first.
    pub fn lease_requests(&self, agent: &str) -> Result<RequestList> {
        self.write(|tx| {
            tx_close_stale(tx)?;
            let me = tx_canon(tx, agent)?;
            Ok(RequestList {
                to_me: tx_reqs(tx, "WHERE status = ?1 AND to_agent = ?2", &[&REQ_OPEN, &me])?,
                from_me: tx_reqs(
                    tx,
                    "WHERE status = ?1 AND from_agent = ?2",
                    &[&REQ_OPEN, &me],
                )?,
            })
        })
    }

    /// Every open request of the project, oldest first. Requests whose
    /// holder no longer leases the path are closed first.
    pub fn open_lease_requests(&self) -> Result<Vec<LeaseRequest>> {
        self.write(|tx| {
            tx_close_stale(tx)?;
            tx_reqs(tx, "WHERE status = ?1", &[&REQ_OPEN])
        })
    }

    /// Decline open request `id` for its holder (the user answering through
    /// the operator API): it becomes [`REQ_KEPT`] with `reason` as the
    /// answer, and a `lease.kept` event is recorded (`by`: the actor).
    /// Refused when the request is not open. Telling the requester is the
    /// caller's job.
    pub fn keep_lease_request(&self, id: i64, by: &str, reason: &str) -> Result<LeaseRequest> {
        self.write(|tx| {
            tx_close_stale(tx)?;
            let mut r = tx_reqs(tx, "WHERE id = ?1", &[&id])?
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("lease request #{id}")))?;
            if r.status != REQ_OPEN {
                return Err(Error::Refused(format!(
                    "lease request #{id} is {}, not open: nothing to keep",
                    r.status
                )));
            }
            let answer = if reason.trim().is_empty() {
                "kept".to_string()
            } else {
                format!("kept: {}", reason.trim())
            };
            tx_answer(tx, id, REQ_KEPT, &answer)?;
            tx_emit(
                tx,
                "lease.kept",
                Some(&r.to_task),
                Some(by),
                &json!({"request": id, "path": r.path, "glob": r.glob,
                        "from_task": r.from_task, "reason": reason.trim()}),
            )?;
            r.status = REQ_KEPT.into();
            r.answer = Some(answer);
            Ok(r)
        })
    }

    /// One request by id.
    pub fn lease_request(&self, id: i64) -> Result<LeaseRequest> {
        self.read(|tx| {
            tx_reqs(tx, "WHERE id = ?1", &[&id])?
                .into_iter()
                .next()
                .ok_or_else(|| Error::NotFound(format!("lease request #{id}")))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, SqliteLedger) {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        for (id, name) in [("a1", "w1"), ("a2", "w2")] {
            l.register_agent(AgentInfo {
                id: id.into(),
                name: name.into(),
                aliases: vec![],
                role: Role::Worker,
                kind: "claude".into(),
                pane_id: None,
                status: "idle".into(),
                context_used: None,
                last_seen: 0,
            })
            .unwrap();
        }
        for (id, paths) in [
            ("t1", vec!["src/a/**"]),
            ("t2", vec!["src/b/**", "src/c.rs"]),
        ] {
            l.add_task(NewTask {
                id: Some(id.into()),
                title: id.into(),
                goal: String::new(),
                role: Role::Worker,
                paths: paths.into_iter().map(String::from).collect(),
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: None,
                preview: None,
                reviews: None,
            })
            .unwrap();
        }
        assert_eq!(l.next_task("a1").unwrap().unwrap().id, "t1");
        assert_eq!(l.next_task("a2").unwrap().unwrap().id, "t2");
        (d, l)
    }

    #[test]
    fn request_release_answers() {
        let (_d, l) = setup();
        let r = l.request_lease("w1", "src/c.rs", "need it").unwrap();
        assert!(r.new);
        assert_eq!(r.request.to_task, "t2");
        assert_eq!(r.request.to_agent, "a2");
        assert_eq!(r.request.from_agent, "a1");
        assert_eq!(r.request.glob, "src/c.rs");
        // Asking again returns the same open request.
        let again = l.request_lease("a1", "./src/c.rs", "again").unwrap();
        assert!(!again.new);
        assert_eq!(again.request.id, r.request.id);
        let list = l.lease_requests("w2").unwrap();
        assert_eq!(list.to_me.len(), 1);
        assert!(list.from_me.is_empty());
        assert_eq!(l.lease_requests("w1").unwrap().from_me.len(), 1);

        let rel = l.release_lease("w2", "src/c.rs").unwrap();
        assert_eq!(rel.globs, vec!["src/c.rs"]);
        assert_eq!(rel.answered.len(), 1);
        assert_eq!(rel.answered[0].status, REQ_GRANTED);
        assert!(matches!(
            l.check_path(Some("t1"), "src/c.rs").unwrap(),
            LeaseCheck::Free
        ));
        assert_eq!(l.lease_request(r.request.id).unwrap().status, REQ_GRANTED);
        assert!(l.lease_requests("w2").unwrap().to_me.is_empty());
    }

    #[test]
    fn request_refusals() {
        let (_d, l) = setup();
        let e = l.request_lease("w1", "src/a/x.rs", "").unwrap_err();
        assert!(e.to_string().contains("already leases"), "{e}");
        let e = l.request_lease("w1", "free.rs", "").unwrap_err();
        assert!(e.to_string().contains("no task leases"), "{e}");
        let e = l.request_lease("nobody", "src/c.rs", "").unwrap_err();
        assert!(e.to_string().contains("no current task"), "{e}");
    }

    #[test]
    fn release_refusals() {
        let (_d, l) = setup();
        let e = l.release_lease("w2", "src/b/x.rs").unwrap_err();
        assert!(
            e.to_string().contains("part of your lease `src/b/**`"),
            "{e}"
        );
        let e = l.release_lease("w2", "src/zz/**").unwrap_err();
        assert!(e.to_string().contains("leases nothing matching"), "{e}");
        l.record_base("t2", "src/b/y.rs", None).unwrap();
        let e = l.release_lease("w2", "src/b/**").unwrap_err();
        assert!(e.to_string().contains("`src/b/y.rs`"), "{e}");
        // Nothing was released.
        assert_eq!(
            l.leases()
                .unwrap()
                .iter()
                .filter(|x| x.task_id == "t2")
                .count(),
            2
        );
        // A broader glob releases every lease glob it covers... except touched.
        let e = l.release_lease("w2", "src/**").unwrap_err();
        assert!(e.to_string().contains("already touched"), "{e}");
    }

    #[test]
    fn stale_requests_close() {
        let (_d, l) = setup();
        let r = l.request_lease("w1", "src/b/k.rs", "").unwrap();
        l.set_status("t2", TaskStatus::Blocked, Some("stuck"))
            .unwrap();
        assert!(l.lease_requests("w1").unwrap().from_me.is_empty());
        let r = l.lease_request(r.request.id).unwrap();
        assert_eq!(r.status, REQ_CLOSED);
        assert!(r.answer.unwrap().contains("no longer leases"));
    }

    #[test]
    fn open_requests_list_and_keep() {
        let (_d, l) = setup();
        let r = l.request_lease("w1", "src/b/k.rs", "need it").unwrap();
        let open = l.open_lease_requests().unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].to_task, "t2");
        let k = l
            .keep_lease_request(r.request.id, "operator", "busy")
            .unwrap();
        assert_eq!(k.status, REQ_KEPT);
        assert_eq!(k.answer.as_deref(), Some("kept: busy"));
        assert!(l.open_lease_requests().unwrap().is_empty());
        let e = l
            .keep_lease_request(r.request.id, "operator", "")
            .unwrap_err();
        assert!(e.to_string().contains("not open"), "{e}");
        assert!(l.keep_lease_request(999, "operator", "").is_err());
        let ev = l.events_since(0).unwrap();
        assert!(ev.iter().any(|e| e.kind == "lease.kept"));
    }
}
