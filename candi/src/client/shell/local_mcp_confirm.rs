//! Local MCP confirm prompt (docs/local-mcp.md, "Confirm").
//!
//! For a local MCP server registered with `confirm`, the attach bridge on
//! this machine holds every tool call and asks its broker
//! (`crates/jg-cli/src/localmcp/confirm.rs`). The broker reaches the user
//! through this client: `jonggrang attach --remote` names a private unix
//! socket and a token in the client's environment ([`SOCKET_ENV`],
//! [`TOKEN_ENV`]). With neither set (no remote attach) nothing runs.
//!
//! Newline-delimited JSON. The client sends `{"token":…}`; the broker sends
//! `{"op":"ask","id","server","tool","agent","task","args","secs"}` for every
//! pending request (all of them right after connecting) and
//! `{"op":"gone","id"}` when one is decided elsewhere, timed out or withdrawn;
//! the client answers `{"op":"answer","id","answer":"once"|"tool10m"|"detach"|"deny"}`.
//! The broker denies on its own timeout, so an unanswered prompt is safe.
//!
//! A background thread ([`ConfirmLink`]) keeps the connection (reconnecting
//! every few seconds) and hands events to [`ClientShellState::tick_local_mcp_confirm`],
//! polled from the shell tick. Pending requests queue in [`LocalMcpConfirm`];
//! the first one is shown in a centered overlay
//! ([`ClientShellOverlay::LocalMcpConfirm`]) that sets aside whatever overlay
//! was open and restores it once the queue is empty.
//!
//! Operator MCP confirm (docs/operator-mcp.md, "Confirm"): a
//! `jonggrang mcp --operator` server in control mode runs a broker of the
//! same protocol in a private dir under the session's data dir
//! (`<dir of candi.sock>/operator-confirm/<id>/`, socket `c`, token file
//! `token`, both 0600 in 0700 dirs). This client scans that dir every
//! second and keeps one link per broker. Its asks carry `"kind":"operator"`,
//! the operator client's name as `agent` and the reason as `why`; their
//! answers are once, `detach` (this kind for the operator connection) or
//! deny (no 10-minute grant).

use super::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The client's env var with the broker socket's path.
pub(in crate::client::shell) const SOCKET_ENV: &str = "JG_LOCAL_MCP_CONFIRM";
/// The client's env var with the broker socket's token.
pub(in crate::client::shell) const TOKEN_ENV: &str = "JG_LOCAL_MCP_CONFIRM_TOKEN";
/// How long the reader waits before reconnecting to a missing broker.
const RECONNECT: Duration = Duration::from_secs(3);
/// What `secs` means when the broker leaves it out.
const DEFAULT_SECS: u64 = 60;
/// The operator brokers' dir, next to the session's API socket.
pub(in crate::client::shell) const OPERATOR_DIR: &str = "operator-confirm";
/// How often the operator brokers' dir is scanned.
const OPERATOR_SCAN: Duration = Duration::from_secs(1);
/// How long the allow keys (Enter, t, a) stay dead after a request becomes
/// the one shown. The prompt opens asynchronously, maybe mid-typing: a key
/// meant for a pane must not approve a call the user never saw. Esc (deny)
/// is live at once.
pub(in crate::client::shell) const ARM_DELAY: Duration = Duration::from_millis(700);

/// One held tool call, as the broker described it. `agent` and `task` are
/// what the server reported: shown, never trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) struct ConfirmAsk {
    pub(in crate::client::shell) id: u64,
    pub(in crate::client::shell) server: String,
    pub(in crate::client::shell) tool: String,
    pub(in crate::client::shell) agent: Option<String>,
    pub(in crate::client::shell) task: Option<String>,
    /// Short redacted argument summary.
    pub(in crate::client::shell) args: String,
    /// When the broker denies it by itself.
    pub(in crate::client::shell) deadline: Instant,
    /// Which broker link it came on (0: the attach broker).
    pub(in crate::client::shell) link: u64,
    /// An operator MCP action (`"kind":"operator"`), not a local MCP call.
    pub(in crate::client::shell) operator: bool,
    /// Why it needs a confirm (operator asks).
    pub(in crate::client::shell) why: Option<String>,
}

impl ConfirmAsk {
    /// The overlay's title: `local-<server>.<tool>`, as agents see the tool.
    pub(in crate::client::shell) fn title(&self) -> String {
        if self.operator {
            return format!("operator: {}", self.tool);
        }
        format!("local-{}.{}", self.server, self.tool)
    }

    /// Who asked, labelled as the server's claim.
    pub(in crate::client::shell) fn requested_by(&self) -> String {
        if self.operator {
            let who = self.agent.as_deref().unwrap_or("an unknown MCP client");
            return match &self.why {
                Some(why) => format!("requested by {who} (operator MCP): {why}"),
                None => format!("requested by {who} (operator MCP)"),
            };
        }
        let agent = self.agent.as_deref().unwrap_or("an unknown agent");
        let task = match &self.task {
            Some(task) => format!("task {task}"),
            None => "no task".to_owned(),
        };
        format!("requested by {agent} ({task}, reported by server)")
    }

    /// Whole seconds left before the broker denies it, rounded up.
    pub(in crate::client::shell) fn secs_left(&self, now: Instant) -> u64 {
        let left = self.deadline.saturating_duration_since(now);
        left.as_millis().div_ceil(1000) as u64
    }
}

/// The user's answer to one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client::shell) enum ConfirmAnswer {
    /// Enter: allow this call.
    Once,
    /// t: allow this tool for 10 minutes.
    Tool10m,
    /// a: allow this tool until detach.
    Detach,
    /// Esc: deny.
    Deny,
}

impl ConfirmAnswer {
    fn as_str(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Tool10m => "tool10m",
            Self::Detach => "detach",
            Self::Deny => "deny",
        }
    }

    /// The overlay key for an answer, if `key` is one.
    pub(in crate::client::shell) fn from_key(key: &crate::input::TerminalKey) -> Option<Self> {
        use crossterm::event::KeyModifiers;
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return None;
        }
        match key.code {
            KeyCode::Enter => Some(Self::Once),
            KeyCode::Char('t') => Some(Self::Tool10m),
            KeyCode::Char('a') => Some(Self::Detach),
            KeyCode::Esc => Some(Self::Deny),
            _ => None,
        }
    }

    /// True for the answers that allow the call (held back until armed).
    pub(in crate::client::shell) fn allows(self) -> bool {
        !matches!(self, Self::Deny)
    }
}

/// The line the client sends for an answer.
pub(in crate::client::shell) fn answer_line(id: u64, answer: ConfirmAnswer) -> String {
    format!(
        "{}\n",
        json!({"op": "answer", "id": id, "answer": answer.as_str()})
    )
}

/// What the reader thread hands to the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::client::shell) enum ConfirmEvent {
    Ask(ConfirmAsk),
    Gone(u64),
    /// The connection closed: the broker resends what is pending on reconnect.
    Disconnected,
}

/// One broker line, read at `now`. Unknown or malformed lines are `None`.
pub(in crate::client::shell) fn parse_line(line: &str, now: Instant) -> Option<ConfirmEvent> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let id = v.get("id")?.as_u64()?;
    let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    match v.get("op")?.as_str()? {
        "ask" => Some(ConfirmEvent::Ask(ConfirmAsk {
            id,
            server: text("server")?,
            tool: text("tool")?,
            agent: text("agent").filter(|s| !s.is_empty()),
            task: text("task").filter(|s| !s.is_empty()),
            args: text("args").unwrap_or_default(),
            link: 0,
            operator: v.get("kind").and_then(Value::as_str) == Some("operator"),
            why: text("why").filter(|s| !s.is_empty()),
            deadline: now
                + Duration::from_secs(
                    v.get("secs")
                        .and_then(Value::as_u64)
                        .unwrap_or(DEFAULT_SECS),
                ),
        })),
        "gone" => Some(ConfirmEvent::Gone(id)),
        _ => None,
    }
}

type Writer = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

/// The connection to the broker: events in, answers out.
pub(in crate::client::shell) struct ConfirmLink {
    rx: Receiver<ConfirmEvent>,
    out: Writer,
    /// The reader thread ended (an operator broker went away).
    ended: bool,
}

impl ConfirmLink {
    /// A link to the broker named in the environment, or `None` when this
    /// client was not started by `jonggrang attach --remote`.
    fn from_env() -> Option<Self> {
        let path = std::env::var_os(SOCKET_ENV).filter(|p| !p.is_empty())?;
        let token = std::env::var(TOKEN_ENV).ok().filter(|t| !t.is_empty())?;
        Some(Self::connect(PathBuf::from(path), token))
    }

    /// Start the reader thread for the broker at `path`.
    pub(in crate::client::shell) fn connect(path: PathBuf, token: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let out: Writer = Arc::default();
        let writer = Arc::clone(&out);
        let _ = std::thread::Builder::new()
            .name("local-mcp-confirm".into())
            .spawn(move || reader_loop(path, token, tx, writer, true));
        Self {
            rx,
            out,
            ended: false,
        }
    }

    /// A link to the operator broker in `dir` (socket `c`, token file
    /// `token`), or `None` when its token cannot be read. It never
    /// reconnects: a broker that went away does not come back.
    pub(in crate::client::shell) fn connect_operator(dir: &std::path::Path) -> Option<Self> {
        let token = std::fs::read_to_string(dir.join("token")).ok()?;
        let token = token.trim().to_owned();
        if token.is_empty() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let out: Writer = Arc::default();
        let writer = Arc::clone(&out);
        let path = dir.join("c");
        let _ = std::thread::Builder::new()
            .name("operator-confirm".into())
            .spawn(move || reader_loop(path, token, tx, writer, false));
        Some(Self {
            rx,
            out,
            ended: false,
        })
    }

    /// A link fed by `tx` whose answers go to `out` (tests).
    #[cfg(test)]
    pub(in crate::client::shell) fn fake(
        out: Box<dyn Write + Send>,
    ) -> (mpsc::Sender<ConfirmEvent>, Self) {
        let (tx, rx) = mpsc::channel();
        let link = Self {
            rx,
            out: Arc::new(Mutex::new(Some(out))),
            ended: false,
        };
        (tx, link)
    }

    /// Every event that arrived since the last call.
    fn drain(&mut self) -> Vec<ConfirmEvent> {
        let mut events = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                // The thread is gone: nothing more will come.
                Err(TryRecvError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
        events
    }

    /// Send one answer. A broken connection is dropped; the reader then
    /// reconnects and the broker resends what is still pending.
    fn send(&self, id: u64, answer: ConfirmAnswer) {
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = out.as_mut() {
            let line = answer_line(id, answer);
            if w.write_all(line.as_bytes())
                .and_then(|()| w.flush())
                .is_err()
            {
                *out = None;
            }
        }
    }
}

/// Keep a connection to the broker for the client's lifetime
/// (`reconnect`), or for one connection (an operator broker).
fn reader_loop(
    path: PathBuf,
    token: String,
    tx: mpsc::Sender<ConfirmEvent>,
    out: Writer,
    reconnect: bool,
) {
    loop {
        if let Ok(stream) = UnixStream::connect(&path) {
            if let Ok(mut w) = stream.try_clone() {
                let hello = format!("{}\n", json!({ "token": token }));
                if w.write_all(hello.as_bytes())
                    .and_then(|()| w.flush())
                    .is_ok()
                {
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(w));
                    for line in BufReader::new(stream).lines() {
                        let Ok(line) = line else { break };
                        if let Some(event) = parse_line(&line, Instant::now()) {
                            if tx.send(event).is_err() {
                                return;
                            }
                        }
                    }
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    if tx.send(ConfirmEvent::Disconnected).is_err() {
                        return;
                    }
                }
            }
        }
        if !reconnect {
            return;
        }
        std::thread::sleep(RECONNECT);
    }
}

/// The shell's confirm state: the link and the queue of pending requests,
/// oldest first.
#[derive(Default)]
pub(in crate::client::shell) struct LocalMcpConfirm {
    started: bool,
    link: Option<ConfirmLink>,
    /// Where operator brokers appear (`None`: not scanned).
    operator_dir: Option<PathBuf>,
    last_scan: Option<Instant>,
    /// Operator broker links: (dir name, link id, link).
    operators: Vec<(String, u64, ConfirmLink)>,
    /// Broker dirs whose link ended or could not start: not retried.
    dead: std::collections::HashSet<String>,
    next_link: u64,
    pending: Vec<ConfirmAsk>,
    /// The countdown last drawn, to repaint once a second.
    shown_secs: Option<u64>,
    /// The request shown and when its allow keys arm.
    front: Option<((u64, u64), Instant)>,
    /// Whether the hint was last drawn armed, to repaint when it arms.
    shown_armed: bool,
}

impl LocalMcpConfirm {
    /// Use `link` instead of the environment's broker (tests).
    #[cfg(test)]
    pub(in crate::client::shell) fn with_link(link: ConfirmLink) -> Self {
        Self {
            started: true,
            link: Some(link),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(in crate::client::shell) fn pending(&self) -> &[ConfirmAsk] {
        &self.pending
    }

    /// Apply one event of the attach broker; true when the queue changed.
    #[cfg(test)]
    pub(in crate::client::shell) fn apply(&mut self, event: ConfirmEvent) -> bool {
        self.apply_from(0, event)
    }

    /// Apply one event that came on `link`; true when the queue changed.
    pub(in crate::client::shell) fn apply_from(&mut self, link: u64, event: ConfirmEvent) -> bool {
        match event {
            ConfirmEvent::Ask(mut ask) => {
                ask.link = link;
                if let Some(at) = self
                    .pending
                    .iter()
                    .position(|p| p.link == link && p.id == ask.id)
                {
                    // Resent after a reconnect: keep its place.
                    self.pending[at] = ask;
                } else {
                    self.pending.push(ask);
                }
                true
            }
            ConfirmEvent::Gone(id) => {
                let before = self.pending.len();
                self.pending.retain(|p| !(p.link == link && p.id == id));
                self.pending.len() != before
            }
            ConfirmEvent::Disconnected => {
                let before = self.pending.len();
                self.pending.retain(|p| p.link != link);
                self.pending.len() != before
            }
        }
    }

    /// Every event since the last call, from every link, with its link
    /// id. Operator links whose broker went away are dropped.
    fn drain_all(&mut self) -> Vec<(u64, ConfirmEvent)> {
        let mut out: Vec<(u64, ConfirmEvent)> = self
            .link
            .as_mut()
            .map(ConfirmLink::drain)
            .unwrap_or_default()
            .into_iter()
            .map(|e| (0, e))
            .collect();
        for (_, id, link) in &mut self.operators {
            out.extend(link.drain().into_iter().map(|e| (*id, e)));
        }
        let dead = &mut self.dead;
        self.operators.retain(|(name, id, link)| {
            if link.ended {
                dead.insert(name.clone());
                out.push((*id, ConfirmEvent::Disconnected));
            }
            !link.ended
        });
        out
    }

    /// Look for new operator brokers (at most every [`OPERATOR_SCAN`]).
    fn scan_operators(&mut self, now: Instant) {
        let Some(dir) = self.operator_dir.clone() else {
            return;
        };
        if self
            .last_scan
            .is_some_and(|at| now.saturating_duration_since(at) < OPERATOR_SCAN)
        {
            return;
        }
        self.last_scan = Some(now);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.dead.contains(&name) || self.operators.iter().any(|(n, _, _)| *n == name) {
                continue;
            }
            match ConfirmLink::connect_operator(&entry.path()) {
                Some(link) => {
                    self.next_link += 1;
                    self.operators.push((name, self.next_link, link));
                }
                None => {
                    self.dead.insert(name);
                }
            }
        }
    }

    /// Note a new request at the front: its allow keys arm after
    /// [`ARM_DELAY`] from `now`.
    pub(in crate::client::shell) fn refresh_front(&mut self, now: Instant) {
        let id = self.pending.first().map(|p| (p.link, p.id));
        if self.front.map(|(f, _)| f) != id {
            self.front = id.map(|id| (id, now + ARM_DELAY));
        }
    }

    /// When the front request's allow keys arm.
    pub(in crate::client::shell) fn armed_at(&self) -> Option<Instant> {
        self.front.map(|(_, at)| at)
    }

    /// Whether the front request's allow keys are live at `now`.
    pub(in crate::client::shell) fn armed(&self, now: Instant) -> bool {
        self.armed_at().is_some_and(|at| now >= at)
    }

    /// Drop requests past their deadline (the broker has denied them);
    /// true when the queue changed.
    pub(in crate::client::shell) fn expire(&mut self, now: Instant) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.deadline > now);
        self.pending.len() != before
    }

    /// Answer the request shown (the oldest) and drop it from the queue.
    pub(in crate::client::shell) fn answer(&mut self, answer: ConfirmAnswer) -> Option<u64> {
        if self.pending.is_empty() {
            return None;
        }
        let ask = self.pending.remove(0);
        // An operator ask has no 10-minute grant: `t` is not offered.
        let link = if ask.link == 0 {
            self.link.as_ref()
        } else {
            self.operators
                .iter()
                .find(|(_, id, _)| *id == ask.link)
                .map(|(_, _, l)| l)
        };
        if let Some(link) = link {
            link.send(ask.id, answer);
        }
        Some(ask.id)
    }
}

/// The overlay: a copy of the queue to draw, and the overlay it covers.
#[derive(Debug)]
pub(in crate::client::shell) struct LocalMcpConfirmOverlay {
    pub(in crate::client::shell) pending: Vec<ConfirmAsk>,
    pub(in crate::client::shell) covered: Option<Box<ClientShellOverlay>>,
    /// When the allow keys arm (drawn dimmed until then).
    pub(in crate::client::shell) armed_at: Option<Instant>,
}

/// The overlay's allow-key hints, dimmed until armed.
pub(in crate::client::shell) const CONFIRM_HINT_ALLOW: &str =
    "↵ allow once   t this tool 10 min   a until detach";
/// The allow-key hints of an operator ask (no 10-minute grant).
pub(in crate::client::shell) const CONFIRM_HINT_ALLOW_OPERATOR: &str =
    "↵ allow once   a this kind for this connection";
/// The overlay's deny-key hint, always live.
pub(in crate::client::shell) const CONFIRM_HINT_DENY: &str = "esc deny";

impl ClientShellState {
    /// Timer tick: connect on first use, take the broker's events, expire
    /// requests and keep the overlay in step with the queue.
    pub(in crate::client::shell) fn tick_local_mcp_confirm(
        &mut self,
        now: Instant,
        outcome: &mut ClientShellInput,
    ) {
        let confirm = &mut self.local_mcp_confirm;
        if !confirm.started {
            confirm.started = true;
            confirm.link = ConfirmLink::from_env();
            confirm.operator_dir = crate::session::active_api_socket_path()
                .parent()
                .map(|d| d.join(OPERATOR_DIR));
        }
        confirm.scan_operators(now);
        let mut changed = false;
        for (link, event) in confirm.drain_all() {
            changed |= confirm.apply_from(link, event);
        }
        changed |= confirm.expire(now);
        confirm.refresh_front(now);
        let armed = confirm.armed(now);
        if armed != confirm.shown_armed {
            confirm.shown_armed = armed;
            outcome.repaint = true;
        }
        let secs = confirm.pending.first().map(|p| p.secs_left(now));
        if secs != confirm.shown_secs {
            confirm.shown_secs = secs;
            outcome.repaint = true;
        }
        let shown = matches!(self.overlay, Some(ClientShellOverlay::LocalMcpConfirm(_)));
        if changed || shown == self.local_mcp_confirm.pending.is_empty() {
            self.sync_local_mcp_confirm();
            outcome.repaint = true;
        }
    }

    /// Show the queue's first request, or restore the covered overlay once
    /// the queue is empty.
    fn sync_local_mcp_confirm(&mut self) {
        let pending = self.local_mcp_confirm.pending.clone();
        let armed_at = self.local_mcp_confirm.armed_at();
        match self.overlay.as_mut() {
            Some(ClientShellOverlay::LocalMcpConfirm(o)) if pending.is_empty() => {
                let covered = o.covered.take();
                self.overlay = covered.map(|c| *c);
            }
            Some(ClientShellOverlay::LocalMcpConfirm(o)) => {
                o.pending = pending;
                o.armed_at = armed_at;
            }
            _ if pending.is_empty() => {}
            _ => {
                let covered = self.overlay.take().map(Box::new);
                self.overlay = Some(ClientShellOverlay::LocalMcpConfirm(Box::new(
                    LocalMcpConfirmOverlay {
                        pending,
                        covered,
                        armed_at,
                    },
                )));
            }
        }
    }

    /// A key while the confirm overlay is open: answer or swallow it.
    pub(in crate::client::shell) fn route_local_mcp_confirm_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) {
        self.route_local_mcp_confirm_key_at(key, Instant::now(), outcome);
    }

    /// [`Self::route_local_mcp_confirm_key`] at `now`: an allow key before
    /// the front request is armed is swallowed, not answered.
    pub(in crate::client::shell) fn route_local_mcp_confirm_key_at(
        &mut self,
        key: &crate::input::TerminalKey,
        now: Instant,
        outcome: &mut ClientShellInput,
    ) {
        let Some(answer) = ConfirmAnswer::from_key(key) else {
            return;
        };
        let confirm = &mut self.local_mcp_confirm;
        if answer.allows() && !confirm.armed(now) {
            return;
        }
        let operator = confirm.pending.first().is_some_and(|p| p.operator);
        if operator && answer == ConfirmAnswer::Tool10m {
            return;
        }
        if confirm.answer(answer).is_some() {
            confirm.refresh_front(now);
            self.sync_local_mcp_confirm();
            outcome.repaint = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::TerminalKey;
    use crossterm::event::KeyModifiers;

    /// A writer whose bytes the test can read.
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Sink {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
    }

    fn ask_json(id: u64, tool: &str) -> String {
        json!({"op": "ask", "id": id, "server": "chrome", "tool": tool,
               "agent": "worker-2", "task": "foo", "args": "url=https://x", "secs": 42})
        .to_string()
    }

    fn ask(id: u64, tool: &str) -> ConfirmEvent {
        parse_line(&ask_json(id, tool), Instant::now()).unwrap()
    }

    fn state() -> (ClientShellState, mpsc::Sender<ConfirmEvent>, Sink) {
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        let sink = Sink::default();
        let (tx, link) = ConfirmLink::fake(Box::new(sink.clone()));
        state.local_mcp_confirm = LocalMcpConfirm::with_link(link);
        (state, tx, sink)
    }

    fn tick(state: &mut ClientShellState) -> ClientShellInput {
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(Instant::now(), &mut outcome);
        outcome
    }

    /// Press a key once the front request is armed.
    fn press(state: &mut ClientShellState, code: KeyCode) {
        state.local_mcp_confirm.front = state
            .local_mcp_confirm
            .front
            .map(|(id, at)| (id, at - ARM_DELAY));
        press_now(state, code);
    }

    /// Press a key at once, through the overlay's key routing.
    fn press_now(state: &mut ClientShellState, code: KeyCode) {
        let mut outcome = ClientShellInput::default();
        state.route_overlay_key(&TerminalKey::new(code, KeyModifiers::NONE), &mut outcome);
    }

    #[test]
    fn allow_keys_wait_for_the_arming_delay() {
        let (mut state, tx, sink) = state();
        let now = Instant::now();
        tx.send(ask(1, "a")).unwrap();
        tx.send(ask(2, "b")).unwrap();
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(now, &mut outcome);
        let key = |c| TerminalKey::new(c, KeyModifiers::NONE);
        let mut outcome = ClientShellInput::default();
        // Typed right after the prompt opened: swallowed, no answer.
        for code in [KeyCode::Enter, KeyCode::Char('t'), KeyCode::Char('a')] {
            state.route_local_mcp_confirm_key_at(&key(code), now, &mut outcome);
            state.route_local_mcp_confirm_key_at(
                &key(code),
                now + ARM_DELAY - Duration::from_millis(1),
                &mut outcome,
            );
        }
        assert!(sink.lines().is_empty());
        assert_eq!(shown(&state), vec![1, 2]);
        // The tick repaints once it arms.
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(now + ARM_DELAY, &mut outcome);
        assert!(outcome.repaint);
        // The same key after the delay answers.
        let t1 = now + ARM_DELAY;
        state.route_local_mcp_confirm_key_at(&key(KeyCode::Enter), t1, &mut outcome);
        assert_eq!(sink.lines().len(), 1);
        assert_eq!(sink.lines()[0]["id"], 1);
        assert_eq!(sink.lines()[0]["answer"], "once");
        // The next request moved to the front: disarmed again.
        state.route_local_mcp_confirm_key_at(&key(KeyCode::Char('a')), t1, &mut outcome);
        assert_eq!(sink.lines().len(), 1);
        assert_eq!(shown(&state), vec![2]);
        state.route_local_mcp_confirm_key_at(
            &key(KeyCode::Char('a')),
            t1 + ARM_DELAY,
            &mut outcome,
        );
        assert_eq!(sink.lines().len(), 2);
        assert_eq!(sink.lines()[1]["answer"], "detach");
        assert!(state.overlay.is_none());
    }

    #[test]
    fn deny_is_live_at_once() {
        let (mut state, tx, sink) = state();
        tx.send(ask(1, "a")).unwrap();
        tick(&mut state);
        press_now(&mut state, KeyCode::Esc);
        assert_eq!(sink.lines()[0]["answer"], "deny");
        assert!(state.overlay.is_none());
    }

    fn shown(state: &ClientShellState) -> Vec<u64> {
        match &state.overlay {
            Some(ClientShellOverlay::LocalMcpConfirm(o)) => {
                o.pending.iter().map(|p| p.id).collect()
            }
            _ => Vec::new(),
        }
    }

    #[test]
    fn parses_ask_and_gone() {
        let now = Instant::now();
        let Some(ConfirmEvent::Ask(a)) = parse_line(&ask_json(7, "navigate"), now) else {
            panic!("not an ask");
        };
        assert_eq!(a.id, 7);
        assert_eq!(a.title(), "local-chrome.navigate");
        assert_eq!(
            a.requested_by(),
            "requested by worker-2 (task foo, reported by server)"
        );
        assert_eq!(a.args, "url=https://x");
        assert_eq!(a.secs_left(now), 42);
        let anon = parse_line(
            r#"{"op":"ask","id":1,"server":"s","tool":"t","agent":null,"task":null,"args":"","secs":5}"#,
            now,
        );
        let Some(ConfirmEvent::Ask(anon)) = anon else {
            panic!("not an ask");
        };
        assert_eq!(
            anon.requested_by(),
            "requested by an unknown agent (no task, reported by server)"
        );
        assert_eq!(
            parse_line(r#"{"op":"gone","id":3}"#, now),
            Some(ConfirmEvent::Gone(3))
        );
        assert_eq!(parse_line("not json", now), None);
        assert_eq!(parse_line(r#"{"op":"ask","id":1}"#, now), None);
    }

    #[test]
    fn keys_send_the_right_answer() {
        let (mut state, tx, sink) = state();
        for (id, tool) in [(1, "a"), (2, "b"), (3, "c"), (4, "d")] {
            tx.send(ask(id, tool)).unwrap();
        }
        tick(&mut state);
        // Ignored keys answer nothing.
        press(&mut state, KeyCode::Char('x'));
        assert!(sink.lines().is_empty());
        press(&mut state, KeyCode::Enter);
        press(&mut state, KeyCode::Char('t'));
        press(&mut state, KeyCode::Char('a'));
        press(&mut state, KeyCode::Esc);
        let got: Vec<(u64, String)> = sink
            .lines()
            .iter()
            .map(|v| {
                assert_eq!(v["op"], "answer");
                (
                    v["id"].as_u64().unwrap(),
                    v["answer"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (1, "once".to_owned()),
                (2, "tool10m".to_owned()),
                (3, "detach".to_owned()),
                (4, "deny".to_owned()),
            ]
        );
        assert!(state.overlay.is_none());
    }

    #[test]
    fn queue_keeps_order_and_gone_removes() {
        let (mut state, tx, sink) = state();
        tx.send(ask(5, "a")).unwrap();
        tx.send(ask(6, "b")).unwrap();
        tx.send(ask(7, "c")).unwrap();
        tick(&mut state);
        assert_eq!(shown(&state), vec![5, 6, 7]);
        // A resent ask keeps its place.
        tx.send(ask(6, "b")).unwrap();
        tx.send(ConfirmEvent::Gone(5)).unwrap();
        tick(&mut state);
        assert_eq!(shown(&state), vec![6, 7]);
        press(&mut state, KeyCode::Enter);
        assert_eq!(sink.lines()[0]["id"], 6);
        assert_eq!(shown(&state), vec![7]);
        tx.send(ConfirmEvent::Gone(7)).unwrap();
        tick(&mut state);
        assert!(state.overlay.is_none());
        // A disconnect clears the queue (the broker resends on reconnect).
        tx.send(ask(8, "a")).unwrap();
        tick(&mut state);
        tx.send(ConfirmEvent::Disconnected).unwrap();
        tick(&mut state);
        assert!(state.overlay.is_none());
        assert!(state.local_mcp_confirm.pending().is_empty());
    }

    #[test]
    fn covered_overlay_comes_back() {
        let (mut state, tx, _sink) = state();
        state.overlay = Some(ClientShellOverlay::Onboarding);
        tx.send(ask(1, "a")).unwrap();
        tick(&mut state);
        assert_eq!(shown(&state), vec![1]);
        press(&mut state, KeyCode::Esc);
        assert!(matches!(
            state.overlay,
            Some(ClientShellOverlay::Onboarding)
        ));
    }

    #[test]
    fn closed_overlay_reopens_while_pending() {
        let (mut state, tx, _sink) = state();
        tx.send(ask(1, "a")).unwrap();
        tick(&mut state);
        state.overlay = None;
        tick(&mut state);
        assert_eq!(shown(&state), vec![1]);
    }

    #[test]
    fn countdown_and_expiry() {
        let now = Instant::now();
        let mut confirm = LocalMcpConfirm::default();
        let Some(ConfirmEvent::Ask(a)) = parse_line(&ask_json(1, "a"), now) else {
            panic!("not an ask");
        };
        confirm.apply(ConfirmEvent::Ask(a));
        let first = &confirm.pending()[0];
        assert_eq!(first.secs_left(now), 42);
        assert_eq!(first.secs_left(now + Duration::from_millis(500)), 42);
        assert_eq!(first.secs_left(now + Duration::from_millis(1500)), 41);
        assert_eq!(first.secs_left(now + Duration::from_secs(60)), 0);
        assert!(!confirm.expire(now + Duration::from_secs(41)));
        assert!(confirm.expire(now + Duration::from_secs(42)));
        assert!(confirm.pending().is_empty());
    }

    #[test]
    fn countdown_repaints_each_second() {
        let (mut state, tx, _sink) = state();
        let now = Instant::now();
        tx.send(ask(1, "a")).unwrap();
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(now, &mut outcome);
        assert!(outcome.repaint);
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(now, &mut outcome);
        assert!(!outcome.repaint);
        let mut outcome = ClientShellInput::default();
        state.tick_local_mcp_confirm(now + Duration::from_secs(2), &mut outcome);
        assert!(outcome.repaint);
    }

    #[test]
    fn renders_title_requester_and_queue() {
        let (mut state, tx, _sink) = state();
        tx.send(ask(1, "navigate")).unwrap();
        tx.send(ask(2, "click")).unwrap();
        tick(&mut state);
        let overlay = state.overlay.as_ref().unwrap();
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 100, 30));
        let drawn = crate::client::shell::render::render_client_overlay(
            &mut buffer,
            overlay,
            &crate::client::shell::tests::snapshot(),
            &state.endpoints,
            &state.active_endpoint_id,
            &state.config.keybinds,
            state.config.tab_badges,
            &state.config.palette,
        );
        assert!(drawn.is_some());
        let text: String = (0..30)
            .map(|y| {
                (0..100)
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(text.contains("local-chrome.navigate"), "{text}");
        assert!(
            text.contains("requested by worker-2 (task foo, reported by server)"),
            "{text}"
        );
        assert!(text.contains("url=https://x"), "{text}");
        assert!(text.contains("1 more"), "{text}");
        assert!(text.contains("esc deny"), "{text}");
    }

    #[test]
    fn talks_to_a_broker_socket() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("candi-mcp-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c");
        let listener = UnixListener::bind(&path).unwrap();
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.local_mcp_confirm =
            LocalMcpConfirm::with_link(ConfirmLink::connect(path.clone(), "tok".into()));
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut hello = String::new();
        reader.read_line(&mut hello).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&hello).unwrap()["token"],
            "tok"
        );
        let mut w = stream;
        writeln!(w, "{}", ask_json(9, "navigate")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while shown(&state).is_empty() && Instant::now() < deadline {
            tick(&mut state);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shown(&state), vec![9]);
        press(&mut state, KeyCode::Char('t'));
        let mut answer = String::new();
        reader.read_line(&mut answer).unwrap();
        let v: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(
            (v["id"].as_u64(), v["answer"].as_str()),
            (Some(9), Some("tool10m"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn operator_ask_json(id: u64, tool: &str) -> String {
        json!({"op": "ask", "id": id, "kind": "operator", "server": "operator",
               "tool": tool, "agent": "hermes", "task": null,
               "why": "input to a pane that is not an agent's",
               "args": "pane=w1:p2 text=ls", "secs": 120})
        .to_string()
    }

    #[test]
    fn operator_asks_render_and_refuse_the_10_minute_grant() {
        let now = Instant::now();
        let Some(ConfirmEvent::Ask(a)) = parse_line(&operator_ask_json(1, "pane_send"), now) else {
            panic!("not an ask");
        };
        assert!(a.operator);
        assert_eq!(a.title(), "operator: pane_send");
        assert_eq!(
            a.requested_by(),
            "requested by hermes (operator MCP): input to a pane that is not an agent's"
        );
        let (mut state, tx, sink) = state();
        tx.send(ConfirmEvent::Ask(a)).unwrap();
        tick(&mut state);
        let overlay = state.overlay.as_ref().unwrap();
        let mut buffer = ratatui::buffer::Buffer::empty(ratatui::layout::Rect::new(0, 0, 100, 30));
        crate::client::shell::render::render_client_overlay(
            &mut buffer,
            overlay,
            &crate::client::shell::tests::snapshot(),
            &state.endpoints,
            &state.active_endpoint_id,
            &state.config.keybinds,
            state.config.tab_badges,
            &state.config.palette,
        );
        let text: String = (0..30)
            .map(|y| {
                (0..100)
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(text.contains("operator: pane_send"), "{text}");
        assert!(text.contains("this kind for this connection"), "{text}");
        assert!(!text.contains("10 min"), "{text}");
        press(&mut state, KeyCode::Char('t'));
        assert!(sink.lines().is_empty(), "t is no answer to an operator ask");
        press(&mut state, KeyCode::Char('a'));
        assert_eq!(sink.lines()[0]["answer"], "detach");
    }

    #[test]
    fn links_keep_their_ids_apart() {
        let mut confirm = LocalMcpConfirm::default();
        let now = Instant::now();
        let ev = |id| parse_line(&ask_json(id, "a"), now).unwrap();
        assert!(confirm.apply_from(0, ev(1)));
        assert!(confirm.apply_from(4, ev(1)));
        assert_eq!(confirm.pending().len(), 2);
        assert!(confirm.apply_from(4, ConfirmEvent::Gone(1)));
        assert_eq!(confirm.pending()[0].link, 0);
        assert!(confirm.apply_from(4, ev(2)));
        assert!(confirm.apply_from(4, ConfirmEvent::Disconnected));
        assert_eq!(confirm.pending().len(), 1);
        assert_eq!(confirm.pending()[0].link, 0);
    }

    #[test]
    fn finds_operator_brokers_and_drops_gone_ones() {
        use std::os::unix::net::UnixListener;
        let base = std::env::temp_dir().join(format!("candi-op-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("1234-ab");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("token"), "optok\n").unwrap();
        let listener = UnixListener::bind(dir.join("c")).unwrap();
        // A dir without a token is ignored for good.
        std::fs::create_dir_all(base.join("junk")).unwrap();
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.local_mcp_confirm.started = true;
        state.local_mcp_confirm.operator_dir = Some(base.clone());
        tick(&mut state);
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut hello = String::new();
        reader.read_line(&mut hello).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&hello).unwrap()["token"],
            "optok"
        );
        let mut w = stream;
        writeln!(w, "{}", operator_ask_json(1, "team_down")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while shown(&state).is_empty() && Instant::now() < deadline {
            tick(&mut state);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shown(&state), vec![1]);
        assert!(state.local_mcp_confirm.dead.contains("junk"));
        press(&mut state, KeyCode::Enter);
        let mut answer = String::new();
        reader.read_line(&mut answer).unwrap();
        let v: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(
            (v["id"].as_u64(), v["answer"].as_str()),
            (Some(1), Some("once"))
        );
        // The broker goes away: its link is dropped and not retried.
        writeln!(w, "{}", operator_ask_json(2, "team_down")).unwrap();
        drop(w);
        drop(reader);
        drop(listener);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !state.local_mcp_confirm.operators.is_empty() && Instant::now() < deadline {
            tick(&mut state);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(state.local_mcp_confirm.operators.is_empty());
        assert!(state.local_mcp_confirm.dead.contains("1234-ab"));
        assert!(state.local_mcp_confirm.pending().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
