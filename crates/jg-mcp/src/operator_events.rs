//! `events_wait`: a long-poll over the operator's candi session and the
//! boards in scope.
//!
//! Each call compares a snapshot of the session (workspaces, tabs, panes
//! and their agent status, in scope only) and the ledger event sequence of
//! each project in scope against the snapshot its `cursor` names, and
//! returns the differences as events plus a new cursor. Snapshots live in
//! the operator server's memory (the last [`KEEP`]); an unknown cursor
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
use crate::operator::Operator;
use crate::operator_candi::Space;
use crate::operator_tools::resolve;
use crate::{opt_str, pretty, str_list, tool, ToolOut};
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Snapshots kept for cursors.
pub const KEEP: usize = 32;
/// Default and largest `timeout` (seconds).
pub const TIMEOUT: u64 = 30;
pub const TIMEOUT_MAX: u64 = 60;
/// Board event kinds `events_wait` reports (prefixes).
pub const BOARD_KINDS: &[&str] = &["task.", "review.", "agent.", "lease.", "operator."];
/// At most one `pane.output` per pane this often (4 per second).
pub const OUTPUT_EVERY: Duration = Duration::from_millis(250);
/// The host event log's file name, in the session's operator dir.
pub const HOST_LOG: &str = "events.jsonl";
/// The host log is rotated (renamed to `.old`) past this size.
const HOST_LOG_MAX: u64 = 1 << 20;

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
}

impl EventsState {
    fn store(&mut self, snap: Snap) -> String {
        self.next += 1;
        self.snaps.push_back((self.next, snap));
        while self.snaps.len() > KEEP {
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
        "Wait (long-poll) for what changed since `cursor`: candi events (workspace.created/closed/focused/renamed, tab.created/closed/focused/renamed/moved, layout.changed (a tab's split tree; read it with layout_get), pane.created/closed/focused, pane.agent_status_changed, pane.program_status_changed, pane.title, pane.cwd, pane.process (foreground program started/exited), pane.output (new output, no content, at most 4/s per pane), pane.output_matched), host events (host.notify, host.confirm_pending, host.confirm_resolved) and the ledger's events (task.*, review.*, agent.*, lease.*, operator.* — operator actions) of the projects in scope, all behind one cursor. Returns {cursor, events}; pass the cursor to the next call. Without cursor it starts now.",
        json!({
            "cursor": {"type": "string", "description": "The cursor the previous call returned."},
            "timeout": {"type": "integer", "description": "Seconds to wait for an event. Default 30, at most 60; 0 returns at once."},
            "project": {"type": "string", "description": "Only events of this project (name or root path)."},
            "kinds": {"type": "array", "items": {"type": "string"}, "description": "Only these kinds or kind prefixes, e.g. [\"pane.agent_status_changed\", \"task\"]."},
            "pane": {"type": "string", "description": "Only events of this pane."},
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
    pub(crate) fn load(op: &Operator, panes: &[Value]) -> PaneExtras {
        let mut records = HashMap::new();
        if let Ok(r) = op.candi("pane.program_status", json!({})) {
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
            if let Ok(r) = op.candi("pane.process_info", json!({"pane_id": id})) {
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
    if op.candi.is_some() {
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

/// Snapshot now. `prev` gives the ledger seqs to read on from; `output`:
/// also hash each pane's visible screen (for `pane.output`).
pub(crate) fn snapshot_with(
    op: &Operator,
    prev: Option<&Snap>,
    output: bool,
) -> Result<Snap, String> {
    let sp = Space::load(op)?;
    let mut snap = Snap {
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
        if let Ok(l) = op.candi("layout.export", json!({"tab_id": id})) {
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
    let extras = PaneExtras::load(op, &panes);
    for p in &panes {
        let id = s(p, "pane_id");
        let output = if output {
            op.candi(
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
    let mut roots: Vec<PathBuf> = sp.project_of.values().cloned().collect();
    roots.extend(op.cfg.projects.iter().cloned());
    roots.sort();
    roots.dedup();
    for root in roots.into_iter().filter(|r| r.join(".jonggrang").is_dir()) {
        let after = prev.and_then(|p| p.seqs.get(&root).copied()).unwrap_or(0);
        let seq = last_seq(&root, after);
        snap.seqs.insert(root, seq);
    }
    Ok(snap)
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
            if let Some((pid, name, cmd)) = &p0.process {
                out.push(ev(
                    "pane.process",
                    ws,
                    json!({"pane": id, "tab": tab, "state": "exited", "pid": pid, "name": name,
                           "cmdline": cmd, "exit_code": Value::Null}),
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
            if e.seq > *upto || !BOARD_KINDS.iter().any(|k| e.kind.starts_with(k)) {
                continue;
            }
            // events_wait's own log entries would wake every next wait.
            if e.kind == crate::operator::CALL_EVENT
                && e.data.get("tool").and_then(Value::as_str) == Some("events_wait")
            {
                continue;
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
            out.push(v);
        }
    }
    out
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

struct Filter {
    project: Option<String>,
    kinds: Vec<String>,
    pane: Option<String>,
}

impl Filter {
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
        self.project.as_deref().is_none_or(|p| s(e, "project") == p)
            && self.pane.as_deref().is_none_or(|p| s(e, "pane") == p)
            && self.wants(kind)
    }
}

pub(crate) fn wait(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => TIMEOUT,
        Some(v) => v
            .as_u64()
            .ok_or("timeout must be a whole number of seconds")?
            .min(TIMEOUT_MAX),
    };
    let project = match opt_str(args, "project")?.filter(|p| !p.trim().is_empty()) {
        Some(_) => Some(resolve(op, args, false)?.display().to_string()),
        None => None,
    };
    let filter = Filter {
        project,
        kinds: str_list(args, "kinds")?,
        pane: opt_str(args, "pane")?.filter(|p| !p.trim().is_empty()),
    };
    let output = opt_str(args, "output")?.filter(|o| !o.is_empty());
    let start = Instant::now();
    let deadline = start + Duration::from_secs(timeout);
    let cursor = opt_str(args, "cursor")?.filter(|c| !c.trim().is_empty());
    let known = cursor.as_deref().and_then(|c| op.events.borrow().get(c));
    let reset = cursor.is_some() && known.is_none();
    let want_output = filter.wants("pane.output");
    let mut base = match known {
        Some(b) => b,
        None => snapshot_with(op, None, want_output)?,
    };
    if want_output && base.panes.values().any(|p| p.output.is_none()) {
        // The cursor came from a call that did not read screens: take
        // today's screens as the baseline.
        let now = snapshot_with(op, Some(&base), true)?;
        for (id, p) in base.panes.iter_mut() {
            if p.output.is_none() {
                p.output = now.panes.get(id).and_then(|n| n.output);
            }
        }
    }
    let log = host_log(op);
    let mut matched = vec![];
    if let Some(re) = output {
        let pane = filter
            .pane
            .clone()
            .ok_or("output needs pane: the pane whose output to match")?;
        Space::load(op)?.pane(op, &pane)?;
        let r = op.candi(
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
            matched
                .push(json!({"kind": "pane.output_matched", "pane": pane, "matched_line": line}));
        }
    }
    loop {
        let mut now = snapshot_with(op, Some(&base), want_output)?;
        let mut events: Vec<Value> = diff(&base, &now);
        events.extend(board_events(&base, &now));
        if let (Some(path), Some(from), Some(upto)) = (&log, base.host_off, now.host_off) {
            if upto != from {
                let mine = op_projects(op);
                events.extend(
                    host_events(path, from, upto)
                        .into_iter()
                        .filter(|e| host_visible(&mine, e))
                        .map(|mut e| {
                            if let Value::Object(o) = &mut e {
                                o.remove("scope");
                                o.remove("args");
                            }
                            e
                        }),
                );
            }
        }
        events.retain(|e| filter.keep(e));
        throttle_output(
            &mut op.events.borrow_mut().last_output,
            &base,
            &mut now,
            &mut events,
            Instant::now(),
        );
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
        let left = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(op.poll.min(left));
    }
}
