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

/// One look at the session.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snap {
    /// id → (label, focused)
    ws: BTreeMap<String, (String, bool)>,
    /// id → (workspace, label, focused)
    tabs: BTreeMap<String, (String, String, bool)>,
    /// id → (workspace, tab, agent status, focused)
    panes: BTreeMap<String, (String, String, String, bool)>,
    /// project root → last ledger event seq
    seqs: BTreeMap<PathBuf, i64>,
    project_of: HashMap<String, PathBuf>,
}

/// The operator server's cursors.
#[derive(Debug, Default)]
pub struct EventsState {
    next: u64,
    snaps: VecDeque<(u64, Snap)>,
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
        "Wait (long-poll) for what changed since `cursor`: candi events (workspace.created/closed/focused/renamed, tab.created/closed/focused/renamed, pane.created/closed/focused, pane.agent_status_changed, pane.output_matched) and the ledger's events (task.*, review.*, agent.*, lease.*, operator.* — operator actions) of the projects in scope, all behind one cursor. Returns {cursor, events}; pass the cursor to the next call. Without cursor it starts now.",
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

/// Snapshot now. `prev` gives the ledger seqs to read on from.
pub(crate) fn snapshot(op: &Operator, prev: Option<&Snap>) -> Result<Snap, String> {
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
        snap.tabs.insert(
            s(&t, "tab_id").into(),
            (
                s(&t, "workspace_id").into(),
                s(&t, "label").into(),
                t.get("focused").and_then(Value::as_bool).unwrap_or(false),
            ),
        );
    }
    for p in sp.panes(op)? {
        snap.panes.insert(
            s(&p, "pane_id").into(),
            (
                s(&p, "workspace_id").into(),
                s(&p, "tab_id").into(),
                s(&p, "agent_status").into(),
                p.get("focused").and_then(Value::as_bool).unwrap_or(false),
            ),
        );
    }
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
    for (id, (ws, tab, status, focused)) in &b.panes {
        match a.panes.get(id) {
            None => out.push(ev("pane.created", ws, json!({"pane": id, "tab": tab}))),
            Some((_, _, st0, f0)) => {
                if st0 != status {
                    out.push(ev(
                        "pane.agent_status_changed",
                        ws,
                        json!({"pane": id, "tab": tab, "from": st0, "agent_status": status}),
                    ));
                }
                if *focused && !f0 {
                    out.push(ev("pane.focused", ws, json!({"pane": id, "tab": tab})));
                }
            }
        }
    }
    for (id, (ws, tab, _, _)) in a.panes.iter().filter(|(id, _)| !b.panes.contains_key(*id)) {
        out.push(ev("pane.closed", ws, json!({"pane": id, "tab": tab})));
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

struct Filter {
    project: Option<String>,
    kinds: Vec<String>,
    pane: Option<String>,
}

impl Filter {
    fn keep(&self, e: &Value) -> bool {
        let kind = s(e, "kind");
        self.project.as_deref().is_none_or(|p| s(e, "project") == p)
            && self.pane.as_deref().is_none_or(|p| s(e, "pane") == p)
            && (self.kinds.is_empty()
                || self.kinds.iter().any(|k| {
                    let k = k.trim_end_matches('.');
                    kind == k || kind.starts_with(&format!("{k}."))
                }))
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
    let base = match known {
        Some(b) => b,
        None => snapshot(op, None)?,
    };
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
        let now = snapshot(op, Some(&base))?;
        let mut events: Vec<Value> = diff(&base, &now);
        events.extend(board_events(&base, &now));
        events.retain(|e| filter.keep(e));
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
