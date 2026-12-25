//! `jonggrang report`: a session report built from the ledger's event log.
//!
//! Per task: title, assignees, claimed→done wall time, gate runs and
//! failures (with the failing check's tail while the task still holds it),
//! waits, handoffs, review rejections and the commit. Per agent: tasks done
//! and busy time (holding a task, minus waits). Totals for the window.
//!
//! The window is the session: from the last `jonggrang up` (its burst of
//! `agent.started` events) by default, `--since <seq|RFC3339|2h>` or `--all`.
//! Output: a text table, `--json`, or `--html <file>` (one self-contained
//! page, no scripts, light and dark).
//!
//! Usage (tokens and cost per agent and task) comes from the ledger's usage
//! totals, which the hook records from each harness's session file. It
//! covers the whole ledger, not the window.
use crate::project::Project;
use crate::style::{bold, dim, pad, red, trunc};
use anyhow::{bail, Context};
use jg_hook::usage::{fmt_cost, fmt_tokens};
use jg_proto::{AgentInfo, Event, Ledger, Task, Usage, UsageRow};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

/// Options of `jonggrang report`.
#[derive(clap::Args, Debug, Default, Clone)]
pub struct ReportArgs {
    /// Start of the window: an event seq (events after it), an RFC 3339
    /// time (2026-12-22T09:00:00Z) or a duration back from now (90m, 2h,
    /// 1d, 1h30m). Default: the last `jonggrang up`.
    #[arg(long, value_name = "WHEN", conflicts_with = "all")]
    pub since: Option<String>,
    /// The whole event log.
    #[arg(long)]
    pub all: bool,
    /// Also write a self-contained HTML report to this file.
    #[arg(long, value_name = "FILE")]
    pub html: Option<PathBuf>,
}

/// Print the report (`json`: the global `--json` flag).
pub fn run(p: &Project, args: &ReportArgs, json: bool) -> anyhow::Result<()> {
    let events = p.ledger.events_since(0).context("read events")?;
    let tasks = p.ledger.list_tasks(None).context("list tasks")?;
    let agents = p.ledger.list_agents().unwrap_or_default();
    let names = name_map(&agents);
    let now = crate::style::now();
    let window = pick_window(args, &events, now)?;
    let mut r = build(&events, &tasks, &names, window, now);
    r.usage = usage_summary(&p.ledger.usage_totals().unwrap_or_default(), &agents);
    if let Some(path) = &args.html {
        std::fs::write(path, html(&r, &p.name()))
            .with_context(|| format!("write {}", path.display()))?;
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&to_json(&r))?);
    } else {
        print!("{}", text(&r));
        if let Some(path) = &args.html {
            println!("{}", dim(&format!("HTML report: {}", path.display())));
        }
    }
    Ok(())
}

// ───────────────────────────── window ─────────────────────────────

/// Which events the report covers.
#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    All,
    /// Events with seq > N.
    AfterSeq(i64),
    /// The last `jonggrang up`: events from this seq (its first
    /// `agent.started`) on.
    SinceUp(i64),
    /// Events at or after this unix time.
    FromTime(i64),
}

impl Window {
    fn contains(&self, e: &Event) -> bool {
        match self {
            Window::All => true,
            Window::AfterSeq(s) => e.seq > *s,
            Window::SinceUp(s) => e.seq >= *s,
            Window::FromTime(t) => e.at >= *t,
        }
    }
}

/// `agent.started` events of one `up` lie within this many seconds of the
/// previous one.
const UP_BURST_SECS: i64 = 120;

fn pick_window(args: &ReportArgs, events: &[Event], now: i64) -> anyhow::Result<Window> {
    if args.all {
        return Ok(Window::All);
    }
    match &args.since {
        Some(s) => parse_since(s, now),
        None => Ok(last_up(events).map(Window::SinceUp).unwrap_or(Window::All)),
    }
}

/// Seq of the first `agent.started` of the last `jonggrang up` (only `up`
/// emits that kind); None when the team was never brought up.
/// One `up` is a burst: no task activity between its starts, and each
/// within [`UP_BURST_SECS`] of the previous one.
pub fn last_up(events: &[Event]) -> Option<i64> {
    let mut first: Option<&Event> = None;
    for e in events.iter().rev() {
        if e.kind == "agent.started" {
            match first {
                Some(f) if f.at - e.at > UP_BURST_SECS => break,
                _ => first = Some(e),
            }
        } else if first.is_some() && e.kind.starts_with("task.") {
            break;
        }
    }
    first.map(|e| e.seq)
}

/// `--since`: a seq, an RFC 3339 time or a duration back from `now`.
pub fn parse_since(s: &str, now: i64) -> anyhow::Result<Window> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        return Ok(Window::AfterSeq(n.max(0)));
    }
    if let Some(t) = parse_rfc3339(s) {
        return Ok(Window::FromTime(t));
    }
    if let Some(d) = parse_duration(s) {
        return Ok(Window::FromTime(now - d));
    }
    bail!("--since {s:?}: expected an event seq, an RFC 3339 time (2026-12-22T09:00:00Z) or a duration (90m, 2h, 1d)")
}

/// `1h30m`, `90m`, `2d`, `45s`, `1w` → seconds.
pub fn parse_duration(s: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut num = String::new();
    let mut any = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let unit = match c {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86400,
            'w' => 7 * 86400,
            _ => return None,
        };
        let n: i64 = num.parse().ok()?;
        total = total.checked_add(n.checked_mul(unit)?)?;
        num.clear();
        any = true;
    }
    (any && num.is_empty()).then_some(total)
}

/// `YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)` (a space for `T`, and a bare
/// date meaning midnight UTC, are accepted) → unix seconds.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        t.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| t.parse().ok())?
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    if b.len() == 10 {
        return Some(days * 86400);
    }
    if !matches!(b[10], b'T' | b't' | b' ') || b.len() < 19 || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut i = 19;
    if b.get(i) == Some(&b'.') {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    let off = match b.get(i)? {
        b'Z' | b'z' if b.len() == i + 1 => 0,
        c @ (b'+' | b'-') if b.len() == i + 6 && b[i + 3] == b':' => {
            let o = num(i + 1..i + 3)? * 3600 + num(i + 4..i + 6)? * 60;
            if *c == b'+' {
                o
            } else {
                -o
            }
        }
        _ => return None,
    };
    Some(days * 86400 + h * 3600 + mi * 60 + sec - off)
}

/// Days since 1970-01-01 (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

/// Unix seconds → `2026-12-22 09:05:03Z`.
pub fn fmt_time(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// Seconds → `42s`, `5m03s`, `2h07m`.
pub fn fmt_dur(s: i64) -> String {
    let s = s.max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{}h{:02}m", s / 3600, s / 60 % 60)
    }
}

// ───────────────────────────── model ─────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Gap {
    pub at: i64,
    pub end: Option<i64>,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct TaskReport {
    pub id: String,
    pub title: String,
    pub status: String,
    pub assignees: Vec<String>,
    pub first_at: i64,
    pub last_at: i64,
    pub claimed_at: Option<i64>,
    pub done_at: Option<i64>,
    pub gate_runs: usize,
    pub gate_failures: usize,
    /// Tail of the failing gate's output, while the task's note still holds it.
    pub failure_tail: Option<String>,
    pub fail_ats: Vec<i64>,
    pub waits: Vec<Gap>,
    pub handoffs: Vec<Value>,
    pub rejections: Vec<Value>,
    pub blocks: usize,
    pub commit: Option<String>,
    /// `task cancel`: who and why.
    pub cancel: Option<Value>,
}

impl TaskReport {
    pub fn wall(&self) -> Option<i64> {
        Some(self.done_at? - self.claimed_at?)
    }
}

#[derive(Debug, Clone, Default)]
pub struct AgentReport {
    pub name: String,
    pub tasks_done: Vec<String>,
    pub busy: i64,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub window: Window,
    pub from_at: Option<i64>,
    pub to_at: i64,
    pub events: usize,
    pub tasks: Vec<TaskReport>,
    pub agents: Vec<AgentReport>,
    /// Tokens and cost, whole ledger (filled in by `run`).
    pub usage: UsageSummary,
}

/// Usage per agent and per task.
#[derive(Debug, Clone, Default)]
pub struct UsageSummary {
    /// Every known agent by name; `None`: its harness reported nothing.
    pub agents: Vec<(String, Option<Usage>)>,
    /// Per task id, most tokens first.
    pub tasks: Vec<(String, Usage)>,
    /// Used while holding no task.
    pub no_task: Option<Usage>,
    pub total: Usage,
}

/// Sum the ledger's usage rows per agent (all `agents`, in ledger order)
/// and per task.
pub fn usage_summary(rows: &[UsageRow], agents: &[AgentInfo]) -> UsageSummary {
    let mut per_agent: HashMap<&str, Usage> = HashMap::new();
    let mut per_task: BTreeMap<&str, Usage> = BTreeMap::new();
    let mut no_task: Option<Usage> = None;
    let mut total = Usage::default();
    for r in rows {
        let a = per_agent.entry(r.agent.as_str()).or_default();
        *a = a.add(&r.usage);
        match &r.task_id {
            Some(t) => {
                let e = per_task.entry(t.as_str()).or_default();
                *e = e.add(&r.usage);
            }
            None => no_task = Some(no_task.unwrap_or_default().add(&r.usage)),
        }
        total = total.add(&r.usage);
    }
    let mut out_agents: Vec<(String, Option<Usage>)> = agents
        .iter()
        .map(|a| (a.name.clone(), per_agent.remove(a.id.as_str())))
        .collect();
    // Rows of agents the ledger no longer lists (forgotten): by id.
    let mut rest: Vec<_> = per_agent.into_iter().collect();
    rest.sort_by(|a, b| a.0.cmp(b.0));
    out_agents.extend(rest.into_iter().map(|(id, u)| (id.to_string(), Some(u))));
    let mut tasks: Vec<(String, Usage)> = per_task
        .into_iter()
        .map(|(t, u)| (t.to_string(), u))
        .collect();
    tasks.sort_by(|a, b| b.1.tokens().cmp(&a.1.tokens()).then(a.0.cmp(&b.0)));
    UsageSummary {
        agents: out_agents,
        tasks,
        no_task,
        total,
    }
}

fn usage_json(u: &Usage) -> Value {
    json!({
        "tokens": u.tokens(),
        "input": u.input,
        "output": u.output,
        "cache_read": u.cache_read,
        "cache_write": u.cache_write,
        "cost_usd": u.cost_usd,
    })
}

/// Agent id, current name and former names → current name.
fn name_map(agents: &[jg_proto::AgentInfo]) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for a in agents {
        m.insert(a.id.clone(), a.name.clone());
        for al in &a.aliases {
            m.entry(al.clone()).or_insert_with(|| a.name.clone());
        }
        m.insert(a.name.clone(), a.name.clone());
    }
    m
}

const TAIL_LINES: usize = 8;

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Events that end an agent's hold on a task.
fn ends_hold(kind: &str) -> bool {
    matches!(
        kind,
        "task.approval"
            | "task.done"
            | "task.review"
            | "task.blocked"
            | "task.queued"
            | "task.handed"
            | "task.reclaimed"
            | "task.cancelled"
    )
}

/// Build the report for the events in `window` (`now` closes open spans).
pub fn build(
    events: &[Event],
    tasks: &[Task],
    names: &HashMap<String, String>,
    window: Window,
    now: i64,
) -> Report {
    let name = |a: &str| names.get(a).cloned().unwrap_or_else(|| a.to_string());
    let by_id: HashMap<&str, &Task> = tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let evs: Vec<&Event> = events.iter().filter(|e| window.contains(e)).collect();

    let mut order: Vec<String> = Vec::new();
    let mut per: HashMap<String, TaskReport> = HashMap::new();
    let mut agents: BTreeMap<String, AgentReport> = BTreeMap::new();
    // task → (agent, since) while an agent holds it.
    let mut held: HashMap<String, (String, i64)> = HashMap::new();
    let mut waiting_since: HashMap<String, i64> = HashMap::new();

    for e in &evs {
        let Some(tid) = e.task_id.as_deref() else {
            continue;
        };
        if !(e.kind.starts_with("task.") || e.kind.starts_with("review.")) {
            continue;
        }
        let who = e.agent.as_deref().map(&name);
        let tr = per.entry(tid.to_string()).or_insert_with(|| {
            order.push(tid.to_string());
            let t = by_id.get(tid);
            TaskReport {
                id: tid.to_string(),
                title: t
                    .map(|t| t.title.clone())
                    .or_else(|| e.data["title"].as_str().map(str::to_string))
                    .unwrap_or_default(),
                status: t
                    .map(|t| t.status.as_str().to_string())
                    .unwrap_or_else(|| "gone".into()),
                first_at: e.at,
                ..Default::default()
            }
        });
        tr.last_at = e.at;
        let d = &e.data;
        let str_of = |k: &str| d[k].as_str().map(str::to_string);
        let add_assignee = |tr: &mut TaskReport| {
            if let Some(w) = &who {
                if !tr.assignees.contains(w) {
                    tr.assignees.push(w.clone());
                }
            }
        };
        match e.kind.as_str() {
            "task.claimed" => {
                add_assignee(tr);
                tr.claimed_at.get_or_insert(e.at);
                if let Some(w) = &who {
                    held.insert(tid.to_string(), (w.clone(), e.at));
                }
            }
            "task.running" => add_assignee(tr),
            "task.approval" => {
                tr.gate_runs += 1;
                tr.done_at = Some(e.at);
                tr.commit = str_of("commit").or(tr.commit.take());
                if let Some(w) = &who {
                    let a = agents.entry(w.clone()).or_default();
                    if !a.tasks_done.iter().any(|x| x == tid) {
                        a.tasks_done.push(tid.to_string());
                    }
                }
            }
            "task.done" => {
                if d["approved_by"].is_null() {
                    // Passed its gate with no reviewer on the team.
                    tr.gate_runs += 1;
                    if let Some(w) = &who {
                        let a = agents.entry(w.clone()).or_default();
                        if !a.tasks_done.iter().any(|x| x == tid) {
                            a.tasks_done.push(tid.to_string());
                        }
                    }
                }
                tr.done_at = Some(e.at);
                tr.commit = str_of("commit").or(tr.commit.take());
            }
            "task.review" if d["gate"] == "failed" => {
                tr.gate_runs += 1;
                tr.gate_failures += 1;
                tr.fail_ats.push(e.at);
            }
            "task.waiting" => {
                let on = match (str_of("on"), str_of("path")) {
                    (Some(t), _) => format!("on {t}"),
                    (None, Some(p)) => format!("on path {p}"),
                    _ => String::new(),
                };
                let reason = str_of("reason").unwrap_or_default();
                tr.waits.push(Gap {
                    at: e.at,
                    end: None,
                    detail: [on, reason]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(": "),
                });
                waiting_since.insert(tid.to_string(), e.at);
            }
            "task.resumed" => {
                if let Some(w) = tr.waits.iter_mut().rev().find(|w| w.end.is_none()) {
                    w.end = Some(e.at);
                }
                if let (Some(since), Some((agent, _))) = (waiting_since.remove(tid), held.get(tid))
                {
                    agents.entry(agent.clone()).or_default().busy -= e.at - since;
                }
            }
            "task.handed" => tr.handoffs.push(json!({
                "at": e.at,
                "from": who,
                "to": d["to"].as_str().map(&name),
                "note": d["note"],
            })),
            "task.rejected" => {
                tr.done_at = None;
                tr.rejections.push(json!({
                    "at": e.at,
                    "by": d["rejected_by"].as_str().map(&name),
                    "reason": d["reason"],
                }));
            }
            "task.blocked" => tr.blocks += 1,
            "task.cancelled" => {
                tr.cancel = Some(json!({
                    "at": e.at,
                    "by": who,
                    "reason": d["reason"],
                }))
            }
            _ => {}
        }
        if ends_hold(&e.kind) {
            // A wait ends with the hold even without a `task.resumed`.
            for w in tr.waits.iter_mut().filter(|w| w.end.is_none()) {
                w.end = Some(e.at);
            }
            if let Some((agent, since)) = held.remove(tid) {
                let a = agents.entry(agent).or_default();
                a.busy += e.at - since;
                if let Some(ws) = waiting_since.remove(tid) {
                    a.busy -= e.at - ws;
                }
            }
        }
    }
    // Still held at the end of the window.
    for (tid, (agent, since)) in held {
        let a = agents.entry(agent).or_default();
        a.busy += now - since;
        if let Some(ws) = waiting_since.get(&tid) {
            a.busy -= now - ws;
        }
    }
    let mut out: Vec<TaskReport> = order.into_iter().filter_map(|id| per.remove(&id)).collect();
    for tr in &mut out {
        if tr.gate_failures > 0 && tr.status == "review" {
            tr.failure_tail = by_id
                .get(tr.id.as_str())
                .and_then(|t| t.note.as_deref())
                .map(|n| tail(n, TAIL_LINES))
                .filter(|s| !s.is_empty());
        }
    }
    let agents = agents
        .into_iter()
        .map(|(n, mut a)| {
            a.name = n;
            a.busy = a.busy.max(0);
            a
        })
        .collect();
    Report {
        window,
        from_at: evs.first().map(|e| e.at),
        to_at: evs.last().map_or(now, |e| e.at.max(now)),
        events: evs.len(),
        tasks: out,
        agents,
        usage: UsageSummary::default(),
    }
}

// ───────────────────────────── output ─────────────────────────────

fn window_label(w: &Window) -> String {
    match w {
        Window::All => "the whole event log".into(),
        Window::AfterSeq(s) => format!("events after seq {s}"),
        Window::SinceUp(s) => format!("since the last `jonggrang up` (seq {s})"),
        Window::FromTime(t) => format!("since {}", fmt_time(*t)),
    }
}

struct Totals {
    tasks: usize,
    done: usize,
    cancelled: usize,
    gate_runs: usize,
    gate_failures: usize,
    waits: usize,
    handoffs: usize,
    rejections: usize,
    commits: usize,
}

fn totals(r: &Report) -> Totals {
    let sum = |f: fn(&TaskReport) -> usize| r.tasks.iter().map(f).sum();
    Totals {
        tasks: r.tasks.len(),
        done: r.tasks.iter().filter(|t| t.done_at.is_some()).count(),
        cancelled: r.tasks.iter().filter(|t| t.status == "cancelled").count(),
        gate_runs: sum(|t| t.gate_runs),
        gate_failures: sum(|t| t.gate_failures),
        waits: sum(|t| t.waits.len()),
        handoffs: sum(|t| t.handoffs.len()),
        rejections: sum(|t| t.rejections.len()),
        commits: r.tasks.iter().filter(|t| t.commit.is_some()).count(),
    }
}

/// The JSON form (`--json`).
pub fn to_json(r: &Report) -> Value {
    let t = totals(r);
    json!({
        "session": {
            "window": match &r.window {
                Window::All => json!({"all": true}),
                Window::AfterSeq(s) => json!({"after_seq": s}),
                Window::SinceUp(s) => json!({"since_up_seq": s}),
                Window::FromTime(t) => json!({"from_time": t}),
            },
            "from_at": r.from_at,
            "to_at": r.to_at,
            "events": r.events,
        },
        "tasks": r.tasks.iter().map(|t| json!({
            "id": t.id,
            "title": t.title,
            "status": t.status,
            "assignees": t.assignees,
            "claimed_at": t.claimed_at,
            "done_at": t.done_at,
            "wall_secs": t.wall(),
            "gate_runs": t.gate_runs,
            "gate_failures": t.gate_failures,
            "failure_tail": t.failure_tail,
            "waits": t.waits.iter().map(|w| json!({
                "at": w.at, "end": w.end, "detail": w.detail,
            })).collect::<Vec<_>>(),
            "handoffs": t.handoffs,
            "rejections": t.rejections,
            "blocks": t.blocks,
            "commit": t.commit,
            "cancel": t.cancel,
        })).collect::<Vec<_>>(),
        "agents": r.agents.iter().map(|a| json!({
            "name": a.name,
            "tasks_done": a.tasks_done.len(),
            "tasks": a.tasks_done,
            "busy_secs": a.busy,
        })).collect::<Vec<_>>(),
        "totals": {
            "tasks": t.tasks,
            "done": t.done,
            "cancelled": t.cancelled,
            "gate_runs": t.gate_runs,
            "gate_failures": t.gate_failures,
            "waits": t.waits,
            "handoffs": t.handoffs,
            "rejections": t.rejections,
            "commits": t.commits,
            "span_secs": r.from_at.map(|f| r.to_at - f),
        },
        "usage": {
            "agents": r.usage.agents.iter().map(|(n, u)| {
                let mut v = u.as_ref().map(usage_json).unwrap_or_else(|| json!({"tokens": null, "cost_usd": null}));
                v["name"] = json!(n);
                v
            }).collect::<Vec<_>>(),
            "tasks": r.usage.tasks.iter().map(|(t, u)| {
                let mut v = usage_json(u);
                v["id"] = json!(t);
                v
            }).collect::<Vec<_>>(),
            "no_task": r.usage.no_task.as_ref().map(usage_json),
            "total": usage_json(&r.usage.total),
        },
    })
}

fn short_commit(c: &Option<String>) -> String {
    c.as_deref()
        .map(|c| c.chars().take(8).collect())
        .unwrap_or_else(|| "-".into())
}

/// The plain text form.
pub fn text(r: &Report) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let span = r.from_at.map(|f| {
        format!(
            "{} → {} ({})",
            fmt_time(f),
            fmt_time(r.to_at),
            fmt_dur(r.to_at - f)
        )
    });
    let _ = writeln!(
        o,
        "{} {} · {} events{}",
        bold("Session report:"),
        window_label(&r.window),
        r.events,
        span.map(|s| format!(" · {s}")).unwrap_or_default()
    );
    if r.tasks.is_empty() {
        let _ = writeln!(o, "{}", dim("No task activity in this window."));
    } else {
        let iw = r
            .tasks
            .iter()
            .map(|t| t.id.chars().count())
            .max()
            .unwrap_or(4)
            .max(4);
        let aw = r
            .tasks
            .iter()
            .map(|t| t.assignees.join(",").chars().count())
            .max()
            .unwrap_or(8)
            .clamp(8, 24);
        let _ = writeln!(
            o,
            "\n{}",
            bold(&format!(
                "{} {} {} {} {} {} {} {} {} {} TITLE",
                pad("TASK", iw),
                pad("STATUS", 9),
                pad("ASSIGNEE", aw),
                pad("WALL", 7),
                pad("GATES", 5),
                pad("FAIL", 4),
                pad("WAITS", 5),
                pad("HAND", 4),
                pad("REJ", 3),
                pad("COMMIT", 8),
            ))
        );
        for t in &r.tasks {
            let fail = t.gate_failures.to_string();
            let _ = writeln!(
                o,
                "{} {} {} {} {} {} {} {} {} {} {}",
                pad(&t.id, iw),
                pad(&t.status, 9),
                pad(&trunc(&t.assignees.join(","), aw), aw),
                pad(&t.wall().map(fmt_dur).unwrap_or_else(|| "-".into()), 7),
                pad(&t.gate_runs.to_string(), 5),
                pad(
                    &if t.gate_failures > 0 {
                        red(&fail)
                    } else {
                        fail
                    },
                    4
                ),
                pad(&t.waits.len().to_string(), 5),
                pad(&t.handoffs.len().to_string(), 4),
                pad(&t.rejections.len().to_string(), 3),
                pad(&short_commit(&t.commit), 8),
                t.title
            );
        }
        let details: Vec<&TaskReport> = r
            .tasks
            .iter()
            .filter(|t| {
                t.failure_tail.is_some()
                    || !t.waits.is_empty()
                    || !t.handoffs.is_empty()
                    || !t.rejections.is_empty()
                    || t.cancel.is_some()
            })
            .collect();
        if !details.is_empty() {
            let _ = writeln!(o, "\n{}", bold("Details"));
        }
        for t in details {
            let _ = writeln!(o, "{}", bold(&t.id));
            for w in &t.waits {
                let len = w
                    .end
                    .map(|e| fmt_dur(e - w.at))
                    .unwrap_or_else(|| "open".into());
                let _ = writeln!(o, "  wait {len}: {}", w.detail);
            }
            for h in &t.handoffs {
                let _ = writeln!(
                    o,
                    "  handoff {} → {}: {}",
                    h["from"].as_str().unwrap_or("?"),
                    h["to"].as_str().unwrap_or("anyone"),
                    h["note"].as_str().unwrap_or("")
                );
            }
            for j in &t.rejections {
                let _ = writeln!(
                    o,
                    "  rejected by {}: {}",
                    j["by"].as_str().unwrap_or("?"),
                    j["reason"].as_str().unwrap_or("")
                );
            }
            if let Some(c) = &t.cancel {
                let _ = writeln!(
                    o,
                    "  ⊘ cancelled by {}: {}",
                    c["by"].as_str().unwrap_or("?"),
                    c["reason"].as_str().unwrap_or("")
                );
            }
            if let Some(tail) = &t.failure_tail {
                let _ = writeln!(o, "  {}", red("failing gate (tail):"));
                for l in tail.lines() {
                    let _ = writeln!(o, "    {l}");
                }
            }
        }
    }
    if !r.agents.is_empty() {
        let nw = r
            .agents
            .iter()
            .map(|a| a.name.chars().count())
            .max()
            .unwrap_or(5)
            .max(5);
        let _ = writeln!(
            o,
            "\n{}",
            bold(&format!("{} {} BUSY", pad("AGENT", nw), pad("DONE", 4)))
        );
        for a in &r.agents {
            let _ = writeln!(
                o,
                "{} {} {}",
                pad(&a.name, nw),
                pad(&a.tasks_done.len().to_string(), 4),
                fmt_dur(a.busy)
            );
        }
    }
    usage_text(&mut o, &r.usage);
    let t = totals(r);
    let _ = writeln!(
        o,
        "\n{} {} tasks, {} done{}, {} commits · gates {} run / {} failed · {} waits · {} handoffs · {} rejections",
        bold("Totals:"),
        t.tasks,
        t.done,
        if t.cancelled > 0 {
            format!(", ⊘ {} cancelled", t.cancelled)
        } else {
            String::new()
        },
        t.commits,
        t.gate_runs,
        t.gate_failures,
        t.waits,
        t.handoffs,
        t.rejections
    );
    o
}

/// Usage cells: tokens, input, output, cache read, cache write, cost.
/// `None` (no data) shows `—` in each.
fn usage_cells(u: Option<&Usage>) -> [String; 6] {
    match u {
        Some(u) => [
            fmt_tokens(u.tokens()),
            fmt_tokens(u.input),
            fmt_tokens(u.output),
            fmt_tokens(u.cache_read),
            fmt_tokens(u.cache_write),
            fmt_cost(u.cost_usd),
        ],
        None => std::array::from_fn(|_| "—".to_string()),
    }
}

/// The usage tables of the text report.
fn usage_text(o: &mut String, us: &UsageSummary) {
    use std::fmt::Write;
    if us.agents.is_empty() && us.tasks.is_empty() {
        return;
    }
    let mut rows: Vec<(String, Option<&Usage>)> = vec![];
    let section = |o: &mut String, head: &str, rows: &[(String, Option<&Usage>)]| {
        let w = rows
            .iter()
            .map(|(n, _)| n.chars().count())
            .max()
            .unwrap_or(5)
            .max(head.len());
        let _ = writeln!(
            o,
            "\n{}",
            bold(&format!(
                "{} {} {} {} {} {} COST",
                pad(head, w),
                pad("TOKENS", 7),
                pad("INPUT", 7),
                pad("OUTPUT", 7),
                pad("CACHE-R", 7),
                pad("CACHE-W", 7),
            ))
        );
        for (n, u) in rows {
            let c = usage_cells(*u);
            let _ = writeln!(
                o,
                "{} {} {} {} {} {} {}",
                pad(n, w),
                pad(&c[0], 7),
                pad(&c[1], 7),
                pad(&c[2], 7),
                pad(&c[3], 7),
                pad(&c[4], 7),
                c[5]
            );
        }
    };
    rows.extend(us.agents.iter().map(|(n, u)| (n.clone(), u.as_ref())));
    section(o, "USAGE BY AGENT", &rows);
    let mut rows: Vec<(String, Option<&Usage>)> =
        us.tasks.iter().map(|(t, u)| (t.clone(), Some(u))).collect();
    if let Some(u) = &us.no_task {
        rows.push(("(no task)".into(), Some(u)));
    }
    if !rows.is_empty() {
        section(o, "USAGE BY TASK", &rows);
    }
    let _ = writeln!(
        o,
        "{} {} tokens, cost {} (whole ledger; — means the harness reports no cost)",
        bold("Usage total:"),
        fmt_tokens(us.total.tokens()),
        fmt_cost(us.total.cost_usd)
    );
}

/// HTML-escape text and attribute values.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

const CSS: &str = "
:root{color-scheme:light dark;--bg:#fbfbfa;--fg:#1d1d1f;--mut:#6b6b70;--line:#e3e3e0;
--card:#fff;--bar:#3b6fd6;--wait:#d9a62b;--fail:#d2463c;--ok:#2f9e5b}
@media (prefers-color-scheme:dark){:root{--bg:#161618;--fg:#e9e9ea;--mut:#9a9aa1;
--line:#2c2c30;--card:#1e1e21;--bar:#6d97ef;--wait:#e3b648;--fail:#ef6b60;--ok:#4cc27c}}
*{box-sizing:border-box}
body{margin:0;padding:32px;background:var(--bg);color:var(--fg);
font:14px/1.45 system-ui,-apple-system,'Segoe UI',sans-serif}
main{max-width:1200px;margin:0 auto}
h1{font-size:22px;margin:0 0 4px}h2{font-size:16px;margin:28px 0 10px}
.mut{color:var(--mut)}
.kpis{display:flex;flex-wrap:wrap;gap:12px;margin:18px 0}
.kpi{background:var(--card);border:1px solid var(--line);border-radius:8px;padding:10px 14px;min-width:110px}
.kpi b{display:block;font-size:20px}
table{border-collapse:collapse;width:100%;background:var(--card);border:1px solid var(--line);border-radius:8px}
th,td{text-align:left;padding:6px 10px;border-bottom:1px solid var(--line);vertical-align:top}
th{font-size:12px;color:var(--mut);font-weight:600}
td.n{text-align:right;font-variant-numeric:tabular-nums}
code{font:12px ui-monospace,Menlo,Consolas,monospace}
.fail{color:var(--fail);font-weight:600}
.tl{position:relative;height:14px;min-width:220px;background:var(--line);border-radius:3px}
.tl span{position:absolute;top:0;bottom:0;border-radius:3px}
.tl .b{background:var(--bar)}.tl .b.done{background:var(--ok)}
.tl .w{background:var(--wait);top:3px;bottom:3px}
.tl .x{background:var(--fail);width:3px}
.legend span{display:inline-block;width:10px;height:10px;border-radius:2px;margin:0 4px 0 12px;vertical-align:-1px}
pre{margin:6px 0 0;padding:8px;background:var(--bg);border:1px solid var(--line);border-radius:6px;
overflow:auto;font:12px ui-monospace,Menlo,Consolas,monospace;white-space:pre-wrap}
ul{margin:4px 0;padding-left:18px}
";

/// The self-contained HTML page (`--html`).
pub fn html(r: &Report, project: &str) -> String {
    use std::fmt::Write;
    let t = totals(r);
    let from = r.from_at.unwrap_or(r.to_at);
    let span = (r.to_at - from).max(1) as f64;
    let pct = |at: i64| ((at - from) as f64 / span * 100.0).clamp(0.0, 100.0);
    let mut o = String::new();
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{} · jonggrang session report</title><style>{CSS}</style></head><body><main>\
         <h1>Session report · {}</h1><div class=\"mut\">{} · {} events{}</div>",
        esc(project),
        esc(project),
        esc(&window_label(&r.window)),
        r.events,
        r.from_at
            .map(|f| esc(&format!(
                " · {} → {} ({})",
                fmt_time(f),
                fmt_time(r.to_at),
                fmt_dur(r.to_at - f)
            )))
            .unwrap_or_default()
    );
    let _ = write!(o, "<div class=\"kpis\">");
    for (k, v) in [
        ("tasks", t.tasks),
        ("done", t.done),
        ("cancelled", t.cancelled),
        ("commits", t.commits),
        ("gate runs", t.gate_runs),
        ("gate failures", t.gate_failures),
        ("waits", t.waits),
        ("handoffs", t.handoffs),
        ("rejections", t.rejections),
    ] {
        let _ = write!(
            o,
            "<div class=\"kpi\"><b>{v}</b><span class=\"mut\">{k}</span></div>"
        );
    }
    let _ = write!(o, "</div><h2>Tasks</h2>");
    if r.tasks.is_empty() {
        let _ = write!(o, "<p class=\"mut\">No task activity in this window.</p>");
    } else {
        let _ = write!(
            o,
            "<p class=\"legend mut\">Timeline:<span style=\"background:var(--bar)\"></span>held\
             <span style=\"background:var(--ok)\"></span>finished\
             <span style=\"background:var(--wait)\"></span>waiting\
             <span style=\"background:var(--fail)\"></span>gate failure</p>\
             <table><thead><tr><th>Task</th><th>Status</th><th>Assignee</th><th>Wall</th>\
             <th>Gates</th><th>Fail</th><th>Commit</th><th>Timeline</th></tr></thead><tbody>"
        );
        for tr in &r.tasks {
            let start = tr.claimed_at.unwrap_or(tr.first_at);
            let end = tr
                .done_at
                .unwrap_or(if tr.status == "done" || tr.status == "cancelled" {
                    tr.last_at
                } else {
                    r.to_at
                })
                .max(start);
            let mut bar = format!(
                "<span class=\"b{}\" style=\"left:{:.2}%;width:{:.2}%\" title=\"{}\"></span>",
                if tr.done_at.is_some() { " done" } else { "" },
                pct(start),
                (pct(end) - pct(start)).max(0.6),
                esc(&format!("{} → {}", fmt_time(start), fmt_time(end)))
            );
            for w in &tr.waits {
                let we = w.end.unwrap_or(r.to_at);
                let _ = write!(
                    bar,
                    "<span class=\"w\" style=\"left:{:.2}%;width:{:.2}%\" title=\"{}\"></span>",
                    pct(w.at),
                    (pct(we) - pct(w.at)).max(0.4),
                    esc(&format!("waiting {}: {}", fmt_dur(we - w.at), w.detail))
                );
            }
            for f in &tr.fail_ats {
                let _ = write!(
                    bar,
                    "<span class=\"x\" style=\"left:{:.2}%\" title=\"gate failed {}\"></span>",
                    pct(*f),
                    esc(&fmt_time(*f))
                );
            }
            let mut extra = String::new();
            for w in &tr.waits {
                let len = w
                    .end
                    .map(|e| fmt_dur(e - w.at))
                    .unwrap_or_else(|| "open".into());
                let _ = write!(extra, "<li>wait {}: {}</li>", esc(&len), esc(&w.detail));
            }
            for h in &tr.handoffs {
                let _ = write!(
                    extra,
                    "<li>handoff {} → {}: {}</li>",
                    esc(h["from"].as_str().unwrap_or("?")),
                    esc(h["to"].as_str().unwrap_or("anyone")),
                    esc(h["note"].as_str().unwrap_or(""))
                );
            }
            for j in &tr.rejections {
                let _ = write!(
                    extra,
                    "<li>rejected by {}: {}</li>",
                    esc(j["by"].as_str().unwrap_or("?")),
                    esc(j["reason"].as_str().unwrap_or(""))
                );
            }
            let mut sub = String::new();
            if !extra.is_empty() {
                let _ = write!(sub, "<ul class=\"mut\">{extra}</ul>");
            }
            if let Some(tail) = &tr.failure_tail {
                let _ = write!(
                    sub,
                    "<div class=\"fail\">failing gate (tail)</div><pre>{}</pre>",
                    esc(tail)
                );
            }
            let _ = write!(
                o,
                "<tr><td><code>{}</code><div>{}</div>{sub}</td><td>{}</td><td>{}</td><td class=\"n\">{}</td>\
                 <td class=\"n\">{}</td><td class=\"n{}\">{}</td><td><code>{}</code></td>\
                 <td><div class=\"tl\">{bar}</div></td></tr>",
                esc(&tr.id),
                esc(&tr.title),
                esc(&tr.status),
                esc(&tr.assignees.join(", ")),
                esc(&tr.wall().map(fmt_dur).unwrap_or_else(|| "–".into())),
                tr.gate_runs,
                if tr.gate_failures > 0 { " fail" } else { "" },
                tr.gate_failures,
                esc(&short_commit(&tr.commit)),
            );
        }
        let _ = write!(o, "</tbody></table>");
    }
    if !r.agents.is_empty() {
        let _ = write!(
            o,
            "<h2>Agents</h2><table><thead><tr><th>Agent</th><th>Tasks done</th><th>Busy</th>\
             <th>Tasks</th></tr></thead><tbody>"
        );
        for a in &r.agents {
            let _ = write!(
                o,
                "<tr><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td><td><code>{}</code></td></tr>",
                esc(&a.name),
                a.tasks_done.len(),
                esc(&fmt_dur(a.busy)),
                esc(&a.tasks_done.join(", "))
            );
        }
        let _ = write!(o, "</tbody></table>");
    }
    usage_html(&mut o, &r.usage);
    let _ = writeln!(o, "</main></body></html>");
    o
}

// ───────────────────────────── session summary ─────────────────────────────

/// What the end-of-session summary says (see [`summary_md`]).
#[derive(Debug, Clone, Default)]
pub struct SessionSummary {
    pub done: usize,
    pub cancelled: usize,
    /// Done after at least one failed gate.
    pub fixed: Vec<String>,
    pub commits: usize,
    pub span_secs: Option<i64>,
    pub usage: Usage,
    /// Tasks still in review or blocked: `(id, status, title)`.
    pub open: Vec<(String, String, String)>,
    /// Gotchas recorded in project memory during the session (titles).
    pub gotchas: Vec<String>,
}

/// Collect the summary for the session `r` covers. `tasks`: every task now;
/// `gotchas`: memory gotcha titles added in the window.
pub fn session_summary(r: &Report, tasks: &[Task], gotchas: Vec<String>) -> SessionSummary {
    let t = totals(r);
    SessionSummary {
        done: t.done,
        cancelled: t.cancelled,
        fixed: r
            .tasks
            .iter()
            .filter(|t| t.gate_failures > 0 && t.done_at.is_some())
            .map(|t| t.id.clone())
            .collect(),
        commits: t.commits,
        span_secs: r.from_at.map(|f| r.to_at - f),
        usage: r.usage.total,
        open: tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    jg_proto::TaskStatus::Review | jg_proto::TaskStatus::Blocked
                )
            })
            .map(|t| (t.id.clone(), t.status.as_str().to_string(), t.title.clone()))
            .collect(),
        gotchas,
    }
}

/// The summary of the session since the last `jonggrang up`, from `p`'s
/// ledger, at unix time `now`.
pub fn build_session_summary(p: &Project, now: i64) -> anyhow::Result<SessionSummary> {
    let events = p.ledger.events_since(0).context("read events")?;
    let tasks = p.ledger.list_tasks(None).context("list tasks")?;
    let agents = p.ledger.list_agents().unwrap_or_default();
    let names = name_map(&agents);
    let window = pick_window(&ReportArgs::default(), &events, now)?;
    let mut r = build(&events, &tasks, &names, window.clone(), now);
    r.usage = usage_summary(&p.ledger.usage_totals().unwrap_or_default(), &agents);
    let mut gotchas = Vec::new();
    for e in events.iter().filter(|e| e.kind == "memory.added") {
        if !window.contains(e) {
            continue;
        }
        for id in e.data["ids"].as_array().into_iter().flatten() {
            let Some(id) = id.as_str() else { continue };
            if let Ok(v) = p.ledger.mem_get(id) {
                if v.node.kind == "gotcha" {
                    gotchas.push(v.node.title);
                }
            }
        }
    }
    Ok(session_summary(&r, &tasks, gotchas))
}

/// One line for the board banner and the lead's message.
pub fn summary_headline(s: &SessionSummary) -> String {
    let mut parts = vec![format!("{} done", s.done)];
    if s.cancelled > 0 {
        parts.push(format!("{} cancelled", s.cancelled));
    }
    if !s.fixed.is_empty() {
        parts.push(format!("{} fixed after a failed gate", s.fixed.len()));
    }
    parts.push(format!("{} commits", s.commits));
    if let Some(d) = s.span_secs {
        parts.push(fmt_dur(d));
    }
    if s.usage.tokens() > 0 {
        let cost = match s.usage.cost_usd {
            Some(_) => format!(" {}", fmt_cost(s.usage.cost_usd)),
            None => String::new(),
        };
        parts.push(format!("{} tokens{cost}", fmt_tokens(s.usage.tokens())));
    }
    if !s.open.is_empty() {
        parts.push(format!("{} open", s.open.len()));
    }
    parts.join(" · ")
}

/// The summary as Markdown, written at unix time `at`.
pub fn summary_md(s: &SessionSummary, at: i64) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let _ = writeln!(
        o,
        "# Session summary
"
    );
    let _ = writeln!(
        o,
        "Every task is done. Written {}.
",
        fmt_time(at)
    );
    let _ = writeln!(
        o,
        "| | |
|---|---|"
    );
    let _ = writeln!(o, "| Done | {} |", s.done);
    let _ = writeln!(o, "| Cancelled | {} |", s.cancelled);
    let _ = writeln!(
        o,
        "| Fixed after a failed gate | {} |",
        if s.fixed.is_empty() {
            "0".to_string()
        } else {
            format!("{} ({})", s.fixed.len(), s.fixed.join(", "))
        }
    );
    let _ = writeln!(o, "| Commits | {} |", s.commits);
    let _ = writeln!(
        o,
        "| Time | {} |",
        s.span_secs.map(fmt_dur).unwrap_or_else(|| "-".into())
    );
    let _ = writeln!(
        o,
        "| Tokens | {} |",
        if s.usage.tokens() > 0 {
            fmt_tokens(s.usage.tokens())
        } else {
            "—".into()
        }
    );
    let _ = writeln!(o, "| Cost | {} |", fmt_cost(s.usage.cost_usd));
    let _ = writeln!(
        o,
        "
## Open follow-ups
"
    );
    if s.open.is_empty() && s.gotchas.is_empty() {
        let _ = writeln!(o, "None.");
    }
    for (id, st, title) in &s.open {
        let _ = writeln!(o, "- {id} is {st}: {title}");
    }
    for g in &s.gotchas {
        let _ = writeln!(o, "- gotcha added to memory: {g}");
    }
    let _ = writeln!(
        o,
        "
Details: `jonggrang report`. Tokens and cost cover the whole ledger."
    );
    o
}

/// The usage tables of the HTML report.
fn usage_html(o: &mut String, us: &UsageSummary) {
    use std::fmt::Write;
    if us.agents.is_empty() && us.tasks.is_empty() {
        return;
    }
    let table = |o: &mut String, title: &str, first: &str, rows: &[(String, Option<&Usage>)]| {
        let _ = write!(
            o,
            "<h2>{}</h2><table><thead><tr><th>{}</th><th>Tokens</th><th>Input</th>\
             <th>Output</th><th>Cache read</th><th>Cache write</th><th>Cost</th></tr></thead><tbody>",
            esc(title),
            esc(first)
        );
        for (n, u) in rows {
            let c = usage_cells(*u);
            let _ = write!(o, "<tr><td>{}</td>", esc(n));
            for x in &c {
                let _ = write!(o, "<td class=\"n\">{}</td>", esc(x));
            }
            let _ = write!(o, "</tr>");
        }
        let _ = write!(o, "</tbody></table>");
    };
    let rows: Vec<(String, Option<&Usage>)> = us
        .agents
        .iter()
        .map(|(n, u)| (n.clone(), u.as_ref()))
        .collect();
    table(o, "Usage by agent", "Agent", &rows);
    let mut rows: Vec<(String, Option<&Usage>)> =
        us.tasks.iter().map(|(t, u)| (t.clone(), Some(u))).collect();
    if let Some(u) = &us.no_task {
        rows.push(("(no task)".into(), Some(u)));
    }
    if !rows.is_empty() {
        table(o, "Usage by task", "Task", &rows);
    }
    let _ = write!(
        o,
        "<p class=\"mut\">Usage total: {} tokens, cost {}. Whole ledger. — means the harness reports no cost.</p>",
        esc(&fmt_tokens(us.total.tokens())),
        esc(&fmt_cost(us.total.cost_usd))
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(
        seq: i64,
        at: i64,
        kind: &str,
        task: Option<&str>,
        agent: Option<&str>,
        data: Value,
    ) -> Event {
        Event {
            seq,
            at,
            kind: kind.into(),
            task_id: task.map(Into::into),
            agent: agent.map(Into::into),
            data,
        }
    }

    #[test]
    fn report_parses_since_forms() {
        assert_eq!(parse_since("42", 1000).unwrap(), Window::AfterSeq(42));
        assert_eq!(
            parse_since("2h", 10_000).unwrap(),
            Window::FromTime(10_000 - 7200)
        );
        assert_eq!(parse_duration("1h30m"), Some(5400));
        assert_eq!(parse_duration("90"), None);
        assert_eq!(parse_duration("h"), None);
        assert_eq!(parse_rfc3339("1970-01-02T00:00:00Z"), Some(86400));
        assert_eq!(
            parse_rfc3339("2026-12-22T09:00:00.5+02:00"),
            Some(1_797_922_800)
        );
        assert_eq!(parse_rfc3339("2026-12-22"), Some(1_797_897_600));
        assert!(parse_since("yesterday", 0).is_err());
        assert_eq!(fmt_time(1_797_922_800), "2026-12-22 07:00:00Z");
        assert_eq!(fmt_dur(3725), "1h02m");
        assert_eq!(fmt_dur(65), "1m05s");
    }

    #[test]
    fn report_last_up_takes_the_last_burst() {
        let evs = vec![
            ev(1, 100, "agent.started", None, Some("lead"), json!({})),
            ev(2, 101, "agent.started", None, Some("a1"), json!({})),
            ev(3, 5000, "task.claimed", Some("t1"), Some("a1"), json!({})),
            ev(6, 8990, "agent.started", None, Some("a2"), json!({})),
            ev(7, 8995, "task.claimed", Some("t1"), Some("a1"), json!({})),
            ev(4, 9000, "agent.started", None, Some("lead"), json!({})),
            ev(5, 9010, "agent.started", None, Some("a1"), json!({})),
        ];
        assert_eq!(last_up(&evs), Some(4));
        assert_eq!(last_up(&evs[2..3]), None);
    }

    #[test]
    fn report_busy_excludes_waits_and_counts_reviewed_tasks_once() {
        let evs = vec![
            ev(1, 0, "task.claimed", Some("t1"), Some("a1"), json!({})),
            ev(
                2,
                10,
                "task.waiting",
                Some("t1"),
                Some("a1"),
                json!({"on": "t2", "reason": "need api"}),
            ),
            ev(
                3,
                40,
                "task.resumed",
                Some("t1"),
                Some("a1"),
                json!({"why": "t2 is done"}),
            ),
            ev(
                4,
                100,
                "task.approval",
                Some("t1"),
                Some("a1"),
                json!({"commit": "abc1234"}),
            ),
            ev(
                5,
                120,
                "task.done",
                Some("t1"),
                Some("a1"),
                json!({"commit": "abc1234", "approved_by": "a9"}),
            ),
        ];
        let names = HashMap::from([("a1".to_string(), "worker-1".to_string())]);
        let r = build(&evs, &[], &names, Window::All, 200);
        let a = &r.agents[0];
        assert_eq!(
            (a.name.as_str(), a.busy, a.tasks_done.len()),
            ("worker-1", 70, 1)
        );
        let t = &r.tasks[0];
        assert_eq!(
            (t.gate_runs, t.wall(), t.waits[0].end),
            (1, Some(120), Some(40))
        );
        assert_eq!(t.waits[0].detail, "on t2: need api");
    }
}
