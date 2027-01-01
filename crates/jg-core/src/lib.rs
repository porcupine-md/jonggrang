//! SQLite ledger: tasks, leases, changesets, agents, events. See docs/architecture.md.
use jg_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub mod gate;
pub mod glob;
pub mod memory;
#[doc(hidden)]
pub mod testexec;
pub mod wait;

// Feature modules: each adds `impl SqliteLedger` blocks and its own schema
// through `migrate`, so features do not have to share this file.
pub mod agents;
pub mod agentstate;
pub mod cancel;
pub mod delta;
pub mod fresh;
pub mod handoff;
pub mod leasereq;
pub mod leases_park;
pub mod peermsg;
pub mod peertask;
pub mod promptq;
pub mod review;
pub mod sessions;
pub mod stray;
pub mod task;
pub mod tasksize;
pub mod usage;

pub(crate) use agents::tx_agent_model;
pub use agents::{valid_profile_name, AgentModel};
pub use glob::{matches as glob_matches, normalize as normalize_path, overlap as globs_overlap};
pub use leases_park::{is_parked, Handed, PARKED as PARKED_HOLDER, PARTIAL_TRAILER};

/// `.jonggrang/state.db` under `root`. Shared with `jg_link::SqliteInbox`.
pub fn db_path(root: &Path) -> PathBuf {
    root.join(".jonggrang").join("state.db")
}

/// One connection per ledger. `Send + Sync` (the connection sits behind a mutex).
pub struct SqliteLedger {
    root: PathBuf,
    conn: Mutex<Connection>,
    /// FTS5 is available for the memory index.
    fts: bool,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    goal TEXT NOT NULL DEFAULT '',
    role TEXT NOT NULL,
    paths TEXT NOT NULL DEFAULT '[]',
    deps TEXT NOT NULL DEFAULT '[]',
    agent TEXT,
    graph TEXT,
    accept TEXT,
    preview TEXT,
    status TEXT NOT NULL,
    assignee TEXT,
    note TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    profile TEXT,
    reviews TEXT
);
CREATE INDEX IF NOT EXISTS tasks_status ON tasks(status);
CREATE TABLE IF NOT EXISTS leases (
    task_id TEXT NOT NULL,
    glob TEXT NOT NULL,
    holder TEXT NOT NULL,
    acquired_at INTEGER NOT NULL,
    PRIMARY KEY (task_id, glob)
);
CREATE TABLE IF NOT EXISTS bases (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id TEXT NOT NULL,
    path TEXT NOT NULL,
    base TEXT,
    UNIQUE (task_id, path)
);
CREATE TABLE IF NOT EXISTS agents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    aliases TEXT NOT NULL DEFAULT '[]',
    role TEXT NOT NULL,
    kind TEXT NOT NULL,
    pane_id TEXT,
    status TEXT NOT NULL,
    context_used REAL,
    last_seen INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    task_id TEXT,
    agent TEXT,
    data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS waits (
    task_id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    on_task TEXT,
    on_path TEXT,
    reason TEXT NOT NULL DEFAULT '',
    since INTEGER NOT NULL,
    on_status TEXT
);
CREATE TABLE IF NOT EXISTS mem_nodes (
    id TEXT PRIMARY KEY,
    node TEXT NOT NULL
);
"#;

/// Bring an older ledger up to the current schema (inside the schema
/// transaction). Agents from before ids existed (`agents.name` was the key)
/// get id = their old name, so stored assignees/holders/senders still match
/// and older `JG_AGENT` values still resolve.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('agents')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !cols.iter().any(|c| c == "id") {
        conn.execute_batch(
            "ALTER TABLE agents RENAME COLUMN name TO id;
             ALTER TABLE agents ADD COLUMN name TEXT NOT NULL DEFAULT '';
             ALTER TABLE agents ADD COLUMN aliases TEXT NOT NULL DEFAULT '[]';
             UPDATE agents SET name = id;",
        )?;
    }
    conn.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS agents_name ON agents(name);")?;
    let task_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('tasks')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !task_cols.iter().any(|c| c == "profile") {
        conn.execute_batch("ALTER TABLE tasks ADD COLUMN profile TEXT;")?;
    }
    if !task_cols.iter().any(|c| c == "reviews") {
        conn.execute_batch("ALTER TABLE tasks ADD COLUMN reviews TEXT;")?;
    }
    Ok(())
}

/// Full-text index of the memory nodes (derived, rebuilt from the files).
/// Optional: without FTS5 the search falls back to substring matching.
const FTS_SCHEMA: &str =
    "CREATE VIRTUAL TABLE IF NOT EXISTS mem_fts USING fts5(id UNINDEXED, title, body, about);";

/// `meta` key holding the signature of the indexed node-file listing.
const MEM_SIG: &str = "mem_sig";

const TASK_COLS: &str = "id, title, goal, role, paths, deps, agent, graph, accept, preview, \
                         status, assignee, note, created_at, updated_at, profile, reviews";

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) trait Ctx<T> {
    fn ctx(self, what: &str) -> Result<T>;
}
impl<T> Ctx<T> for std::result::Result<T, rusqlite::Error> {
    fn ctx(self, what: &str) -> Result<T> {
        self.map_err(|e| Error::Other(format!("ledger {what}: {e}")))
    }
}

pub(crate) fn to_json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

pub(crate) fn opt_json<T: serde::Serialize>(v: &Option<T>) -> Option<String> {
    v.as_ref().map(to_json)
}

pub(crate) fn conv_err(i: usize, e: impl std::fmt::Display) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        i,
        rusqlite::types::Type::Text,
        Box::<dyn std::error::Error + Send + Sync>::from(e.to_string()),
    )
}

pub(crate) fn from_json<T: serde::de::DeserializeOwned>(i: usize, s: &str) -> rusqlite::Result<T> {
    serde_json::from_str(s).map_err(|e| conv_err(i, e))
}

pub(crate) fn row_task(r: &Row) -> rusqlite::Result<Task> {
    let role: String = r.get(3)?;
    let status: String = r.get(10)?;
    let graph: Option<String> = r.get(7)?;
    let preview: Option<String> = r.get(9)?;
    let reviews: Option<String> = r.get(16)?;
    Ok(Task {
        id: r.get(0)?,
        title: r.get(1)?,
        goal: r.get(2)?,
        role: Role::parse(&role).ok_or_else(|| conv_err(3, format!("bad role {role}")))?,
        paths: from_json(4, &r.get::<_, String>(4)?)?,
        deps: from_json(5, &r.get::<_, String>(5)?)?,
        agent: r.get(6)?,
        profile: r.get(15)?,
        graph: graph.map(|g| from_json(7, &g)).transpose()?,
        accept: r.get(8)?,
        preview: preview.map(|p| from_json(9, &p)).transpose()?,
        reviews: reviews.map(|v| from_json(16, &v)).transpose()?,
        status: TaskStatus::parse(&status)
            .ok_or_else(|| conv_err(10, format!("bad status {status}")))?,
        assignee: r.get(11)?,
        note: r.get(12)?,
        created_at: r.get(13)?,
        updated_at: r.get(14)?,
    })
}

pub(crate) fn row_lease(r: &Row) -> rusqlite::Result<Lease> {
    Ok(Lease {
        task_id: r.get(0)?,
        glob: r.get(1)?,
        holder: r.get(2)?,
        acquired_at: r.get(3)?,
    })
}

const AGENT_COLS: &str = "id, name, aliases, role, kind, pane_id, status, context_used, last_seen";

pub(crate) fn row_agent(r: &Row) -> rusqlite::Result<AgentInfo> {
    let role: String = r.get(3)?;
    let aliases: String = r.get(2)?;
    Ok(AgentInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        aliases: serde_json::from_str(&aliases).map_err(|e| conv_err(2, e))?,
        role: Role::parse(&role).ok_or_else(|| conv_err(3, format!("bad role {role}")))?,
        kind: r.get(4)?,
        pane_id: r.get(5)?,
        status: r.get(6)?,
        context_used: r.get::<_, Option<f64>>(7)?.map(|v| v as f32),
        last_seen: r.get(8)?,
    })
}

// ───────────────────────── transaction helpers ─────────────────────────

pub(crate) fn tx_get_task(tx: &Transaction, id: &str) -> Result<Task> {
    tx.query_row(
        &format!("SELECT {TASK_COLS} FROM tasks WHERE id = ?1"),
        [id],
        row_task,
    )
    .optional()
    .ctx("get task")?
    .ok_or_else(|| Error::NotFound(format!("task {id}")))
}

pub(crate) fn tx_tasks(
    tx: &Transaction,
    where_: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Task>> {
    let mut st = tx
        .prepare(&format!(
            "SELECT {TASK_COLS} FROM tasks {where_} ORDER BY created_at, rowid"
        ))
        .ctx("list tasks")?;
    let rows = st.query_map(p, row_task).ctx("list tasks")?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ctx("list tasks")
}

pub(crate) fn tx_ready(tx: &Transaction) -> Result<Vec<Task>> {
    let queued = tx_tasks(tx, "WHERE status = 'queued'", &[])?;
    let mut out = Vec::new();
    for t in queued {
        let mut ok = true;
        for d in &t.deps {
            let st: Option<String> = tx
                .query_row("SELECT status FROM tasks WHERE id = ?1", [d], |r| r.get(0))
                .optional()
                .ctx("ready deps")?;
            if st.as_deref() != Some("done") {
                ok = false;
                break;
            }
        }
        if ok {
            out.push(t);
        }
    }
    Ok(out)
}

pub(crate) fn tx_current(tx: &Transaction, agent: &str) -> Result<Option<Task>> {
    Ok(tx_tasks(
        tx,
        "WHERE status IN ('claimed','running','waiting') AND assignee = ?1",
        &[&agent],
    )?
    .into_iter()
    .next())
}

pub(crate) fn tx_leases(
    tx: &Transaction,
    where_: &str,
    p: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Lease>> {
    let mut st = tx
        .prepare(&format!(
            "SELECT task_id, glob, holder, acquired_at FROM leases {where_} \
             ORDER BY acquired_at, rowid"
        ))
        .ctx("leases")?;
    let rows = st.query_map(p, row_lease).ctx("leases")?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ctx("leases")
}

pub(crate) fn tx_agents(tx: &Transaction) -> Result<Vec<AgentInfo>> {
    let mut st = tx
        .prepare(&format!("SELECT {AGENT_COLS} FROM agents ORDER BY name"))
        .ctx("list agents")?;
    let rows = st.query_map([], row_agent).ctx("list agents")?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .ctx("list agents")
}

/// The agent `who` names: by id, then current name, then alias.
pub(crate) fn tx_find_agent(tx: &Transaction, who: &str) -> Result<Option<AgentInfo>> {
    let all = tx_agents(tx)?;
    let pos = all
        .iter()
        .position(|a| a.id == who)
        .or_else(|| all.iter().position(|a| a.name == who))
        .or_else(|| all.iter().position(|a| a.aliases.iter().any(|x| x == who)));
    Ok(pos.map(|i| all.into_iter().nth(i).expect("position")))
}

/// The id `who` resolves to, else `who` unchanged (unregistered agents).
pub(crate) fn tx_canon(tx: &Transaction, who: &str) -> Result<String> {
    Ok(tx_find_agent(tx, who)?
        .map(|a| a.id)
        .unwrap_or_else(|| who.to_string()))
}

/// The current display name of `id` (or `id` itself when unknown).
pub(crate) fn tx_shown(tx: &Transaction, id: &str) -> String {
    tx_find_agent(tx, id)
        .ok()
        .flatten()
        .map(|a| a.name)
        .unwrap_or_else(|| id.to_string())
}

pub(crate) fn tx_get_agent(tx: &Transaction, name: &str) -> Result<AgentInfo> {
    tx_find_agent(tx, name)?.ok_or_else(|| Error::NotFound(format!("agent {name}")))
}

/// Refuse `name` unless it is valid and no agent other than `except` uses
/// it as id, name or alias.
pub(crate) fn tx_name_free(tx: &Transaction, name: &str, except: Option<&str>) -> Result<()> {
    if !valid_agent_name(name) {
        return Err(Error::Invalid(format!(
            "agent name {name:?}: use lowercase letters, digits and '-' (not a<digits>, at most 32)"
        )));
    }
    for a in tx_agents(tx)? {
        if Some(a.id.as_str()) == except {
            continue;
        }
        if a.id == name || a.name == name || a.aliases.iter().any(|x| x == name) {
            return Err(Error::Conflict(format!(
                "agent name {name} is taken by {} ({})",
                a.name, a.id
            )));
        }
    }
    Ok(())
}

/// A fresh `a<N>` id: one past the highest allocated so far.
pub(crate) fn tx_new_agent_id(tx: &Transaction) -> Result<String> {
    let n = tx_agents(tx)?
        .iter()
        .filter(|a| is_agent_id_shaped(&a.id))
        .filter_map(|a| a.id[1..].parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        .max(agents::tx_id_hwm(tx)?);
    Ok(format!("a{}", n + 1))
}

pub(crate) fn tx_emit(
    tx: &Transaction,
    kind: &str,
    task_id: Option<&str>,
    agent: Option<&str>,
    data: &serde_json::Value,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO events (at, kind, task_id, agent, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![now(), kind, task_id, agent, data.to_string()],
    )
    .ctx("emit")?;
    Ok(tx.last_insert_rowid())
}

pub(crate) fn tx_release(tx: &Transaction, task_id: &str) -> Result<usize> {
    tx.execute("DELETE FROM leases WHERE task_id = ?1", [task_id])
        .ctx("release leases")
}

pub(crate) fn tx_set(
    tx: &Transaction,
    id: &str,
    status: TaskStatus,
    assignee: Option<&str>,
    note: Option<&str>,
) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET status = ?2, assignee = ?3, note = ?4, updated_at = ?5 WHERE id = ?1",
        params![id, status.as_str(), assignee, note, now()],
    )
    .ctx("update task")?;
    if status != TaskStatus::Waiting {
        tx.execute("DELETE FROM waits WHERE task_id = ?1", [id])
            .ctx("clear wait")?;
    }
    Ok(())
}

pub(crate) fn row_wait(r: &Row) -> rusqlite::Result<Wait> {
    let st: Option<String> = r.get(6)?;
    Ok(Wait {
        task_id: r.get(0)?,
        agent: r.get(1)?,
        on_task: r.get(2)?,
        on_path: r.get(3)?,
        reason: r.get(4)?,
        since: r.get(5)?,
        on_status: st.as_deref().and_then(TaskStatus::parse),
    })
}

pub(crate) fn tx_waits(tx: &Transaction) -> Result<Vec<Wait>> {
    let mut st = tx
        .prepare(
            "SELECT task_id, agent, on_task, on_path, reason, since, on_status \
             FROM waits ORDER BY since, rowid",
        )
        .ctx("waits")?;
    let rows = st.query_map([], row_wait).ctx("waits")?;
    rows.collect::<rusqlite::Result<Vec<_>>>().ctx("waits")
}

/// Waiting -> running, clearing the wait; emits `task.resumed`.
pub(crate) fn tx_resume(tx: &Transaction, id: &str, why: &str) -> Result<Task> {
    let t = tx_get_task(tx, id)?;
    if t.status != TaskStatus::Waiting {
        return Err(Error::Refused(format!(
            "task {id} is {}, not waiting",
            t.status.as_str()
        )));
    }
    tx_set(
        tx,
        id,
        TaskStatus::Running,
        t.assignee.as_deref(),
        t.note.as_deref(),
    )?;
    tx_emit(
        tx,
        "task.resumed",
        Some(id),
        t.assignee.as_deref(),
        &json!({ "why": why }),
    )?;
    tx_get_task(tx, id)
}

/// First lease of another task that overlaps any of `globs`.
pub(crate) fn conflicting_lease(
    tx: &Transaction,
    task_id: &str,
    globs: &[String],
) -> Result<Option<Lease>> {
    let others = tx_leases(tx, "WHERE task_id <> ?1", &[&task_id])?;
    Ok(others
        .into_iter()
        .find(|l| globs.iter().any(|g| glob::overlap(g, &l.glob))))
}

/// Agent kinds a task may be routed to: the harness registry's available kinds.
pub const AGENT_KINDS: &[&str] = jg_hook::harness::KINDS;

/// `^[A-Za-z0-9][A-Za-z0-9_.-]*$`
pub fn valid_task_id(id: &str) -> bool {
    let mut cs = id.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && cs.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Field checks shared by `add_task` and `add_tasks`. Returns the normalised
/// lease globs.
pub fn validate_new_task(t: &NewTask) -> Result<Vec<String>> {
    let what = || match &t.id {
        Some(id) => format!("task {id} ({:?})", t.title),
        None => format!("task {:?}", t.title),
    };
    if t.title.trim().is_empty() {
        return Err(Error::Invalid("task title is empty".into()));
    }
    if let Some(id) = &t.id {
        if !valid_task_id(id) {
            return Err(Error::Invalid(format!(
                "task id {id:?} is invalid: use letters, digits, `_`, `.` or `-`, starting with a letter or digit"
            )));
        }
    }
    if let Some(a) = &t.agent {
        if !AGENT_KINDS.contains(&a.as_str()) {
            return Err(Error::Invalid(format!(
                "{}: agent {a:?} is not one of {}",
                what(),
                AGENT_KINDS.join(", ")
            )));
        }
    }
    if let Some(p) = &t.profile {
        if !agents::valid_profile_name(p) {
            return Err(Error::Invalid(format!(
                "{}: profile {p:?} is not a profile name (letters, digits, `-`, `_`)",
                what()
            )));
        }
    }
    for l in t.reviews.iter().flatten() {
        if !valid_lane(l) {
            return Err(Error::Invalid(format!(
                "{}: review lane {l:?} is not a lane name (lowercase letters, digits, `-`, `_`)",
                what()
            )));
        }
    }
    let paths: Vec<String> = t.paths.iter().map(|p| glob::normalize(p)).collect();
    for p in &paths {
        if p.starts_with('/') || p.split('/').any(|c| c == "..") {
            return Err(Error::Invalid(format!(
                "{}: path glob `{p}` must be relative to the project root (no leading `/`, no `..`)",
                what()
            )));
        }
        glob::validate(p)?;
    }
    for d in &t.deps {
        if !valid_task_id(d) {
            return Err(Error::Invalid(format!(
                "{}: invalid dependency id {d:?}",
                what()
            )));
        }
    }
    Ok(paths)
}

/// A cycle in a dependency graph (`edges[i]` = indices task i depends on),
/// as a path whose first and last element are equal.
fn find_cycle(edges: &[Vec<usize>]) -> Option<Vec<usize>> {
    // 0 = unvisited, 1 = on stack, 2 = done
    fn dfs(
        i: usize,
        e: &[Vec<usize>],
        st: &mut [u8],
        stack: &mut Vec<usize>,
    ) -> Option<Vec<usize>> {
        st[i] = 1;
        stack.push(i);
        for &j in &e[i] {
            if st[j] == 1 {
                let k = stack.iter().position(|&x| x == j).unwrap_or(0);
                let mut c = stack[k..].to_vec();
                c.push(j);
                return Some(c);
            }
            if st[j] == 0 {
                if let Some(c) = dfs(j, e, st, stack) {
                    return Some(c);
                }
            }
        }
        stack.pop();
        st[i] = 2;
        None
    }
    let mut st = vec![0u8; edges.len()];
    for i in 0..edges.len() {
        if st[i] == 0 {
            if let Some(c) = dfs(i, edges, &mut st, &mut Vec::new()) {
                return Some(c);
            }
        }
    }
    None
}

pub(crate) fn tx_exists(tx: &Transaction, id: &str) -> Result<bool> {
    tx.query_row("SELECT 1 FROM tasks WHERE id = ?1", [id], |_| Ok(()))
        .optional()
        .ctx("add task")
        .map(|o| o.is_some())
}

/// Next free `t<N>` id (advances the counter).
pub(crate) fn tx_next_id(tx: &Transaction) -> Result<String> {
    let mut n: i64 = tx
        .query_row("SELECT value FROM meta WHERE key = 'next_task'", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .ctx("add task")?
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    while tx_exists(tx, &format!("t{n}"))? {
        n += 1;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES ('next_task', ?1)",
        [(n + 1).to_string()],
    )
    .ctx("add task")?;
    Ok(format!("t{n}"))
}

pub(crate) fn tx_insert_task(
    tx: &Transaction,
    id: &str,
    t: &NewTask,
    paths: &[String],
) -> Result<Task> {
    tx_insert_task_by(tx, id, t, paths, None)
}

/// [`tx_insert_task`] whose `task.added` event names the agent `by`.
pub(crate) fn tx_insert_task_by(
    tx: &Transaction,
    id: &str,
    t: &NewTask,
    paths: &[String],
    by: Option<&str>,
) -> Result<Task> {
    let ts = now();
    tx.execute(
        &format!(
            "INSERT INTO tasks ({TASK_COLS}) VALUES \
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'queued', NULL, NULL, ?11, ?11, ?12, ?13)"
        ),
        params![
            id,
            t.title,
            t.goal,
            t.role.as_str(),
            to_json(&paths),
            to_json(&t.deps),
            t.agent,
            opt_json(&t.graph),
            t.accept,
            opt_json(&t.preview),
            ts,
            t.profile,
            opt_json(&t.reviews)
        ],
    )
    .ctx("add task")?;
    tx_emit(tx, "task.added", Some(id), by, &json!({ "title": t.title }))?;
    tx_get_task(tx, id)
}

impl SqliteLedger {
    /// Open (creating `.jonggrang/` and the schema if needed).
    pub fn open(root: &Path) -> Result<Self> {
        let dir = root.join(".jonggrang");
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::Other(format!("create {}: {e}", dir.display())))?;
        let conn = Connection::open(db_path(root)).ctx("open")?;
        conn.busy_timeout(Duration::from_secs(5))
            .ctx("busy_timeout")?;
        // On a brand-new db, concurrent openers can get SQLITE_BUSY from the
        // WAL switch / schema creation without the busy handler kicking in:
        // retry every 20ms for up to ~5s.
        let mut last = None;
        for _ in 0..250 {
            let r = conn
                .query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0))
                .and_then(|_| conn.execute_batch("PRAGMA synchronous = NORMAL;"))
                .and_then(|_| conn.execute_batch(&format!("BEGIN IMMEDIATE;{SCHEMA}")))
                .and_then(|_| migrate(&conn))
                .and_then(|_| agents::migrate(&conn))
                .and_then(|_| agentstate::migrate(&conn))
                .and_then(|_| review::migrate(&conn))
                .and_then(|_| handoff::migrate(&conn))
                .and_then(|_| leasereq::migrate(&conn))
                .and_then(|_| cancel::migrate(&conn))
                .and_then(|_| usage::migrate(&conn))
                .and_then(|_| sessions::migrate(&conn))
                .and_then(|_| peermsg::migrate(&conn))
                .and_then(|_| promptq::migrate(&conn))
                .and_then(|_| conn.execute_batch("COMMIT;"));
            match r {
                Ok(()) => {
                    last = None;
                    break;
                }
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    last = Some(e);
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        if let Some(e) = last {
            return Err(Error::Other(format!("ledger schema: {e}")));
        }
        let fts = conn.execute_batch(FTS_SCHEMA).is_ok();
        Ok(SqliteLedger {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
            fts,
        })
    }

    /// Store `value` under `key` in the `meta` table (replacing it).
    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![key, value],
            )
            .ctx("set meta")?;
            Ok(())
        })
    }

    /// The value stored under `key`, if any.
    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        self.read(|tx| {
            tx.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()
                .ctx("get meta")
        })
    }

    /// Remove `key` and return its value, atomically: of several processes
    /// taking the same key, exactly one gets `Some`.
    pub fn take_meta(&self, key: &str) -> Result<Option<String>> {
        self.write(|tx| {
            let v: Option<String> = tx
                .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()
                .ctx("take meta")?;
            if v.is_some() {
                tx.execute("DELETE FROM meta WHERE key = ?1", [key])
                    .ctx("take meta")?;
            }
            Ok(v)
        })
    }

    /// Compare-and-set `key`: store `new` only if the current value is `old`
    /// (None = absent). True when it was stored. Lets several boards share
    /// one cursor without doing the same work twice.
    pub fn cas_meta(&self, key: &str, old: Option<&str>, new: &str) -> Result<bool> {
        self.write(|tx| {
            let cur: Option<String> = tx
                .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()
                .ctx("cas meta")?;
            if cur.as_deref() != old {
                return Ok(false);
            }
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![key, new],
            )
            .ctx("cas meta")?;
            Ok(true)
        })
    }

    /// [`Ledger::resume`], storing `meta` (key, value) in the same
    /// transaction (the wake-up prompt still to deliver), so exactly the
    /// process that resumed the task owns its wake-up.
    pub fn resume_with(&self, id: &str, why: &str, meta: Option<(&str, &str)>) -> Result<Task> {
        self.write(|tx| {
            let t = tx_resume(tx, id, why)?;
            if let Some((k, v)) = meta {
                tx.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                    params![k, v],
                )
                .ctx("resume")?;
            }
            Ok(t)
        })
    }

    /// Ledger key prefix for an agent's home team tab (from `up` / `agent
    /// add`): where relayout and `agent show` put its pane.
    pub const HOME_TAB_META_PREFIX: &'static str = "agent.tab.";

    /// Record `id`'s home team tab.
    pub fn set_home_tab(&self, id: &str, tab: &str) -> Result<()> {
        self.set_meta(&format!("{}{id}", Self::HOME_TAB_META_PREFIX), tab)
    }

    /// `id`'s recorded home team tab, if any.
    pub fn home_tab(&self, id: &str) -> Result<Option<String>> {
        self.get_meta(&format!("{}{id}", Self::HOME_TAB_META_PREFIX))
    }

    /// Ledger key prefix for a pane parked on the background `hidden` tab.
    /// The value is the team tab the pane came from.
    pub const HIDDEN_META_PREFIX: &'static str = "agent.hidden.";

    /// Remember that `id`'s pane is hidden, and which team tab to restore it to.
    pub fn hide_agent(&self, id: &str, tab: &str) -> Result<()> {
        self.set_meta(&format!("{}{id}", Self::HIDDEN_META_PREFIX), tab)
    }

    /// The team tab a hidden agent's pane came from, if it is hidden.
    pub fn hidden_origin(&self, id: &str) -> Result<Option<String>> {
        self.get_meta(&format!("{}{id}", Self::HIDDEN_META_PREFIX))
    }

    /// Forget that `id` is hidden. Returns the tab it came from. Also drops
    /// its compact mark: an agent shown or stopped by hand (even if hidden
    /// again later) is no longer compact's to show.
    pub fn unhide_agent(&self, id: &str) -> Result<Option<String>> {
        let _ = self.take_meta(&format!("{}{id}", Self::COMPACT_HID_META_PREFIX))?;
        self.take_meta(&format!("{}{id}", Self::HIDDEN_META_PREFIX))
    }

    /// Ledger key prefix of an agent's candi workspace (`agent.ws.<id>`).
    pub const AGENT_WS_META_PREFIX: &'static str = "agent.ws.";

    /// Record the candi workspace `id`'s pane lives in. Each workspace
    /// holds one team; `up`, `agent add` and restart record it.
    pub fn set_agent_workspace(&self, id: &str, ws: &str) -> Result<()> {
        self.set_meta(&format!("{}{id}", Self::AGENT_WS_META_PREFIX), ws)
    }

    /// The candi workspace recorded for `id`, if any.
    pub fn agent_workspace(&self, id: &str) -> Result<Option<String>> {
        self.get_meta(&format!("{}{id}", Self::AGENT_WS_META_PREFIX))
    }

    /// Ledger key prefix marking an agent `jonggrang compact on` hid.
    pub const COMPACT_HID_META_PREFIX: &'static str = "compact.hid.";

    /// Mark `id` as hidden by compact mode (`compact off` shows it).
    pub fn mark_compact_hidden(&self, id: &str) -> Result<()> {
        self.set_meta(&format!("{}{id}", Self::COMPACT_HID_META_PREFIX), "1")
    }

    /// Agents still marked as hidden by compact mode, by key order.
    pub fn compact_hidden(&self) -> Result<Vec<String>> {
        Ok(self
            .meta_keys(Self::COMPACT_HID_META_PREFIX)?
            .into_iter()
            .filter_map(|k| {
                k.strip_prefix(Self::COMPACT_HID_META_PREFIX)
                    .map(str::to_string)
            })
            .collect())
    }

    /// Drop `id`'s compact mark. True when it had one.
    pub fn take_compact_hidden(&self, id: &str) -> Result<bool> {
        Ok(self
            .take_meta(&format!("{}{id}", Self::COMPACT_HID_META_PREFIX))?
            .is_some())
    }

    /// Hidden agents as `(id, origin tab)`, oldest key first.
    pub fn hidden_agents(&self) -> Result<Vec<(String, String)>> {
        let keys = self.meta_keys(Self::HIDDEN_META_PREFIX)?;
        let mut out = Vec::new();
        for k in keys {
            let Some(id) = k.strip_prefix(Self::HIDDEN_META_PREFIX) else {
                continue;
            };
            if let Some(tab) = self.get_meta(&k)? {
                out.push((id.to_string(), tab));
            }
        }
        Ok(out)
    }

    /// Keys in `meta` starting with `prefix`.
    pub fn meta_keys(&self, prefix: &str) -> Result<Vec<String>> {
        self.read(|tx| {
            let mut st = tx
                .prepare("SELECT key FROM meta WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key")
                .ctx("meta keys")?;
            let rows = st
                .query_map([prefix], |r| r.get::<_, String>(0))
                .ctx("meta keys")?;
            rows.collect::<rusqlite::Result<Vec<_>>>().ctx("meta keys")
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Run `f` in a BEGIN IMMEDIATE transaction; commit on Ok.
    pub(crate) fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut c = self.lock();
        let tx = c
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .ctx("begin")?;
        let before = delta::last_seq(&tx);
        let v = f(&tx)?;
        if let Some(after) = before {
            delta::attach(&tx, after);
        }
        tx.commit().ctx("commit")?;
        Ok(v)
    }

    /// Run `f` in a deferred (read) transaction.
    pub(crate) fn read<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut c = self.lock();
        let tx = c.transaction().ctx("begin")?;
        let v = f(&tx)?;
        tx.commit().ctx("commit")?;
        Ok(v)
    }

    /// Path relative to root: strips `./`, and the root prefix for absolute
    /// paths under root.
    pub(crate) fn rel(&self, path: &str) -> String {
        let p = Path::new(path);
        if p.is_absolute() {
            if let Ok(r) = p.strip_prefix(&self.root) {
                return glob::normalize(&r.to_string_lossy());
            }
            if let Ok(canon) = self.root.canonicalize() {
                if let Ok(r) = p.strip_prefix(&canon) {
                    return glob::normalize(&r.to_string_lossy());
                }
            }
        }
        glob::normalize(path)
    }
}

// ───────────────────────── project memory ─────────────────────────

impl SqliteLedger {
    /// The memory graph, from the index; the index is rebuilt first when the
    /// node files changed (see [`SqliteLedger::mem_sync`]).
    pub fn memory_graph(&self) -> Result<memory::Graph> {
        self.mem_sync()?;
        let nodes = self.read(|tx| {
            let mut st = tx
                .prepare("SELECT node FROM mem_nodes ORDER BY id")
                .ctx("memory")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0)).ctx("memory")?;
            let mut out = Vec::new();
            for r in rows {
                if let Ok(n) = serde_json::from_str::<MemNode>(&r.ctx("memory")?) {
                    out.push(n);
                }
            }
            Ok(out)
        })?;
        Ok(memory::Graph::new(nodes))
    }

    /// Rebuild the derived memory index when the listing of the node files
    /// (names, sizes, mtimes) differs from the indexed one, e.g. after a
    /// checkout, merge or a new node. Returns true when it rebuilt.
    pub fn mem_sync(&self) -> Result<bool> {
        let (sig, files) = memory::scan(&self.root);
        if self.get_meta(MEM_SIG)?.as_deref() == Some(sig.as_str()) {
            return Ok(false);
        }
        let (nodes, _bad) = memory::load_files(&files);
        let fts = self.fts;
        self.write(|tx| {
            tx.execute("DELETE FROM mem_nodes", [])
                .ctx("memory index")?;
            if fts {
                tx.execute("DELETE FROM mem_fts", []).ctx("memory index")?;
            }
            for n in &nodes {
                tx.execute(
                    "INSERT OR REPLACE INTO mem_nodes (id, node) VALUES (?1, ?2)",
                    params![n.id, to_json(n)],
                )
                .ctx("memory index")?;
                if fts {
                    tx.execute(
                        "INSERT INTO mem_fts (id, title, body, about) VALUES (?1, ?2, ?3, ?4)",
                        params![n.id, n.title, n.body, n.about.join(" ")],
                    )
                    .ctx("memory index")?;
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                params![MEM_SIG, sig],
            )
            .ctx("memory index")?;
            Ok(())
        })?;
        Ok(true)
    }

    /// Is the FTS5 index in use (else substring search)?
    pub fn mem_fts(&self) -> bool {
        self.fts
    }

    /// Ids of nodes matching a text query, best first: FTS5 (bm25, title
    /// weighted) when available, else substring matching.
    fn mem_text(&self, g: &memory::Graph, q: &str) -> Result<Vec<String>> {
        let toks = memory::tokens(q);
        if toks.is_empty() {
            return Ok(vec![]);
        }
        if self.fts {
            let m = toks
                .iter()
                .map(|t| format!("\"{t}\"*"))
                .collect::<Vec<_>>()
                .join(" OR ");
            let r = self.read(|tx| {
                let mut st = tx
                    .prepare(
                        "SELECT id FROM mem_fts WHERE mem_fts MATCH ?1 \
                         ORDER BY bm25(mem_fts, 0.0, 4.0, 1.0, 2.0), id DESC",
                    )
                    .ctx("memory search")?;
                let rows = st
                    .query_map([&m], |r| r.get::<_, String>(0))
                    .ctx("memory search")?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .ctx("memory search")
            });
            if let Ok(ids) = r {
                return Ok(ids);
            }
        }
        let all: Vec<&MemNode> = g.nodes.values().collect();
        Ok(memory::substring_rank(&all, &toks)
            .into_iter()
            .map(|n| n.id.clone())
            .collect())
    }
}

/// Where a [`TaskDiff`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffSource {
    /// The task's commit (`git show`): what task_done committed.
    Commit,
    /// The working tree: touched paths against their recorded base.
    Worktree,
}

impl DiffSource {
    pub fn as_str(self) -> &'static str {
        match self {
            DiffSource::Commit => "commit",
            DiffSource::Worktree => "worktree",
        }
    }
}

/// A task's change, as `jonggrang diff` and the board show it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TaskDiff {
    pub source: DiffSource,
    /// The commit shown (source `commit`).
    pub commit: Option<String>,
    /// Paths changed under the task's leases that no hook recorded as
    /// touched (source `worktree`): task_done would commit them too.
    pub untouched: Vec<String>,
    pub text: String,
}

/// The change of a task.
///
/// A task with a commit (in `approval` or `done`, its note is the sha) shows
/// that commit's diff: the commit is the source of truth, and it includes
/// paths task_done committed without a hook recording them as touched.
/// Project memory nodes come last.
///
/// Otherwise: the unified diff of every path the task touched, base ->
/// current file, then the worktree diff (against HEAD) of paths under the
/// task's own leases that changed but are not touched, each after an
/// `untouched under lease: <path>` line. A new file (base "absent") has a
/// `--- /dev/null` header, a deleted one `+++ /dev/null`; a new or deleted
/// *empty* file has no hunk, so it gets a `new file <path> (empty)` /
/// `deleted file <path> (empty)` line instead.
pub fn task_diff(ledger: &dyn Ledger, task_id: &str) -> Result<TaskDiff> {
    let task = ledger.get_task(task_id)?;
    let root = ledger.root();
    if matches!(task.status, TaskStatus::Approval | TaskStatus::Done) {
        if let Some(sha) = task.note.as_deref().map(str::trim) {
            if let Some(text) = gate::commit_diff(root, sha) {
                return Ok(TaskDiff {
                    source: DiffSource::Commit,
                    commit: Some(sha.to_string()),
                    untouched: vec![],
                    text,
                });
            }
        }
    }
    let read = |p: &str| -> Result<Option<String>> {
        match std::fs::read(root.join(p)) {
            Ok(b) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Other(format!("read {p}: {e}"))),
        }
    };
    let mut out = String::new();
    let touched = ledger.touched(task_id)?;
    for t in &touched {
        push_file_diff(
            &mut out,
            &t.path,
            t.base.as_deref(),
            read(&t.path)?.as_deref(),
        );
    }
    let globs: Vec<String> = ledger
        .leases()?
        .into_iter()
        .filter(|l| l.task_id == task_id)
        .map(|l| l.glob)
        .collect();
    let mut untouched = Vec::new();
    if !globs.is_empty() {
        for p in gate::changed_paths(root) {
            if touched.iter().any(|t| t.path == p) || !globs.iter().any(|g| glob::matches(g, &p)) {
                continue;
            }
            let base = gate::head_blob(root, &p).map(|b| String::from_utf8_lossy(&b).into_owned());
            let cur = read(&p)?;
            if base == cur {
                continue;
            }
            out.push_str(&format!("untouched under lease: {p}\n"));
            push_file_diff(&mut out, &p, base.as_deref(), cur.as_deref());
            untouched.push(p);
        }
    }
    Ok(TaskDiff {
        source: DiffSource::Worktree,
        commit: None,
        untouched,
        text: out,
    })
}

/// Append the unified diff of one file, `base` -> `cur` (None: absent).
fn push_file_diff(out: &mut String, path: &str, base: Option<&str>, cur: Option<&str>) {
    let (old_name, new_name) = match (base, cur) {
        (None, None) => return,
        (Some(b), Some(c)) if b == c => return,
        (None, Some("")) => {
            out.push_str(&format!("new file {path} (empty)\n"));
            return;
        }
        (Some(""), None) => {
            out.push_str(&format!("deleted file {path} (empty)\n"));
            return;
        }
        (None, Some(_)) => ("/dev/null".to_string(), format!("b/{path}")),
        (Some(_), None) => (format!("a/{path}"), "/dev/null".to_string()),
        (Some(_), Some(_)) => (format!("a/{path}"), format!("b/{path}")),
    };
    let diff = similar::TextDiff::from_lines(base.unwrap_or(""), cur.unwrap_or(""));
    let text = diff
        .unified_diff()
        .context_radius(3)
        .header(&old_name, &new_name)
        .to_string();
    out.push_str(&text);
    if !out.ends_with('\n') {
        out.push('\n');
    }
}

/// Parse a plan file: a YAML list of NewTask, or `{ tasks: [...] }`.
pub fn parse_plan(yaml: &str) -> Result<Vec<NewTask>> {
    let v: serde_yaml::Value =
        serde_yaml::from_str(yaml).map_err(|e| Error::Invalid(format!("plan is not YAML: {e}")))?;
    let list = match v {
        serde_yaml::Value::Sequence(s) => s,
        serde_yaml::Value::Mapping(mut m) => match m.remove("tasks") {
            Some(serde_yaml::Value::Sequence(s)) => s,
            Some(_) => return Err(Error::Invalid("plan: `tasks` must be a list".into())),
            None => {
                return Err(Error::Invalid(
                    "plan: expected a list of tasks or a map with `tasks:`".into(),
                ))
            }
        },
        _ => {
            return Err(Error::Invalid(
                "plan: expected a list of tasks or a map with `tasks:`".into(),
            ))
        }
    };
    let tasks = list
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let title = item
                .get("title")
                .and_then(|t| t.as_str())
                .map(|t| format!(" ({t:?})"))
                .unwrap_or_default();
            serde_yaml::from_value::<NewTask>(item)
                .map_err(|e| Error::Invalid(format!("plan task #{}{title}: {e}", i + 1)))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut seen = std::collections::HashSet::new();
    for t in &tasks {
        if let Some(id) = &t.id {
            if !seen.insert(id.as_str()) {
                return Err(Error::Invalid(format!(
                    "plan: task id {id} appears more than once"
                )));
            }
        }
    }
    Ok(tasks)
}

impl Ledger for SqliteLedger {
    fn root(&self) -> &Path {
        &self.root
    }

    fn add_task(&self, t: NewTask) -> Result<Task> {
        self.add_task_by(t, None)
    }

    fn add_task_by(&self, t: NewTask, by: Option<&str>) -> Result<Task> {
        let paths = validate_new_task(&t)?;
        self.write(|tx| {
            let id = match &t.id {
                Some(id) => {
                    if tx_exists(tx, id)? {
                        return Err(Error::Conflict(format!("task {id} already exists")));
                    }
                    id.clone()
                }
                None => tx_next_id(tx)?,
            };
            for d in &t.deps {
                if d == &id {
                    return Err(Error::Invalid(format!("task {id} depends on itself")));
                }
                if !tx_exists(tx, d)? {
                    return Err(Error::Invalid(format!("dependency {d} does not exist")));
                }
            }
            tx_insert_task_by(tx, &id, &t, &paths, by)
        })
    }

    fn add_tasks(&self, ts: Vec<NewTask>) -> Result<Vec<Task>> {
        let mut paths = Vec::with_capacity(ts.len());
        for t in &ts {
            paths.push(validate_new_task(t)?);
        }
        self.write(|tx| {
            // Ids first (explicit, then generated), so deps may point forward.
            let mut ids: Vec<String> = Vec::with_capacity(ts.len());
            let mut seen = std::collections::HashSet::new();
            for t in &ts {
                if let Some(id) = &t.id {
                    if !seen.insert(id.clone()) {
                        return Err(Error::Invalid(format!(
                            "task id {id} appears more than once in the plan"
                        )));
                    }
                    if tx_exists(tx, id)? {
                        return Err(Error::Conflict(format!("task {id} already exists")));
                    }
                }
            }
            for t in &ts {
                let id = match &t.id {
                    Some(id) => id.clone(),
                    None => loop {
                        let id = tx_next_id(tx)?;
                        if !seen.contains(&id) {
                            seen.insert(id.clone());
                            break id;
                        }
                    },
                };
                ids.push(id);
            }
            let plan: std::collections::HashMap<&str, usize> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            for (t, id) in ts.iter().zip(&ids) {
                for d in &t.deps {
                    if d == id {
                        return Err(Error::Invalid(format!("task {id} depends on itself")));
                    }
                    if !plan.contains_key(d.as_str()) && !tx_exists(tx, d)? {
                        return Err(Error::Invalid(format!(
                            "task {id}: dependency {d} is neither in the plan nor on the board"
                        )));
                    }
                }
            }
            // Board tasks cannot depend on new ones, so a cycle lies within the plan.
            let edges: Vec<Vec<usize>> = ts
                .iter()
                .map(|t| {
                    t.deps
                        .iter()
                        .filter_map(|d| plan.get(d.as_str()).copied())
                        .collect()
                })
                .collect();
            if let Some(cycle) = find_cycle(&edges) {
                let names: Vec<&str> = cycle.iter().map(|&i| ids[i].as_str()).collect();
                return Err(Error::Invalid(format!(
                    "dependency cycle: {}",
                    names.join(" -> ")
                )));
            }
            let mut out = Vec::with_capacity(ts.len());
            for ((t, id), p) in ts.iter().zip(&ids).zip(&paths) {
                out.push(tx_insert_task(tx, id, t, p)?);
            }
            Ok(out)
        })
    }

    fn get_task(&self, id: &str) -> Result<Task> {
        self.read(|tx| tx_get_task(tx, id))
    }

    fn list_tasks(&self, status: Option<TaskStatus>) -> Result<Vec<Task>> {
        self.read(|tx| match status {
            Some(s) => tx_tasks(tx, "WHERE status = ?1", &[&s.as_str()]),
            None => tx_tasks(tx, "", &[]),
        })
    }

    fn ready_tasks(&self) -> Result<Vec<Task>> {
        self.read(tx_ready)
    }

    fn current_task(&self, agent: &str) -> Result<Option<Task>> {
        self.read(|tx| tx_current(tx, &tx_canon(tx, agent)?))
    }

    fn next_task(&self, agent: &str) -> Result<Option<Task>> {
        // Parked files back at HEAD no longer hold anything.
        self.prune_parked()?;
        // What is changed before the claim is not the task's (stray.rs).
        let dirty = stray::snapshot(&self.root);
        self.write(|tx| {
            let info = tx_get_agent(tx, agent)?;
            let agent = info.id.as_str();
            if let Some(cur) = tx_current(tx, agent)? {
                return Err(Error::Refused(format!(
                    "{} already has task {} ({}); finish it first",
                    info.name,
                    cur.id,
                    cur.status.as_str()
                )));
            }
            // Handed off, or context at the limit: a fresh session claims next.
            if let Some(why) = fresh::tx_refusal(tx, &info)? {
                return Err(Error::Refused(format!(
                    "restart first: {why}. {name} may not claim a task until it is restarted \
                     with a fresh session. End your turn now: the board restarts you (or the \
                     lead runs `jonggrang agent restart {name}`).",
                    name = info.name
                )));
            }
            let leases = tx_leases(tx, "", &[])?;
            let profile = tx_agent_model(tx, agent)?.and_then(|m| m.profile);
            // A rejected review stays with its previous assignee.
            let mut ready = Vec::new();
            for t in tx_ready(tx)? {
                // A handed-off task goes to another free agent first.
                if !review::reserved_for_other(tx, &t, agent)? && !fresh::tx_avoid(tx, &t, &info)? {
                    ready.push(t);
                }
            }
            // A handoff (and a rejected review) reserved via assignee is offered first.
            ready.sort_by_key(|t| t.assignee.as_deref() != Some(agent));
            let pick = ready.into_iter().find(|t| {
                t.role == info.role
                    && t.agent.as_deref().is_none_or(|k| k == info.kind)
                    && t.profile.as_deref().is_none_or(|p| profile.as_deref() == Some(p))
                    // Own lease rows do not block: a handoff keeps them with the task.
                    && !handoff::claim_blocked(&t.id, &t.paths, &leases)
            });
            let Some(t) = pick else { return Ok(None) };
            fresh::tx_claimed(tx, &t.id)?;
            // Keep the queued note (handoff note, review rejection) for task_next.
            tx_set(
                tx,
                &t.id,
                TaskStatus::Claimed,
                Some(agent),
                t.note.as_deref(),
            )?;
            // Claimed again: its parked files are under its own globs now.
            let unparked = leases_park::tx_unpark(tx, &t.id)?;
            if !unparked.is_empty() {
                tx_emit(
                    tx,
                    "lease.unparked",
                    Some(&t.id),
                    Some(agent),
                    &json!({ "paths": unparked, "why": "claimed" }),
                )?;
            }
            handoff::tx_rebind_leases(tx, &t.id, &t.paths, agent)?;
            stray::tx_store(tx, &t.id, &dirty)?;
            tx_emit(
                tx,
                "task.claimed",
                Some(&t.id),
                Some(agent),
                &json!({ "paths": t.paths }),
            )?;
            tx_get_task(tx, &t.id).map(Some)
        })
    }

    fn mark_running(&self, id: &str) -> Result<Task> {
        self.write(|tx| {
            let t = tx_get_task(tx, id)?;
            match t.status {
                TaskStatus::Running => Ok(t),
                // The agent carried on by itself (edited a file).
                TaskStatus::Waiting => tx_resume(tx, id, "the agent continued on its own"),
                TaskStatus::Claimed => {
                    tx_set(
                        tx,
                        id,
                        TaskStatus::Running,
                        t.assignee.as_deref(),
                        t.note.as_deref(),
                    )?;
                    tx_emit(
                        tx,
                        "task.running",
                        Some(id),
                        t.assignee.as_deref(),
                        &json!({}),
                    )?;
                    tx_get_task(tx, id)
                }
                s => Err(Error::Refused(format!(
                    "task {id} is {}, not claimed/waiting",
                    s.as_str()
                ))),
            }
        })
    }

    fn set_status(&self, id: &str, status: TaskStatus, note: Option<&str>) -> Result<Task> {
        if status == TaskStatus::Waiting {
            return Err(Error::Refused(format!(
                "task {id}: use task_wait to make a task wait"
            )));
        }
        self.write(|tx| {
            let t = tx_get_task(tx, id)?;
            if status.is_active() && !t.status.is_active() {
                return Err(Error::Refused(format!(
                    "task {id} is {}: only next_task can claim it",
                    t.status.as_str()
                )));
            }
            if !status.is_active() {
                tx_release(tx, id)?;
                // Review / blocked keep a parked lease on uncommitted work.
                if matches!(status, TaskStatus::Review | TaskStatus::Blocked) {
                    leases_park::tx_park(tx, &self.root, id, t.assignee.as_deref())?;
                }
            }
            let assignee = if status == TaskStatus::Queued {
                None
            } else {
                t.assignee.as_deref()
            };
            tx_set(tx, id, status, assignee, note)?;
            tx_emit(
                tx,
                &format!("task.{}", status.as_str()),
                Some(id),
                t.assignee.as_deref(),
                &json!({ "from": t.status.as_str(), "note": note }),
            )?;
            tx_get_task(tx, id)
        })
    }

    fn finish(&self, id: &str, agent: &str) -> Result<(Task, GateResult)> {
        self.finish_with(id, agent, &CommitFields::default())
    }

    fn finish_with(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
    ) -> Result<(Task, GateResult)> {
        self.finish_opts(id, agent, commit, None)
    }

    fn stray_paths(&self, task_id: &str) -> Result<Vec<String>> {
        self.stray(task_id)
    }

    fn finish_opts(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
        allow_stray: Option<&str>,
    ) -> Result<(Task, GateResult)> {
        let agent_id = self.read(|tx| tx_canon(tx, agent))?;
        let agent = agent_id.as_str();
        // Phase 1: validate (short transaction; the gate runs outside it).
        let task = self.read(|tx| {
            let t = tx_get_task(tx, id)?;
            if !t.status.is_active() {
                return Err(Error::Refused(format!(
                    "task {id} is {}, not claimed/running",
                    t.status.as_str()
                )));
            }
            if t.assignee.as_deref() != Some(agent) {
                return Err(Error::Refused(format!(
                    "task {id} is assigned to {}, not {}",
                    t.assignee
                        .as_deref()
                        .map(|a| tx_shown(tx, a))
                        .unwrap_or_else(|| "nobody".into()),
                    tx_shown(tx, agent)
                )));
            }
            Ok(t)
        })?;
        // Files changed outside every lease would be left out of the commit.
        self.check_stray(id, agent, allow_stray)?;

        // Phase 2: gate.
        // A shared-tree failure runs again in an isolated tree (gate/isolate.rs).
        let _ = gate::output::take(); // a note of an earlier call on this thread
        let mut gate = match task.accept.as_deref().filter(|a| !a.trim().is_empty()) {
            Some(cmd) => {
                let shared = gate::run_task_gate(
                    &self.root,
                    &self.root,
                    id,
                    "shared",
                    cmd,
                    gate::GATE_TIMEOUT,
                    &[],
                )?;
                self.gate_rerun_isolated(id, agent, cmd, shared, gate::GATE_TIMEOUT)?
            }
            None => GateResult {
                passed: true,
                ..Default::default()
            },
        };

        // Phase 3: commit touched paths.
        let mut note: Option<String> = None;
        if gate.passed && gate::is_work_tree(&self.root) {
            // Pending memory of cancelled tasks that this task replaces or
            // whose paths it shares becomes touched, so it is committed here.
            if let Err(e) = self.adopt_pending_memory(id) {
                let _ = self.emit(
                    "memory.adopt_failed",
                    Some(id),
                    Some(agent),
                    json!({ "error": e.to_string() }),
                );
            }
            let mut paths: Vec<String> = self.touched(id)?.into_iter().map(|t| t.path).collect();
            // Safety net for changes no hook recorded as touched: a deleted
            // file (Edit/Write never touch one), or a write by a Bash command
            // whose post hook never ran. Leases are exclusive, so every change
            // under this task's own leases is this task's and goes into its
            // commit. The extras are reported as `task.commit_extra`.
            let globs: Vec<String> = self
                .read(|tx| tx_leases(tx, "WHERE task_id = ?1", &[&id]))?
                .into_iter()
                .map(|l| l.glob)
                .collect();
            let changed = gate::changed_paths(&self.root);
            let mut extra: Vec<String> = Vec::new();
            if !globs.is_empty() {
                for p in &changed {
                    if !paths.contains(p) && globs.iter().any(|g| glob::matches(g, p)) {
                        extra.push(p.clone());
                    }
                }
            }
            paths.extend(extra.iter().cloned());
            // The touched list outlives a review round: a retried task still
            // lists files it touched before, which another task may lease and
            // edit now. Never commit those: they belong to their holder's
            // change. Touched files that are back at HEAD have nothing to
            // commit either.
            let foreign = self.read(|tx| tx_leases(tx, "WHERE task_id != ?1", &[&id]))?;
            let unchanged: Vec<String> = paths
                .iter()
                .filter(|p| !changed.contains(p))
                .cloned()
                .collect();
            let at_head = gate::tracked_paths(&self.root, &unchanged);
            let mut left_out = Vec::new();
            paths.retain(|p| {
                if let Some(l) = foreign.iter().find(|l| glob::matches(&l.glob, p)) {
                    left_out.push(format!("{p} (leased by task {})", l.task_id));
                    return false;
                }
                !at_head.contains(p)
            });
            if !left_out.is_empty() {
                let _ = self.emit(
                    "task.commit_left_out",
                    Some(id),
                    Some(agent),
                    json!({ "paths": left_out }),
                );
            }
            gate.left_out = left_out;
            if !paths.is_empty() {
                // The trailer names the agent by its current name.
                let mut shown = task.clone();
                if let Some(a) = &task.assignee {
                    shown.assignee = Some(self.get_agent(a).map(|x| x.name).unwrap_or(a.clone()));
                }
                let msg = task_commit_message_with(&shown, commit);
                let merging = gate::merge_in_progress(&self.root);
                let committed = if merging {
                    // A merge cannot take a pathspec: commit the index with
                    // its merge parents, own paths and project memory only.
                    let own = |p: &str| {
                        p.starts_with(".jonggrang/memory/")
                            || globs.iter().any(|g| glob::matches(g, p))
                    };
                    gate::commit_merge(&self.root, &paths, &own, &msg)
                } else {
                    gate::commit_paths(&self.root, &paths, &msg)
                };
                note = committed.map_err(|e| {
                    let _ = self.emit(
                        "task.commit_failed",
                        Some(id),
                        Some(agent),
                        json!({ "error": e.to_string() }),
                    );
                    let left = if merging {
                        "the merge and its staged files are left as they were"
                    } else {
                        "nothing was left staged"
                    };
                    Error::Other(format!(
                        "task {id}: gate passed but the commit failed; {left} \
                         and the task is still {} with its leases. Run `task done` again. ({e})",
                        task.status.as_str()
                    ))
                })?;
                if note.is_some() && !extra.is_empty() {
                    let _ = self.emit(
                        "task.commit_extra",
                        Some(id),
                        Some(agent),
                        json!({ "commit": note, "paths": extra }),
                    );
                }
            }
        }

        // Phase 4: record the outcome (with the deciding run's output tail,
        // for the operator's gate_log when the log file is not there).
        let kept = gate::output::take().and_then(|o| serde_json::to_string(&o).ok());
        let t = self.write(|tx| {
            let t = tx_get_task(tx, id)?;
            if !t.status.is_active() || t.assignee.as_deref() != Some(agent) {
                return Err(Error::Conflict(format!(
                    "task {id} changed while its gate ran (now {})",
                    t.status.as_str()
                )));
            }
            tx_release(tx, id)?;
            if let Some(v) = &kept {
                tx.execute(
                    "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
                    rusqlite::params![gate::output::key(id), v],
                )
                .ctx("gate output")?;
            }
            if gate.passed {
                tx.execute("DELETE FROM meta WHERE key = ?1", [stray::snapshot_key(id)])
                    .ctx("snapshot")?;
                // `approval` instead of `done` while the team has a reviewer.
                let st = review::passed_status(tx, id)?;
                tx_set(tx, id, st, Some(agent), note.as_deref())?;
                tx_emit(
                    tx,
                    &format!("task.{}", st.as_str()),
                    Some(id),
                    Some(agent),
                    &json!({ "commit": note, "gate_run": gate::decided_by(&gate) }),
                )?;
            } else {
                leases_park::tx_park(tx, &self.root, id, Some(agent))?;
                tx_set(tx, id, TaskStatus::Review, Some(agent), Some(&gate.output))?;
                tx_emit(
                    tx,
                    "task.review",
                    Some(id),
                    Some(agent),
                    &json!({ "gate": "failed", "gate_run": gate::decided_by(&gate) }),
                )?;
            }
            tx_get_task(tx, id)
        })?;
        Ok((t, gate))
    }

    fn retry(&self, id: &str) -> Result<Task> {
        self.write(|tx| {
            let t = tx_get_task(tx, id)?;
            if !matches!(t.status, TaskStatus::Review | TaskStatus::Blocked) {
                return Err(Error::Refused(format!(
                    "task {id} is {}: only review/blocked tasks can be retried",
                    t.status.as_str()
                )));
            }
            // Parked rows stay until the task is claimed again.
            leases_park::tx_release_unparked(tx, id)?;
            tx_set(tx, id, TaskStatus::Queued, None, t.note.as_deref())?;
            tx_emit(
                tx,
                "task.queued",
                Some(id),
                None,
                &json!({ "from": t.status.as_str(), "retry": true }),
            )?;
            tx_get_task(tx, id)
        })
    }

    fn review_claims(&self) -> Result<Vec<ReviewClaim>> {
        self.review_claims_tx()
    }

    fn review_next(&self, reviewer: &str) -> Result<Option<Task>> {
        Ok(self.review_next_tx(reviewer)?.map(|(t, _)| t))
    }

    fn review_next_lane(&self, reviewer: &str) -> Result<Option<(Task, String)>> {
        self.review_next_tx(reviewer)
    }

    fn review_approve(&self, id: &str, reviewer: &str, note: Option<&str>) -> Result<Task> {
        self.review_approve_tx(id, reviewer, None, note)
    }

    fn review_approve_lane(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        note: Option<&str>,
    ) -> Result<Task> {
        self.review_approve_tx(id, reviewer, lane, note)
    }

    fn review_reject(&self, id: &str, reviewer: &str, reason: &str) -> Result<Task> {
        self.review_reject_tx(id, reviewer, None, reason)
    }

    fn review_reject_lane(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        reason: &str,
    ) -> Result<Task> {
        self.review_reject_tx(id, reviewer, lane, reason)
    }

    fn review_lanes(&self, id: &str) -> Result<Vec<LaneState>> {
        self.review_lanes_tx(id)
    }

    fn lead_approve(&self, id: &str, by: &str, note: Option<&str>) -> Result<Task> {
        self.operator_approve(id, by, note)
    }

    fn lead_reject(&self, id: &str, by: &str, reason: &str) -> Result<Task> {
        self.operator_reject(id, by, reason)
    }

    fn wait_task(
        &self,
        agent: &str,
        on: Option<&str>,
        path: Option<&str>,
        reason: &str,
    ) -> Result<WaitResult> {
        let agent_id = self.read(|tx| tx_canon(tx, agent))?;
        let agent = agent_id.as_str();
        let on = on.map(str::trim).filter(|s| !s.is_empty());
        let path = path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| self.rel(p));
        if on.is_none() && path.is_none() {
            return Err(Error::Invalid(
                "task_wait needs `on` (a task id) and/or `path` (a path or glob)".into(),
            ));
        }
        if let Some(p) = &path {
            if p.starts_with('/') || p.split('/').any(|c| c == "..") {
                return Err(Error::Invalid(format!(
                    "path `{p}` must be inside the project (relative to its root)"
                )));
            }
            glob::validate(p)?;
        }
        // `id@peer`: a proxy of a task delegated to a peer (peertask.rs).
        let proxy = match on.filter(|o| peertask::split_proxy(o).is_some()) {
            Some(o) => Some(
                self.peer_task_get(o)?
                    .ok_or_else(|| Error::Invalid(format!("there is no peer task {o}")))?
                    .as_task(),
            ),
            None => None,
        };
        self.write(|tx| {
            let Some(cur) = tx_current(tx, agent)? else {
                return Err(Error::Refused(format!(
                    "{} has no current task: only the assignee of an active task may wait",
                    tx_shown(tx, agent)
                )));
            };
            let mut ready: Vec<String> = Vec::new();
            let mut on_task: Option<Task> = None;
            if let Some(on) = on {
                if on == cur.id {
                    return Err(Error::Refused(format!(
                        "{on} is your own task: you cannot wait on it"
                    )));
                }
                let t = match &proxy {
                    Some(p) => p.clone(),
                    None => tx_get_task(tx, on)
                        .map_err(|_| Error::Invalid(format!("there is no task {on}")))?,
                };
                match t.status {
                    TaskStatus::Done => ready.push(match t.note.as_deref() {
                        Some(c) if !c.trim().is_empty() => {
                            format!("{on} is already done (commit {c})")
                        }
                        _ => format!("{on} is already done"),
                    }),
                    TaskStatus::Blocked | TaskStatus::Review | TaskStatus::Cancelled => {
                        return Err(Error::Refused(format!(
                            "{on} is {}{}: waiting on it would not end. Ask the lead (link_send), \
                             work around it, or task_block with a reason",
                            t.status.as_str(),
                            t.note
                                .as_deref()
                                .and_then(|n| n.trim().lines().last())
                                .map(|n| format!(" ({n})"))
                                .unwrap_or_default()
                        )))
                    }
                    _ => on_task = Some(t),
                }
            }
            let leases = tx_leases(tx, "", &[])?;
            let mut on_path: Option<String> = None;
            if let Some(p) = &path {
                let holders = wait::path_holders(&cur.id, p, &leases);
                if holders.is_empty() {
                    ready.push(format!("`{p}` is free now (no other task leases it)"));
                } else {
                    on_path = Some(p.clone());
                }
            }
            if on_task.is_none() && on_path.is_none() {
                return Ok(WaitResult::Ready {
                    message: format!("{}: continue.", ready.join("; ")),
                });
            }
            let w = Wait {
                task_id: cur.id.clone(),
                agent: agent.to_string(),
                on_task: on_task.as_ref().map(|t| t.id.clone()),
                on_path,
                reason: reason.trim().to_string(),
                since: now(),
                on_status: on_task.as_ref().map(|t| t.status),
            };
            // The new wait first, so the search starts at the caller.
            let mut waits: Vec<Wait> = vec![w.clone()];
            waits.extend(tx_waits(tx)?.into_iter().filter(|x| x.task_id != cur.id));
            if let Some(mut c) = wait::find_cycle(&waits, &leases) {
                if let Some(k) = c.iter().position(|x| x == &cur.id) {
                    // Start the cycle at the caller: t3 → t4 → t3.
                    c.pop();
                    c.rotate_left(k);
                    c.push(cur.id.clone());
                    let why: Vec<String> = c
                        .windows(2)
                        .filter(|p| p[0] != cur.id)
                        .filter_map(|p| {
                            waits
                                .iter()
                                .find(|x| x.task_id == p[0])
                                .map(|x| format!("{} ({}) waits on {}", p[0], x.agent, p[1]))
                        })
                        .collect();
                    return Err(Error::Refused(format!(
                        "waiting would deadlock: {}{}. Do not wait; proceed another way, \
                         coordinate with link_send, or task_block with a reason",
                        wait::cycle_text(&c),
                        if why.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", why.join("; "))
                        }
                    )));
                }
            }
            tx.execute(
                "INSERT OR REPLACE INTO waits \
                 (task_id, agent, on_task, on_path, reason, since, on_status) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    w.task_id,
                    w.agent,
                    w.on_task,
                    w.on_path,
                    w.reason,
                    w.since,
                    w.on_status.map(|s| s.as_str())
                ],
            )
            .ctx("wait")?;
            tx.execute(
                "UPDATE tasks SET status = 'waiting', updated_at = ?2 WHERE id = ?1",
                params![cur.id, now()],
            )
            .ctx("wait")?;
            tx_emit(
                tx,
                "task.waiting",
                Some(&cur.id),
                Some(agent),
                &json!({ "on": w.on_task, "path": w.on_path, "reason": w.reason }),
            )?;
            Ok(WaitResult::Waiting { wait: w })
        })
    }

    fn waits(&self) -> Result<Vec<Wait>> {
        self.read(tx_waits)
    }

    fn resume(&self, id: &str, why: &str) -> Result<Task> {
        self.write(|tx| tx_resume(tx, id, why))
    }

    fn leases(&self) -> Result<Vec<Lease>> {
        self.read(|tx| tx_leases(tx, "", &[]))
    }

    fn check_path(&self, task_id: Option<&str>, path: &str) -> Result<LeaseCheck> {
        let path = self.rel(path);
        self.read(|tx| {
            let all = tx_leases(tx, "", &[])?;
            if let Some(tid) = task_id {
                if all
                    .iter()
                    .any(|l| l.task_id == tid && glob::matches(&l.glob, &path))
                {
                    return Ok(LeaseCheck::Own);
                }
            }
            Ok(all
                .into_iter()
                .find(|l| Some(l.task_id.as_str()) != task_id && glob::matches(&l.glob, &path))
                .map(LeaseCheck::Other)
                .unwrap_or(LeaseCheck::Free))
        })
    }

    fn extend_lease(&self, task_id: &str, g: &str) -> Result<Lease> {
        let g = glob::normalize(g);
        glob::validate(&g)?;
        self.write(|tx| {
            let t = tx_get_task(tx, task_id)?;
            if !t.status.is_active() {
                return Err(Error::Refused(format!(
                    "task {task_id} is {}, not claimed/running",
                    t.status.as_str()
                )));
            }
            let holder = t.assignee.clone().unwrap_or_default();
            if let Some(l) = tx_leases(tx, "WHERE task_id = ?1 AND glob = ?2", &[&task_id, &g])?
                .into_iter()
                .next()
            {
                return Ok(l);
            }
            if let Some(l) = conflicting_lease(tx, task_id, std::slice::from_ref(&g))? {
                return Err(Error::Conflict(format!(
                    "`{g}` overlaps `{}` leased by task {} ({})",
                    l.glob, l.task_id, l.holder
                )));
            }
            let ts = now();
            tx.execute(
                "INSERT INTO leases (task_id, glob, holder, acquired_at) VALUES (?1, ?2, ?3, ?4)",
                params![task_id, g, holder, ts],
            )
            .ctx("extend lease")?;
            tx_emit(
                tx,
                "lease.extended",
                Some(task_id),
                Some(&holder),
                &json!({ "glob": g }),
            )?;
            Ok(Lease {
                glob: g.clone(),
                task_id: task_id.to_string(),
                holder,
                acquired_at: ts,
            })
        })
    }

    fn record_base(&self, task_id: &str, path: &str, base: Option<String>) -> Result<()> {
        let path = self.rel(path);
        self.write(|tx| {
            tx_get_task(tx, task_id)?;
            tx.execute(
                "INSERT OR IGNORE INTO bases (task_id, path, base) VALUES (?1, ?2, ?3)",
                params![task_id, path, base],
            )
            .ctx("record base")?;
            Ok(())
        })
    }

    fn touched(&self, task_id: &str) -> Result<Vec<Touched>> {
        self.read(|tx| {
            let mut st = tx
                .prepare("SELECT path, base FROM bases WHERE task_id = ?1 ORDER BY seq")
                .ctx("touched")?;
            let rows = st
                .query_map([task_id], |r| {
                    Ok(Touched {
                        path: r.get(0)?,
                        base: r.get(1)?,
                    })
                })
                .ctx("touched")?;
            rows.collect::<rusqlite::Result<Vec<_>>>().ctx("touched")
        })
    }

    fn register_agent(&self, info: AgentInfo) -> Result<()> {
        self.write(|tx| {
            let seen = if info.last_seen > 0 {
                info.last_seen
            } else {
                now()
            };
            let existing = if info.id.is_empty() {
                tx_find_agent(tx, &info.name)?
            } else {
                tx_find_agent(tx, &info.id)?.filter(|a| a.id == info.id)
            };
            // A (re)launch is a fresh session: it may claim again.
            if info.status == "starting" {
                if let Some(a) = &existing {
                    fresh::tx_clear(tx, &a.id)?;
                }
            }
            match existing {
                Some(a) => {
                    tx.execute(
                        "UPDATE agents SET role = ?2, kind = ?3, pane_id = ?4, status = ?5, \
                         context_used = ?6, last_seen = ?7 WHERE id = ?1",
                        params![
                            a.id,
                            info.role.as_str(),
                            info.kind,
                            info.pane_id,
                            info.status,
                            info.context_used.map(|v| v as f64),
                            seen
                        ],
                    )
                    .ctx("register agent")?;
                }
                None => {
                    let id = if info.id.is_empty() {
                        tx_new_agent_id(tx)?
                    } else {
                        info.id.clone()
                    };
                    let name = if info.name.is_empty() {
                        id.clone()
                    } else {
                        info.name.clone()
                    };
                    // A legacy-style registration may use its id as name.
                    if name != id {
                        tx_name_free(tx, &name, None)?;
                    }
                    tx.execute(
                        &format!(
                            "INSERT INTO agents ({AGENT_COLS}) \
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                        ),
                        params![
                            id,
                            name,
                            to_json(&info.aliases),
                            info.role.as_str(),
                            info.kind,
                            info.pane_id,
                            info.status,
                            info.context_used.map(|v| v as f64),
                            seen
                        ],
                    )
                    .ctx("register agent")?;
                }
            }
            Ok(())
        })
    }

    fn get_agent(&self, name: &str) -> Result<AgentInfo> {
        self.read(|tx| tx_get_agent(tx, name))
    }

    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        self.read(tx_agents)
    }

    fn resolve_agent(&self, who: &str) -> Result<Option<AgentName>> {
        self.read(|tx| Ok(tx_find_agent(tx, who)?.map(|a| a.id)))
    }

    fn rename_agent(&self, who: &str, new_name: &str) -> Result<AgentInfo> {
        self.write(|tx| {
            let mut a = tx_get_agent(tx, who)?;
            if a.name == new_name {
                return Ok(a);
            }
            tx_name_free(tx, new_name, Some(&a.id))?;
            let old = std::mem::replace(&mut a.name, new_name.to_string());
            a.aliases.retain(|x| x != new_name);
            if !a.aliases.contains(&old) {
                a.aliases.push(old.clone());
            }
            tx.execute(
                "UPDATE agents SET name = ?2, aliases = ?3 WHERE id = ?1",
                params![a.id, a.name, to_json(&a.aliases)],
            )
            .ctx("rename agent")?;
            tx_emit(
                tx,
                "agent.renamed",
                None,
                Some(&a.id),
                &json!({ "from": old, "to": a.name }),
            )?;
            Ok(a)
        })
    }

    fn heartbeat(&self, name: &str, status: Option<&str>, context_used: Option<f32>) -> Result<()> {
        self.write(|tx| {
            let id = tx_canon(tx, name)?;
            let n = tx
                .execute(
                    "UPDATE agents SET status = COALESCE(?2, status), \
                     context_used = COALESCE(?3, context_used), last_seen = ?4 WHERE id = ?1",
                    params![id, status, context_used.map(|v| v as f64), now()],
                )
                .ctx("heartbeat")?;
            if n == 0 {
                return Err(Error::NotFound(format!("agent {name}")));
            }
            Ok(())
        })
    }

    fn usage_cursor(&self, agent: &str, source: &str) -> Result<Option<String>> {
        self.usage_cursor_impl(agent, source)
    }

    fn record_usage(
        &self,
        agent: &str,
        task: Option<&str>,
        source: &str,
        expected: Option<&str>,
        cursor: &str,
        delta: &Usage,
    ) -> Result<bool> {
        self.record_usage_impl(agent, task, source, expected, cursor, delta)
    }

    fn usage_totals(&self) -> Result<Vec<UsageRow>> {
        self.usage_totals_impl()
    }

    fn record_agent_session(&self, agent: &str, s: &AgentSession) -> Result<()> {
        self.record_agent_session_impl(agent, s)
    }

    fn agent_session(&self, agent: &str) -> Result<Option<AgentSession>> {
        self.agent_session_impl(agent)
    }

    fn agent_model_id(&self, agent: &str) -> Result<Option<String>> {
        Ok(self.agent_model(agent)?.model.filter(|m| !m.is_empty()))
    }

    fn emit(
        &self,
        kind: &str,
        task_id: Option<&str>,
        agent: Option<&str>,
        data: serde_json::Value,
    ) -> Result<i64> {
        self.write(|tx| tx_emit(tx, kind, task_id, agent, &data))
    }

    fn mem_add(&self, by: &MemBy, learnings: &[Learning]) -> Result<Vec<MemNode>> {
        if learnings.is_empty() {
            return Ok(vec![]);
        }
        if let Some(t) = &by.task {
            let task = self.get_task(t)?;
            if !task.status.is_active() {
                return Err(Error::Refused(format!(
                    "task {t} is {}, not claimed/running: memory is committed with an active task",
                    task.status.as_str()
                )));
            }
        }
        let g = self.memory_graph()?;
        let ls = memory::validate_all(&g, learnings, &jg_hook::security::looks_secret)?;
        let mut by = by.clone();
        if by.branch.is_none() {
            by.branch = memory::branch(&self.root);
        }
        let created = memory::rfc3339(now());
        let mut out = Vec::with_capacity(ls.len());
        let mut fresh = Vec::new();
        for l in ls {
            // Idempotent per task: `task_done` may be re-run after a refusal.
            if let Some(t) = &by.task {
                if let Some(n) = g.nodes.values().find(|n| {
                    n.by.task.as_deref() == Some(t) && n.kind == l.kind && n.title == l.title
                }) {
                    out.push(n.clone());
                    continue;
                }
            }
            let n = MemNode {
                id: memory::new_ulid(),
                kind: l.kind,
                title: l.title,
                about: l.about,
                links: l.links,
                supersedes: l.supersedes,
                by: by.clone(),
                created: created.clone(),
                body: l.body,
            };
            let rel = memory::write_node(&self.root, &n)?;
            if let Some(t) = &by.task {
                // Touched by the task: `finish` commits it with the task's code.
                self.record_base(t, &rel, None)?;
            }
            fresh.push(n.id.clone());
            out.push(n);
        }
        if !fresh.is_empty() {
            self.emit(
                "memory.added",
                by.task.as_deref(),
                by.agent.as_deref(),
                json!({ "ids": fresh }),
            )?;
            self.mem_sync()?;
        }
        Ok(out)
    }

    fn mem_search(
        &self,
        query: Option<&str>,
        path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemHit>> {
        let g = self.memory_graph()?;
        let limit = limit.clamp(1, 50);
        let live = g.live();
        let live_ids: std::collections::HashSet<&str> =
            live.iter().map(|n| n.id.as_str()).collect();
        let mut ids: Vec<String> = match query.map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) => self.mem_text(&g, q)?,
            None => live.iter().map(|n| n.id.clone()).collect(),
        };
        ids.retain(|i| live_ids.contains(i.as_str()));
        if let Some(p) = path.map(str::trim).filter(|p| !p.is_empty()) {
            ids.retain(|i| g.get(i).is_some_and(|n| memory::about_matches(&n.about, p)));
        }
        ids.truncate(limit);
        let mut seen: std::collections::HashSet<String> = ids.iter().cloned().collect();
        let mut out: Vec<MemHit> = ids
            .iter()
            .filter_map(|i| g.get(i))
            .map(|n| MemHit {
                node: n.clone(),
                via: None,
            })
            .collect();
        for i in &ids {
            for nb in g.neighbours(i) {
                if out.len() < 2 * limit && seen.insert(nb.id.clone()) {
                    out.push(MemHit {
                        node: nb.clone(),
                        via: Some(i.clone()),
                    });
                }
            }
        }
        Ok(out)
    }

    fn mem_get(&self, id: &str) -> Result<MemView> {
        let g = self.memory_graph()?;
        let n = g.resolve(id)?;
        Ok(MemView {
            node: n.clone(),
            head: g.is_head(&n.id),
            superseded_by: g.superseded_by(&n.id).to_vec(),
            chain: g.chain(&n.id).into_iter().cloned().collect(),
            links: g.all_links(&n.id).into_iter().cloned().collect(),
        })
    }

    fn mem_context(&self, paths: &[String], max_chars: usize) -> Result<Option<String>> {
        let g = self.memory_graph()?;
        Ok(memory::context_text(&g, paths, max_chars))
    }

    fn events_since(&self, seq: i64) -> Result<Vec<Event>> {
        self.read(|tx| {
            let mut st = tx
                .prepare(
                    "SELECT seq, at, kind, task_id, agent, data FROM events \
                     WHERE seq > ?1 ORDER BY seq",
                )
                .ctx("events")?;
            let rows = st
                .query_map([seq], |r| {
                    let data: String = r.get(5)?;
                    Ok(Event {
                        seq: r.get(0)?,
                        at: r.get(1)?,
                        kind: r.get(2)?,
                        task_id: r.get(3)?,
                        agent: r.get(4)?,
                        data: serde_json::from_str(&data)
                            .unwrap_or(serde_json::Value::String(data)),
                    })
                })
                .ctx("events")?;
            rows.collect::<rusqlite::Result<Vec<_>>>().ctx("events")
        })
    }
}

impl SqliteLedger {
    /// Up to `limit` events with seq below `before` (`None`: the newest),
    /// newest first: page backwards through the log.
    pub fn events_page(&self, before: Option<i64>, limit: usize) -> Result<Vec<Event>> {
        self.read(|tx| {
            let mut st = tx
                .prepare(
                    "SELECT seq, at, kind, task_id, agent, data FROM events \
                     WHERE seq < ?1 ORDER BY seq DESC LIMIT ?2",
                )
                .ctx("events")?;
            let rows = st
                .query_map(params![before.unwrap_or(i64::MAX), limit as i64], |r| {
                    let data: String = r.get(5)?;
                    Ok(Event {
                        seq: r.get(0)?,
                        at: r.get(1)?,
                        kind: r.get(2)?,
                        task_id: r.get(3)?,
                        agent: r.get(4)?,
                        data: serde_json::from_str(&data)
                            .unwrap_or(serde_json::Value::String(data)),
                    })
                })
                .ctx("events")?;
            rows.collect::<rusqlite::Result<Vec<_>>>().ctx("events")
        })
    }
}

/// Wrap words at 72 columns; lines after the first start with `indent`.
/// Ends with a newline.
fn wrap72(text: &str, indent: &str) -> String {
    let mut out = String::new();
    let mut line = String::new();
    for w in text.split(' ').filter(|w| !w.is_empty()) {
        if !line.trim().is_empty() && line.len() + 1 + w.len() > 72 {
            out.push_str(&line);
            out.push('\n');
            line = indent.to_string();
        }
        if !line.trim().is_empty() {
            line.push(' ');
        }
        line.push_str(w);
    }
    out.push_str(&line);
    out.push('\n');
    out
}

/// Co-author trailer on every commit jonggrang makes for a task (as in the JavaScript line);
/// override with `$JONGGRANG_COAUTHOR` ("name <email>").
pub const DEFAULT_COAUTHOR: &str = "jonggrang-dev <koko@jonggrang.dev>";

/// Commit message for a finished task: `<id>: <title>`, the goal as body, then
/// trailers naming the task, the agent and the jonggrang co-author.
pub fn task_commit_message(task: &Task) -> String {
    task_commit_message_with(task, &CommitFields::default())
}

/// [`task_commit_message`] with the commit convention fields (`Context:`,
/// `What:`, `Why:`, `Tradeoff:`, `Caveats:`) after the goal, in that order.
/// Blank fields are left out; with none the message is the plain one.
pub fn task_commit_message_with(task: &Task, commit: &CommitFields) -> String {
    let mut m = format!("{}: {}\n", task.id, task.title);
    let goal = task.goal.split_whitespace().collect::<Vec<_>>().join(" ");
    if !goal.is_empty() {
        m.push('\n');
        m.push_str(&wrap72(&goal, ""));
    }
    let fields = commit.entries();
    if !fields.is_empty() {
        m.push('\n');
        for (label, text) in fields {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            m.push_str(&wrap72(&format!("{label}: {text}"), "  "));
        }
    }
    m.push_str(&format!("\nJonggrang-Task: {}\n", task.id));
    if let Some(a) = &task.assignee {
        m.push_str(&format!("Jonggrang-Agent: {a}\n"));
    }
    let co = std::env::var("JONGGRANG_COAUTHOR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_COAUTHOR.to_string());
    m.push_str(&format!("Co-authored-by: {co}\n"));
    m
}

#[cfg(test)]
mod tests;
