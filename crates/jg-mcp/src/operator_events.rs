//! `events_wait`: a long-poll over the operator's candi session and the
//! boards in scope.
//!
//! Each call compares a snapshot of the session (workspaces, tabs, panes
//! and their agent status, in scope only) and the ledger event sequence of
//! each project in scope against the snapshot its `cursor` names, and
//! returns the differences as events plus a new cursor. Snapshots live in
//! the operator server's memory (the last [`CURSOR_KEEP`]); an unknown cursor
//! (another server process, or too old) starts over with `reset: true`.
//! A change that appears and disappears between two polls is not seen.
//!
//! Per pane it also compares the program status ([`program_status`]),
//! title, cwd, foreground process and (when the caller wants
//! `pane.output`) a hash of the visible screen; `pane.output` is throttled
//! to one event per pane per [`OUTPUT_EVERY`]. Host events (`host.*`: the
//! `notify` tool, operator confirms pending and resolved) come from a
//! session-wide JSONL log every operator process of the session appends
//! to ([`host_emit`]), read on from the cursor's offset. Each host line
//! carries the emitter's `scope.projects`; an operator with a project
//! allowlist sees only lines whose scope overlaps it ([`host_visible`]),
//! and `scope` is stripped before the event is returned.
//!
//! The same events can be pushed: a client that sent
//! `capabilities.experimental["jonggrang/events"]` at initialize may
//! `events/subscribe`; the serve loop then looks every [`Operator::poll`]
//! and writes `notifications/jonggrang/events` ([`subscribe`], [`pump`]).
//! `events_history` returns the last ledger and host events, and
//! `gate_log` a task's gate log tail.
use crate::operator::Operator;
use crate::operator_candi::Space;
use crate::operator_tools::resolve;
use crate::{opt_str, pretty, str_list, tool, ToolOut};
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Cursor retention: how many cursors (snapshots) one operator server
/// process keeps, in memory only. Every `events_wait` answer and every
/// push notification stores one; past this many the oldest is dropped,
/// and a wait or subscribe from a dropped (or another process's, or
/// another candi session's) cursor starts over from now with
/// `reset: true`. There is no time limit: an idle server keeps its
/// cursors as long as it runs. Ledger events are never lost behind a
/// known cursor (they are read on from its seq); host events are, when
/// the host log was rotated twice ([`HOST_LOG_MAX`]) since the cursor.
pub const CURSOR_KEEP: usize = 32;
/// Default and largest `timeout` (seconds).
pub const TIMEOUT: u64 = 30;
pub const TIMEOUT_MAX: u64 = 60;
/// Board event kinds `events_wait` reports (prefixes).
pub const BOARD_KINDS: &[&str] = &[
    "task.",
    "review.",
    "agent.",
    "lease.",
    "operator.",
    "ci.",
    "notify.",
];
/// The operator tools whose own `operator.call` log entries are left out
/// of the events (they would wake every next wait).
pub const QUIET_TOOLS: &[&str] = &["events_wait", "events_history"];
/// Most subscriptions (`events/subscribe`) one connection may hold.
pub const MAX_SUBS: usize = 8;
/// `events_history`: default and largest `n`.
pub const HISTORY_N: u64 = 50;
pub const HISTORY_MAX: u64 = 500;
/// `gate_log`: default and largest `max_bytes`.
pub const GATE_LOG_BYTES: u64 = 65536;
pub const GATE_LOG_MAX: u64 = 524288;
/// At most one `pane.output` per pane this often (4 per second).
pub const OUTPUT_EVERY: Duration = Duration::from_millis(250);
/// How often the running projects are looked at again (one
/// `jonggrang projects --json`, which pings each recorded project's candi
/// session) for `project.opened` / `project.closed`; polls in between
/// reuse the last look.
#[cfg(not(test))]
pub const PROJECTS_EVERY: Duration = Duration::from_secs(2);
#[cfg(test)]
pub const PROJECTS_EVERY: Duration = Duration::ZERO;
/// The host event log's file name, in the session's operator dir.
pub const HOST_LOG: &str = "events.jsonl";
/// The host log is rotated (renamed to `.old`) past this size.
pub const HOST_LOG_MAX: u64 = 1 << 20;

/// project root → (session, workspace) of each running project in scope.
type Running = BTreeMap<String, (String, String)>;

/// One pane as the snapshot sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PaneSnap {
    ws: String,
    tab: String,
    agent_status: String,
    focused: bool,
    title: String,
    cwd: String,
    program: Value,
    /// The foreground program other than the shell: pid, name, cmdline.
    process: Option<(u64, String, String)>,
    /// Hash of the visible screen; None: not read.
    output: Option<u64>,
}

/// One look at the session.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snap {
    /// The candi session looked at ("" before the first look: the own one).
    session: String,
    /// id → (label, focused)
    ws: BTreeMap<String, (String, bool)>,
    /// id → (workspace, label, focused)
    tabs: BTreeMap<String, (String, String, bool)>,
    /// workspace → its tab ids in order
    tab_order: BTreeMap<String, Vec<String>>,
    /// tab id → hash of its `layout.export`; absent: not read
    layouts: BTreeMap<String, u64>,
    panes: BTreeMap<String, PaneSnap>,
    /// Host log length.
    host_off: Option<u64>,
    /// project root → last ledger event seq
    seqs: BTreeMap<PathBuf, i64>,
    project_of: HashMap<String, PathBuf>,
    /// (project root, agent id) → (end of the transcript's complete lines,
    /// harness), for `agent.transcript`.
    transcripts: BTreeMap<(PathBuf, String), (u64, String)>,
    /// project root → (session, workspace) of each project in scope whose
    /// team is live (`jonggrang projects --json` running), for
    /// `project.opened` / `project.closed`; None: not known (the look
    /// failed), so no project events.
    running: Option<Running>,
}

impl Snap {
    /// Was this a look at candi session `session`?
    pub(crate) fn watches(&self, op: &Operator, session: &str) -> bool {
        let mine = if self.session.is_empty() {
            op.cfg.session.as_str()
        } else {
            self.session.as_str()
        };
        mine == session
    }
}

#[cfg(test)]
impl Snap {
    pub(crate) fn set_output(&mut self, pane: &str, out: u64) {
        self.panes.entry(pane.into()).or_default().output = Some(out);
    }

    pub(crate) fn output_of(&self, pane: &str) -> Option<u64> {
        self.panes.get(pane).and_then(|p| p.output)
    }
}

/// The operator server's cursors.
#[derive(Debug, Default)]
pub struct EventsState {
    next: u64,
    snaps: VecDeque<(u64, Snap)>,
    /// Pane id → when its last `pane.output` went out.
    last_output: HashMap<String, Instant>,
    /// (root, agent, recorded session value) → its located transcript.
    located: HashMap<(PathBuf, String, String), jg_hook::transcript::TranscriptFile>,
    /// Transcript path → (size, end of its complete lines) at the last look.
    ends: HashMap<PathBuf, (u64, u64)>,
    /// The last look at the running projects and when it was taken
    /// ([`PROJECTS_EVERY`]).
    running: Option<(Instant, Running)>,
}

impl EventsState {
    fn store(&mut self, snap: Snap) -> String {
        self.next += 1;
        self.snaps.push_back((self.next, snap));
        while self.snaps.len() > CURSOR_KEEP {
            self.snaps.pop_front();
        }
        format!("c{}", self.next)
    }

    fn get(&self, cursor: &str) -> Option<Snap> {
        let n: u64 = cursor.strip_prefix('c')?.parse().ok()?;
        self.snaps
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, s)| s.clone())
    }
}

pub(crate) fn def() -> Value {
    tool(
        "events_wait",
        "Wait (long-poll) for what changed since `cursor`: candi events (workspace.created/closed/focused/renamed, tab.created/closed/focused/renamed/moved, layout.changed (a tab's split tree; read it with layout_get), pane.created/closed/focused, pane.agent_status_changed, pane.program_status_changed, pane.title, pane.cwd, pane.process (foreground program started/exited), pane.output (new output, no content, at most 4/s per pane), pane.output_matched), host events (host.notify — the notify tool's and candi's own toasts, with source notify or candi, host.seen, host.confirm_pending, host.confirm_resolved), project.opened / project.closed (a project's team came up or went down: project, session, workspace) and the ledger's events (task.*, review.*, agent.*, lease.*, operator.* — operator actions, ci.*, notify.* — the board's toasts) of the projects in scope, all behind one cursor. Returns {cursor, events}; pass the cursor to the next call. Without cursor it starts now. Cursors live in this server process's memory: the last 32 (each answer and push notification makes one; no time limit); an unknown one (older, from another process or another session) starts over from now with reset: true. A client that opted in at initialize can get the same events pushed instead (events/subscribe).",
        json!({
            "cursor": {"type": "string", "description": "The cursor the previous call returned."},
            "timeout": {"type": "integer", "description": "Seconds to wait for an event. Default 30, at most 60; 0 returns at once."},
            "project": {"type": "string", "description": "Only events of this project (name or root path); its candi events come from the session that runs it."},
            "projects": {"type": "array", "items": {"type": "string"}, "description": "Only events of these projects (names or root paths); with project, of any of them."},
            "kinds": {"type": "array", "items": {"type": "string"}, "description": "Only these kinds or kind prefixes, e.g. [\"pane.agent_status_changed\", \"task\"]."},
            "pane": {"type": "string", "description": "Only events of this pane: bare, or qualified with its session (`jg-api/w1:p1`: watches that session)."},
            "session": {"type": "string", "description": "Watch the candi events of this session (in scope) instead of the operator's own; they then carry `session` and qualified pane ids. Default: with one project the session that runs it, else the own session while it runs; when it is stopped, the one running session of a project in scope (several running: pass session or project)."},
            "output": {"type": "string", "description": "With pane: wait until the pane's recent output matches this regular expression (pane.output_matched)."}
        }),
        &[],
    )
}

fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn last_seq(root: &std::path::Path, after: i64) -> i64 {
    jg_core::SqliteLedger::open(root)
        .ok()
        .and_then(|l| l.events_since(after).ok())
        .and_then(|e| e.last().map(|e| e.seq))
        .unwrap_or(after)
}

/// Per pane: OSC 7501 records (candi `pane.program_status`) and process
/// info (`pane.process_info`). Best effort: an older candi has neither.
pub(crate) struct PaneExtras {
    records: HashMap<String, Vec<Value>>,
    procs: HashMap<String, Value>,
}

impl PaneExtras {
    /// Only the OSC 7501 records (no process info).
    pub(crate) fn load_records_in(op: &Operator, session: &str) -> PaneExtras {
        let mut x = PaneExtras::load_in(op, session, &[]);
        x.procs.clear();
        x
    }

    /// One pane's OSC 7501 records.
    pub(crate) fn records(&self, pane: &str) -> &[Value] {
        self.records.get(pane).map(Vec::as_slice).unwrap_or(&[])
    }

    /// `pane_list`'s `unseen` of one candi pane.
    pub(crate) fn unseen(&self, pane: &Value) -> bool {
        crate::operator_seen::pane_unseen(pane, self.records(s(pane, "pane_id")))
    }

    /// OSC 7501 records and process info of `panes` in candi session
    /// `session`.
    pub(crate) fn load_in(op: &Operator, session: &str, panes: &[Value]) -> PaneExtras {
        let mut records = HashMap::new();
        if let Ok(r) = op.candi_in(session, "pane.program_status", json!({})) {
            for p in r
                .get("panes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let recs = p.get("records").and_then(Value::as_array).cloned();
                records.insert(s(p, "pane_id").to_string(), recs.unwrap_or_default());
            }
        }
        let mut procs = HashMap::new();
        for p in panes {
            let id = s(p, "pane_id");
            if let Ok(r) = op.candi_in(session, "pane.process_info", json!({"pane_id": id})) {
                if let Some(info) = r.get("process_info").filter(|i| i.is_object()) {
                    procs.insert(id.to_string(), info.clone());
                }
            }
        }
        PaneExtras { records, procs }
    }

    /// The foreground program, unless it is the pane's shell.
    pub(crate) fn process(&self, pane: &str) -> Option<(u64, String, String)> {
        let info = self.procs.get(pane)?;
        let pgid = info
            .get("foreground_process_group_id")
            .and_then(Value::as_u64);
        let shell = info.get("shell_pid").and_then(Value::as_u64);
        if pgid.is_none() || pgid == shell {
            return None;
        }
        let first = info
            .get("foreground_processes")
            .and_then(Value::as_array)
            .and_then(|l| l.first())?;
        Some((
            first.get("pid").and_then(Value::as_u64).or(pgid)?,
            s(first, "name").to_string(),
            s(first, "cmdline").to_string(),
        ))
    }

    /// `pane_list`'s `program_status` of one candi pane.
    pub(crate) fn program_status(&self, pane: &Value) -> Value {
        let id = s(pane, "pane_id");
        program_status(
            self.records.get(id).map(Vec::as_slice).unwrap_or(&[]),
            s(pane, "agent_status"),
            s(pane, "agent"),
            self.procs.contains_key(id),
            self.process(id).as_ref(),
        )
    }
}

/// A pane's program status: its OSC 7501 root record (source `osc7501`),
/// else the detected agent's status (`agent`), else what runs in the
/// foreground (`process`: `working` while a program other than the shell
/// runs, else `idle`; `unknown` without process info).
pub(crate) fn program_status(
    records: &[Value],
    agent_status: &str,
    agent: &str,
    has_proc: bool,
    process: Option<&(u64, String, String)>,
) -> Value {
    let rec = records
        .iter()
        .find(|r| s(r, "id").is_empty())
        .or_else(|| records.first());
    if let Some(r) = rec {
        let mut v = json!({
            "state": s(r, "state"),
            "seen": r.get("seen").and_then(Value::as_bool).unwrap_or(true),
            "source": "osc7501",
        });
        for (from, to) in [
            ("kind", "kind"),
            ("message", "msg"),
            ("app", "app"),
            ("progress", "progress"),
        ] {
            if let Some(x) = r.get(from).filter(|x| !x.is_null()) {
                v[to] = x.clone();
            }
        }
        return v;
    }
    if !matches!(agent_status, "" | "unknown") {
        let mut v = json!({"state": agent_status, "seen": true, "source": "agent"});
        if !agent.is_empty() {
            v["app"] = json!(agent);
        }
        return v;
    }
    match process {
        Some((_, name, _)) => {
            json!({"state": "working", "app": name, "seen": true, "source": "process"})
        }
        None if has_proc => json!({"state": "idle", "seen": true, "source": "process"}),
        None => json!({"state": "unknown", "seen": true, "source": "process"}),
    }
}

/// The title `pane_list` shows.
pub(crate) fn pane_title(p: &Value) -> &str {
    [
        s(p, "label"),
        s(p, "title"),
        s(p, "terminal_title_stripped"),
    ]
    .into_iter()
    .find(|t| !t.is_empty())
    .unwrap_or("")
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

thread_local! {
    static HOST_LOG_OVERRIDE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Tests: use `path` as this thread's host log.
#[cfg(test)]
pub(crate) fn set_host_log(path: Option<PathBuf>) {
    HOST_LOG_OVERRIDE.with(|o| o.replace(path));
}

/// The session's host log: `<session data dir>/operator-confirm/events.jsonl`.
/// None for a fake candi (tests) unless set with `set_host_log`.
pub(crate) fn host_log(op: &Operator) -> Option<PathBuf> {
    if let Some(p) = HOST_LOG_OVERRIDE.with(|o| o.borrow().clone()) {
        return Some(p);
    }
    if op.candi.is_some() || op.candi_for.is_some() {
        return None;
    }
    crate::operator_confirm::session_dir(&op.cfg.session).map(|d| d.join(HOST_LOG))
}

/// Append one host event (`host.<kind>`) to the log at `path`. Best effort;
/// the dir is private (0700) and the file 0600. Past [`HOST_LOG_MAX`] the
/// log is renamed to `.old` first.
pub fn host_emit(path: &std::path::Path, kind: &str, data: Value) {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > HOST_LOG_MAX) {
        let _ = std::fs::rename(path, path.with_extension("jsonl.old"));
    }
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut line = json!({"kind": format!("host.{kind}"), "at_ms": at});
    if let (Value::Object(o), Value::Object(d)) = (&mut line, data) {
        for (k, v) in d {
            o.entry(k).or_insert(v);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
    {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

/// The operator's project allowlist as canonical path strings; empty = the
/// whole session.
pub(crate) fn op_projects(op: &Operator) -> Vec<String> {
    op.cfg
        .projects
        .iter()
        .map(|p| {
            std::fs::canonicalize(p)
                .unwrap_or_else(|_| p.clone())
                .display()
                .to_string()
        })
        .collect()
}

/// The scope a confirm of the current call is logged with: its target
/// project when the call names one, else the operator's allowlist.
pub(crate) fn confirm_scope(op: &Operator) -> Vec<String> {
    let args = op.current.borrow().clone();
    let named = opt_str(&args, "project")
        .ok()
        .flatten()
        .is_some_and(|p| !p.trim().is_empty());
    if named {
        if let Ok(root) = resolve(op, &args, false) {
            return vec![root.display().to_string()];
        }
    }
    op_projects(op)
}

/// May an operator with allowlist `mine` (empty = whole session) see host
/// event `e`? Only when the event's `scope.projects` overlaps `mine`; an
/// unscoped event (empty or missing scope) is for whole-session operators.
pub(crate) fn host_visible(mine: &[String], e: &Value) -> bool {
    if mine.is_empty() {
        return true;
    }
    e.pointer("/scope/projects")
        .and_then(Value::as_array)
        .is_some_and(|ps| {
            ps.iter()
                .filter_map(Value::as_str)
                .any(|p| mine.iter().any(|m| m == p))
        })
}

/// Host events from byte `from` to `upto` of the log (a shorter file was
/// rotated: read it from the start).
/// Every host event in the log at `path` (the `.old` one first), oldest
/// first, with `scope` kept.
pub(crate) fn host_events_all(path: &std::path::Path) -> Vec<Value> {
    let old = path.with_extension("jsonl.old");
    let mut out = host_events(&old, 0, u64::MAX);
    out.extend(host_events(path, 0, u64::MAX));
    out
}

fn host_events(path: &std::path::Path, from: u64, upto: u64) -> Vec<Value> {
    use std::io::{Read, Seek, SeekFrom};
    let from = if upto < from { 0 } else { from };
    let Ok(mut f) = std::fs::File::open(path) else {
        return vec![];
    };
    let mut buf = String::new();
    if f.seek(SeekFrom::Start(from)).is_err()
        || f.take(upto - from).read_to_string(&mut buf).is_err()
    {
        return vec![];
    }
    buf.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| s(v, "kind").starts_with("host."))
        .collect()
}

/// Snapshot candi session `session` (in scope) now. `prev` gives the
/// ledger seqs to read on from; `output`: also hash each pane's visible
/// screen (for `pane.output`).
pub(crate) fn snapshot_in(
    op: &Operator,
    session: &str,
    prev: Option<&Snap>,
    output: bool,
) -> Result<Snap, String> {
    let sp = Space::load_in(op, session)?;
    let mut snap = Snap {
        session: session.to_string(),
        project_of: sp.project_of.clone(),
        ..Snap::default()
    };
    for w in &sp.workspaces {
        snap.ws.insert(
            s(w, "workspace_id").into(),
            (
                s(w, "label").into(),
                w.get("focused").and_then(Value::as_bool).unwrap_or(false),
            ),
        );
    }
    for t in sp.tabs(op)? {
        let id = s(&t, "tab_id");
        snap.tab_order
            .entry(s(&t, "workspace_id").into())
            .or_default()
            .push(id.into());
        if let Ok(l) = sp.call(op, "layout.export", json!({"tab_id": id})) {
            let l = l.get("layout").cloned().unwrap_or(l);
            snap.layouts.insert(id.into(), hash(&l.to_string()));
        }
        snap.tabs.insert(
            s(&t, "tab_id").into(),
            (
                s(&t, "workspace_id").into(),
                s(&t, "label").into(),
                t.get("focused").and_then(Value::as_bool).unwrap_or(false),
            ),
        );
    }
    let panes = sp.panes(op)?;
    let extras = PaneExtras::load_in(op, session, &panes);
    for p in &panes {
        let id = s(p, "pane_id");
        let output = if output {
            sp.call(
                op,
                "pane.read",
                json!({"pane_id": id, "source": "visible", "format": "text", "strip_ansi": true}),
            )
            .ok()
            .map(|r| {
                hash(
                    r.pointer("/read/text")
                        .or_else(|| r.get("text"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                )
            })
        } else {
            None
        };
        snap.panes.insert(
            id.into(),
            PaneSnap {
                ws: s(p, "workspace_id").into(),
                tab: s(p, "tab_id").into(),
                agent_status: s(p, "agent_status").into(),
                focused: p.get("focused").and_then(Value::as_bool).unwrap_or(false),
                title: pane_title(p).into(),
                cwd: s(p, "cwd").into(),
                program: extras.program_status(p),
                process: extras.process(id),
                output,
            },
        );
    }
    snap.host_off = host_log(op).map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0));
    for root in scope_roots(op, &sp) {
        let after = prev.and_then(|p| p.seqs.get(&root).copied()).unwrap_or(0);
        let seq = last_seq(&root, after);
        transcript_ends(op, &root, &mut snap.transcripts);
        snap.seqs.insert(root, seq);
    }
    snap.running = running_projects(op);
    Ok(snap)
}

/// Each project in scope whose team is live → (session, workspace), as
/// `jonggrang projects --json` says; looked at again at most every
/// [`PROJECTS_EVERY`]. None when the look fails.
fn running_projects(op: &Operator) -> Option<Running> {
    if let Some((at, last)) = &op.events.borrow().running {
        if at.elapsed() < PROJECTS_EVERY {
            return Some(last.clone());
        }
    }
    let now: Running = crate::operator_tools::projects_in_scope(op)
        .ok()?
        .iter()
        .filter(|p| p.get("running").and_then(Value::as_bool) == Some(true))
        .filter_map(|p| {
            let path = p.get("path").and_then(Value::as_str)?;
            let root = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
            Some((
                root.display().to_string(),
                (s(p, "session").to_string(), s(p, "workspace").to_string()),
            ))
        })
        .collect();
    op.events.borrow_mut().running = Some((Instant::now(), now.clone()));
    Some(now)
}

/// `project.opened` / `project.closed` from `a` to `b`: a project whose
/// team came up or went down (a move to another session is a closed then
/// an opened).
pub(crate) fn project_events(a: &Snap, b: &Snap) -> Vec<Value> {
    let (Some(ra), Some(rb)) = (&a.running, &b.running) else {
        return vec![];
    };
    let ev = |kind: &str, project: &str, (session, ws): &(String, String)| json!({"kind": kind, "project": project, "session": session, "workspace": ws});
    let mut out = vec![];
    for (p, was) in ra {
        if rb.get(p) != Some(was) {
            out.push(ev("project.closed", p, was));
        }
    }
    for (p, now) in rb {
        if ra.get(p) != Some(now) {
            out.push(ev("project.opened", p, now));
        }
    }
    out
}

/// Each live agent of `root` whose transcript jonggrang can read: the end
/// of its complete lines (the cursor `agent_transcript` would reach).
/// Located paths and ends are cached in the operator's [`EventsState`], so
/// a poll is one stat per agent while nothing changes.
fn transcript_ends(
    op: &Operator,
    root: &std::path::Path,
    out: &mut BTreeMap<(PathBuf, String), (u64, String)>,
) {
    use jg_hook::transcript;
    use jg_proto::Ledger;
    let Ok(l) = jg_core::SqliteLedger::open(root) else {
        return;
    };
    let homes = transcript::Homes::from_env();
    for a in l.list_agents().unwrap_or_default() {
        if a.status == "gone" {
            continue;
        }
        let Ok(Some(s)) = l.agent_session(&a.id) else {
            continue;
        };
        if !crate::operator_agents::transcript_supported(&s.harness) {
            continue;
        }
        let key = (root.to_path_buf(), a.id.clone(), s.value.clone());
        let cached = op.events.borrow().located.get(&key).cloned();
        let file = match cached {
            Some(f) => f,
            None => match transcript::locate(&s, &homes) {
                Ok(f) => {
                    op.events.borrow_mut().located.insert(key, f.clone());
                    f
                }
                Err(_) => continue,
            },
        };
        let Ok(len) = std::fs::metadata(&file.path).map(|m| m.len()) else {
            continue;
        };
        let prev = op.events.borrow().ends.get(&file.path).copied();
        let end = match prev {
            Some((l0, e0)) if l0 == len => e0,
            _ => {
                let e = lines_end(&file.path, len).unwrap_or(match prev {
                    Some((_, e0)) if e0 <= len => e0,
                    _ => 0,
                });
                op.events
                    .borrow_mut()
                    .ends
                    .insert(file.path.clone(), (len, e));
                e
            }
        };
        out.insert((root.to_path_buf(), a.id), (end, s.harness));
    }
}

/// The byte offset just past the last `\n` of the file's first `len`
/// bytes (reads at most its last 64 KiB); `None`: no newline there.
fn lines_end(path: &std::path::Path, len: u64) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let start = len.saturating_sub(64 * 1024);
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = vec![0u8; (len - start) as usize];
    f.read_exact(&mut buf).ok()?;
    let i = buf.iter().rposition(|b| *b == b'\n')?;
    Some(start + i as u64 + 1)
}

/// `agent.transcript` for every agent whose transcript grew (or was
/// rewritten: `reset`) between `a` and `b`. An agent new in `b` starts now.
pub(crate) fn transcript_events(a: &Snap, b: &Snap) -> Vec<Value> {
    let mut out = vec![];
    for ((root, agent), (end, harness)) in &b.transcripts {
        let Some((from, _)) = a.transcripts.get(&(root.clone(), agent.clone())) else {
            continue;
        };
        if end == from {
            continue;
        }
        let mut data = json!({"harness": harness, "cursor": format!("{end}.0")});
        if end < from {
            data["reset"] = json!(true);
        } else {
            data["from"] = json!(format!("{from}.0"));
        }
        out.push(
            json!({"kind": "agent.transcript", "project": root.display().to_string(),
                        "agent": agent, "data": data}),
        );
    }
    out
}

/// The project roots in scope that have a board: the session's projects
/// and the allowlist.
/// The projects in scope by the ledger alone (no candi): the allowlist,
/// else every project `jonggrang projects` lists in scope.
fn ledger_roots(op: &Operator) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = if op.cfg.projects.is_empty() {
        crate::operator_tools::projects_in_scope(op)
            .unwrap_or_default()
            .iter()
            .filter_map(|p| p.get("path").and_then(Value::as_str).map(PathBuf::from))
            .collect()
    } else {
        op.cfg.projects.clone()
    };
    roots.sort();
    roots.dedup();
    roots.retain(|r| r.join(".jonggrang").is_dir());
    roots
}

pub(crate) fn scope_roots(op: &Operator, sp: &Space) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = sp.project_of.values().cloned().collect();
    roots.extend(op.cfg.projects.iter().cloned());
    roots.sort();
    roots.dedup();
    roots.retain(|r| r.join(".jonggrang").is_dir());
    roots
}

/// The longest run of `b` that keeps `a`'s order (the tabs that did not
/// move); the rest moved.
fn in_order(a: &[String], b: &[String]) -> Vec<String> {
    let (n, m) = (a.len(), b.len());
    let mut l = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if a[i] == b[j] {
                l[i + 1][j + 1] + 1
            } else {
                l[i + 1][j].max(l[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push(a[i].clone());
            (i, j) = (i + 1, j + 1);
        } else if l[i + 1][j] >= l[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// What changed from `a` to `b`, oldest kinds first.
pub(crate) fn diff(a: &Snap, b: &Snap) -> Vec<Value> {
    let mut out = vec![];
    let proj = |ws: &str| {
        b.project_of
            .get(ws)
            .or_else(|| a.project_of.get(ws))
            .map(|r| r.display().to_string())
    };
    let ev = |kind: &str, ws: &str, extra: Value| {
        let mut v = json!({"kind": kind, "workspace": ws});
        if let Some(p) = proj(ws) {
            v["project"] = json!(p);
        }
        if let (Value::Object(o), Value::Object(e)) = (&mut v, extra) {
            o.extend(e);
        }
        v
    };
    for (id, (label, focused)) in &b.ws {
        match a.ws.get(id) {
            None => out.push(ev("workspace.created", id, json!({"label": label}))),
            Some((l0, f0)) => {
                if l0 != label {
                    out.push(ev("workspace.renamed", id, json!({"label": label})));
                }
                if *focused && !f0 {
                    out.push(ev("workspace.focused", id, json!({})));
                }
            }
        }
    }
    for id in a.ws.keys().filter(|id| !b.ws.contains_key(*id)) {
        out.push(ev("workspace.closed", id, json!({})));
    }
    for (id, (ws, label, focused)) in &b.tabs {
        match a.tabs.get(id) {
            None => out.push(ev("tab.created", ws, json!({"tab": id, "label": label}))),
            Some((_, l0, f0)) => {
                if l0 != label {
                    out.push(ev("tab.renamed", ws, json!({"tab": id, "label": label})));
                }
                if *focused && !f0 {
                    out.push(ev("tab.focused", ws, json!({"tab": id})));
                }
            }
        }
    }
    for (id, (ws, _, _)) in a.tabs.iter().filter(|(id, _)| !b.tabs.contains_key(*id)) {
        out.push(ev("tab.closed", ws, json!({"tab": id})));
    }
    // A move changes the order of the tabs both looks share.
    for (ws, order) in &b.tab_order {
        let Some(old) = a.tab_order.get(ws) else {
            continue;
        };
        let common = |x: &Vec<String>, y: &Vec<String>| -> Vec<String> {
            x.iter().filter(|t| y.contains(t)).cloned().collect()
        };
        let (was, now) = (common(old, order), common(order, old));
        let stayed = in_order(&was, &now);
        for id in now.iter().filter(|t| !stayed.contains(*t)) {
            let pos = order.iter().position(|t| t == id).unwrap_or(0) + 1;
            out.push(ev("tab.moved", ws, json!({"tab": id, "position": pos})));
        }
    }
    for (id, h) in &b.layouts {
        if a.layouts.get(id).is_some_and(|h0| h0 != h) {
            let ws = b.tabs.get(id).map(|t| t.0.as_str()).unwrap_or("");
            out.push(ev("layout.changed", ws, json!({"tab": id})));
        }
    }
    for (id, p) in &b.panes {
        let (ws, tab) = (&p.ws, &p.tab);
        let Some(p0) = a.panes.get(id) else {
            out.push(ev("pane.created", ws, json!({"pane": id, "tab": tab})));
            continue;
        };
        if p0.agent_status != p.agent_status {
            out.push(ev(
                "pane.agent_status_changed",
                ws,
                json!({"pane": id, "tab": tab, "from": p0.agent_status, "agent_status": p.agent_status}),
            ));
        }
        // Agent status alone is pane.agent_status_changed already.
        let only_agent = s(&p0.program, "source") == "agent" && s(&p.program, "source") == "agent";
        if p0.program != p.program && !p.program.is_null() && !only_agent {
            out.push(ev(
                "pane.program_status_changed",
                ws,
                json!({"pane": id, "tab": tab, "from": p0.program, "program_status": p.program}),
            ));
        }
        if p0.title != p.title {
            out.push(ev(
                "pane.title",
                ws,
                json!({"pane": id, "tab": tab, "from": p0.title, "title": p.title}),
            ));
        }
        if p0.cwd != p.cwd {
            out.push(ev(
                "pane.cwd",
                ws,
                json!({"pane": id, "tab": tab, "from": p0.cwd, "cwd": p.cwd}),
            ));
        }
        if p0.process != p.process {
            // No exit status: the foreground job is the shell's child, not
            // candi's (the shell reaps it), so nobody here can know it.
            if let Some((pid, name, cmd)) = &p0.process {
                out.push(ev(
                    "pane.process",
                    ws,
                    json!({"pane": id, "tab": tab, "state": "exited", "pid": pid, "name": name,
                           "cmdline": cmd}),
                ));
            }
            if let Some((pid, name, cmd)) = &p.process {
                out.push(ev(
                    "pane.process",
                    ws,
                    json!({"pane": id, "tab": tab, "state": "started", "pid": pid, "name": name,
                           "cmdline": cmd}),
                ));
            }
        }
        if let (Some(o0), Some(o)) = (p0.output, p.output) {
            if o0 != o {
                out.push(ev("pane.output", ws, json!({"pane": id, "tab": tab})));
            }
        }
        if p.focused && !p0.focused {
            out.push(ev("pane.focused", ws, json!({"pane": id, "tab": tab})));
        }
    }
    for (id, p) in a.panes.iter().filter(|(id, _)| !b.panes.contains_key(*id)) {
        out.push(ev("pane.closed", &p.ws, json!({"pane": id, "tab": p.tab})));
    }
    out
}

/// Board events of each project between `a`'s and `b`'s seqs.
fn board_events(a: &Snap, b: &Snap) -> Vec<Value> {
    let mut out = vec![];
    for (root, upto) in &b.seqs {
        let Some(from) = a.seqs.get(root).copied() else {
            continue; // new in scope: starts now
        };
        if *upto <= from {
            continue;
        }
        let Ok(l) = jg_core::SqliteLedger::open(root) else {
            continue;
        };
        for e in l.events_since(from).unwrap_or_default() {
            if e.seq <= *upto {
                out.extend(board_event(root, e));
            }
        }
    }
    out
}

/// One ledger event as returned, if it is a board kind and not a quiet
/// tool's own log entry.
fn board_event(root: &std::path::Path, e: jg_proto::Event) -> Option<Value> {
    if !BOARD_KINDS.iter().any(|k| e.kind.starts_with(k)) {
        return None;
    }
    if e.kind == crate::operator::CALL_EVENT
        && e.data
            .get("tool")
            .and_then(Value::as_str)
            .is_some_and(|t| QUIET_TOOLS.contains(&t))
    {
        return None;
    }
    let mut v = json!({"kind": e.kind, "project": root.display().to_string(),
                       "seq": e.seq, "at": e.at});
    if let Some(t) = e.task_id {
        v["task"] = json!(t);
    }
    if let Some(ag) = e.agent {
        v["agent"] = json!(ag);
    }
    if !e.data.is_null() {
        v["data"] = e.data;
    }
    Some(v)
}

/// Drop `pane.output` events of panes that had one less than
/// [`OUTPUT_EVERY`] ago; their old screen hash stays in `now` so the change
/// is reported by a later call.
pub(crate) fn throttle_output(
    last: &mut HashMap<String, Instant>,
    base: &Snap,
    now: &mut Snap,
    events: &mut Vec<Value>,
    at: Instant,
) {
    events.retain(|e| {
        if s(e, "kind") != "pane.output" {
            return true;
        }
        let pane = s(e, "pane").to_string();
        if last
            .get(&pane)
            .is_some_and(|t| at.saturating_duration_since(*t) < OUTPUT_EVERY)
        {
            if let (Some(p), Some(b)) = (now.panes.get_mut(&pane), base.panes.get(&pane)) {
                p.output = b.output;
            }
            return false;
        }
        last.insert(pane, at);
        true
    });
}

/// Which events a wait or a subscription wants.
#[derive(Debug, Clone, Default)]
pub(crate) struct Filter {
    /// Project roots (empty: every project in scope).
    projects: Vec<String>,
    kinds: Vec<String>,
    /// The bare candi pane id.
    pane: Option<String>,
    /// The candi session watched (None: the operator's own).
    session: Option<String>,
}

impl Filter {
    /// The filter `args` names: `project` and/or `projects` (each resolved
    /// in scope), `kinds`, `pane`.
    pub(crate) fn from_args(op: &Operator, args: &Map<String, Value>) -> Result<Filter, String> {
        use crate::operator_candi as oc;
        let projects = projects_arg(op, args)?;
        let raw = opt_str(args, "pane")?.filter(|p| !p.trim().is_empty());
        let (qualified, pane) = match &raw {
            Some(r) => {
                let (q, p) = oc::split_pane_id(r.trim());
                (q.map(str::to_string), Some(p.to_string()))
            }
            None => (None, None),
        };
        let named = opt_str(args, "session")?.filter(|s| !s.trim().is_empty());
        let session = match (qualified, named) {
            (Some(q), Some(n)) if q != n.trim() => {
                return Err(format!(
                    "pane {} is in session {q}, not in session {}",
                    raw.unwrap_or_default(),
                    n.trim()
                ))
            }
            (Some(q), _) => Some(q),
            (None, Some(n)) => Some(n.trim().to_string()),
            // One project: watch the session that runs it (when it runs).
            (None, None) if projects.len() == 1 && str_list(args, "projects")?.len() <= 1 => {
                opt_str(args, "project")?
                    .or_else(|| str_list(args, "projects").ok()?.into_iter().next())
                    .and_then(|p| oc::project_session(op, &p).ok())
            }
            _ => None,
        }
        .filter(|s| *s != op.cfg.session);
        if let Some(s) = &session {
            oc::session_in_scope(op, s)?;
        }
        Ok(Filter {
            projects,
            kinds: str_list(args, "kinds")?,
            pane,
            session,
        })
    }

    /// With no session of its own (no `session`, qualified `pane`, or one
    /// running `project`), watch [`default_session`]: the operator's own
    /// while it runs, else the one running session of a project in
    /// scope; Err `not running: …` when none or several run.
    ///
    /// [`default_session`]: crate::operator_candi::default_session
    pub(crate) fn watch_default(&mut self, op: &Operator) -> Result<(), String> {
        if self.session.is_none() {
            let d = crate::operator_candi::default_session(op)?;
            self.session = Some(d).filter(|d| *d != op.cfg.session);
        }
        Ok(())
    }

    /// The candi session this filter watches.
    pub(crate) fn session<'a>(&'a self, op: &'a Operator) -> &'a str {
        self.session.as_deref().unwrap_or(&op.cfg.session)
    }

    /// Give candi events of another session its name, and their pane a
    /// qualified id (`<session>/<pane>`).
    fn mark(&self, e: &mut Value) {
        let Some(session) = &self.session else {
            return;
        };
        let kind = s(e, "kind");
        if !["workspace.", "tab.", "pane.", "layout."]
            .iter()
            .any(|k| kind.starts_with(k))
        {
            return;
        }
        let pane = s(e, "pane").to_string();
        e["session"] = json!(session);
        if !pane.is_empty() {
            e["pane"] = json!(format!("{session}/{pane}"));
        }
    }

    /// Would an event of `kind` pass the kinds filter?
    fn wants(&self, kind: &str) -> bool {
        self.kinds.is_empty()
            || self.kinds.iter().any(|k| {
                let k = k.trim_end_matches('.');
                kind == k || kind.starts_with(&format!("{k}."))
            })
    }

    fn keep(&self, e: &Value) -> bool {
        let kind = s(e, "kind");
        (self.projects.is_empty() || self.projects.iter().any(|p| s(e, "project") == p))
            && self.pane.as_deref().is_none_or(|p| s(e, "pane") == p)
            && self.wants(kind)
    }

    /// Does this filter read screens (`pane.output`)?
    pub(crate) fn wants_output(&self) -> bool {
        self.wants("pane.output")
    }
}

/// The roots `project` (one) and `projects` (a list) name, resolved in
/// scope; empty when neither is given.
fn projects_arg(op: &Operator, args: &Map<String, Value>) -> Result<Vec<String>, String> {
    let mut names = str_list(args, "projects")?;
    if let Some(p) = opt_str(args, "project")? {
        names.insert(0, p);
    }
    let mut out = vec![];
    for name in names.into_iter().filter(|n| !n.trim().is_empty()) {
        let mut one = Map::new();
        one.insert("project".into(), json!(name));
        let root = resolve(op, &one, false)?.display().to_string();
        if !out.contains(&root) {
            out.push(root);
        }
    }
    Ok(out)
}

/// Everything that changed from `base` to now that `filter` keeps: candi,
/// board and host events (the throttled `pane.output` included), with
/// the new snapshot to read on from.
pub(crate) fn collect(
    op: &Operator,
    base: &Snap,
    filter: &Filter,
    want_output: bool,
) -> Result<(Snap, Vec<Value>), String> {
    let mut now = snapshot_in(op, filter.session(op), Some(base), want_output)?;
    let mut events: Vec<Value> = diff(base, &now);
    events.extend(board_events(base, &now));
    events.extend(transcript_events(base, &now));
    events.extend(project_events(base, &now));
    if let (Some(path), Some(from), Some(upto)) = (host_log(op), base.host_off, now.host_off) {
        if upto != from {
            let mine = op_projects(op);
            events.extend(
                host_events(&path, from, upto)
                    .into_iter()
                    .filter(|e| host_visible(&mine, e))
                    .map(strip_host),
            );
        }
    }
    if let Some(hook) = &op.cfg.webhook {
        // Before the client's filter: the webhook sees every pane in scope.
        for e in events
            .iter()
            .filter(|e| match e["project"].as_str().filter(|p| !p.is_empty()) {
                Some(p) => op.cfg.allows(std::path::Path::new(p)),
                None => op.cfg.projects.is_empty(),
            })
        {
            crate::webhook::program_event(hook, e);
        }
    }
    events.retain(|e| filter.keep(e));
    throttle_output(
        &mut op.events.borrow_mut().last_output,
        base,
        &mut now,
        &mut events,
        Instant::now(),
    );
    events.iter_mut().for_each(|e| filter.mark(e));
    Ok((now, events))
}

/// A host event as returned: its `scope` and `args` removed.
fn strip_host(mut e: Value) -> Value {
    if let Value::Object(o) = &mut e {
        o.remove("scope");
        o.remove("args");
    }
    e
}

/// A snapshot of now to start a wait or subscription from; with
/// `want_output` every pane's screen is hashed.
fn baseline(
    op: &Operator,
    session: &str,
    known: Option<Snap>,
    want_output: bool,
) -> Result<Snap, String> {
    let mut base = match known {
        Some(b) => b,
        None => snapshot_in(op, session, None, want_output)?,
    };
    if want_output && base.panes.values().any(|p| p.output.is_none()) {
        // The cursor came from a call that did not read screens: take
        // today's screens as the baseline.
        let now = snapshot_in(op, session, Some(&base), true)?;
        for (id, p) in base.panes.iter_mut() {
            if p.output.is_none() {
                p.output = now.panes.get(id).and_then(|n| n.output);
            }
        }
    }
    Ok(base)
}

pub(crate) fn wait(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => TIMEOUT,
        Some(v) => v
            .as_u64()
            .ok_or("timeout must be a whole number of seconds")?
            .min(TIMEOUT_MAX),
    };
    let mut filter = Filter::from_args(op, args)?;
    filter.watch_default(op)?;
    let output = opt_str(args, "output")?.filter(|o| !o.is_empty());
    let start = Instant::now();
    let deadline = start + Duration::from_secs(timeout);
    let cursor = opt_str(args, "cursor")?.filter(|c| !c.trim().is_empty());
    let known = cursor
        .as_deref()
        .and_then(|c| op.events.borrow().get(c))
        .filter(|k| k.watches(op, filter.session(op)));
    let reset = cursor.is_some() && known.is_none();
    let want_output = filter.wants_output();
    let base = baseline(op, filter.session(op), known, want_output)?;
    let mut matched = vec![];
    if let Some(re) = output {
        let pane = filter
            .pane
            .clone()
            .ok_or("output needs pane: the pane whose output to match")?;
        let sp = Space::load_in(op, filter.session(op))?;
        sp.pane(op, &pane)?;
        let pane_out = sp.client_id(&pane);
        let r = sp.call(
            op,
            "pane.wait_for_output",
            json!({"pane_id": pane, "source": "recent", "match": {"type": "regex", "value": re},
                   "timeout_ms": timeout * 1000, "strip_ansi": true}),
        );
        if let Ok(r) = r {
            let line = r
                .get("matched_line")
                .or_else(|| r.pointer("/result/matched_line"))
                .and_then(Value::as_str)
                .unwrap_or("");
            matched.push(
                json!({"kind": "pane.output_matched", "pane": pane_out, "matched_line": line}),
            );
        }
    }
    loop {
        let (now, mut events) = collect(op, &base, &filter, want_output)?;
        events.append(&mut matched);
        let timed_out = Instant::now() >= deadline;
        if !events.is_empty() || timed_out {
            let cursor = op.events.borrow_mut().store(now);
            let mut out = json!({"cursor": cursor, "events": events});
            if reset {
                out["reset"] = json!(true);
            }
            return Ok(pretty(&out));
        }
        if op.cancelled() {
            return Err("events_wait cancelled".into());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(op.poll.min(left));
    }
}

// ---- server push: events/subscribe ----

/// One `events/subscribe` subscription: what it wants and the snapshot it
/// reads on from (kept here, so it outlives the [`CURSOR_KEEP`] cursor ring).
#[derive(Debug)]
struct Sub {
    id: String,
    filter: Filter,
    want_output: bool,
    base: Snap,
    /// The next notification says `reset: true` (the cursor was unknown).
    reset: bool,
}

/// A connection's push state.
#[derive(Debug, Default)]
pub struct Subs {
    /// The client opted in at initialize (`capabilities.experimental
    /// ["jonggrang/events"]`).
    pub push: bool,
    next: u64,
    list: Vec<Sub>,
}

impl Subs {
    /// Are any subscriptions open (the serve loop then polls)?
    pub fn active(&self) -> bool {
        !self.list.is_empty()
    }
}

/// The notification method push events come as.
pub const EVENTS_NOTIFICATION: &str = "notifications/jonggrang/events";
/// The experimental capability that turns push on.
pub const EVENTS_CAPABILITY: &str = "jonggrang/events";

/// A JSON-RPC error: (code, message).
pub(crate) type RpcErr = (i64, String);

fn bad(msg: impl Into<String>) -> RpcErr {
    (crate::INVALID_PARAMS, msg.into())
}

/// `events/subscribe {subscription?, cursor?, project?, projects?, kinds?,
/// pane?, session?}` → `{subscription, cursor, reset?}`.
pub(crate) fn subscribe(op: &Operator, params: &Value) -> Result<Value, RpcErr> {
    if !op.subs.borrow().push {
        return Err((
            crate::METHOD_NOT_FOUND,
            format!(
                "events/subscribe needs capabilities.experimental[\"{EVENTS_CAPABILITY}\"] at initialize"
            ),
        ));
    }
    let empty = Map::new();
    let args = match params {
        Value::Object(o) => o,
        Value::Null => &empty,
        _ => return Err(bad("events/subscribe: params must be an object")),
    };
    let mut filter = Filter::from_args(op, args).map_err(bad)?;
    filter.watch_default(op).map_err(bad)?;
    let id = opt_str(args, "subscription")
        .map_err(bad)?
        .filter(|s| !s.trim().is_empty());
    {
        let subs = op.subs.borrow();
        if subs.list.len() >= MAX_SUBS {
            return Err(bad(format!(
                "too many subscriptions: at most {MAX_SUBS} per connection (events/unsubscribe one)"
            )));
        }
        if let Some(id) = &id {
            if subs.list.iter().any(|s| &s.id == id) {
                return Err(bad(format!("subscription {id} already exists")));
            }
        }
    }
    let cursor = opt_str(args, "cursor")
        .map_err(bad)?
        .filter(|c| !c.trim().is_empty());
    let known = cursor
        .as_deref()
        .and_then(|c| op.events.borrow().get(c))
        .filter(|k| k.watches(op, filter.session(op)));
    let reset = cursor.is_some() && known.is_none();
    let want_output = filter.wants_output();
    let from_cursor = known.is_some();
    let base = baseline(op, filter.session(op), known, want_output)
        .map_err(|e| (crate::INVALID_PARAMS, e))?;
    let cursor = match cursor.filter(|_| from_cursor) {
        Some(c) => c,
        None => op.events.borrow_mut().store(base.clone()),
    };
    let mut subs = op.subs.borrow_mut();
    let id = id.unwrap_or_else(|| {
        subs.next += 1;
        format!("s{}", subs.next)
    });
    subs.list.push(Sub {
        id: id.clone(),
        filter,
        want_output,
        base,
        reset,
    });
    let mut out = json!({"subscription": id, "cursor": cursor});
    if reset {
        out["reset"] = json!(true);
    }
    Ok(out)
}

/// `events/unsubscribe {subscription}` → `{}`.
pub(crate) fn unsubscribe(op: &Operator, params: &Value) -> Result<Value, RpcErr> {
    let id = params
        .get("subscription")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("events/unsubscribe: missing subscription"))?;
    let mut subs = op.subs.borrow_mut();
    let before = subs.list.len();
    subs.list.retain(|s| s.id != id);
    if subs.list.len() == before {
        return Err(bad(format!("no subscription {id}")));
    }
    Ok(json!({}))
}

/// Look once for every subscription: the notifications to send (one per
/// subscription with events). A failed look (candi gone) is tried again
/// on the next pump.
pub(crate) fn pump(op: &Operator) -> Vec<Value> {
    let mut subs = std::mem::take(&mut op.subs.borrow_mut().list);
    let mut out = vec![];
    for sub in subs.iter_mut() {
        let Ok((now, events)) = collect(op, &sub.base, &sub.filter, sub.want_output) else {
            continue;
        };
        // A quiet look moves the base on too: what the filter dropped is
        // not wanted, and a throttled screen keeps its old hash in `now`.
        let quiet = events.is_empty();
        sub.base = now;
        if quiet {
            continue;
        }
        let cursor = op.events.borrow_mut().store(sub.base.clone());
        let mut params = json!({"subscription": sub.id, "cursor": cursor, "events": events});
        if std::mem::take(&mut sub.reset) {
            params["reset"] = json!(true);
        }
        out.push(json!({"jsonrpc": "2.0", "method": EVENTS_NOTIFICATION, "params": params}));
    }
    op.subs.borrow_mut().list = subs;
    out
}

// ---- events_history ----

pub(crate) fn history_def() -> Value {
    tool(
        "events_history",
        "The last n events of the projects in scope, oldest first: the ledger's (task.*, review.*, agent.*, lease.*, operator.*, ci.*, notify.*) and the host's (host.notify, host.seen, host.confirm_*), in the shapes events_wait returns. For a client that opens and wants recent history before it starts waiting.",
        json!({
            "n": {"type": "integer", "description": "How many events. Default 50, at most 500."},
            "project": {"type": "string", "description": "Only events of this project (name or root path)."},
            "projects": {"type": "array", "items": {"type": "string"}, "description": "Only events of these projects (names or root paths)."},
            "kinds": {"type": "array", "items": {"type": "string"}, "description": "Only these kinds or kind prefixes, e.g. [\"task\", \"ci\"]."}
        }),
        &[],
    )
}

/// Milliseconds since the epoch an event happened (ledger `at` is
/// seconds, host `at_ms` milliseconds).
fn event_ms(e: &Value) -> u64 {
    e.get("at_ms")
        .and_then(Value::as_u64)
        .or_else(|| e.get("at").and_then(Value::as_u64).map(|s| s * 1000))
        .unwrap_or(0)
}

pub(crate) fn history(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let n = match args.get("n") {
        None | Some(Value::Null) => HISTORY_N,
        Some(v) => v
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("n must be a positive whole number")?
            .min(HISTORY_MAX),
    } as usize;
    if args.contains_key("pane") {
        return Err("events_history takes no pane: it returns ledger and host events".into());
    }
    let filter = Filter::from_args(op, args)?;
    // Ledger events need no candi: a connection whose own session is
    // stopped still reads the history of every project in scope.
    let roots = match Space::load(op) {
        Ok(sp) => scope_roots(op, &sp),
        Err(_) => ledger_roots(op),
    };
    let mut events: Vec<Value> = vec![];
    for root in roots {
        let root_s = root.display().to_string();
        if !filter.projects.is_empty() && !filter.projects.contains(&root_s) {
            continue;
        }
        let Ok(l) = jg_core::SqliteLedger::open(&root) else {
            continue;
        };
        // Page back until n kept events (or the start of the log).
        let (mut before, mut kept) = (None, vec![]);
        while kept.len() < n {
            let page = l.events_page(before, 200).map_err(|e| e.to_string())?;
            let Some(last) = page.last() else { break };
            before = Some(last.seq);
            for e in page {
                if let Some(v) = board_event(&root, e).filter(|v| filter.keep(v)) {
                    kept.push(v);
                }
            }
        }
        kept.truncate(n);
        kept.reverse();
        events.extend(kept);
    }
    if let Some(path) = host_log(op) {
        let mine = op_projects(op);
        let upto = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut host: Vec<Value> = host_events(&path, 0, upto)
            .into_iter()
            .filter(|e| host_visible(&mine, e))
            .map(strip_host)
            .filter(|e| filter.keep(e))
            .collect();
        let skip = host.len().saturating_sub(n);
        events.extend(host.drain(skip..));
    }
    // Stable: same-millisecond events keep their per-source order.
    events.sort_by_key(event_ms);
    let skip = events.len().saturating_sub(n);
    Ok(pretty(&json!({"events": events.split_off(skip)})))
}

// ---- gate_log ----

pub(crate) fn gate_log_def() -> Value {
    tool(
        "gate_log",
        "The end of a task's newest gate log (the output of its accept command when task_done ran it), cut at max_bytes from the end at a line start, secrets redacted. For a task that failed its gate. Without a log file (cleaned, or the gate ran in another checkout) it answers from the ledger, which keeps the last 64 KiB of every task's last gate output (source: ledger).",
        json!({
            "task": {"type": "string", "description": "Task id."},
            "project": {"type": "string", "description": "Project name or root path. Optional when only one project is in scope."},
            "max_bytes": {"type": "integer", "description": "Read at most this much of the log's end. Default 65536, at most 524288."}
        }),
        &["task"],
    )
}

pub(crate) fn gate_log(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let task = crate::req_str(args, "task")?;
    let max = match args.get("max_bytes") {
        None | Some(Value::Null) => GATE_LOG_BYTES,
        Some(v) => v
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("max_bytes must be a positive whole number")?
            .min(GATE_LOG_MAX),
    };
    let root = resolve(op, args, false)?;
    let board = crate::operator_tools::Board::open(&root)?;
    if let Some(tail) = jg_core::gate::summary::tail_log(&board.root, &task, max) {
        return Ok(pretty(&json!({
            "task": task,
            "source": "log",
            "path": tail.path,
            "bytes": tail.bytes,
            "truncated": tail.truncated,
            "text": jg_hook::security::redact(&tail.text),
        })));
    }
    // No log file (cleaned, or the gate ran in another checkout): the
    // ledger keeps the last gate output's tail with the gate result.
    let kept = jg_core::SqliteLedger::open(&board.root)
        .and_then(|l| l.last_gate_output(&task))
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no gate log for task {task}"))?;
    let (text, cut) = jg_core::gate::output::tail(kept.text.as_bytes(), max as usize);
    Ok(pretty(&json!({
        "task": task,
        "source": "ledger",
        "path": Value::Null,
        "bytes": kept.bytes,
        "truncated": kept.truncated || cut,
        "passed": kept.passed,
        "run": kept.run,
        "exit": kept.exit,
        "at": kept.at,
        "text": jg_hook::security::redact(&text),
    })))
}

#[cfg(test)]
mod retention_tests {
    use super::*;

    #[test]
    fn cursors_are_kept_up_to_cursor_keep_then_the_oldest_resets() {
        let mut st = EventsState::default();
        let first = st.store(Snap::default());
        for _ in 1..CURSOR_KEEP {
            st.store(Snap::default());
        }
        assert!(st.get(&first).is_some(), "the last CURSOR_KEEP are kept");
        let last = st.store(Snap::default());
        assert!(st.get(&first).is_none(), "the oldest is dropped");
        assert!(st.get(&last).is_some());
        assert!(st.get("c0").is_none() && st.get("bogus").is_none());
        // The documented number is the constant.
        let desc = def()["description"].as_str().unwrap().to_string();
        assert!(desc.contains(&format!("the last {CURSOR_KEEP} ")), "{desc}");
    }
}
