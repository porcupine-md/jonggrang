//! "MCP servers…": register and manage local MCP servers (docs/local-mcp.md).
//!
//! Local MCP servers are kept on the user's own machine and loaded into a
//! remote team's agents while the user is attached (`jonggrang attach
//! --remote`). The candi client runs on that machine, also when attached
//! remotely, so this dialog runs the LOCAL jonggrang (`jonggrang machine mcp
//! … --json`, the binary this client runs from, or `$CANDI_LOCAL_JONGGRANG`)
//! in a background thread: never `jonggrang.exec` on the server, which must
//! never see commands, env values or headers. The attach bridge watches the
//! registry file and re-registers the connection when it changes.
//!
//! Opened from the global menu and from the space menu of a team space under
//! `attach --remote`. [`LocalMcpOverlay`] is the state machine (keys in,
//! commands out); [`ClientShellState::tick_local_mcp`] polls the running
//! command from the client's timer tick.

use super::*;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};

/// Overrides the local jonggrang binary the dialog runs (tests).
pub(in crate::client::shell) const LOCAL_JONGGRANG_ENV: &str = "CANDI_LOCAL_JONGGRANG";

/// A server's scope as `machine mcp list --json` gives it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub(in crate::client::shell) struct McpScope {
    #[serde(default)]
    pub(in crate::client::shell) all: bool,
    #[serde(default)]
    pub(in crate::client::shell) machines: Vec<String>,
    #[serde(default)]
    pub(in crate::client::shell) sessions: Vec<String>,
}

impl McpScope {
    pub(in crate::client::shell) fn allows(&self, machine: Option<&str>, session: &str) -> bool {
        self.all
            || machine.is_some_and(|m| self.machines.iter().any(|x| x == m))
            || self.sessions.iter().any(|s| s == session)
    }

    pub(in crate::client::shell) fn describe(&self) -> String {
        if self.all {
            return "all".into();
        }
        let parts: Vec<String> = self
            .machines
            .iter()
            .map(|m| format!("machine:{m}"))
            .chain(self.sessions.iter().map(|s| format!("session:{s}")))
            .collect();
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(", ")
        }
    }
}

/// One registered server (`machine mcp list --json`): never env or header
/// values, only their keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub(in crate::client::shell) struct McpEntry {
    pub(in crate::client::shell) name: String,
    #[serde(default)]
    pub(in crate::client::shell) enabled: bool,
    #[serde(default)]
    pub(in crate::client::shell) transport: String,
    #[serde(default)]
    pub(in crate::client::shell) scope: McpScope,
    #[serde(default)]
    pub(in crate::client::shell) tools: Vec<String>,
    #[serde(default)]
    pub(in crate::client::shell) command: Option<String>,
    #[serde(default)]
    pub(in crate::client::shell) args: Vec<String>,
    #[serde(default)]
    pub(in crate::client::shell) url: Option<String>,
    #[serde(default)]
    pub(in crate::client::shell) env_keys: Vec<String>,
    #[serde(default)]
    pub(in crate::client::shell) header_keys: Vec<String>,
}

impl McpEntry {
    /// The command line or URL.
    pub(in crate::client::shell) fn target(&self) -> String {
        match &self.url {
            Some(url) => url.clone(),
            None => std::iter::once(self.command.clone().unwrap_or_default())
                .chain(self.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// `env: K=*** …` / `headers: K=***`, or nothing.
    pub(in crate::client::shell) fn secrets(&self) -> Option<String> {
        let (what, keys) = if self.url.is_some() {
            ("headers", &self.header_keys)
        } else {
            ("env", &self.env_keys)
        };
        (!keys.is_empty()).then(|| {
            let masked: Vec<String> = keys.iter().map(|k| format!("{k}=***")).collect();
            format!("{what}: {}", masked.join(" "))
        })
    }
}

/// Which attach this client is: what decides "forwarded" for a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::client::shell) struct McpConnection {
    /// `(ssh target, remote session)` under `attach --remote`; `None` for a
    /// local client.
    pub(in crate::client::shell) remote: Option<(String, String)>,
    /// The saved machine label of the target (`jonggrang machine list`).
    pub(in crate::client::shell) machine: Option<String>,
}

impl McpConnection {
    /// This client's connection: the remote identity `attach --remote` gives
    /// its client, and the label of the saved machine with that target.
    pub(in crate::client::shell) fn current() -> Self {
        let remote = std::env::var(crate::remote::REMOTE_PREFERENCES_ENV_VAR)
            .ok()
            .and_then(|raw| serde_json::from_str::<(String, String)>(&raw).ok())
            .filter(|(target, session)| !target.is_empty() && !session.is_empty());
        let machine = remote.as_ref().and_then(|(target, _)| {
            crate::client::endpoint::EndpointCatalog::load_profiles()
                .ok()?
                .into_iter()
                .find(|profile| &profile.target == target)
                .map(|profile| profile.label)
        });
        Self { remote, machine }
    }

    pub(in crate::client::shell) fn session(&self) -> Option<&str> {
        self.remote.as_ref().map(|(_, session)| session.as_str())
    }
}

/// A server's live status for this connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum McpStatus {
    Forwarded,
    NotInScope,
    Disabled,
    /// Not attached to a remote team: nothing is forwarded from here.
    NotRemote,
    /// The last test of the server failed.
    Error(String),
}

impl McpStatus {
    pub(in crate::client::shell) fn label(&self) -> &str {
        match self {
            Self::Forwarded => "forwarded",
            Self::NotInScope => "not in scope",
            Self::Disabled => "disabled",
            Self::NotRemote => "enabled",
            Self::Error(_) => "error",
        }
    }
}

pub(in crate::client::shell) fn status(
    entry: &McpEntry,
    connection: &McpConnection,
    errors: &BTreeMap<String, String>,
) -> McpStatus {
    if let Some(error) = errors.get(&entry.name) {
        return McpStatus::Error(error.clone());
    }
    if !entry.enabled {
        return McpStatus::Disabled;
    }
    let Some(session) = connection.session() else {
        return McpStatus::NotRemote;
    };
    if entry.scope.allows(connection.machine.as_deref(), session) {
        McpStatus::Forwarded
    } else {
        McpStatus::NotInScope
    }
}

/// A row of the import list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct ImportRow {
    pub(in crate::client::shell) original: String,
    /// The name it gets, or `Err(why it is skipped)`.
    pub(in crate::client::shell) name: Result<String, String>,
    pub(in crate::client::shell) detail: String,
    pub(in crate::client::shell) checked: bool,
}

/// The rows of `machine mcp import --json`.
pub(in crate::client::shell) fn parse_import(stdout: &str) -> Option<Vec<ImportRow>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let found = value.get("found")?.as_array()?;
    Some(
        found
            .iter()
            .map(|row| {
                let original = row["original"].as_str().unwrap_or_default().to_owned();
                match row.get("server") {
                    Some(server) => {
                        let entry: McpEntry =
                            serde_json::from_value(server.clone()).unwrap_or_default();
                        ImportRow {
                            original,
                            detail: format!("{}  {}", entry.transport, entry.target()),
                            name: Ok(entry.name),
                            checked: true,
                        }
                    }
                    None => ImportRow {
                        original,
                        name: Err(row["skipped"].as_str().unwrap_or("skipped").to_owned()),
                        detail: String::new(),
                        checked: false,
                    },
                }
            })
            .collect(),
    )
}

/// Split a command line into words: whitespace separates, '…' and "…"
/// quote, `\` escapes the next character (outside single quotes).
pub(in crate::client::shell) fn split_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), c) => word.push(c),
            (_, '\\') => {
                word.push(chars.next().ok_or("the line ends in a lone \\")?);
                in_word = true;
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            (None, c) => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("a quote is not closed".into());
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// The `machine mcp add` arguments for the Add form: a URL becomes `--url`
/// and the rows `--header`, else the line is a command and the rows `--env`.
pub(in crate::client::shell) fn add_args(
    name: &str,
    target: &str,
    pairs: &[String],
) -> Result<Vec<String>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("give the server a name (a-z, 0-9, -)".into());
    }
    let target = target.trim();
    if target.is_empty() {
        return Err("give a command line or an http(s):// URL".into());
    }
    let http = target.starts_with("http://") || target.starts_with("https://");
    let mut args = vec!["add".to_owned(), name.to_owned()];
    if http {
        args.extend(["--url".to_owned(), target.to_owned()]);
    }
    for pair in pairs.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if pair
            .split_once('=')
            .is_none_or(|(k, _)| k.trim().is_empty())
        {
            return Err(format!("bad row {:?}: give KEY=VALUE", mask_pair(pair)));
        }
        args.push(if http { "--header" } else { "--env" }.to_owned());
        args.push(pair.to_owned());
    }
    if !http {
        let words = split_words(target)?;
        if words.is_empty() {
            return Err("give a command line or an http(s):// URL".into());
        }
        args.push("--".to_owned());
        args.extend(words);
    }
    Ok(args)
}

/// `KEY=VALUE` with every character of the value shown as `•` (one column
/// each, so a cursor index stays right).
pub(in crate::client::shell) fn mask_pair(pair: &str) -> String {
    match pair.split_once('=') {
        Some((key, value)) => format!("{key}={}", "•".repeat(value.chars().count())),
        None => pair.to_owned(),
    }
}

/// The local jonggrang binary: `$CANDI_LOCAL_JONGGRANG`, else this client's
/// own executable (candi runs inside the `jonggrang` binary).
pub(in crate::client::shell) fn local_program() -> std::path::PathBuf {
    std::env::var_os(LOCAL_JONGGRANG_ENV)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("jonggrang"))
}

/// Run `<program> machine mcp --json <args…>` in a thread: `Ok(stdout)`, or
/// `Err(the error line)` when it fails or cannot start.
fn spawn(program: &std::path::Path, args: Vec<String>) -> Receiver<Result<String, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let program = program.to_owned();
    std::thread::spawn(move || {
        let run = || {
            std::process::Command::new(&program)
                .args(["machine", "mcp", "--json"])
                .args(&args)
                .stdin(std::process::Stdio::null())
                .output()
        };
        let mut output = run();
        // ETXTBSY: the binary was just written (an update, a test's fake).
        for _ in 0..20 {
            if !matches!(&output, Err(e) if e.raw_os_error() == Some(26)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
            output = run();
        }
        let result = match output {
            Err(error) => Err(format!("cannot run {}: {error}", program.display())),
            Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into()),
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let line = stderr
                    .lines()
                    .map(str::trim)
                    .rfind(|line| !line.is_empty() && !line.starts_with("Caused by"))
                    .unwrap_or("failed")
                    .trim_start_matches("Error: ")
                    .trim_start_matches("error: ")
                    .to_owned();
                Err(line)
            }
        };
        let _ = tx.send(result);
    });
    rx
}

/// What a running command is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum Job {
    List,
    /// A change; then the list is read again.
    Change,
    Test {
        name: String,
    },
    FetchTools {
        name: String,
    },
    ImportScan,
    /// `import --yes`, then remove the ones not in `keep`.
    Import {
        keep: Vec<String>,
    },
}

/// An action of a server ("↵" on its row, or its key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum EntryAction {
    Toggle,
    Scope,
    Tools,
    Test,
    Remove,
}

pub(in crate::client::shell) const ENTRY_ACTIONS: [EntryAction; 5] = [
    EntryAction::Toggle,
    EntryAction::Scope,
    EntryAction::Tools,
    EntryAction::Test,
    EntryAction::Remove,
];

impl EntryAction {
    pub(in crate::client::shell) fn label(self, enabled: bool) -> &'static str {
        match self {
            Self::Toggle if enabled => "Disable",
            Self::Toggle => "Enable",
            Self::Scope => "Scope…",
            Self::Tools => "Tools…",
            Self::Test => "Test",
            Self::Remove => "Remove…",
        }
    }
}

/// A choice of the Scope view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum ScopeChoice {
    All,
    Machine(String),
    Session(String),
}

impl ScopeChoice {
    pub(in crate::client::shell) fn label(&self) -> String {
        match self {
            Self::All => "All machines and sessions".into(),
            Self::Machine(m) => format!("Only this machine ({m})"),
            Self::Session(s) => format!("Only this session ({s})"),
        }
    }

    fn args(&self) -> Vec<String> {
        match self {
            Self::All => vec!["--all".into()],
            Self::Machine(m) => vec!["--machine".into(), m.clone()],
            Self::Session(s) => vec!["--session".into(), s.clone()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum McpView {
    List,
    Actions {
        name: String,
        selected: usize,
    },
    Add {
        name: TextEditor,
        target: TextEditor,
        /// KEY=VALUE rows; the last one is always empty (a new row).
        pairs: Vec<TextEditor>,
        /// 0 name, 1 target, 2.. the rows.
        focus: usize,
    },
    Import {
        rows: Vec<ImportRow>,
        selected: usize,
    },
    Scope {
        name: String,
        choices: Vec<ScopeChoice>,
        selected: usize,
    },
    Tools {
        name: String,
        tools: Vec<(String, bool)>,
        selected: usize,
    },
    ConfirmRemove {
        name: String,
    },
}

/// A row of the list view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum McpRow {
    Entry(usize),
    Add,
    Import,
}

pub(in crate::client::shell) enum McpKey {
    Ignored,
    Repaint,
    Close,
}

#[derive(Debug)]
pub(in crate::client::shell) struct LocalMcpOverlay {
    pub(in crate::client::shell) program: std::path::PathBuf,
    pub(in crate::client::shell) connection: McpConnection,
    /// `None` until the first list arrives.
    pub(in crate::client::shell) entries: Option<Vec<McpEntry>>,
    pub(in crate::client::shell) selected: usize,
    pub(in crate::client::shell) view: McpView,
    /// Failed tests, by server name: their status is `error`.
    pub(in crate::client::shell) errors: BTreeMap<String, String>,
    /// The last result line (test, change), or an error.
    pub(in crate::client::shell) message: Option<Result<String, String>>,
    pub(in crate::client::shell) busy: Option<String>,
    pending: Option<(Job, Receiver<Result<String, String>>)>,
    queue: VecDeque<(Job, Vec<String>, String)>,
}

impl LocalMcpOverlay {
    /// Open the dialog and read the list.
    pub(in crate::client::shell) fn new(
        program: std::path::PathBuf,
        connection: McpConnection,
    ) -> Self {
        let mut overlay = Self {
            program,
            connection,
            entries: None,
            selected: 0,
            view: McpView::List,
            errors: BTreeMap::new(),
            message: None,
            busy: None,
            pending: None,
            queue: VecDeque::new(),
        };
        overlay.run(Job::List, vec!["list".into()], "reading local MCP servers…");
        overlay
    }

    pub(in crate::client::shell) fn entries(&self) -> &[McpEntry] {
        self.entries.as_deref().unwrap_or_default()
    }

    pub(in crate::client::shell) fn rows(&self) -> Vec<McpRow> {
        (0..self.entries().len())
            .map(McpRow::Entry)
            .chain([McpRow::Add, McpRow::Import])
            .collect()
    }

    pub(in crate::client::shell) fn entry(&self, name: &str) -> Option<&McpEntry> {
        self.entries().iter().find(|e| e.name == name)
    }

    fn selected_entry(&self) -> Option<&McpEntry> {
        match self.rows().get(self.selected) {
            Some(McpRow::Entry(at)) => self.entries().get(*at),
            _ => None,
        }
    }

    pub(in crate::client::shell) fn status_of(&self, entry: &McpEntry) -> McpStatus {
        status(entry, &self.connection, &self.errors)
    }

    /// Whether a command is running or queued.
    #[cfg(test)]
    pub(in crate::client::shell) fn working(&self) -> bool {
        self.pending.is_some() || !self.queue.is_empty()
    }

    /// Queue a command; it starts when nothing else runs.
    fn run(&mut self, job: Job, args: Vec<String>, busy: &str) {
        self.queue.push_back((job, args, busy.to_owned()));
        self.start_next();
    }

    fn start_next(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some((job, args, busy)) = self.queue.pop_front() else {
            self.busy = None;
            return;
        };
        self.busy = Some(busy);
        self.pending = Some((job, spawn(&self.program, args)));
    }

    fn change(&mut self, args: Vec<String>, busy: &str) {
        self.message = None;
        self.run(Job::Change, args, busy);
    }

    fn refresh(&mut self) {
        self.run(Job::List, vec!["list".into()], "reading local MCP servers…");
    }

    /// Take a finished command's result. Returns whether to repaint.
    pub(in crate::client::shell) fn poll(&mut self) -> bool {
        let Some((_, rx)) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("the command ended without an answer".into()),
        };
        let (job, _) = self.pending.take().expect("checked pending");
        self.finished(job, result);
        self.start_next();
        true
    }

    /// Wait for every queued command (tests).
    #[cfg(test)]
    pub(in crate::client::shell) fn settle(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while self.working() {
            assert!(
                std::time::Instant::now() < deadline,
                "local mcp command hung"
            );
            if !self.poll() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    fn finished(&mut self, job: Job, result: Result<String, String>) {
        let stdout = match result {
            Ok(stdout) => stdout,
            Err(error) => {
                match &job {
                    Job::Test { name } | Job::FetchTools { name } => {
                        self.errors.insert(name.clone(), error.clone());
                        if matches!(job, Job::FetchTools { .. }) {
                            self.view = McpView::List;
                        }
                    }
                    Job::ImportScan => self.view = McpView::List,
                    _ => {}
                }
                if job != Job::List {
                    // Drop what was queued behind a failed change; read the truth.
                    self.queue.clear();
                    self.refresh();
                }
                self.message = Some(Err(error));
                return;
            }
        };
        match job {
            Job::List => match serde_json::from_str::<Vec<McpEntry>>(stdout.trim()) {
                Ok(entries) => {
                    self.errors
                        .retain(|name, _| entries.iter().any(|e| &e.name == name));
                    self.entries = Some(entries);
                    let rows = self.rows().len();
                    self.selected = self.selected.min(rows.saturating_sub(1));
                }
                Err(_) => {
                    self.entries.get_or_insert_with(Vec::new);
                    self.message = Some(Err("jonggrang gave an unexpected server list".into()));
                }
            },
            Job::Change => {
                if self.queue.is_empty() {
                    self.refresh();
                }
            }
            Job::Test { name } => {
                let value: serde_json::Value =
                    serde_json::from_str(stdout.trim()).unwrap_or_default();
                let tools: Vec<String> = value["tools"]
                    .as_array()
                    .map(|t| {
                        t.iter()
                            .filter_map(|t| t.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let from = value["server"]
                    .as_str()
                    .map(|s| format!(" from {s}"))
                    .unwrap_or_default();
                self.errors.remove(&name);
                self.message = Some(Ok(format!(
                    "{name}: {} tool(s){from}: {}",
                    tools.len(),
                    tools.join(", ")
                )));
            }
            Job::FetchTools { name } => {
                let value: serde_json::Value =
                    serde_json::from_str(stdout.trim()).unwrap_or_default();
                let allowed = self
                    .entry(&name)
                    .map(|e| e.tools.clone())
                    .unwrap_or_default();
                let tools = value["tools"]
                    .as_array()
                    .map(|t| {
                        t.iter()
                            .filter_map(|t| t.as_str())
                            .map(|t| {
                                (
                                    t.to_owned(),
                                    allowed.is_empty() || allowed.iter().any(|a| a == t),
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                self.errors.remove(&name);
                if tools.is_empty() {
                    self.message = Some(Err(format!("{name} offers no tools")));
                    self.view = McpView::List;
                } else if let McpView::Tools { name: open, .. } = &self.view {
                    if *open == name {
                        self.view = McpView::Tools {
                            name,
                            tools,
                            selected: 0,
                        };
                    }
                }
            }
            Job::ImportScan => match parse_import(&stdout) {
                Some(rows) if !rows.is_empty() => {
                    if let McpView::Import { .. } = self.view {
                        self.view = McpView::Import { rows, selected: 0 };
                    }
                }
                _ => {
                    self.view = McpView::List;
                    self.message = Some(Ok(
                        "no Claude Code MCP servers found (~/.claude.json, ~/.claude/settings.json)"
                            .into(),
                    ));
                }
            },
            Job::Import { keep } => {
                let imported: Vec<String> = parse_import(&stdout)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|row| row.name.ok())
                    .collect();
                // `import --yes` takes every new one: drop those not checked.
                for name in imported.iter().filter(|n| !keep.contains(n)) {
                    self.queue.push_back((
                        Job::Change,
                        vec!["rm".into(), name.clone()],
                        "importing…".into(),
                    ));
                }
                let kept = imported.iter().filter(|n| keep.contains(n)).count();
                self.message = Some(Ok(format!(
                    "imported {kept} server(s), disabled: enable the ones you want"
                )));
                if self.queue.is_empty() {
                    self.refresh();
                }
            }
        }
    }

    pub(in crate::client::shell) fn handle_key(
        &mut self,
        key: &crate::input::TerminalKey,
    ) -> McpKey {
        if key.kind == crossterm::event::KeyEventKind::Release {
            return McpKey::Ignored;
        }
        match &self.view {
            McpView::List => self.list_key(key),
            McpView::Actions { .. } => self.actions_key(key),
            McpView::Add { .. } => self.add_key(key),
            McpView::Import { .. } => self.import_key(key),
            McpView::Scope { .. } => self.scope_key(key),
            McpView::Tools { .. } => self.tools_key(key),
            McpView::ConfirmRemove { name } => match key.code {
                KeyCode::Enter | KeyCode::Char('y') => {
                    let name = name.clone();
                    self.view = McpView::List;
                    self.change(
                        vec!["rm".into(), name.clone()],
                        &format!("removing {name}…"),
                    );
                    McpKey::Repaint
                }
                KeyCode::Esc | KeyCode::Char('n') => {
                    self.view = McpView::List;
                    McpKey::Repaint
                }
                _ => McpKey::Ignored,
            },
        }
    }

    fn list_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let rows = self.rows();
        match key.code {
            KeyCode::Esc => return McpKey::Close,
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.selected = (self.selected + 1).min(rows.len().saturating_sub(1));
            }
            KeyCode::Enter => match rows.get(self.selected) {
                Some(McpRow::Entry(_)) => {
                    let name = self
                        .selected_entry()
                        .map(|e| e.name.clone())
                        .unwrap_or_default();
                    self.view = McpView::Actions { name, selected: 0 };
                }
                Some(McpRow::Add) => self.open_add(),
                Some(McpRow::Import) => self.open_import(),
                None => return McpKey::Ignored,
            },
            KeyCode::Char('a') => self.open_add(),
            KeyCode::Char('i') => self.open_import(),
            KeyCode::Char(c) => {
                let action = match c {
                    ' ' | 'e' => EntryAction::Toggle,
                    's' => EntryAction::Scope,
                    't' => EntryAction::Tools,
                    'r' => EntryAction::Test,
                    'd' | 'x' => EntryAction::Remove,
                    _ => return McpKey::Ignored,
                };
                let Some(name) = self.selected_entry().map(|e| e.name.clone()) else {
                    return McpKey::Ignored;
                };
                self.entry_action(&name, action);
            }
            KeyCode::Delete => {
                let Some(name) = self.selected_entry().map(|e| e.name.clone()) else {
                    return McpKey::Ignored;
                };
                self.entry_action(&name, EntryAction::Remove);
            }
            _ => return McpKey::Ignored,
        }
        McpKey::Repaint
    }

    fn actions_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let McpView::Actions { name, selected } = &mut self.view else {
            return McpKey::Ignored;
        };
        match key.code {
            KeyCode::Esc => self.view = McpView::List,
            KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1).min(ENTRY_ACTIONS.len() - 1)
            }
            KeyCode::Enter => {
                let (name, action) = (name.clone(), ENTRY_ACTIONS[*selected]);
                self.view = McpView::List;
                self.entry_action(&name, action);
            }
            _ => return McpKey::Ignored,
        }
        McpKey::Repaint
    }

    /// Carry out a server's action (from its row's key or the actions menu).
    pub(in crate::client::shell) fn entry_action(&mut self, name: &str, action: EntryAction) {
        let Some(entry) = self.entry(name).cloned() else {
            return;
        };
        match action {
            EntryAction::Toggle => {
                let (verb, busy) = if entry.enabled {
                    ("disable", "disabling")
                } else {
                    ("enable", "enabling")
                };
                self.change(
                    vec![verb.into(), entry.name.clone()],
                    &format!("{busy} {name}…"),
                );
            }
            EntryAction::Scope => {
                let mut choices = vec![ScopeChoice::All];
                if let Some(machine) = &self.connection.machine {
                    choices.push(ScopeChoice::Machine(machine.clone()));
                }
                if let Some(session) = self.connection.session() {
                    choices.push(ScopeChoice::Session(session.to_owned()));
                }
                let selected = choices
                    .iter()
                    .position(|c| match c {
                        ScopeChoice::All => entry.scope.all,
                        ScopeChoice::Machine(m) => {
                            !entry.scope.all && entry.scope.machines == [m.clone()]
                        }
                        ScopeChoice::Session(s) => {
                            !entry.scope.all && entry.scope.sessions == [s.clone()]
                        }
                    })
                    .unwrap_or(0);
                self.view = McpView::Scope {
                    name: entry.name,
                    choices,
                    selected,
                };
            }
            EntryAction::Tools => {
                self.view = McpView::Tools {
                    name: entry.name.clone(),
                    tools: Vec::new(),
                    selected: 0,
                };
                self.message = None;
                self.run(
                    Job::FetchTools {
                        name: entry.name.clone(),
                    },
                    vec!["test".into(), entry.name],
                    &format!("starting {name} to list its tools…"),
                );
            }
            EntryAction::Test => {
                self.message = None;
                self.run(
                    Job::Test {
                        name: entry.name.clone(),
                    },
                    vec!["test".into(), entry.name],
                    &format!("testing {name}…"),
                );
            }
            EntryAction::Remove => self.view = McpView::ConfirmRemove { name: entry.name },
        }
    }

    fn open_add(&mut self) {
        self.message = None;
        self.view = McpView::Add {
            name: TextEditor::default(),
            target: TextEditor::default(),
            pairs: vec![TextEditor::default()],
            focus: 0,
        };
    }

    fn open_import(&mut self) {
        self.message = None;
        self.view = McpView::Import {
            rows: Vec::new(),
            selected: 0,
        };
        self.run(
            Job::ImportScan,
            vec!["import".into()],
            "reading your Claude Code MCP servers…",
        );
    }

    fn add_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let McpView::Add {
            name,
            target,
            pairs,
            focus,
        } = &mut self.view
        else {
            return McpKey::Ignored;
        };
        let fields = 2 + pairs.len();
        match key.code {
            KeyCode::Esc => {
                self.view = McpView::List;
                return McpKey::Repaint;
            }
            KeyCode::Tab | KeyCode::Down => {
                *focus = (*focus + 1) % fields;
                return McpKey::Repaint;
            }
            KeyCode::BackTab | KeyCode::Up => {
                *focus = (*focus + fields - 1) % fields;
                return McpKey::Repaint;
            }
            KeyCode::Enter => {
                let rows: Vec<String> = pairs.iter().map(|p| p.as_str().to_owned()).collect();
                match add_args(name, target, &rows) {
                    Ok(args) => {
                        let label = name.trim().to_owned();
                        self.view = McpView::List;
                        self.change(args, &format!("adding {label}…"));
                    }
                    Err(error) => self.message = Some(Err(error)),
                }
                return McpKey::Repaint;
            }
            _ => {}
        }
        let editor = match *focus {
            0 => name,
            1 => target,
            n => &mut pairs[n - 2],
        };
        if editor.handle_key(key).is_none() {
            return McpKey::Ignored;
        }
        Self::grow_pairs(pairs);
        McpKey::Repaint
    }

    /// Keep exactly one empty row at the end of the KEY=VALUE rows.
    fn grow_pairs(pairs: &mut Vec<TextEditor>) {
        if pairs.last().is_none_or(|p| !p.is_empty()) {
            pairs.push(TextEditor::default());
        }
    }

    pub(in crate::client::shell) fn insert_text(&mut self, text: &str) {
        if let McpView::Add {
            name,
            target,
            pairs,
            focus,
        } = &mut self.view
        {
            let editor = match *focus {
                0 => name,
                1 => target,
                n => &mut pairs[n - 2],
            };
            editor.insert(text);
            Self::grow_pairs(pairs);
        }
    }

    fn import_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let McpView::Import { rows, selected } = &mut self.view else {
            return McpKey::Ignored;
        };
        match key.code {
            KeyCode::Esc => self.view = McpView::List,
            KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1).min(rows.len().saturating_sub(1))
            }
            KeyCode::Char(' ') => {
                if let Some(row) = rows.get_mut(*selected).filter(|r| r.name.is_ok()) {
                    row.checked = !row.checked;
                }
            }
            KeyCode::Enter => {
                if rows.is_empty() {
                    return McpKey::Ignored;
                }
                let keep: Vec<String> = rows
                    .iter()
                    .filter(|r| r.checked)
                    .filter_map(|r| r.name.clone().ok())
                    .collect();
                self.view = McpView::List;
                if keep.is_empty() {
                    self.message = Some(Ok("nothing imported".into()));
                } else {
                    self.message = None;
                    self.run(
                        Job::Import { keep },
                        vec!["import".into(), "--yes".into()],
                        "importing…",
                    );
                }
            }
            _ => return McpKey::Ignored,
        }
        McpKey::Repaint
    }

    fn scope_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let McpView::Scope {
            name,
            choices,
            selected,
        } = &mut self.view
        else {
            return McpKey::Ignored;
        };
        match key.code {
            KeyCode::Esc => self.view = McpView::List,
            KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1).min(choices.len().saturating_sub(1))
            }
            KeyCode::Enter => {
                let name = name.clone();
                let mut args = vec!["scope".into(), name.clone()];
                args.extend(choices[*selected].args());
                self.view = McpView::List;
                self.change(args, &format!("changing the scope of {name}…"));
            }
            _ => return McpKey::Ignored,
        }
        McpKey::Repaint
    }

    fn tools_key(&mut self, key: &crate::input::TerminalKey) -> McpKey {
        let McpView::Tools {
            name,
            tools,
            selected,
        } = &mut self.view
        else {
            return McpKey::Ignored;
        };
        match key.code {
            KeyCode::Esc => self.view = McpView::List,
            KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1).min(tools.len().saturating_sub(1))
            }
            KeyCode::Char(' ') => {
                if let Some(tool) = tools.get_mut(*selected) {
                    tool.1 = !tool.1;
                }
            }
            KeyCode::Char('a') => {
                let all = tools.iter().all(|t| t.1);
                tools.iter_mut().for_each(|t| t.1 = !all);
            }
            KeyCode::Enter => {
                if tools.is_empty() {
                    return McpKey::Ignored;
                }
                let allowed: Vec<String> =
                    tools.iter().filter(|t| t.1).map(|t| t.0.clone()).collect();
                if allowed.is_empty() {
                    self.message =
                        Some(Err("check at least one tool (or disable the server)".into()));
                    return McpKey::Repaint;
                }
                let name = name.clone();
                let mut args = vec!["tools".into(), name.clone()];
                if allowed.len() == tools.len() {
                    args.push("--all".into());
                } else {
                    args.extend(["--allow".into(), allowed.join(",")]);
                }
                self.view = McpView::List;
                self.change(args, &format!("saving the tools of {name}…"));
            }
            _ => return McpKey::Ignored,
        }
        McpKey::Repaint
    }

    /// The title and key hint of the current view.
    pub(in crate::client::shell) fn title_and_hint(&self) -> (String, &'static str) {
        match &self.view {
            McpView::List => (
                "MCP servers on this machine".into(),
                "↵ actions  a add  i import  space on/off  s scope  t tools  r test  d remove  esc close",
            ),
            McpView::Actions { name, .. } => (name.clone(), "↑↓ move  ↵ choose  esc back"),
            McpView::Add { .. } => (
                "Add MCP server".into(),
                "tab next field  ↵ add  esc back",
            ),
            McpView::Import { .. } => (
                "Import from Claude Code".into(),
                "space check  ↵ import (disabled)  esc back",
            ),
            McpView::Scope { name, .. } => {
                (format!("Scope of {name}"), "↑↓ move  ↵ set  esc back")
            }
            McpView::Tools { name, .. } => (
                format!("Tools of {name}"),
                "space check  a all/none  ↵ save  esc back",
            ),
            McpView::ConfirmRemove { name } => {
                (format!("Remove {name}?"), "↵/y remove  esc cancel")
            }
        }
    }
}

impl ClientShellState {
    /// "MCP servers…": open the dialog (global menu, a remote team's space menu).
    pub(in crate::client::shell) fn open_local_mcp(&mut self, outcome: &mut ClientShellInput) {
        self.overlay = Some(ClientShellOverlay::LocalMcp(Box::new(
            LocalMcpOverlay::new(local_program(), McpConnection::current()),
        )));
        outcome.repaint = true;
    }

    /// Timer tick: take the dialog's finished command.
    pub(in crate::client::shell) fn tick_local_mcp(&mut self, outcome: &mut ClientShellInput) {
        if let Some(ClientShellOverlay::LocalMcp(mcp)) = self.overlay.as_mut() {
            outcome.repaint |= mcp.poll();
        }
    }

    pub(in crate::client::shell) fn route_local_mcp_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) {
        let Some(ClientShellOverlay::LocalMcp(mcp)) = self.overlay.as_mut() else {
            return;
        };
        match mcp.handle_key(key) {
            McpKey::Ignored => {}
            McpKey::Repaint => outcome.repaint = true,
            McpKey::Close => {
                self.overlay = None;
                outcome.repaint = true;
            }
        }
    }
}

#[cfg(test)]
#[path = "local_mcp/tests.rs"]
mod tests;
