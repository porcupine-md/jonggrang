//! Automations: the optional `automations:` list of jonggrang.yaml, run by
//! the board every round ([`tick`], called by the engine after autoscale).
//!
//! ```yaml
//! automations:
//!   - name: fix-failing          # unique
//!     on: gate_failed            # gate_failed | task_blocked | every | all_done
//!     count: 2                   # gate_failed: the Nth failure of a task (default 1)
//!     do: add_task               # add_task | message | run
//!   - name: tell-lead
//!     on: task_blocked
//!     do: message
//!     to: lead                   # an agent, a role (lead/worker/reviewer) or *
//!     text: "{task} is blocked: {note}"
//!   - name: nightly
//!     on: every
//!     interval: 30m              # 45s | 30m | 2h | 1d
//!     do: run
//!     command: cargo test        # sh -c, from the project root
//! ```
//!
//! Each firing is recorded as an `automation.fired` event (rule, trigger
//! key, outcome), so it shows in `jonggrang events` and the board's RECENT
//! list, and a rule fires at most once per trigger key even across board
//! restarts or several boards: the fired keys are read back from the
//! ledger. A `run` finishes in the background and records an
//! `automation.run` event with its exit code and output tail.
use crate::engine::{Engine, JONGGRANG};
use crate::project::Project;
use crate::team::{Team, TEAM_FILE};
use anyhow::{anyhow, bail, Context};
use jg_proto::{AgentInfo, Inbox, Ledger, NewTask, Role, Task, TaskStatus};
use jg_runtime::Candi;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::thread::JoinHandle;

/// The `automations:` list. Left out of the file (and of `up --json`)
/// while empty.
#[derive(Default, Deserialize, Serialize, PartialEq, Clone, Debug)]
#[serde(transparent)]
pub struct Config {
    pub rules: Vec<Rule>,
}

impl Config {
    /// True when there are no rules (then the block is not written).
    pub fn is_default(&self) -> bool {
        self.rules.is_empty()
    }
}

/// What fires a rule.
#[derive(Deserialize, Serialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A task failed its gate for the `count`th time.
    GateFailed,
    /// A task was blocked (`task_block`).
    TaskBlocked,
    /// Every `interval`, the first time one interval after the board saw
    /// the rule.
    Every,
    /// Every task is done (once per drained board).
    AllDone,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Trigger::GateFailed => "gate_failed",
            Trigger::TaskBlocked => "task_blocked",
            Trigger::Every => "every",
            Trigger::AllDone => "all_done",
        }
    }

    /// Fired by one task (so `add_task` and the task placeholders apply).
    fn has_task(self) -> bool {
        matches!(self, Trigger::GateFailed | Trigger::TaskBlocked)
    }
}

/// What a rule does.
#[derive(Deserialize, Serialize, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Queue a fix task `<task>-fix`: the source task's paths, role, agent
    /// kind and gate; the goal names the failure (override with `goal`).
    AddTask,
    /// Send `text` to `to` (agent, role or `*`) from `jonggrang`.
    Message,
    /// Run `command` with `sh -c` from the project root, in the background.
    Run,
}

impl Action {
    fn as_str(self) -> &'static str {
        match self {
            Action::AddTask => "add_task",
            Action::Message => "message",
            Action::Run => "run",
        }
    }
}

/// One `automations:` entry. `title`, `goal` and `text` are templates:
/// `{rule}`, `{task}`, `{title}`, `{goal}`, `{note}`, `{output}` (last
/// lines of the task's note: the gate output) and `{count}`. `command` is
/// not templated; it gets `JG_AUTOMATION` and `JG_TASK` in its environment.
#[derive(Deserialize, Serialize, PartialEq, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub on: Trigger,
    #[serde(rename = "do")]
    pub action: Action,
    /// gate_failed: which failure of a task fires (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// every: `45s`, `30m`, `2h`, `1d` or plain seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
    /// message: agent name/id, role or `*`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// message: the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// run: the shell command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// add_task: the fix task's title (default `Fix {task}: {title}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// add_task: the fix task's goal (default: names the failure and the
    /// output tail, then the source goal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
}

const DEFAULT_TITLE: &str = "Fix {task}: {title}";
const DEFAULT_GOAL: &str =
    "Task {task} ({title}) {why}. Find the cause and make its gate pass.\n\n\
Last output:\n{output}\n\nGoal of {task}:\n{goal}";
/// Lines of a task's note kept for `{output}`.
const OUTPUT_LINES: usize = 30;

/// `45s`, `30m`, `2h`, `1d` or plain seconds, in seconds.
pub fn parse_interval(s: &str) -> Option<i64> {
    let s = s.trim();
    let (num, mult) = match s.char_indices().last()? {
        (i, 's') => (&s[..i], 1),
        (i, 'm') => (&s[..i], 60),
        (i, 'h') => (&s[..i], 3600),
        (i, 'd') => (&s[..i], 86400),
        _ => (s, 1),
    };
    let n: i64 = num.trim().parse().ok()?;
    (n > 0).then_some(n * mult)
}

/// Check the list; `src` is the team file's text, for line numbers.
pub fn validate(cfg: &Config, src: &str) -> anyhow::Result<()> {
    let mut names = HashSet::new();
    for (i, r) in cfg.rules.iter().enumerate() {
        let err = |field: &str, msg: String| -> anyhow::Error {
            match item_line(src, "automations", i, field) {
                Some(n) => anyhow!("{TEAM_FILE} line {n}: automations[{i}].{field}: {msg}"),
                None => anyhow!("{TEAM_FILE}: automations[{i}].{field}: {msg}"),
            }
        };
        if r.name.trim().is_empty() {
            bail!(err("name", "must not be empty".into()));
        }
        if !names.insert(r.name.as_str()) {
            bail!(err("name", format!("{:?} is used by another rule", r.name)));
        }
        let only = |field: &str, set: bool, ok: bool, what: &str| -> anyhow::Result<()> {
            if set && !ok {
                bail!(err(field, format!("only for {what}")));
            }
            Ok(())
        };
        only(
            "count",
            r.count.is_some(),
            r.on == Trigger::GateFailed,
            "on: gate_failed",
        )?;
        only(
            "interval",
            r.interval.is_some(),
            r.on == Trigger::Every,
            "on: every",
        )?;
        only(
            "to",
            r.to.is_some(),
            r.action == Action::Message,
            "do: message",
        )?;
        only(
            "text",
            r.text.is_some(),
            r.action == Action::Message,
            "do: message",
        )?;
        only(
            "command",
            r.command.is_some(),
            r.action == Action::Run,
            "do: run",
        )?;
        only(
            "title",
            r.title.is_some(),
            r.action == Action::AddTask,
            "do: add_task",
        )?;
        only(
            "goal",
            r.goal.is_some(),
            r.action == Action::AddTask,
            "do: add_task",
        )?;
        if r.count == Some(0) {
            bail!(err("count", "must be at least 1".into()));
        }
        if r.on == Trigger::Every {
            match &r.interval {
                None => bail!(err(
                    "interval",
                    "on: every needs an interval, e.g. 30m".into()
                )),
                Some(s) if parse_interval(s).is_none() => bail!(err(
                    "interval",
                    format!("{s:?} is not an interval: use e.g. 45s, 30m, 2h or 1d")
                )),
                Some(_) => {}
            }
        }
        if r.action == Action::AddTask && !r.on.has_task() {
            bail!(err(
                "do",
                format!("add_task needs a task: on {} has none", r.on.as_str())
            ));
        }
        let need = |field: &str, v: &Option<String>| -> anyhow::Result<()> {
            if v.as_deref().is_none_or(|s| s.trim().is_empty()) {
                bail!(err(
                    field,
                    format!("do: {} needs {field}", r.action.as_str())
                ));
            }
            Ok(())
        };
        match r.action {
            Action::Message => {
                need("to", &r.to)?;
                need("text", &r.text)?;
            }
            Action::Run => need("command", &r.command)?,
            Action::AddTask => {}
        }
    }
    Ok(())
}

/// 1-based line of `field:` in item `i` of the top-level list `section`,
/// else the item's own line (best effort).
fn item_line(src: &str, section: &str, i: usize, field: &str) -> Option<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim_end() == format!("{section}:"))?;
    let mut item: Option<usize> = None;
    let mut item_line = None;
    for (n, l) in lines.iter().enumerate().skip(start + 1) {
        let t = l.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !l.starts_with(' ') && !l.starts_with('-') {
            break;
        }
        let body = if let Some(rest) = t.strip_prefix("- ") {
            item = Some(item.map_or(0, |k| k + 1));
            if item == Some(i) {
                item_line = Some(n + 1);
            }
            rest
        } else {
            t
        };
        if item == Some(i) && body.starts_with(&format!("{field}:")) {
            return Some(n + 1);
        }
        if item.is_some_and(|k| k > i) {
            break;
        }
    }
    item_line
}

/// Automation state kept across board rounds.
#[derive(Debug, Default)]
pub struct State {
    /// Last event seq read.
    seen_seq: i64,
    /// (rule, key) already fired, by any process.
    fired: HashSet<(String, String)>,
    /// Gate failures per task, from `task.review` events.
    gate_fails: HashMap<String, u32>,
    /// Task triggers seen in events, not yet matched against the rules.
    pending: Vec<Seen>,
    /// Last firing per `every` rule.
    last_every: HashMap<String, i64>,
    /// When this board first saw each `every` rule (its first interval
    /// starts there).
    first_seen: HashMap<String, i64>,
    /// Last team-file error logged.
    config_err: Option<String>,
    /// Background `run` commands.
    runs: Vec<JoinHandle<()>>,
}

impl State {
    /// Wait for the background `run` commands started so far.
    #[cfg(test)]
    pub fn wait_runs(&mut self) {
        for h in self.runs.drain(..) {
            let _ = h.join();
        }
    }
}

/// A task trigger read from the event log.
#[derive(Debug, Clone)]
struct Seen {
    on: Trigger,
    task: String,
    /// gate_failed: which failure this is.
    count: u32,
    seq: i64,
}

/// One automations round. `agents` is every registered agent.
pub fn tick(p: &Project, _h: &Candi, agents: &[AgentInfo], eng: &mut Engine) -> anyhow::Result<()> {
    // A broken team file must not fail the board's round: log it once.
    let team = match Team::load_or_default(&p.root) {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("automations: team file: {e:#}");
            if eng.automate.config_err.as_deref() != Some(msg.as_str()) {
                eng.automate.config_err = Some(msg.clone());
                eng.note(msg);
            }
            return Ok(());
        }
    };
    eng.automate.config_err = None;
    let now = crate::style::now();
    if team.session_summary {
        if let Err(e) = summary_tick(p, agents, now) {
            eng.note(format!("session summary: {e:#}"));
        }
    }
    tick_at(p, agents, eng, &team.automations, now)
}

/// [`summary_tick`] unless the team file sets `session_summary: false`
/// (a broken team file counts as on).
pub fn summary_if_enabled(
    p: &Project,
    agents: &[AgentInfo],
    now: i64,
) -> anyhow::Result<Option<std::path::PathBuf>> {
    if Team::load_or_default(&p.root).is_ok_and(|t| !t.session_summary) {
        return Ok(None);
    }
    summary_tick(p, agents, now)
}

/// Meta keys of the session summary: the drained board it was written
/// for, its path (relative to the project), its one-line headline, and the
/// path the board's `s` key dismissed.
pub const SUMMARY_KEY: &str = "summary.key";
pub const SUMMARY_PATH: &str = "summary.path";
pub const SUMMARY_HEADLINE: &str = "summary.headline";
pub const SUMMARY_DISMISSED: &str = "summary.dismissed";

/// When every task is done (the moment `all_done` rules fire), write the
/// session summary once per drained board: `.jonggrang/reports/<time>.md`,
/// a board update to the lead, and the board banner. A compare-and-set on
/// [`SUMMARY_KEY`] makes exactly one of several boards write it. Returns
/// the path written, if any.
pub fn summary_tick(
    p: &Project,
    agents: &[AgentInfo],
    now: i64,
) -> anyhow::Result<Option<std::path::PathBuf>> {
    let tasks = p.ledger.list_tasks(None)?;
    if !crate::board::all_done(&tasks) {
        return Ok(None);
    }
    let last = tasks.iter().map(|t| t.updated_at).max().unwrap_or(0);
    let key = format!("{}:{last}", tasks.len());
    let cur = p.ledger.get_meta(SUMMARY_KEY)?;
    if cur.as_deref() == Some(key.as_str())
        || !p.ledger.cas_meta(SUMMARY_KEY, cur.as_deref(), &key)?
    {
        return Ok(None);
    }
    let s = crate::report::build_session_summary(p, now)?;
    let dir = p.root.join(".jonggrang").join("reports");
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let file = dir.join(format!("{}.md", stamp(now)));
    std::fs::write(&file, crate::report::summary_md(&s, now))
        .with_context(|| format!("write {}", file.display()))?;
    let rel = file
        .strip_prefix(&p.root)
        .unwrap_or(&file)
        .display()
        .to_string();
    let headline = crate::report::summary_headline(&s);
    p.ledger.set_meta(SUMMARY_PATH, &rel)?;
    p.ledger.set_meta(SUMMARY_HEADLINE, &headline)?;
    let _ = p.ledger.emit(
        "session.summary",
        None,
        Some(JONGGRANG),
        json!({"path": rel, "key": key, "headline": headline}),
    );
    if let Some(lead) = agents.iter().find(|a| a.role == Role::Lead) {
        let mut body =
            format!("[jonggrang] board update:\n- ✔ all done: {headline}\n- summary: {rel}");
        for (id, st, _) in &s.open {
            body.push_str(&format!("\n- {id} is still {st}"));
        }
        let msg = p.inbox.send(JONGGRANG, &lead.id, &body)?;
        let _ = p.ledger.emit(
            "link.sent",
            None,
            Some(JONGGRANG),
            json!({"to": lead.id, "message_id": msg.id}),
        );
    }
    Ok(Some(file))
}

/// `20261225-073005`: UTC, sortable, safe in a file name.
fn stamp(t: i64) -> String {
    crate::report::fmt_time(t)
        .trim_end_matches('Z')
        .replace(['-', ':'], "")
        .replace(' ', "-")
}

/// [`tick`] with the rules and the time given (tests).
pub fn tick_at(
    p: &Project,
    agents: &[AgentInfo],
    eng: &mut Engine,
    cfg: &Config,
    now: i64,
) -> anyhow::Result<()> {
    eng.automate.runs.retain(|h| !h.is_finished());
    read_events(p, &mut eng.automate)?;
    if cfg.rules.is_empty() {
        eng.automate.pending.clear();
        return Ok(());
    }
    let pending = std::mem::take(&mut eng.automate.pending);
    for r in &cfg.rules {
        match r.on {
            Trigger::GateFailed | Trigger::TaskBlocked => {
                for s in pending.iter().filter(|s| s.on == r.on) {
                    if r.on == Trigger::GateFailed && s.count != r.count.unwrap_or(1) {
                        continue;
                    }
                    let key = match r.on {
                        Trigger::GateFailed => format!("{}#{}", s.task, s.count),
                        _ => format!("{}@{}", s.task, s.seq),
                    };
                    if eng.automate.fired.contains(&(r.name.clone(), key.clone())) {
                        continue;
                    }
                    // Only while it still applies (a replayed log after a
                    // restart does not act on tasks long since fixed).
                    let Ok(t) = p.ledger.get_task(&s.task) else {
                        continue;
                    };
                    let want = match r.on {
                        Trigger::GateFailed => TaskStatus::Review,
                        _ => TaskStatus::Blocked,
                    };
                    if t.status != want {
                        continue;
                    }
                    fire(p, agents, eng, r, &key, Some((&t, s.count)));
                }
            }
            Trigger::Every => {
                let Some(iv) = r.interval.as_deref().and_then(parse_interval) else {
                    continue;
                };
                let st = &mut eng.automate;
                let since = match st.last_every.get(&r.name) {
                    Some(&t) => t,
                    None => *st.first_seen.entry(r.name.clone()).or_insert(now),
                };
                if now - since >= iv {
                    st.last_every.insert(r.name.clone(), now);
                    fire(p, agents, eng, r, &now.to_string(), None);
                }
            }
            Trigger::AllDone => {
                let tasks = p.ledger.list_tasks(None)?;
                if !crate::board::all_done(&tasks) {
                    continue;
                }
                let last = tasks.iter().map(|t| t.updated_at).max().unwrap_or(0);
                let key = format!("{}:{last}", tasks.len());
                if !eng.automate.fired.contains(&(r.name.clone(), key.clone())) {
                    fire(p, agents, eng, r, &key, None);
                }
            }
        }
    }
    Ok(())
}

/// Read new events into `st`: fired keys, gate-failure counts, triggers.
fn read_events(p: &Project, st: &mut State) -> anyhow::Result<()> {
    for e in p.ledger.events_since(st.seen_seq)? {
        st.seen_seq = e.seq;
        match e.kind.as_str() {
            "automation.fired" => {
                let (Some(rule), Some(key)) = (e.data["rule"].as_str(), e.data["key"].as_str())
                else {
                    continue;
                };
                // An `every` key is the round time it fired at.
                if e.data["on"] == "every" {
                    let at = key.parse().unwrap_or(e.at);
                    let t = st.last_every.entry(rule.to_string()).or_insert(at);
                    *t = (*t).max(at);
                }
                st.fired.insert((rule.to_string(), key.to_string()));
            }
            "task.review" if e.data["gate"] == "failed" => {
                let Some(task) = e.task_id else { continue };
                let n = st.gate_fails.entry(task.clone()).or_default();
                *n += 1;
                st.pending.push(Seen {
                    on: Trigger::GateFailed,
                    task,
                    count: *n,
                    seq: e.seq,
                });
            }
            "task.blocked" => {
                let Some(task) = e.task_id else { continue };
                st.pending.push(Seen {
                    on: Trigger::TaskBlocked,
                    task,
                    count: 0,
                    seq: e.seq,
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Fill `{name}` placeholders from `vars` (unknown ones stay as written).
fn render(tpl: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}').map(|j| (&after[..j], j)) {
            Some((k, j)) if vars.contains_key(k) => {
                out.push_str(&vars[k]);
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Act on one firing of `r` and record it.
fn fire(
    p: &Project,
    agents: &[AgentInfo],
    eng: &mut Engine,
    r: &Rule,
    key: &str,
    task: Option<(&Task, u32)>,
) {
    let mut vars: HashMap<&str, String> = HashMap::new();
    vars.insert("rule", r.name.clone());
    if let Some((t, count)) = task {
        let note = t.note.clone().unwrap_or_default();
        vars.insert("task", t.id.clone());
        vars.insert("title", t.title.clone());
        vars.insert("goal", t.goal.clone());
        vars.insert("output", tail(&note, OUTPUT_LINES));
        vars.insert("note", note);
        vars.insert("count", count.to_string());
        vars.insert(
            "why",
            match r.on {
                Trigger::GateFailed if count > 1 => format!("failed its gate {count} times"),
                Trigger::GateFailed => "failed its gate".into(),
                _ => "is blocked".into(),
            },
        );
    }
    let outcome = match r.action {
        Action::AddTask => match task {
            Some((t, _)) => add_fix_task(p, r, t, &vars).map(|id| json!({ "added": id })),
            None => Err(anyhow!("add_task without a task")),
        },
        Action::Message => {
            let text = render(r.text.as_deref().unwrap_or_default(), &vars);
            send(p, agents, r.to.as_deref().unwrap_or_default(), &text)
                .map(|to| json!({ "to": to, "text": text }))
        }
        Action::Run => {
            let cmd = r.command.clone().unwrap_or_default();
            let h = spawn_run(&p.root, &r.name, &cmd, task.map(|(t, _)| t.id.clone()));
            eng.automate.runs.push(h);
            Ok(json!({ "command": cmd }))
        }
    };
    let mut data = json!({
        "rule": r.name,
        "key": key,
        "on": r.on.as_str(),
        "do": r.action.as_str(),
    });
    let line = match &outcome {
        Ok(v) => {
            if let (Value::Object(d), Value::Object(o)) = (&mut data, v) {
                d.extend(o.clone());
            }
            let what = match r.action {
                Action::AddTask => format!("added {}", v["added"].as_str().unwrap_or("?")),
                Action::Message => format!("message to {}", v["to"].as_str().unwrap_or("?")),
                Action::Run => format!("run `{}`", v["command"].as_str().unwrap_or("?")),
            };
            format!("automation {}: {what}", r.name)
        }
        Err(e) => {
            data["error"] = json!(format!("{e:#}"));
            format!("automation {}: {e:#}", r.name)
        }
    };
    let tid = task.map(|(t, _)| t.id.as_str());
    let _ = p
        .ledger
        .emit("automation.fired", tid, Some(JONGGRANG), data);
    eng.automate.fired.insert((r.name.clone(), key.to_string()));
    eng.note(line);
}

/// Queue the fix task for `t`; returns its id (`<id>-fix`, else
/// `<id>-fix-2`, … when taken).
fn add_fix_task(
    p: &Project,
    r: &Rule,
    t: &Task,
    vars: &HashMap<&str, String>,
) -> anyhow::Result<String> {
    let base = format!("{}-fix", t.id);
    let id = (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|id| p.ledger.get_task(id).is_err())
        .expect("some id is free");
    let added = p
        .ledger
        .add_task(NewTask {
            id: Some(id),
            title: render(r.title.as_deref().unwrap_or(DEFAULT_TITLE), vars),
            goal: render(r.goal.as_deref().unwrap_or(DEFAULT_GOAL), vars),
            role: t.role,
            paths: t.paths.clone(),
            deps: vec![],
            agent: t.agent.clone(),
            profile: None,
            graph: None,
            accept: t.accept.clone(),
            preview: None,
            reviews: None,
        })
        .context("add fix task")?;
    Ok(added.id)
}

/// Send `text` to `to`: an agent, else every non-gone agent with that
/// role, else `*`. Returns who got it.
fn send(p: &Project, agents: &[AgentInfo], to: &str, text: &str) -> anyhow::Result<String> {
    if to == "*" || p.ledger.resolve_agent(to)?.is_some() {
        p.inbox.send(JONGGRANG, to, text)?;
        return Ok(to.to_string());
    }
    let Some(role) = Role::parse(to) else {
        bail!("no agent or role {to:?}");
    };
    let got: Vec<&AgentInfo> = agents
        .iter()
        .filter(|a| a.role == role && a.status != "gone")
        .collect();
    if got.is_empty() {
        bail!("no {to} agent to message");
    }
    for a in &got {
        p.inbox.send(JONGGRANG, &a.id, text)?;
    }
    Ok(got
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(","))
}

/// Run `cmd` in the background; record `automation.run` when it ends.
fn spawn_run(root: &Path, rule: &str, cmd: &str, task: Option<String>) -> JoinHandle<()> {
    let (root, rule, cmd) = (root.to_path_buf(), rule.to_string(), cmd.to_string());
    std::thread::spawn(move || {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(&cmd)
            .current_dir(&root)
            .env("JG_AUTOMATION", &rule)
            .env("JG_TASK", task.as_deref().unwrap_or(""))
            .stdin(std::process::Stdio::null())
            .output();
        let data = match out {
            Ok(o) => {
                let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&o.stderr));
                json!({
                    "rule": rule,
                    "command": cmd,
                    "exit": o.status.code(),
                    "ok": o.status.success(),
                    "output": tail(&text, OUTPUT_LINES),
                })
            }
            Err(e) => json!({"rule": rule, "command": cmd, "ok": false, "error": e.to_string()}),
        };
        if let Ok(p) = crate::project::open_unchecked(&root) {
            let _ = p
                .ledger
                .emit("automation.run", task.as_deref(), Some(JONGGRANG), data);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::{agent_info, FakeCandi};

    fn parse(yaml: &str) -> anyhow::Result<Config> {
        let src = format!("{}\nautomations:\n{yaml}", crate::team::EXAMPLE);
        Ok(Team::parse(&src)?.automations)
    }

    fn agent(id: &str, role: Role) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        }
    }

    fn setup() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        let p = crate::project::open_unchecked(dir.path()).unwrap();
        p.ledger.register_agent(agent("lead", Role::Lead)).unwrap();
        p.ledger.register_agent(agent("w1", Role::Worker)).unwrap();
        (dir, p)
    }

    fn add(p: &Project, id: &str, accept: Option<&str>) {
        p.ledger
            .add_task(NewTask {
                id: Some(id.into()),
                title: format!("title {id}"),
                goal: format!("goal {id}"),
                role: Role::Worker,
                paths: vec![format!("src/{id}/**")],
                deps: vec![],
                agent: None,
                profile: None,
                graph: None,
                accept: accept.map(str::to_string),
                preview: None,
                reviews: None,
            })
            .unwrap();
    }

    /// w1 claims the next task and runs its gate.
    fn attempt(p: &Project) {
        let t = p.ledger.next_task("w1").unwrap().expect("a task to claim");
        let (_, g) = p.ledger.finish(&t.id, "w1").unwrap();
        assert!(!g.passed);
    }

    fn fired(p: &Project, rule: &str) -> Vec<Value> {
        p.ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "automation.fired" && e.data["rule"] == rule)
            .map(|e| e.data)
            .collect()
    }

    #[test]
    fn automate_gate_fails_twice_adds_one_fix_task() {
        let (_d, p) = setup();
        add(&p, "t1", Some("echo boom-output; false"));
        let cfg =
            parse("  - name: fix\n    on: gate_failed\n    count: 2\n    do: add_task\n").unwrap();
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);

        attempt(&p);
        tick_at(&p, &agents, &mut e, &cfg, 1000).unwrap();
        assert!(
            p.ledger.get_task("t1-fix").is_err(),
            "one failure: nothing yet"
        );

        p.ledger.retry("t1").unwrap();
        attempt(&p);
        tick_at(&p, &agents, &mut e, &cfg, 1001).unwrap();
        let fix = p.ledger.get_task("t1-fix").expect("fix task added");
        assert_eq!(fix.paths, vec!["src/t1/**".to_string()]);
        assert_eq!(fix.accept.as_deref(), Some("echo boom-output; false"));
        assert!(fix.goal.contains("failed its gate 2 times"), "{}", fix.goal);
        assert!(fix.goal.contains("boom-output"), "{}", fix.goal);
        assert!(fix.goal.contains("goal t1"), "{}", fix.goal);
        assert_eq!(fix.title, "Fix t1: title t1");

        // Again, and from a fresh engine (a restarted board): once in all.
        tick_at(&p, &agents, &mut e, &cfg, 1002).unwrap();
        let mut other = Engine::new(false);
        tick_at(&p, &agents, &mut other, &cfg, 1003).unwrap();
        assert!(p.ledger.get_task("t1-fix-2").is_err());
        let f = fired(&p, "fix");
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0]["added"], "t1-fix");
        assert!(e
            .log
            .iter()
            .any(|(_, l)| l.contains("automation fix: added t1-fix")));
    }

    #[test]
    fn automate_every_fires_on_schedule() {
        let (_d, p) = setup();
        let cfg = parse(
            "  - name: ping\n    on: every\n    interval: 30m\n    do: message\n    to: lead\n    text: tick {rule}\n",
        )
        .unwrap();
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        let t0 = 10_000;
        for (at, want) in [
            (t0, 0),
            (t0 + 1799, 0),
            (t0 + 1800, 1),
            (t0 + 1801, 1),
            (t0 + 3599, 1),
            (t0 + 3600, 2),
        ] {
            tick_at(&p, &agents, &mut e, &cfg, at).unwrap();
            assert_eq!(fired(&p, "ping").len(), want, "at +{}", at - t0);
        }
        let msgs = p.inbox.unread("lead").unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].body, "tick ping");
        // A restarted board resumes from the last firing, not from scratch.
        let mut other = Engine::new(false);
        tick_at(&p, &agents, &mut other, &cfg, t0 + 3700).unwrap();
        assert_eq!(fired(&p, "ping").len(), 2);
        tick_at(&p, &agents, &mut other, &cfg, t0 + 5400).unwrap();
        assert_eq!(fired(&p, "ping").len(), 3);
    }

    #[test]
    fn automate_blocked_and_all_done_message_roles_and_run() {
        let (d, p) = setup();
        add(&p, "t1", None);
        let cfg = parse(
            "  - name: blocked\n    on: task_blocked\n    do: message\n    to: worker\n    text: \"{task} blocked: {note}\"\n  - name: drained\n    on: all_done\n    do: run\n    command: echo done-$JG_AUTOMATION > out.txt\n",
        )
        .unwrap();
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        p.ledger.next_task("w1").unwrap();
        p.ledger
            .set_status("t1", TaskStatus::Blocked, Some("need keys"))
            .unwrap();
        tick_at(&p, &agents, &mut e, &cfg, 1).unwrap();
        tick_at(&p, &agents, &mut e, &cfg, 2).unwrap();
        let msgs = p.inbox.unread("w1").unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].body, "t1 blocked: need keys");

        p.ledger.set_status("t1", TaskStatus::Done, None).unwrap();
        tick_at(&p, &agents, &mut e, &cfg, 3).unwrap();
        tick_at(&p, &agents, &mut e, &cfg, 4).unwrap();
        e.automate.wait_runs();
        assert_eq!(fired(&p, "drained").len(), 1);
        let out = std::fs::read_to_string(d.path().join("out.txt")).unwrap();
        assert_eq!(out.trim(), "done-drained");
        let runs: Vec<_> = p
            .ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "automation.run")
            .collect();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].data["ok"], true);
    }

    #[test]
    fn automate_bad_config_is_rejected_with_line_numbers() {
        let bad = |yaml: &str| parse(yaml).unwrap_err().to_string();
        // Line of the first item: the one after `automations:`.
        let src = format!("{}\nautomations:\n", crate::team::EXAMPLE);
        let base = src.lines().position(|l| l == "automations:").unwrap() + 2;
        let e = bad("  - name: x\n    on: every\n    do: run\n    command: ls\n");
        assert!(
            e.contains("automations[0].interval") && e.contains("needs an interval"),
            "{e}"
        );
        let e =
            bad("  - name: x\n    on: every\n    interval: soon\n    do: run\n    command: ls\n");
        assert!(
            e.contains(&format!("line {}", base + 2)) && e.contains("\"soon\""),
            "{e}"
        );
        let e = bad("  - name: x\n    on: all_done\n    do: add_task\n");
        assert!(e.contains("add_task needs a task"), "{e}");
        let e = bad("  - name: x\n    on: task_blocked\n    do: message\n    to: lead\n");
        assert!(e.contains("automations[0].text"), "{e}");
        let e = bad("  - name: x\n    on: task_blocked\n    count: 2\n    do: add_task\n");
        assert!(
            e.contains(&format!("line {}", base + 2)) && e.contains("only for on: gate_failed"),
            "{e}"
        );
        let e = bad("  - name: a\n    on: all_done\n    do: run\n    command: ls\n  - name: a\n    on: all_done\n    do: run\n    command: ls\n");
        assert!(
            e.contains("automations[1].name") && e.contains(&format!("line {}", base + 4)),
            "{e}"
        );
        let e = bad("  - name: x\n    on: sometimes\n    do: run\n    command: ls\n");
        assert!(e.contains("sometimes"), "{e}");
        let e =
            bad("  - name: x\n    on: all_done\n    do: run\n    command: ls\n    colour: red\n");
        assert!(e.contains("colour"), "{e}");
        assert_eq!(parse_interval("90"), Some(90));
        assert_eq!(parse_interval("2h"), Some(7200));
        assert_eq!(parse_interval("0m"), None);
    }

    #[test]
    fn automate_config_round_trips_and_is_omitted_when_empty() {
        let t = Team::parse(&crate::team::EXAMPLE).unwrap();
        assert!(t.automations.is_default());
        assert!(!serde_yaml::to_string(&t).unwrap().contains("automations"));
        let cfg = parse("  - name: x\n    on: gate_failed\n    do: add_task\n").unwrap();
        let mut t2 = t.clone();
        t2.automations = cfg.clone();
        let y = serde_yaml::to_string(&t2).unwrap();
        assert!(
            y.contains("automations:") && y.contains("do: add_task"),
            "{y}"
        );
        assert_eq!(Team::parse(&y).unwrap().automations, cfg);
    }

    /// Through the board's entry point: the team file is read from the
    /// project root and a fake candi is reachable.
    #[test]
    fn automate_tick_reads_the_team_file() {
        let (d, p) = setup();
        add(&p, "t1", None);
        std::fs::write(
            d.path().join(TEAM_FILE),
            format!(
                "{}\nautomations:\n  - name: drained\n    on: all_done\n    do: message\n    to: \"*\"\n    text: all done\n",
                crate::team::EXAMPLE
            ),
        )
        .unwrap();
        let c = FakeCandi::start(d.path(), |_, _| {
            Ok(agent_info("w1:a1", "idle", None, false))
        });
        c.record_for(d.path());
        let h = crate::link::candi_at(d.path()).expect("fake candi reachable");
        let agents = p.ledger.list_agents().unwrap();
        let mut e = Engine::new(false);
        p.ledger.next_task("w1").unwrap();
        p.ledger.set_status("t1", TaskStatus::Done, None).unwrap();
        tick(&p, &h, &agents, &mut e).unwrap();
        tick(&p, &h, &agents, &mut e).unwrap();
        assert_eq!(fired(&p, "drained").len(), 1);
        // The lead also gets the session summary's board update.
        let bodies: Vec<String> = p
            .inbox
            .unread("lead")
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect();
        assert!(bodies.iter().any(|b| b == "all done"), "{bodies:?}");
    }

    #[test]
    fn session_summary_is_written_once_sent_to_the_lead_and_dismissable() {
        let (dir, p) = setup();
        let agents = p.ledger.list_agents().unwrap();
        add(&p, "t1", None);
        add(&p, "t2", Some("test -f ok"));
        // Not all done yet: nothing.
        assert_eq!(summary_tick(&p, &agents, 1_000).unwrap(), None);
        // t2 fails its gate once, then passes; t1 passes.
        let t = p.ledger.next_task("w1").unwrap().unwrap();
        let first = t.id.clone();
        let (_, g) = p.ledger.finish(&t.id, "w1").unwrap();
        if first == "t2" {
            assert!(!g.passed);
            std::fs::write(dir.path().join("ok"), "").unwrap();
            p.ledger.retry("t2").unwrap();
        }
        while let Some(t) = p.ledger.next_task("w1").unwrap() {
            let (_, g) = p.ledger.finish(&t.id, "w1").unwrap();
            if !g.passed {
                std::fs::write(dir.path().join("ok"), "").unwrap();
                p.ledger.retry(&t.id).unwrap();
            }
        }
        p.ledger
            .mem_add(
                &jg_proto::MemBy::default(),
                &[jg_proto::Learning {
                    kind: "gotcha".into(),
                    title: "Gate needs the ok file".into(),
                    body: "b".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        let tasks = p.ledger.list_tasks(None).unwrap();
        assert!(crate::board::all_done(&tasks), "{tasks:?}");

        let file = summary_tick(&p, &agents, 1_798_000_000)
            .unwrap()
            .expect("written");
        assert!(file.starts_with(dir.path().join(".jonggrang/reports")));
        assert!(file.file_name().unwrap().to_str().unwrap().ends_with(".md"));
        let md = std::fs::read_to_string(&file).unwrap();
        assert!(md.starts_with("# Session summary"), "{md}");
        assert!(md.contains("| Done | 2 |"), "{md}");
        assert!(
            md.contains("| Fixed after a failed gate | 1 (t2) |"),
            "{md}"
        );
        assert!(
            md.contains("gotcha added to memory: Gate needs the ok file"),
            "{md}"
        );
        // Once per drained board.
        assert_eq!(summary_tick(&p, &agents, 1_798_000_100).unwrap(), None);
        let msgs = p.inbox.unread("lead").unwrap();
        assert_eq!(msgs.len(), 1, "{msgs:?}");
        assert!(
            msgs[0]
                .body
                .starts_with("[jonggrang] board update:\n- ✔ all done: 2 done"),
            "{}",
            msgs[0].body
        );
        assert!(
            msgs[0].body.contains(".jonggrang/reports/"),
            "{}",
            msgs[0].body
        );

        // On the board until dismissed.
        let (path, head) = crate::board::open_summary(&p.ledger).expect("open");
        assert!(path.starts_with(".jonggrang/reports/") && head.starts_with("2 done"));
        crate::board::dismiss_summary(&p.ledger).unwrap();
        assert_eq!(crate::board::open_summary(&p.ledger), None);
    }

    #[test]
    fn session_summary_can_be_turned_off_in_the_team_file() {
        let on = Team::parse(crate::team::EXAMPLE.text()).unwrap();
        assert!(on.session_summary);
        let off = Team::parse(&format!(
            "{}\nsession_summary: false\n",
            crate::team::EXAMPLE.text()
        ))
        .unwrap();
        assert!(!off.session_summary);
    }
}
