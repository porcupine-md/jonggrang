//! Notifications for board events: a candi toast with a sound, and an OS
//! notification.
//!
//! The board engine (one per team) calls [`tick`] every round. It reads new
//! ledger events from its own cursor (`notify.cursor`, compare-and-set, so
//! several boards notify once), maps them to notifications
//! ([`from_event`]), checks the board for "all done" and the lead for
//! "waiting for you", drops repeats ([`Dedupe`]) and groups bursts
//! ([`Batcher`]): at most one notification every [`GROUP_SECS`].
//!
//! Channels:
//! - toast: candi's `notification.show`, with its `done` or `request`
//!   sound. candi sends it to the attached client, so a remote attach
//!   shows it on the user's machine.
//! - OS: `terminal-notifier` or `osascript` on macOS, `notify-send` on
//!   Linux, else an OSC 777 and OSC 9 escape to the terminal (only outside
//!   candi: inside it, the toast covers that). It runs on the machine the
//!   board runs on.
//!
//! Text is short and redacted: a task id, a title or one line of a reason,
//! never gate output or logs.
use crate::project::Project;
use jg_proto::{AgentInfo, Event, Ledger, Role, Task, TaskStatus};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Bursts within this many seconds become one notification.
pub const GROUP_SECS: i64 = 10;
/// The lead must stay waiting this long before it counts (an agent is idle
/// for a moment between tool calls).
pub const LEAD_GRACE_SECS: i64 = 20;
/// Longest body line.
const BODY_MAX: usize = 120;
/// `meta` key: the last event seq read for notifications.
const CURSOR: &str = "notify.cursor";
/// `meta` key: the batch of done tasks the last all-done was sent for.
const ALL_DONE: &str = "notify.all_done";

/// One kind of notification. Also the names in the `events:` config list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    AllDone,
    GateFailed,
    Rejected,
    LeadWaiting,
    CiFailed,
    Stuck,
}

pub const ALL_KINDS: [Kind; 6] = [
    Kind::AllDone,
    Kind::GateFailed,
    Kind::Rejected,
    Kind::LeadWaiting,
    Kind::CiFailed,
    Kind::Stuck,
];

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::AllDone => "all_done",
            Kind::GateFailed => "gate_failed",
            Kind::Rejected => "rejected",
            Kind::LeadWaiting => "lead_waiting",
            Kind::CiFailed => "ci_failed",
            Kind::Stuck => "stuck",
        }
    }

    /// Short words for a title and for a grouped body.
    pub fn label(self) -> &'static str {
        match self {
            Kind::AllDone => "all tasks done",
            Kind::GateFailed => "gate failed",
            Kind::Rejected => "rejected",
            Kind::LeadWaiting => "lead waiting",
            Kind::CiFailed => "CI failed",
            Kind::Stuck => "agent stuck",
        }
    }

    /// candi's sound: `done` for good news, `request` when the user is needed.
    pub fn sound(self) -> &'static str {
        match self {
            Kind::AllDone => "done",
            _ => "request",
        }
    }
}

/// The `notify:` block of a team file. Every field is optional: the
/// project file overrides the global one field by field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<Kind>>,
}

impl Config {
    pub fn is_default(&self) -> bool {
        *self == Config::default()
    }

    /// `self` with every field `over` sets replaced.
    pub fn merge(&self, over: &Config) -> Config {
        Config {
            enabled: over.enabled.or(self.enabled),
            os: over.os.or(self.os),
            toast: over.toast.or(self.toast),
            sound: over.sound.or(self.sound),
            events: over.events.clone().or_else(|| self.events.clone()),
        }
    }

    pub fn settings(&self) -> Settings {
        Settings {
            enabled: self.enabled.unwrap_or(true),
            os: self.os.unwrap_or(true),
            toast: self.toast.unwrap_or(true),
            sound: self.sound.unwrap_or(true),
            events: self
                .events
                .clone()
                .unwrap_or_else(|| ALL_KINDS.to_vec())
                .into_iter()
                .collect(),
        }
    }
}

/// The effective settings: everything on by default.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    pub enabled: bool,
    pub os: bool,
    pub toast: bool,
    pub sound: bool,
    pub events: HashSet<Kind>,
}

impl Settings {
    pub fn wants(&self, k: Kind) -> bool {
        self.enabled && self.events.contains(&k)
    }
}

/// The `notify:` block of one YAML file, if it has one.
pub fn read_block(path: &Path) -> anyhow::Result<Option<Config>> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(None);
    };
    let doc: Value = serde_yaml::from_str(&text).unwrap_or(Value::Null);
    match doc.get("notify") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            Ok(Some(serde_json::from_value(v.clone()).map_err(|e| {
                anyhow::anyhow!("{}: notify: {e}", path.display())
            })?))
        }
    }
}

/// Global `notify:` (`~/.config/jonggrang/jonggrang.yaml`), then the
/// project's `jonggrang.yaml` over it. A broken block counts as absent.
pub fn load(root: &Path) -> Settings {
    let global = crate::team::global_path()
        .and_then(|p| read_block(&p).ok().flatten())
        .unwrap_or_default();
    let project = read_block(&root.join(crate::team::TEAM_FILE))
        .ok()
        .flatten()
        .unwrap_or_default();
    global.merge(&project).settings()
}

/// One notification, before or after grouping.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub kinds: Vec<Kind>,
    /// What it is about: a task id, an agent, a workflow.
    pub subject: String,
    pub title: String,
    pub body: String,
}

impl Note {
    pub fn new(project: &str, kind: Kind, subject: &str, body: &str) -> Note {
        let title = if subject.is_empty() {
            format!("jonggrang · {project}: {}", kind.label())
        } else {
            format!("jonggrang · {project}: {}: {subject}", kind.label())
        };
        Note {
            kinds: vec![kind],
            subject: subject.to_string(),
            title: clean(&title, 80),
            body: clean(body, BODY_MAX),
        }
    }

    /// `request` when any part needs the user, else `done`.
    pub fn sound(&self) -> &'static str {
        if self.kinds.iter().any(|k| k.sound() == "request") {
            "request"
        } else {
            "done"
        }
    }
}

/// One line, secrets redacted, control characters dropped, cut to `max`.
pub fn clean(s: &str, max: usize) -> String {
    let line = s
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let red = jg_hook::security::redact(line);
    // Token shapes `redact` leaves alone: drop the line.
    if jg_hook::security::looks_secret(&red).is_some() {
        return "(hidden: looks like a secret)".to_string();
    }
    let plain: String = red.chars().filter(|c| !c.is_control()).collect();
    crate::style::trunc(&plain, max)
}

/// The user did it themselves (a human CLI call): no notification.
fn by_user(e: &Event) -> bool {
    let human = |v: Option<&str>| v.is_some_and(|s| s == "human" || s == "user");
    human(e.agent.as_deref()) || human(e.data["rejected_by"].as_str())
}

/// Names for ids: a task's title, an agent's display name.
pub struct Names<'a> {
    pub title_of: &'a dyn Fn(&str) -> Option<String>,
    pub name_of: &'a dyn Fn(&str) -> String,
}

/// The notification for one ledger event, if any.
pub fn from_event(e: &Event, project: &str, names: &Names) -> Option<Note> {
    if by_user(e) {
        return None;
    }
    let task = e.task_id.as_deref().unwrap_or("");
    let s = |k: &str| e.data[k].as_str().map(str::to_string);
    match e.kind.as_str() {
        "task.review" => {
            let body = (names.title_of)(task).unwrap_or_else(|| "the task went to review".into());
            Some(Note::new(project, Kind::GateFailed, task, &body))
        }
        "task.rejected" => {
            let by = s("rejected_by").map_or_else(|| "reviewer".into(), |b| (names.name_of)(&b));
            let body = match s("reason").filter(|r| !r.trim().is_empty()) {
                Some(r) => format!("{by}: {r}"),
                None => format!("by {by}"),
            };
            Some(Note::new(project, Kind::Rejected, task, &body))
        }
        "ci.failed" => {
            let wf = s("workflow").unwrap_or_else(|| "CI".into());
            let run = match &e.data["run"] {
                Value::String(r) => Some(r.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            let body = [s("branch"), run.map(|r| format!("run {r}"))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            Some(Note::new(project, Kind::CiFailed, &wf, &body))
        }
        "agent.stuck" => {
            let who = e
                .agent
                .as_deref()
                .map_or_else(|| "an agent".into(), names.name_of);
            let mut body = s("reason").unwrap_or_else(|| "no progress".into());
            if !task.is_empty() {
                body = format!("{task}: {body}");
            }
            Some(Note::new(project, Kind::Stuck, &who, &body))
        }
        _ => None,
    }
}

/// The batch key when every task is done (cancelled ones count as
/// finished, at least one done): the sorted done ids. A new batch (a task
/// added and finished) has a new key, so all-done fires once per batch.
pub fn all_done(tasks: &[Task]) -> Option<String> {
    let finished = |t: &&Task| matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled);
    if tasks.is_empty() || !tasks.iter().all(|t| finished(&t)) {
        return None;
    }
    let mut ids: Vec<&str> = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .map(|t| t.id.as_str())
        .collect();
    if ids.is_empty() {
        return None;
    }
    ids.sort();
    Some(ids.join(","))
}

/// Why the lead waits for the user, from candi's status for its pane:
/// `blocked` is a question or a permission prompt; idle with no open
/// task means it waits for a goal.
pub fn lead_waiting(status: Option<&str>, tasks: &[Task]) -> Option<&'static str> {
    match status? {
        "blocked" => Some("the lead is asking you something"),
        "idle" | "done" => {
            let open = tasks
                .iter()
                .any(|t| !matches!(t.status, TaskStatus::Done | TaskStatus::Cancelled));
            (!open).then_some("the lead waits for your next goal")
        }
        _ => None,
    }
}

/// At most one notification per kind per subject.
#[derive(Debug, Default)]
pub struct Dedupe {
    seen: HashSet<(Kind, String)>,
}

impl Dedupe {
    /// True the first time `(kind, subject)` is seen.
    pub fn first(&mut self, kind: Kind, subject: &str) -> bool {
        self.seen.insert((kind, subject.to_string()))
    }
}

/// Groups bursts: the first note goes out at once, later ones wait until
/// [`GROUP_SECS`] passed since the last send and then go out as one.
#[derive(Debug, Default)]
pub struct Batcher {
    last_sent: Option<i64>,
    pending: Vec<Note>,
}

impl Batcher {
    pub fn push(&mut self, n: Note) {
        self.pending.push(n);
    }

    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// The note to send now, if one is due.
    pub fn due(&mut self, now: i64, project: &str) -> Option<Note> {
        if self.pending.is_empty() {
            return None;
        }
        if self.last_sent.is_some_and(|t| now - t < GROUP_SECS) {
            return None;
        }
        self.last_sent = Some(now);
        let all = std::mem::take(&mut self.pending);
        Some(group(all, project))
    }
}

/// One note for several: the title counts them, the body lists them.
pub fn group(mut notes: Vec<Note>, project: &str) -> Note {
    if notes.len() == 1 {
        return notes.remove(0);
    }
    let parts: Vec<String> = notes
        .iter()
        .map(|n| {
            let k = n.kinds.first().copied().unwrap_or(Kind::AllDone);
            if n.subject.is_empty() {
                k.label().to_string()
            } else {
                format!("{} {}", k.label(), n.subject)
            }
        })
        .collect();
    let mut kinds: Vec<Kind> = notes.iter().flat_map(|n| n.kinds.clone()).collect();
    kinds.sort();
    kinds.dedup();
    Note {
        kinds,
        subject: String::new(),
        title: clean(
            &format!("jonggrang · {project}: {} events", notes.len()),
            80,
        ),
        body: clean(&parts.join(", "), BODY_MAX),
    }
}

/// Where a notification goes. The real one talks to candi and the OS; the
/// tests record calls.
pub trait Notifier {
    /// candi toast; `sound` is `done`, `request` or `none`.
    fn toast(&self, title: &str, body: &str, sound: &str) -> anyhow::Result<()>;
    /// OS notification.
    fn os(&self, title: &str, body: &str) -> anyhow::Result<()>;
}

/// Send one note through the channels `s` allows. Returns what was sent
/// or why not, one entry per channel.
pub fn send(n: &Note, s: &Settings, to: &dyn Notifier) -> Vec<(String, Result<(), String>)> {
    let mut out = Vec::new();
    if s.toast {
        let sound = if s.sound { n.sound() } else { "none" };
        out.push((
            "toast".to_string(),
            to.toast(&n.title, &n.body, sound)
                .map_err(|e| e.to_string()),
        ));
    }
    if s.os {
        out.push((
            "os".to_string(),
            to.os(&n.title, &n.body).map_err(|e| e.to_string()),
        ));
    }
    out
}

/// The OS channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Channel {
    TerminalNotifier(PathBuf),
    Osascript(PathBuf),
    NotifySend(PathBuf),
    /// OSC 777 and OSC 9 escapes to the terminal.
    Osc,
}

impl Channel {
    pub fn name(&self) -> &'static str {
        match self {
            Channel::TerminalNotifier(_) => "terminal-notifier",
            Channel::Osascript(_) => "osascript",
            Channel::NotifySend(_) => "notify-send",
            Channel::Osc => "terminal escape (OSC 777 / OSC 9)",
        }
    }

    /// The command line for a note (empty for [`Channel::Osc`]).
    pub fn command(&self, title: &str, body: &str) -> Vec<String> {
        match self {
            Channel::TerminalNotifier(p) => vec![
                p.display().to_string(),
                "-title".into(),
                title.into(),
                "-message".into(),
                body.into(),
                "-group".into(),
                "jonggrang".into(),
            ],
            Channel::Osascript(p) => vec![
                p.display().to_string(),
                "-e".into(),
                format!(
                    "display notification {} with title {}",
                    applescript_str(body),
                    applescript_str(title)
                ),
            ],
            Channel::NotifySend(p) => vec![
                p.display().to_string(),
                "--app-name=jonggrang".into(),
                title.into(),
                body.into(),
            ],
            Channel::Osc => Vec::new(),
        }
    }

    pub fn send(&self, title: &str, body: &str) -> anyhow::Result<()> {
        if *self == Channel::Osc {
            return osc(title, body);
        }
        let argv = self.command(title, body);
        let mut child = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| anyhow::anyhow!("{}: {e}", self.name()))?;
        // Never block the board on a slow notification daemon.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// A double-quoted AppleScript string.
fn applescript_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The OSC 777 and OSC 9 sequences for a note.
pub fn osc_bytes(title: &str, body: &str) -> String {
    let f = |s: &str| -> String { s.chars().filter(|c| !c.is_control() && *c != ';').collect() };
    format!(
        "\x1b]777;notify;{};{}\x1b\\\x1b]9;{}: {}\x1b\\",
        f(title),
        f(body),
        f(title),
        f(body)
    )
}

fn osc(title: &str, body: &str) -> anyhow::Result<()> {
    if std::env::var_os("CANDI_PANE_ID").is_some() {
        // Inside candi the pane swallows the escape; the toast covers it.
        anyhow::bail!("inside candi: the candi toast carries it");
    }
    use std::io::Write;
    let mut tty = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/tty")
        .map_err(|e| anyhow::anyhow!("no terminal: {e}"))?;
    tty.write_all(osc_bytes(title, body).as_bytes())?;
    tty.flush()?;
    Ok(())
}

/// The OS channel for `os` (`std::env::consts::OS`), looking up commands
/// with `which`.
pub fn pick_channel(os: &str, which: &dyn Fn(&str) -> Option<PathBuf>) -> Channel {
    match os {
        "macos" => which("terminal-notifier")
            .map(Channel::TerminalNotifier)
            .or_else(|| which("osascript").map(Channel::Osascript))
            .unwrap_or(Channel::Osc),
        "linux" | "freebsd" | "openbsd" | "netbsd" => which("notify-send")
            .map(Channel::NotifySend)
            .unwrap_or(Channel::Osc),
        _ => Channel::Osc,
    }
}

/// The channel for this machine.
pub fn channel() -> Channel {
    pick_channel(std::env::consts::OS, &|c| jg_hook::on_path(c))
}

/// The real notifier: candi (when reachable) and the OS channel.
pub struct Live<'a> {
    pub candi: Option<&'a jg_runtime::Candi>,
    pub channel: Channel,
}

impl Notifier for Live<'_> {
    fn toast(&self, title: &str, body: &str, sound: &str) -> anyhow::Result<()> {
        let Some(h) = self.candi else {
            anyhow::bail!("candi is not running");
        };
        h.call(
            "notification.show",
            json!({"title": title, "body": body, "sound": sound}),
        )?;
        Ok(())
    }

    fn os(&self, title: &str, body: &str) -> anyhow::Result<()> {
        self.channel.send(title, body)
    }
}

/// State kept across board rounds.
#[derive(Debug, Default)]
pub struct State {
    dedupe: Dedupe,
    batch: Batcher,
    /// When the lead started waiting (unix time), and why.
    lead_since: Option<(i64, &'static str)>,
    /// The lead's current wait was already notified.
    lead_told: bool,
    /// How many lead waits were notified (their dedupe subject).
    lead_waits: u64,
}

/// One board round. `live` is candi's status per agent id.
pub fn tick(
    p: &Project,
    h: Option<&jg_runtime::Candi>,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    st: &mut State,
) -> anyhow::Result<()> {
    let settings = load(&p.root);
    let live_n = Live {
        candi: h,
        channel: channel(),
    };
    let focused = |pane: &str| -> bool {
        h.and_then(|h| h.call("pane.get", json!({"pane_id": pane})).ok())
            .is_some_and(|r| r["pane"]["focused"].as_bool() == Some(true))
    };
    let sent = round(
        p,
        agents,
        live,
        st,
        &settings,
        crate::style::now(),
        &focused,
    )?;
    if let Some(n) = sent {
        // A missing channel is normal (no candi, no notifier): recorded, not logged.
        let mut results = serde_json::Map::new();
        for (ch, r) in send(&n, &settings, &live_n) {
            let v = match r {
                Ok(()) => "sent".to_string(),
                Err(e) => format!("not sent: {}", clean(&e, 80)),
            };
            results.insert(ch, json!(v));
        }
        let _ = p.ledger.emit(
            "notify.sent",
            None,
            Some(crate::engine::JONGGRANG),
            json!({"kinds": n.kinds, "title": n.title, "channel": live_n.channel.name(),
                   "results": results}),
        );
    }
    Ok(())
}

/// Everything [`tick`] does except sending: returns the note due now.
pub fn round(
    p: &Project,
    agents: &[AgentInfo],
    live: &HashMap<String, String>,
    st: &mut State,
    s: &Settings,
    now: i64,
    focused: &dyn Fn(&str) -> bool,
) -> anyhow::Result<Option<Note>> {
    let project = p.name();
    // Read new events once (cursor CAS: one board per event).
    let cur = p.ledger.get_meta(CURSOR)?;
    let events = match cur.as_deref().and_then(|c| c.parse::<i64>().ok()) {
        None => {
            // First round: start after the history.
            let last = p.ledger.events_since(0)?.last().map_or(0, |e| e.seq);
            p.ledger
                .cas_meta(CURSOR, cur.as_deref(), &last.to_string())?;
            Vec::new()
        }
        Some(from) => {
            let evs = p.ledger.events_since(from)?;
            match evs.last() {
                Some(l)
                    if p.ledger
                        .cas_meta(CURSOR, cur.as_deref(), &l.seq.to_string())? =>
                {
                    evs
                }
                _ => Vec::new(),
            }
        }
    };
    let tasks = p.ledger.list_tasks(None)?;
    let title_of = |id: &str| tasks.iter().find(|t| t.id == id).map(|t| t.title.clone());
    let name_of = |id: &str| {
        agents
            .iter()
            .find(|a| a.id == id)
            .map_or_else(|| id.to_string(), |a| a.name.clone())
    };
    let names = Names {
        title_of: &title_of,
        name_of: &name_of,
    };
    for e in &events {
        if let Some(n) = from_event(e, &project, &names) {
            let k = n.kinds[0];
            if s.wants(k) && st.dedupe.first(k, &n.subject) {
                st.batch.push(n);
            }
        }
    }

    // All done, once per batch across boards.
    if let Some(key) = all_done(&tasks) {
        let old = p.ledger.get_meta(ALL_DONE)?;
        if old.as_deref() != Some(key.as_str())
            && p.ledger.cas_meta(ALL_DONE, old.as_deref(), &key)?
            && s.wants(Kind::AllDone)
        {
            let n = tasks
                .iter()
                .filter(|t| t.status == TaskStatus::Done)
                .count();
            st.batch.push(Note::new(
                &project,
                Kind::AllDone,
                "",
                &format!("{n} task(s) done"),
            ));
        }
    }

    // The lead waits for the user.
    let lead = agents
        .iter()
        .find(|a| a.role == Role::Lead && a.status != "gone");
    let why = lead.and_then(|a| lead_waiting(live.get(&a.id).map(String::as_str), &tasks));
    match (why, lead) {
        (Some(w), Some(a)) => {
            let since = match st.lead_since {
                Some((t, old)) if old == w => t,
                _ => {
                    st.lead_since = Some((now, w));
                    st.lead_told = false;
                    now
                }
            };
            let looking = a.pane_id.as_deref().is_some_and(focused);
            if !st.lead_told && now - since >= LEAD_GRACE_SECS && s.wants(Kind::LeadWaiting) {
                st.lead_told = true;
                if !looking {
                    st.lead_waits += 1;
                    if st
                        .dedupe
                        .first(Kind::LeadWaiting, &st.lead_waits.to_string())
                    {
                        let mut n = Note::new(&project, Kind::LeadWaiting, "", w);
                        n.subject = a.name.clone();
                        st.batch.push(n);
                    }
                }
            }
        }
        _ => {
            st.lead_since = None;
            st.lead_told = false;
        }
    }

    if !s.enabled {
        st.batch = Batcher::default();
        return Ok(None);
    }
    Ok(st.batch.due(now, &project))
}

/// `jonggrang notify` subcommands.
#[derive(clap::Subcommand)]
pub enum NotifyCmd {
    /// Send one sample notification through every channel (candi toast
    /// with sound, OS notification) and print what each did.
    Test,
    /// Show the effective notification settings and the OS channel.
    Show,
}

pub fn run(root: &Path, c: NotifyCmd, json_out: bool) -> anyhow::Result<i32> {
    let s = load(root);
    let ch = channel();
    match c {
        NotifyCmd::Show => {
            let mut events: Vec<&str> = s.events.iter().map(|k| k.as_str()).collect();
            events.sort();
            if json_out {
                println!(
                    "{}",
                    json!({"enabled": s.enabled, "os": s.os, "toast": s.toast,
                           "sound": s.sound, "events": events, "channel": ch.name()})
                );
            } else {
                let on = |b: bool| if b { "on" } else { "off" };
                println!("enabled  {}", on(s.enabled));
                println!("toast    {}", on(s.toast));
                println!("sound    {}", on(s.sound));
                println!("os       {} ({})", on(s.os), ch.name());
                println!("events   {}", events.join(", "));
            }
            Ok(0)
        }
        NotifyCmd::Test => {
            let project = crate::project::project_name(root);
            let n = Note::new(
                &project,
                Kind::GateFailed,
                "test",
                "a sample notification from jonggrang notify test",
            );
            let h = crate::link::candi_at(root);
            let live = Live {
                candi: h.as_ref(),
                channel: ch.clone(),
            };
            // Every channel, whatever the config says.
            let all = Settings {
                enabled: true,
                os: true,
                toast: true,
                sound: true,
                events: ALL_KINDS.into_iter().collect(),
            };
            let res = send(&n, &all, &live);
            if json_out {
                let r: Vec<Value> = res
                    .iter()
                    .map(|(c, r)| match r {
                        Ok(()) => json!({"channel": c, "ok": true}),
                        Err(e) => json!({"channel": c, "ok": false, "error": e}),
                    })
                    .collect();
                println!(
                    "{}",
                    json!({"title": n.title, "os_channel": ch.name(), "results": r})
                );
            } else {
                for (c, r) in &res {
                    let label = if c == "os" {
                        format!("os ({})", ch.name())
                    } else {
                        "toast".into()
                    };
                    match r {
                        Ok(()) => println!("{label}: sent"),
                        Err(e) => println!("{label}: not sent ({e})"),
                    }
                }
            }
            Ok(if res.iter().any(|(_, r)| r.is_ok()) {
                0
            } else {
                1
            })
        }
    }
}

#[cfg(test)]
#[path = "notify/tests.rs"]
mod tests;
