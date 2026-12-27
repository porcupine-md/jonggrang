//! Review flow in the ledger: while the team has a live reviewer
//! ([`is_live_reviewer`]), a task whose gate passed ends in `approval`
//! (committed, not final) instead of `done`.
//!
//! Review happens in lanes: every reviewer has a focus (`code` by default,
//! e.g. `security`), recorded with its model selection. A task needs the
//! lanes of the team's `review:` block ([`ReviewConfig`], stored in `meta`
//! by the CLI) or its own `reviews` list; a lane with path globs applies
//! only to tasks whose touched paths match, and a lane counts only while a
//! live reviewer of that focus exists. A reviewer claims one (task, lane)
//! of its focus (`review_next`), then approves it (the task is `done` once
//! every required lane is approved) or rejects it (-> queued, kept for its
//! previous assignee; every lane's approval is cleared, since the next
//! commit is a new revision). Lane rows live in `review_lanes`.
use crate::{
    now, tx_agent_model, tx_agents, tx_emit, tx_find_agent, tx_get_task, tx_set, tx_shown,
    tx_tasks, Ctx, SqliteLedger,
};
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

mod operator;
use serde_json::json;

/// `meta` key of the team's `review:` block (JSON [`ReviewConfig`]).
pub const CONFIG_META: &str = "review.config";

/// The lane whose reviewer runs the end-to-end scenarios covering a task.
pub const E2E_LANE: &str = "e2e";

/// Path filter of lane [`E2E_LANE`] when the `review:` block gives none:
/// the code the e2e scenarios drive (candi's client/server/remote/session,
/// the CLI's team and pane plumbing, the runtime).
pub const E2E_DEFAULT_PATHS: &[&str] = &[
    "candi/src/client/**",
    "candi/src/server/**",
    "candi/src/remote/**",
    "candi/src/session.rs",
    "crates/jg-cli/src/{agentcmd,relayout,board,team,compact,branch,clone,link,pane}.rs",
    "crates/jg-runtime/**",
];

/// The path filter of `lane` (empty = every task): the configured one,
/// else [`E2E_DEFAULT_PATHS`] for lane `e2e`.
pub fn lane_paths(cfg: &ReviewConfig, lane: &str) -> Vec<String> {
    match cfg.lanes.get(lane).map(|l| &l.paths) {
        Some(p) if !p.is_empty() => p.clone(),
        _ if lane == E2E_LANE => E2E_DEFAULT_PATHS.iter().map(|g| g.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// Bring this feature's schema up to date (idempotent). Claims of the
/// single-lane flow (`review_claims`) become `code` lane claims.
pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_lanes (
            task_id TEXT NOT NULL,
            lane TEXT NOT NULL,
            reviewer TEXT NOT NULL,
            since INTEGER NOT NULL,
            approved_at INTEGER,
            PRIMARY KEY (task_id, lane)
        );",
    )?;
    let old: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'review_claims'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if old {
        conn.execute_batch(&format!(
            "INSERT OR IGNORE INTO review_lanes (task_id, lane, reviewer, since) \
             SELECT task_id, '{DEFAULT_LANE}', reviewer, since FROM review_claims;
             DROP TABLE review_claims;"
        ))?;
    }
    Ok(())
}

fn tx_config(tx: &Transaction) -> Result<ReviewConfig> {
    let v: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [CONFIG_META],
            |r| r.get(0),
        )
        .optional()
        .ctx("review config")?;
    Ok(v.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

/// The focus of reviewer `id` (`code` unless its selection says otherwise).
pub(crate) fn tx_focus(tx: &Transaction, id: &str) -> Result<String> {
    Ok(tx_agent_model(tx, id)?
        .map(|m| m.focus().to_string())
        .unwrap_or_else(|| DEFAULT_LANE.to_string()))
}

/// Focuses of the live reviewers.
fn tx_live_focuses(tx: &Transaction) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for a in tx_agents(tx)?.iter().filter(|a| is_live_reviewer(a)) {
        let f = tx_focus(tx, &a.id)?;
        if !out.contains(&f) {
            out.push(f);
        }
    }
    Ok(out)
}

fn tx_touched(tx: &Transaction, id: &str) -> Result<Vec<String>> {
    let mut st = tx
        .prepare("SELECT path FROM bases WHERE task_id = ?1 ORDER BY seq")
        .ctx("touched")?;
    let rows = st.query_map([id], |r| r.get(0)).ctx("touched")?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ctx("touched")
}

/// Lanes `t` needs before the live-reviewer filter: its own `reviews`, else
/// the configured required lanes whose path filter matches what it touched
/// (or, when it touched nothing recorded, its lease globs).
fn tx_applicable(tx: &Transaction, t: &Task) -> Result<Vec<String>> {
    if let Some(r) = &t.reviews {
        return Ok(r.clone());
    }
    let cfg = tx_config(tx)?;
    let touched = tx_touched(tx, &t.id)?;
    let mut out = Vec::new();
    for lane in &cfg.required {
        let globs = lane_paths(&cfg, lane);
        let hit = globs.is_empty()
            || if touched.is_empty() {
                t.paths
                    .iter()
                    .any(|p| globs.iter().any(|g| crate::glob::overlap(g, p)))
            } else {
                touched
                    .iter()
                    .any(|p| globs.iter().any(|g| crate::glob::matches(g, p)))
            };
        if hit && !out.contains(lane) {
            out.push(lane.clone());
        }
    }
    Ok(out)
}

/// Lanes `t` needs now: the applicable ones with a live reviewer.
fn tx_required(tx: &Transaction, t: &Task) -> Result<Vec<String>> {
    let live = tx_live_focuses(tx)?;
    Ok(tx_applicable(tx, t)?
        .into_iter()
        .filter(|l| live.contains(l))
        .collect())
}

/// One `review_lanes` row.
struct Row {
    lane: String,
    reviewer: String,
    since: i64,
    approved_at: Option<i64>,
}

fn tx_rows(tx: &Transaction, id: &str) -> Result<Vec<Row>> {
    let mut st = tx
        .prepare(
            "SELECT lane, reviewer, since, approved_at FROM review_lanes \
             WHERE task_id = ?1 ORDER BY since, rowid",
        )
        .ctx("review lanes")?;
    let rows = st
        .query_map([id], |r| {
            Ok(Row {
                lane: r.get(0)?,
                reviewer: r.get(1)?,
                since: r.get(2)?,
                approved_at: r.get(3)?,
            })
        })
        .ctx("review lanes")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("review lanes")
}

/// Status a task gets when its gate passes: `approval` while some lane is
/// required for it, else `done` (the review flow is off for it). Clears any
/// lane rows of an earlier revision.
pub(crate) fn passed_status(tx: &Transaction, id: &str) -> Result<TaskStatus> {
    tx_clear(tx, id)?;
    let t = tx_get_task(tx, id)?;
    Ok(if tx_required(tx, &t)?.is_empty() {
        TaskStatus::Done
    } else {
        TaskStatus::Approval
    })
}

/// Is queued task `t` kept for an agent other than `agent` (a rejected
/// review)? Only while that agent is registered and not gone; otherwise
/// anyone may take it.
pub(crate) fn reserved_for_other(tx: &Transaction, t: &Task, agent: &str) -> Result<bool> {
    let Some(owner) = t.assignee.as_deref().filter(|a| *a != agent) else {
        return Ok(false);
    };
    if t.status != TaskStatus::Queued {
        return Ok(false);
    }
    Ok(tx_find_agent(tx, owner)?.is_some_and(|a| a.status != "gone"))
}

/// Unapproved claims on tasks still awaiting approval, oldest first
/// (claims on tasks that left `approval` some other way are ignored).
fn tx_claims(tx: &Transaction) -> Result<Vec<ReviewClaim>> {
    let mut st = tx
        .prepare(
            "SELECT c.task_id, c.lane, c.reviewer, c.since FROM review_lanes c \
             JOIN tasks t ON t.id = c.task_id \
             WHERE t.status = 'approval' AND c.approved_at IS NULL \
             ORDER BY c.since, c.rowid",
        )
        .ctx("review claims")?;
    let rows = st
        .query_map([], |r| {
            Ok(ReviewClaim {
                task_id: r.get(0)?,
                lane: r.get(1)?,
                reviewer: r.get(2)?,
                since: r.get(3)?,
            })
        })
        .ctx("review claims")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("review claims")
}

/// The agent `who` names, which must have role reviewer.
fn tx_reviewer(tx: &Transaction, who: &str) -> Result<AgentInfo> {
    let a = tx_find_agent(tx, who)?.ok_or_else(|| Error::NotFound(format!("agent {who}")))?;
    if a.role != Role::Reviewer {
        return Err(Error::Refused(format!(
            "{} is a {}: only reviewers review tasks",
            a.name,
            a.role.as_str()
        )));
    }
    Ok(a)
}

/// Reviewer `who`, its focus and the lane it acts in (`lane`, which must be
/// its focus, else the focus).
fn tx_lane_of(tx: &Transaction, who: &str, lane: Option<&str>) -> Result<(AgentInfo, String)> {
    let a = tx_reviewer(tx, who)?;
    let focus = tx_focus(tx, &a.id)?;
    match lane.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) if l != focus => Err(Error::Refused(format!(
            "{} reviews lane {focus}, not {l}",
            a.name
        ))),
        _ => Ok((a, focus)),
    }
}

/// Task `id`, which must await approval with lane `lane` not claimed by
/// another reviewer than `reviewer` (an agent id) nor approved already.
fn tx_reviewable(tx: &Transaction, id: &str, lane: &str, reviewer: &str) -> Result<Task> {
    let t = tx_get_task(tx, id)?;
    if t.status != TaskStatus::Approval {
        return Err(Error::Refused(format!(
            "task {id} is {}, not awaiting approval",
            t.status.as_str()
        )));
    }
    if let Some(r) = tx_rows(tx, id)?.into_iter().find(|r| r.lane == lane) {
        if r.approved_at.is_some() {
            return Err(Error::Refused(format!(
                "task {id}: lane {lane} is already approved by {}",
                tx_shown(tx, &r.reviewer)
            )));
        }
        if r.reviewer != reviewer {
            return Err(Error::Refused(format!(
                "task {id} is being reviewed by {}",
                tx_shown(tx, &r.reviewer)
            )));
        }
    }
    Ok(t)
}

fn tx_clear(tx: &Transaction, id: &str) -> Result<()> {
    tx.execute("DELETE FROM review_lanes WHERE task_id = ?1", [id])
        .ctx("clear review lanes")?;
    Ok(())
}

/// Approval task `t` -> done when some lane is approved and every lane it
/// needs now is approved. Returns whether it did.
fn tx_settle(tx: &Transaction, t: &Task, note: Option<&str>) -> Result<bool> {
    let rows = tx_rows(tx, &t.id)?;
    let approved: Vec<&Row> = rows.iter().filter(|r| r.approved_at.is_some()).collect();
    if approved.is_empty() {
        return Ok(false);
    }
    let required = tx_required(tx, t)?;
    if !required
        .iter()
        .all(|l| approved.iter().any(|r| &r.lane == l))
    {
        return Ok(false);
    }
    let lanes: serde_json::Map<String, serde_json::Value> = approved
        .iter()
        .map(|r| (r.lane.clone(), json!(r.reviewer)))
        .collect();
    let last = approved
        .iter()
        .max_by_key(|r| r.approved_at)
        .map(|r| r.reviewer.clone());
    tx_clear(tx, &t.id)?;
    tx_set(
        tx,
        &t.id,
        TaskStatus::Done,
        t.assignee.as_deref(),
        t.note.as_deref(),
    )?;
    tx_emit(
        tx,
        "task.done",
        Some(&t.id),
        t.assignee.as_deref(),
        &json!({ "commit": t.note, "approved_by": last, "lanes": lanes, "note": note }),
    )?;
    Ok(true)
}

impl SqliteLedger {
    /// Store the team's `review:` block (the default clears it).
    pub fn set_review_config(&self, cfg: &ReviewConfig) -> Result<()> {
        cfg.validate()?;
        for l in cfg.lanes.values() {
            for g in &l.paths {
                crate::glob::validate(&crate::glob::normalize(g))?;
            }
        }
        if cfg.is_default() {
            self.take_meta(CONFIG_META).map(|_| ())
        } else {
            self.set_meta(CONFIG_META, &crate::to_json(cfg))
        }
    }

    /// The stored `review:` block (default when none).
    pub fn review_config(&self) -> Result<ReviewConfig> {
        self.read(tx_config)
    }

    /// The lane reviewer `who` works (`code` unless its focus says otherwise).
    pub fn agent_focus(&self, who: &str) -> Result<String> {
        self.read(|tx| {
            let id = crate::tx_canon(tx, who)?;
            tx_focus(tx, &id)
        })
    }

    /// Move every `approval` task whose required lanes are all approved to
    /// `done` (a lane stops being required when its last reviewer leaves).
    /// Returns the tasks it finished.
    pub fn review_settle(&self) -> Result<Vec<Task>> {
        self.write(|tx| {
            let mut out = Vec::new();
            for t in tx_tasks(tx, "WHERE status = 'approval'", &[])? {
                if tx_settle(tx, &t, None)? {
                    out.push(tx_get_task(tx, &t.id)?);
                }
            }
            Ok(out)
        })
    }

    pub(crate) fn review_claims_tx(&self) -> Result<Vec<ReviewClaim>> {
        self.read(tx_claims)
    }

    pub(crate) fn review_lanes_tx(&self, id: &str) -> Result<Vec<LaneState>> {
        self.read(|tx| {
            let t = tx_get_task(tx, id)?;
            if t.status != TaskStatus::Approval {
                return Ok(vec![]);
            }
            let rows = tx_rows(tx, id)?;
            let mut lanes = tx_required(tx, &t)?;
            for r in &rows {
                if !lanes.contains(&r.lane) {
                    lanes.push(r.lane.clone());
                }
            }
            Ok(lanes
                .into_iter()
                .map(|lane| match rows.iter().find(|r| r.lane == lane) {
                    Some(r) => LaneState {
                        lane,
                        reviewer: Some(r.reviewer.clone()),
                        approved: r.approved_at.is_some(),
                        since: r.approved_at.unwrap_or(r.since),
                    },
                    None => LaneState {
                        lane,
                        reviewer: None,
                        approved: false,
                        since: 0,
                    },
                })
                .collect())
        })
    }

    pub(crate) fn review_next_tx(&self, reviewer: &str) -> Result<Option<(Task, String)>> {
        self.write(|tx| {
            let (a, focus) = tx_lane_of(tx, reviewer, None)?;
            let me = a.id;
            let claims = tx_claims(tx)?;
            if let Some(c) = claims.iter().find(|c| c.reviewer == me) {
                return Ok(Some((tx_get_task(tx, &c.task_id)?, c.lane.clone())));
            }
            let mut pick = None;
            for t in tx_tasks(tx, "WHERE status = 'approval'", &[])? {
                if !tx_required(tx, &t)?.contains(&focus) {
                    continue;
                }
                if tx_rows(tx, &t.id)?.iter().any(|r| r.lane == focus) {
                    continue;
                }
                pick = Some(t);
                break;
            }
            let Some(t) = pick else { return Ok(None) };
            tx.execute(
                "INSERT OR REPLACE INTO review_lanes (task_id, lane, reviewer, since) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![t.id, focus, me, now()],
            )
            .ctx("claim review")?;
            tx_emit(
                tx,
                "review.claimed",
                Some(&t.id),
                Some(&me),
                &json!({ "lane": focus }),
            )?;
            Ok(Some((t, focus)))
        })
    }

    pub(crate) fn review_approve_tx(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        note: Option<&str>,
    ) -> Result<Task> {
        self.write(|tx| {
            let (a, lane) = tx_lane_of(tx, reviewer, lane)?;
            let me = a.id;
            let t = tx_reviewable(tx, id, &lane, &me)?;
            let at = now();
            tx.execute(
                "INSERT INTO review_lanes (task_id, lane, reviewer, since, approved_at) \
                 VALUES (?1, ?2, ?3, ?4, ?4) \
                 ON CONFLICT (task_id, lane) DO UPDATE SET reviewer = ?3, approved_at = ?4",
                params![id, lane, me, at],
            )
            .ctx("approve lane")?;
            tx_emit(
                tx,
                "review.approved",
                Some(id),
                Some(&me),
                &json!({ "lane": lane, "note": note }),
            )?;
            tx_settle(tx, &t, note)?;
            tx_get_task(tx, id)
        })
    }

    pub(crate) fn review_reject_tx(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        reason: &str,
    ) -> Result<Task> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a rejection needs a reason".into()));
        }
        self.write(|tx| {
            let (r, lane) = tx_lane_of(tx, reviewer, lane)?;
            let t = tx_reviewable(tx, id, &lane, &r.id)?;
            tx_clear(tx, id)?;
            let note = if lane == DEFAULT_LANE {
                format!("review rejected by {}: {reason}", r.name)
            } else {
                format!("review rejected by {} ({lane}): {reason}", r.name)
            };
            tx_set(
                tx,
                id,
                TaskStatus::Queued,
                t.assignee.as_deref(),
                Some(&note),
            )?;
            tx_emit(
                tx,
                "task.rejected",
                Some(id),
                t.assignee.as_deref(),
                &json!({ "rejected_by": r.id, "lane": lane, "reason": reason, "commit": t.note }),
            )?;
            tx_get_task(tx, id)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteLedger;
    use jg_proto::*;

    fn setup() -> (tempfile::TempDir, SqliteLedger) {
        let d = tempfile::tempdir().unwrap();
        let l = SqliteLedger::open(d.path()).unwrap();
        (d, l)
    }

    fn agent(l: &SqliteLedger, id: &str, role: Role, status: &str) {
        l.register_agent(AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: status.into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }

    fn task(l: &SqliteLedger, id: &str, deps: &[&str]) {
        l.add_task(NewTask {
            id: Some(id.into()),
            title: format!("title {id}"),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![format!("src/{id}/**")],
            deps: deps.iter().map(|d| d.to_string()).collect(),
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    }

    /// A team with worker `w1` and reviewer `r1`; `w1` finished `t1` (no
    /// gate), so it awaits approval. `t2` depends on `t1`.
    fn awaiting() -> (tempfile::TempDir, SqliteLedger) {
        let (d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        task(&l, "t1", &[]);
        task(&l, "t2", &["t1"]);
        assert_eq!(l.next_task("w1").unwrap().unwrap().id, "t1");
        let (t, gate) = l.finish("t1", "w1").unwrap();
        assert!(gate.passed);
        assert_eq!(t.status, TaskStatus::Approval);
        (d, l)
    }

    #[test]
    fn without_a_reviewer_a_passed_gate_is_done() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "gone");
        task(&l, "t1", &[]);
        l.next_task("w1").unwrap();
        let (t, _) = l.finish("t1", "w1").unwrap();
        assert_eq!(t.status, TaskStatus::Done, "a gone reviewer does not count");
    }

    #[test]
    fn approval_holds_dependents_and_releases_leases() {
        let (_d, l) = awaiting();
        assert!(l.leases().unwrap().is_empty());
        assert!(l.current_task("w1").unwrap().is_none());
        assert!(
            l.ready_tasks().unwrap().is_empty(),
            "t2 waits until t1 is approved"
        );
        let kinds: Vec<String> = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert!(kinds.iter().any(|k| k == "task.approval"), "{kinds:?}");
        assert!(!kinds.iter().any(|k| k == "task.done"), "{kinds:?}");
    }

    #[test]
    fn approve_makes_it_done_and_frees_dependents() {
        let (_d, l) = awaiting();
        let t = l.review_next("r1").unwrap().unwrap();
        assert_eq!(t.id, "t1");
        assert_eq!(l.review_claims().unwrap().len(), 1);
        // Asking again returns the same claim.
        assert_eq!(l.review_next("r1").unwrap().unwrap().id, "t1");
        let t = l.review_approve("t1", "r1", Some("good")).unwrap();
        assert_eq!(t.status, TaskStatus::Done);
        assert_eq!(t.assignee.as_deref(), Some("w1"));
        assert!(l.review_claims().unwrap().is_empty());
        assert_eq!(l.ready_tasks().unwrap()[0].id, "t2");
        assert!(l.review_next("r1").unwrap().is_none());
    }

    #[test]
    fn reject_keeps_the_task_for_its_previous_assignee() {
        let (_d, l) = awaiting();
        agent(&l, "w2", Role::Worker, "idle");
        let t = l.review_reject("t1", "r1", "missing tests").unwrap();
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.assignee.as_deref(), Some("w1"));
        assert!(t.note.as_deref().unwrap().contains("missing tests"));
        assert!(l.next_task("w2").unwrap().is_none(), "kept for w1");
        let t = l.next_task("w1").unwrap().unwrap();
        assert_eq!((t.id.as_str(), t.status), ("t1", TaskStatus::Claimed));
    }

    #[test]
    fn a_rejected_task_is_free_once_its_assignee_is_gone() {
        let (_d, l) = awaiting();
        agent(&l, "w2", Role::Worker, "idle");
        l.review_reject("t1", "r1", "redo").unwrap();
        l.heartbeat("w1", Some("gone"), None).unwrap();
        assert_eq!(l.next_task("w2").unwrap().unwrap().id, "t1");
    }

    #[test]
    fn refusals() {
        let (_d, l) = awaiting();
        agent(&l, "r2", Role::Reviewer, "idle");
        // Only reviewers.
        assert!(matches!(l.review_next("w1"), Err(Error::Refused(_))));
        assert!(matches!(
            l.review_approve("t1", "w1", None),
            Err(Error::Refused(_))
        ));
        // Not awaiting approval.
        assert!(matches!(
            l.review_approve("t2", "r1", None),
            Err(Error::Refused(_))
        ));
        // A reason is required.
        assert!(matches!(
            l.review_reject("t1", "r1", "  "),
            Err(Error::Invalid(_))
        ));
        // Claimed by another reviewer.
        l.review_next("r2").unwrap();
        let e = l.review_approve("t1", "r1", None).unwrap_err();
        assert!(e.to_string().contains("being reviewed by r2"), "{e}");
        assert!(l.review_next("r1").unwrap().is_none());
        assert_eq!(
            l.get_task("t1").unwrap().status,
            TaskStatus::Approval,
            "refusals change nothing"
        );
    }

    fn focus(l: &SqliteLedger, id: &str, f: &str) {
        agent(l, id, Role::Reviewer, "idle");
        l.set_agent_model(
            id,
            &crate::AgentModel {
                focus: Some(f.into()),
                ..Default::default()
            },
        )
        .unwrap();
    }

    fn lanes_cfg(l: &SqliteLedger, required: &[&str], sec_paths: &[&str]) {
        let mut cfg = ReviewConfig {
            required: required.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        if !sec_paths.is_empty() {
            cfg.lanes.insert(
                "security".into(),
                ReviewLane {
                    paths: sec_paths.iter().map(|s| s.to_string()).collect(),
                    ..Default::default()
                },
            );
        }
        l.set_review_config(&cfg).unwrap();
    }

    /// `w1` finishes `id` after touching `touched`.
    fn finish(l: &SqliteLedger, id: &str, touched: &str) -> Task {
        task(l, id, &[]);
        assert_eq!(l.next_task("w1").unwrap().unwrap().id, id);
        l.record_base(id, touched, None).unwrap();
        l.finish(id, "w1").unwrap().0
    }

    fn two_lanes() -> (tempfile::TempDir, SqliteLedger) {
        let (d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        focus(&l, "s1", "security");
        lanes_cfg(&l, &["code", "security"], &[]);
        let t = finish(&l, "t1", "src/t1/a.rs");
        assert_eq!(t.status, TaskStatus::Approval);
        (d, l)
    }

    #[test]
    fn two_lanes_both_must_approve() {
        let (_d, l) = two_lanes();
        let lanes: Vec<String> = l
            .review_lanes("t1")
            .unwrap()
            .into_iter()
            .map(|x| x.lane)
            .collect();
        assert_eq!(lanes, ["code", "security"]);
        let (t, lane) = l.review_next_lane("s1").unwrap().unwrap();
        assert_eq!((t.id.as_str(), lane.as_str()), ("t1", "security"));
        let (_, lane) = l.review_next_lane("r1").unwrap().unwrap();
        assert_eq!(lane, "code");
        assert_eq!(l.review_claims().unwrap().len(), 2);
        // A reviewer acts only in its own lane.
        assert!(matches!(
            l.review_approve_lane("t1", "r1", Some("security"), None),
            Err(Error::Refused(_))
        ));
        let t = l.review_approve("t1", "s1", None).unwrap();
        assert_eq!(t.status, TaskStatus::Approval, "code is still open");
        let st = l.review_lanes("t1").unwrap();
        assert!(st[1].approved && st[1].reviewer.as_deref() == Some("s1"));
        assert!(!st[0].approved);
        assert!(l.review_next("s1").unwrap().is_none(), "security is done");
        let t = l.review_approve("t1", "r1", None).unwrap();
        assert_eq!(t.status, TaskStatus::Done);
        let done = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .rfind(|e| e.kind == "task.done")
            .unwrap();
        assert_eq!(done.data["lanes"]["security"], "s1");
        assert_eq!(done.data["lanes"]["code"], "r1");
        let approved: Vec<String> = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "review.approved")
            .map(|e| e.data["lane"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(approved, ["security", "code"]);
    }

    #[test]
    fn a_reject_in_one_lane_resets_the_others() {
        let (_d, l) = two_lanes();
        l.review_approve("t1", "s1", None).unwrap();
        let t = l.review_reject("t1", "r1", "no tests").unwrap();
        assert_eq!(t.status, TaskStatus::Queued);
        assert_eq!(t.assignee.as_deref(), Some("w1"));
        let ev = l
            .events_since(0)
            .unwrap()
            .into_iter()
            .rfind(|e| e.kind == "task.rejected")
            .unwrap();
        assert_eq!(ev.data["lane"], "code");
        // The next revision needs both lanes again.
        l.next_task("w1").unwrap().unwrap();
        let (t, _) = l.finish("t1", "w1").unwrap();
        assert_eq!(t.status, TaskStatus::Approval);
        assert!(l.review_lanes("t1").unwrap().iter().all(|x| !x.approved));
        assert_eq!(l.review_next_lane("s1").unwrap().unwrap().1, "security");
    }

    #[test]
    fn a_path_filtered_lane_skips_unrelated_tasks() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        focus(&l, "s1", "security");
        lanes_cfg(&l, &["code", "security"], &["crates/jg-hook/**"]);
        finish(&l, "t1", "src/t1/a.rs");
        let lanes: Vec<String> = l
            .review_lanes("t1")
            .unwrap()
            .into_iter()
            .map(|x| x.lane)
            .collect();
        assert_eq!(lanes, ["code"]);
        assert!(l.review_next("s1").unwrap().is_none());
        assert_eq!(
            l.review_approve("t1", "r1", None).unwrap().status,
            TaskStatus::Done
        );
        finish(&l, "t2", "crates/jg-hook/src/lib.rs");
        assert_eq!(l.review_lanes("t2").unwrap().len(), 2);
        assert_eq!(l.review_next("s1").unwrap().unwrap().id, "t2");
    }

    /// Lane `e2e` without configured paths filters by its default globs.
    #[test]
    fn the_e2e_lane_defaults_to_the_code_the_scenarios_drive() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        focus(&l, "e1", super::E2E_LANE);
        lanes_cfg(&l, &["e2e"], &[]);
        assert_eq!(finish(&l, "t1", "README.md").status, TaskStatus::Done);
        let t = finish(&l, "t2", "crates/jg-cli/src/relayout.rs");
        assert_eq!(t.status, TaskStatus::Approval);
        assert_eq!(l.review_next("e1").unwrap().unwrap().id, "t2");
        assert_eq!(
            l.review_approve("t2", "e1", Some("2 scenarios passed"))
                .unwrap()
                .status,
            TaskStatus::Done
        );
        assert_eq!(
            finish(&l, "t3", "candi/src/server/api.rs").status,
            TaskStatus::Approval
        );
        // Configured paths replace the default.
        let mut cfg = l.review_config().unwrap();
        cfg.lanes.insert(
            "e2e".into(),
            ReviewLane {
                paths: vec!["e2e/**".into()],
                ..Default::default()
            },
        );
        assert_eq!(super::lane_paths(&cfg, "e2e"), ["e2e/**".to_string()]);
        assert!(super::lane_paths(&ReviewConfig::default(), "e2e")
            .iter()
            .any(|g| crate::glob::matches(g, "crates/jg-cli/src/pane.rs")));
        assert!(super::lane_paths(&ReviewConfig::default(), "code").is_empty());
    }

    #[test]
    fn a_lane_without_a_live_reviewer_is_not_required() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        lanes_cfg(&l, &["code", "security"], &[]);
        finish(&l, "t1", "src/t1/a.rs");
        assert_eq!(l.review_lanes("t1").unwrap().len(), 1);
        assert_eq!(
            l.review_approve("t1", "r1", None).unwrap().status,
            TaskStatus::Done
        );
        // A security reviewer alone, no code reviewer: only security counts.
        l.heartbeat("r1", Some("gone"), None).unwrap();
        focus(&l, "s1", "security");
        finish(&l, "t2", "src/t2/a.rs");
        assert_eq!(
            l.review_approve("t2", "s1", None).unwrap().status,
            TaskStatus::Done
        );
    }

    #[test]
    fn settle_finishes_a_task_whose_open_lane_lost_its_reviewer() {
        let (_d, l) = two_lanes();
        l.review_approve("t1", "r1", None).unwrap();
        assert!(l.review_settle().unwrap().is_empty());
        l.heartbeat("s1", Some("gone"), None).unwrap();
        let done = l.review_settle().unwrap();
        assert_eq!(done[0].status, TaskStatus::Done);
    }

    #[test]
    fn task_reviews_override_the_team_rule() {
        let (_d, l) = setup();
        agent(&l, "w1", Role::Worker, "idle");
        agent(&l, "r1", Role::Reviewer, "idle");
        focus(&l, "s1", "security");
        l.add_task(NewTask {
            id: Some("t1".into()),
            title: "x".into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec!["src/**".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: Some(vec!["security".into()]),
        })
        .unwrap();
        l.next_task("w1").unwrap();
        l.finish("t1", "w1").unwrap();
        assert!(l.review_next("r1").unwrap().is_none(), "no code lane");
        assert_eq!(
            l.review_approve("t1", "s1", None).unwrap().status,
            TaskStatus::Done
        );
        assert_eq!(
            l.get_task("t1").unwrap().reviews,
            Some(vec!["security".into()])
        );
    }

    #[test]
    fn old_claims_migrate_to_the_code_lane() {
        let (d, l) = awaiting();
        drop(l);
        {
            let c = rusqlite::Connection::open(crate::db_path(d.path())).unwrap();
            c.execute_batch(
                "DROP TABLE review_lanes;
                 CREATE TABLE review_claims (task_id TEXT PRIMARY KEY, reviewer TEXT NOT NULL, since INTEGER NOT NULL);
                 INSERT INTO review_claims VALUES ('t1', 'r1', 5);",
            )
            .unwrap();
        }
        let l = SqliteLedger::open(d.path()).unwrap();
        let c = l.review_claims().unwrap();
        assert_eq!((c[0].lane.as_str(), c[0].reviewer.as_str()), ("code", "r1"));
        assert_eq!(
            l.review_approve("t1", "r1", None).unwrap().status,
            TaskStatus::Done
        );
    }
}
