//! The operator API: MCP JSON-RPC lines on an operator stream, with typed
//! methods for the operator tools (docs/operator-mcp.md) and a raw
//! [`Operator::call`].

use std::collections::HashMap;
use std::pin::Pin;
// AtomicU32, not AtomicU64: 32-bit targets such as the ESP32-C6
// (riscv32imac) have no 64-bit atomics.
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::BufReader;
use tokio::sync::{mpsc, oneshot};

use crate::api::{Tool, Tools};
use crate::client::{Conn, StreamRead, StreamWrite};
use crate::error::{close, tool_error, Error, Result};
use crate::pane::{PaneOptions, PaneStream};
use crate::wire;

/// MCP protocol versions this SDK speaks, newest first.
pub use jonggrang_sdk_core::rpc::MCP_VERSIONS;
use jonggrang_sdk_core::rpc::{self, tools, ToolResult};

/// Runs in the read loop with a successful result, before the caller
/// sees it (so a `pane/subscribe` sink exists before its first
/// notification is read).
type Hook = Box<dyn FnOnce(&Value) + Send>;

/// A call waiting for its reply.
struct Waiter {
    tx: oneshot::Sender<Result<Value>>,
    on_ok: Option<Hook>,
}

type Pending = Arc<Mutex<Option<HashMap<u64, Waiter>>>>;
/// Push subscriptions by id: where `notifications/jonggrang/events` go.
/// `None` once the stream ended.
type Sinks = Arc<Mutex<Option<HashMap<String, mpsc::UnboundedSender<Value>>>>>;

/// The capability key of the push extension (`capabilities.experimental`).
pub const EVENTS_CAPABILITY: &str = "jonggrang/events";

/// The capability key of pane streams over the operator connection
/// (`capabilities.experimental`, `{"stream": true}`).
pub const PANE_CAPABILITY: &str = "jonggrang/pane";

/// The notification carrying a `pane/subscribe` stream's output
/// (`{stream, pane, kind, ...}`).
pub const PANE_NOTIFICATION: &str = "pane/output";

/// The notification carrying a push subscription's events
/// (`{subscription, cursor, events, reset?}`).
pub const EVENTS_NOTIFICATION: &str = "notifications/jonggrang/events";

/// A JSON-RPC notification from the operator server
/// ([`Operator::notifications`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    /// e.g. [`CONFIRM_PENDING`] or [`EVENTS_NOTIFICATION`].
    pub method: String,
    /// Its parameters (`null` when it has none).
    #[serde(default)]
    pub params: Value,
}

/// The notification an operator server sends when a call starts waiting
/// for the host user's confirm (control mode).
pub const CONFIRM_PENDING: &str = "notifications/jonggrang/confirm_pending";

/// A call waiting for the host user's confirm ([`Operator::confirms`]).
/// The call itself returns once the user answers: done, or an
/// [`Error::Tool`] with code `confirm_denied`, `confirm_timeout` or
/// `confirm_nobody`. `id` is also the id of the host's
/// `host.confirm_pending` / `host.confirm_resolved` events.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConfirmPending {
    /// The confirm id.
    pub id: String,
    /// The JSON-RPC id of the waiting `tools/call` ([`Operator::call_raw`]
    /// requests are numbered from 1 per stream).
    #[serde(default)]
    pub request: Option<u64>,
    /// The tool waiting.
    #[serde(default)]
    pub tool: String,
    /// Why it needs a confirm.
    #[serde(default)]
    pub why: String,
    /// How long the host waits for the answer, in seconds.
    #[serde(default)]
    pub secs: u64,
}

/// What the host granted this connection: the `jonggrang` block of the
/// `initialize` result ([`Operator::grant`]).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Grant {
    /// `read-only`, `control` or `full`.
    pub mode: crate::Mode,
    /// The candi session in scope.
    #[serde(default)]
    pub session: String,
    /// Allowed project roots; empty: every project.
    #[serde(default)]
    pub projects: Vec<String>,
    /// Allowed candi sessions; empty: no limit.
    #[serde(default)]
    pub sessions: Vec<String>,
    /// Whether the raw `candi_call` tool is listed.
    #[serde(default)]
    pub candi_call: bool,
    /// Seconds a control-mode confirm waits for the user.
    #[serde(default)]
    pub confirm_timeout: u64,
    /// This device, as the host names it (`name (id prefix)`), over the tunnel.
    #[serde(default)]
    pub device: Option<String>,
}

struct Inner {
    conn: Conn,
    send: tokio::sync::Mutex<StreamWrite>,
    pending: Pending,
    next_id: AtomicU32,
    server: Value,
    grant: Option<Grant>,
    confirms: tokio::sync::broadcast::Sender<ConfirmPending>,
    notifications: tokio::sync::broadcast::Sender<Notification>,
    sinks: Sinks,
    panes: Sinks,
    next_sub: AtomicU32,
    push: bool,
    pane_push: bool,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.reader.abort();
        self.conn.close(close::DONE, "done");
    }
}

/// An open operator stream: one operator server on the host, in this
/// device's mode. Cheap to clone; calls may run concurrently. Every typed
/// method returns the tool's JSON document unchanged (as
/// `jonggrang <command> --json` prints it), and fails with
/// [`Error::Tool`] (or [`Error::ModeTooLow`]) when the tool refuses.
#[derive(Clone)]
pub struct Operator {
    inner: Arc<Inner>,
    project: Option<String>,
}

impl std::fmt::Debug for Operator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Operator")
            .field("server", &self.inner.server)
            .field("project", &self.project)
            .finish()
    }
}

/// A new task for [`Operator::task_add`] (the fields of `task_add`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NewTask {
    /// Short kebab-case id, e.g. `sidebar-menu` (default: the board picks one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// One line.
    pub title: String,
    /// What done looks like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// Globs the task leases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Task ids that must be done first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<String>,
    /// The gate command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept: Option<String>,
    /// `worker` (default), `reviewer` or `lead`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Reserve it for this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Harness profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Review lanes it needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<String>,
}

impl NewTask {
    /// A task with only a title.
    pub fn new(title: impl Into<String>) -> Self {
        NewTask {
            title: title.into(),
            ..NewTask::default()
        }
    }
}

/// Filters for [`Operator::events`] and [`Operator::events_wait`].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EventFilter {
    /// Only events of this project (name or root path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Only events of these projects (names or root paths), besides `project`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// Only these kinds or kind prefixes, e.g. `["task", "pane.agent_status_changed"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    /// Only events of this pane: bare, or qualified `<session>/<pane>`
    /// (then that session's candi events).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// Watch this candi session's events instead of the operator's own
    /// (in scope); its events carry `session` and qualified pane ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// With `pane`: wait until its output matches this regular expression
    /// (long-poll only: a filter with `output` never uses push).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Seconds each long-poll waits (default 30, at most 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

/// One `events_wait` answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EventsPage {
    /// Pass to the next call.
    pub cursor: String,
    /// What changed, oldest first: objects with at least `kind`.
    #[serde(default)]
    pub events: Vec<Value>,
    /// The server did not know the cursor and started over.
    #[serde(default)]
    pub reset: bool,
}

impl Operator {
    pub(crate) async fn start(
        conn: Conn,
        send: StreamWrite,
        recv: StreamRead,
        client_name: &str,
    ) -> Result<Operator> {
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let (confirms, _) = tokio::sync::broadcast::channel(32);
        let (notifications, _) = tokio::sync::broadcast::channel(256);
        let sinks: Sinks = Arc::new(Mutex::new(Some(HashMap::new())));
        let panes: Sinks = Arc::new(Mutex::new(Some(HashMap::new())));
        let reader = tokio::spawn(read_loop(
            conn.clone(),
            recv,
            pending.clone(),
            Routes {
                confirms: confirms.clone(),
                notifications: notifications.clone(),
                sinks: sinks.clone(),
                panes: panes.clone(),
            },
        ));
        let mut inner = Inner {
            conn,
            send: tokio::sync::Mutex::new(send),
            pending,
            next_id: AtomicU32::new(1),
            server: Value::Null,
            grant: None,
            confirms,
            notifications,
            sinks,
            panes,
            next_sub: AtomicU32::new(1),
            push: false,
            pane_push: false,
            reader,
        };
        let init = request_on(
            &inner,
            "initialize",
            json!({
                "protocolVersion": MCP_VERSIONS[0],
                "capabilities": {"experimental": {EVENTS_CAPABILITY: {}}},
                "clientInfo": {"name": client_name, "version": env!("CARGO_PKG_VERSION")},
            }),
        )
        .await?;
        let version = init
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !MCP_VERSIONS.contains(&version) {
            return Err(Error::VersionMismatch(format!(
                "the operator server speaks MCP {version:?}; this SDK speaks {}",
                MCP_VERSIONS.join(", ")
            )));
        }
        notify_on(&inner, "notifications/initialized", json!({})).await?;
        inner.push = init
            .pointer("/capabilities/experimental")
            .and_then(|x| x.get(EVENTS_CAPABILITY))
            .and_then(|x| x.get("push"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        inner.pane_push = init
            .pointer("/capabilities/experimental")
            .and_then(|x| x.get(PANE_CAPABILITY))
            .and_then(|x| x.get("stream"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        inner.grant = init
            .get("jonggrang")
            .and_then(|g| serde_json::from_value(g.clone()).ok());
        inner.server = init;
        Ok(Operator {
            inner: Arc::new(inner),
            project: None,
        })
    }

    /// Starts `cmd` (e.g. `jonggrang mcp --operator --mode read-only`) as a
    /// child process and opens the operator on its stdin and stdout: the
    /// stdio transport, for a client on the host itself (no pairing, no
    /// network). Its stdin, stdout and stderr are replaced by pipes; the
    /// child's stderr tail explains an early exit. The child is killed on
    /// [`Operator::close`] or when the last handle is dropped. Events use
    /// push and [`Operator::pane_stream`] watches panes, as over the
    /// tunnel. [`crate::OperatorCommand`] builds the usual command.
    #[cfg(feature = "stdio")]
    pub async fn stdio(cmd: std::process::Command) -> Result<Operator> {
        Operator::stdio_named(cmd, "jonggrang-sdk").await
    }

    /// As [`Operator::stdio`], with the `clientInfo.name` to send.
    #[cfg(feature = "stdio")]
    pub async fn stdio_named(cmd: std::process::Command, client_name: &str) -> Result<Operator> {
        let (conn, stdin, stdout) = crate::stdio::spawn(cmd)?;
        let conn = Conn::Stdio(conn);
        match Operator::start(conn.clone(), Box::new(stdin), Box::new(stdout), client_name).await {
            Ok(op) => Ok(op),
            Err(e) => {
                conn.close(close::DONE, "done");
                Err(e)
            }
        }
    }

    /// The `initialize` result: `serverInfo`, `instructions`, `protocolVersion`.
    pub fn server_info(&self) -> &Value {
        &self.inner.server
    }

    /// What the host granted: mode and scope (`None` from an older host
    /// that does not say).
    pub fn grant(&self) -> Option<&Grant> {
        self.inner.grant.as_ref()
    }

    /// The granted mode (`None` from an older host that does not say).
    /// After a [`Error::ModeChanged`] close, [`Error::new_mode`] has the
    /// new one; reconnect to use it.
    pub fn mode(&self) -> Option<crate::Mode> {
        self.inner.grant.as_ref().map(|g| g.mode)
    }

    /// Calls waiting for the host user's confirm, as they start (control
    /// mode). Subscribe before the call; slow receivers lose the oldest.
    pub fn confirms(&self) -> tokio::sync::broadcast::Receiver<ConfirmPending> {
        self.inner.confirms.subscribe()
    }

    /// Every notification the server sends (confirm notices, push events,
    /// ...), as they arrive. Subscribe before the call; slow receivers
    /// lose the oldest.
    pub fn notifications(&self) -> tokio::sync::broadcast::Receiver<Notification> {
        self.inner.notifications.subscribe()
    }

    /// Whether the server pushes events (`capabilities.experimental
    /// ["jonggrang/events"].push` in its `initialize` result):
    /// [`Operator::events`] then subscribes instead of long-polling.
    pub fn pushes_events(&self) -> bool {
        self.inner.push
    }

    /// Whether the server streams panes over this connection
    /// (`capabilities.experimental["jonggrang/pane"].stream`):
    /// [`Operator::pane_stream`] works.
    pub fn streams_panes(&self) -> bool {
        self.inner.pane_push
    }

    /// Watches one candi pane through this operator connection
    /// (`pane/subscribe`): the same [`crate::PaneEvent`]s as
    /// [`crate::Session::pane_stream`] (a snapshot, then raw output,
    /// resizes and the end), from `pane/output` notifications. Dropping the
    /// stream unsubscribes. Works on any transport whose server advertises
    /// it ([`Operator::streams_panes`]); the one way to watch a pane over
    /// the stdio transport.
    pub async fn pane_stream(&self, pane: &str) -> Result<PaneStream> {
        self.pane_stream_with(PaneOptions::new(pane)).await
    }

    /// As [`Operator::pane_stream`], with the snapshot's scrollback size.
    pub async fn pane_stream_with(&self, opts: PaneOptions) -> Result<PaneStream> {
        if !PaneOptions::valid_pane(&opts.pane) {
            return Err(Error::Invalid(format!("pane id {:?}", opts.pane)));
        }
        if !self.inner.pane_push {
            return Err(Error::Refused(
                "this operator server does not stream panes (no jonggrang/pane capability)".into(),
            ));
        }
        let (sink_tx, mut sink) = mpsc::unbounded_channel();
        let panes = self.inner.panes.clone();
        let hook: Hook = Box::new(move |r: &Value| {
            if let Some(id) = r.get("stream").and_then(Value::as_str) {
                if let Some(m) = panes.lock().unwrap().as_mut() {
                    m.insert(id.to_string(), sink_tx);
                }
            }
        });
        let params = serde_json::to_value(&opts).map_err(|e| Error::Invalid(e.to_string()))?;
        let r = request_hooked(&self.inner, "pane/subscribe", params, Some(hook)).await?;
        let Some(id) = r.get("stream").and_then(Value::as_str).map(str::to_string) else {
            return Err(Error::Protocol(format!("pane/subscribe: no stream in {r}")));
        };
        let (tx, rx) = mpsc::channel(64);
        let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let op = self.clone();
        let done = ended.clone();
        let task = tokio::spawn(async move {
            loop {
                let ev = match sink.recv().await {
                    Some(p) => match crate::pane::decode_output(&p) {
                        Some(ev) => ev,
                        None => continue,
                    },
                    None => Err(op
                        .inner
                        .conn
                        .error(Error::Closed("operator stream ended".into()))
                        .await),
                };
                let last = crate::pane::is_last(&ev);
                if last {
                    done.store(true, Ordering::Relaxed);
                }
                if tx.send(ev).await.is_err() || last {
                    return;
                }
            }
        });
        let op = self.clone();
        let stop = Box::new(move || {
            let open = match op.inner.panes.lock().unwrap().as_mut() {
                Some(m) => m.remove(&id).is_some(),
                None => false,
            };
            if !open || ended.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = op.request("pane/unsubscribe", json!({"stream": id})).await;
                });
            }
        });
        Ok(PaneStream::from_parts(rx, task, stop))
    }

    /// A handle whose project-scoped calls name `project` (a name as
    /// [`Operator::projects`] shows it, or a root path) unless the call's
    /// arguments already do. Without one, the host picks the only project
    /// in scope.
    pub fn with_project(&self, project: impl Into<String>) -> Operator {
        Operator {
            inner: self.inner.clone(),
            project: Some(project.into()),
        }
    }

    /// The project set with [`Operator::with_project`].
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// A raw JSON-RPC request (`tools/list`, `ping`, ...): its `result`.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value> {
        request_on(&self.inner, method, params).await
    }

    /// The raw `tools/call` result: `{"content": [...], "isError": bool}`.
    pub async fn call_raw(&self, tool: &str, arguments: Value) -> Result<Value> {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
            .await
    }

    /// Calls any operator tool: the escape hatch for tools without a typed
    /// method. Returns the tool's text parsed as JSON (a JSON string when it
    /// is not JSON); a refusal is an error.
    pub async fn call(&self, tool: &str, arguments: Value) -> Result<Value> {
        let r = self.call_raw(tool, arguments).await?;
        let (code, detail) = result_codes(&r);
        let r: ToolResult = serde_json::from_value(r)
            .map_err(|e| Error::Protocol(format!("{tool} result: {e}")))?;
        if r.is_error {
            return Err(tool_error(tool, r.text(), code, detail));
        }
        Ok(r.json())
    }

    /// Calls any operator tool and returns its result text unchanged (no
    /// JSON parsing); a refusal is an error.
    pub async fn call_text(&self, tool: &str, arguments: Value) -> Result<String> {
        let r = self.call_raw(tool, arguments).await?;
        let (code, detail) = result_codes(&r);
        let r: ToolResult = serde_json::from_value(r)
            .map_err(|e| Error::Protocol(format!("{tool} result: {e}")))?;
        if r.is_error {
            return Err(tool_error(tool, r.text(), code, detail));
        }
        Ok(r.text())
    }

    /// Typed methods for every operator tool, generated from the API spec
    /// (see [`crate::api`]): `op.api().agent_prompt("worker-1", "hi").wait(30).await`.
    pub fn api(&self) -> Tools<'_> {
        Tools { op: self }
    }

    /// Runs one tool from its argument struct (e.g.
    /// [`crate::api::TaskCancelArgs`]) and decodes its result. A
    /// project-scoped tool without `project` gets the one set with
    /// [`Operator::with_project`].
    pub async fn run<P: Tool>(&self, mut args: P) -> Result<P::Output> {
        if let (Some(slot), Some(p)) = (args.project_slot(), &self.project) {
            if slot.is_none() {
                *slot = Some(p.clone());
            }
        }
        let v = serde_json::to_value(&args).map_err(|e| Error::Invalid(e.to_string()))?;
        let text = self.call_text(P::NAME, v).await?;
        P::decode(text)
    }

    /// Calls a project-scoped tool, adding the default project.
    async fn scoped(&self, tool: &str, mut args: Map<String, Value>) -> Result<Value> {
        if let Some(p) = &self.project {
            args.entry("project").or_insert_with(|| json!(p));
        }
        self.call(tool, Value::Object(args)).await
    }

    /// The tools this server lists in this device's mode (`tools/list`).
    pub async fn tools(&self) -> Result<Vec<Value>> {
        let r = self.request("tools/list", json!({})).await?;
        Ok(r.get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// `ping`.
    pub async fn ping(&self) -> Result<()> {
        self.request("ping", json!({})).await.map(|_| ())
    }

    // --- projects and sessions ---

    /// `projects_list`: projects in scope, newest first.
    pub async fn projects(&self) -> Result<Value> {
        self.call(tools::PROJECTS_LIST, json!({})).await
    }

    /// `session_list`: candi sessions and the one in scope.
    pub async fn sessions(&self) -> Result<Value> {
        self.call(tools::SESSION_LIST, json!({})).await
    }

    // --- the board ---

    /// `team_status`: tasks, agents, leases and tasks awaiting approval.
    pub async fn team_status(&self) -> Result<Value> {
        self.scoped(tools::TEAM_STATUS, Map::new()).await
    }

    /// `task_list`, optionally only tasks in `status` (`queued`, `claimed`,
    /// `running`, `waiting`, `review`, `blocked`, `approval`, `done`).
    pub async fn tasks(&self, status: Option<&str>) -> Result<Value> {
        let mut a = Map::new();
        if let Some(s) = status {
            a.insert("status".into(), json!(s));
        }
        self.scoped(tools::TASK_LIST, a).await
    }

    /// `task_get`: one task in full.
    pub async fn task(&self, id: &str) -> Result<Value> {
        self.scoped(tools::TASK_GET, obj(json!({"id": id}))).await
    }

    /// `task_add`: add a task as the project's lead would.
    pub async fn task_add(&self, task: &NewTask) -> Result<Value> {
        let v = serde_json::to_value(task).map_err(|e| Error::Invalid(e.to_string()))?;
        self.scoped(tools::TASK_ADD, obj(v)).await
    }

    /// `task_cancel`: drop a task; its agent is told `reason`.
    pub async fn task_cancel(&self, task: &str, reason: &str) -> Result<Value> {
        self.scoped(
            tools::TASK_CANCEL,
            obj(json!({"task": task, "reason": reason})),
        )
        .await
    }

    // --- reviews ---

    /// Tasks awaiting approval (`task_list` with status `approval`).
    pub async fn reviews(&self) -> Result<Value> {
        self.tasks(Some("approval")).await
    }

    /// `review_approve`: the task becomes done, with the host user's authority.
    pub async fn review_approve(&self, task: &str, note: Option<&str>) -> Result<Value> {
        let mut a = obj(json!({"task": task}));
        if let Some(n) = note {
            a.insert("note".into(), json!(n));
        }
        self.scoped(tools::REVIEW_APPROVE, a).await
    }

    /// `review_reject`: back to its assignee with `reason`.
    pub async fn review_reject(&self, task: &str, reason: &str) -> Result<Value> {
        self.scoped(
            tools::REVIEW_REJECT,
            obj(json!({"task": task, "reason": reason})),
        )
        .await
    }

    // --- candi ---

    /// `workspace_list`: workspaces in scope.
    pub async fn workspaces(&self) -> Result<Value> {
        self.call(tools::WORKSPACE_LIST, json!({})).await
    }

    /// `tab_list`: tabs in scope, or of one workspace.
    pub async fn tabs(&self, workspace: Option<&str>) -> Result<Value> {
        self.call(tools::TAB_LIST, opt("workspace", workspace))
            .await
    }

    /// `pane_list`: panes in scope, or of one workspace.
    pub async fn panes(&self, workspace: Option<&str>) -> Result<Value> {
        self.call(tools::PANE_LIST, opt("workspace", workspace))
            .await
    }

    /// `pane_read`: the last `lines` lines with scrollback (default 200),
    /// or with `screen` only the visible screen.
    pub async fn pane_read(&self, pane: &str, lines: Option<u32>, screen: bool) -> Result<Value> {
        let mut a = obj(json!({"pane": pane, "screen": screen}));
        if let Some(n) = lines {
            a.insert("lines".into(), json!(n));
        }
        self.call(tools::PANE_READ, Value::Object(a)).await
    }

    /// `pane_send`: type `text` into a pane, then Enter when `enter`.
    pub async fn pane_send(&self, pane: &str, text: &str, enter: bool) -> Result<Value> {
        self.call(
            tools::PANE_SEND,
            json!({"pane": pane, "text": text, "enter": enter}),
        )
        .await
    }

    /// `pane_keys`: key names in order, e.g. `["ctrl+c"]`.
    pub async fn pane_keys(&self, pane: &str, keys: &[&str]) -> Result<Value> {
        self.call(tools::PANE_KEYS, json!({"pane": pane, "keys": keys}))
            .await
    }

    // --- files ---

    /// `diff`: the working-tree diff against HEAD, or `task`'s changeset.
    pub async fn diff(&self, task: Option<&str>) -> Result<Value> {
        let mut a = Map::new();
        if let Some(t) = task {
            a.insert("task".into(), json!(t));
        }
        self.scoped(tools::DIFF, a).await
    }

    /// `files_read`: a text file inside the project.
    pub async fn files_read(&self, path: &str) -> Result<Value> {
        self.scoped(tools::FILES_READ, obj(json!({"path": path})))
            .await
    }

    // --- watching ---

    /// One `events_wait` long-poll from `cursor` (`None`: start now).
    pub async fn events_wait(
        &self,
        filter: &EventFilter,
        cursor: Option<&str>,
    ) -> Result<EventsPage> {
        let mut a = obj(serde_json::to_value(filter).map_err(|e| Error::Invalid(e.to_string()))?);
        if let Some(c) = cursor {
            a.insert("cursor".into(), json!(c));
        }
        self.default_project(filter, &mut a);
        let v = self.call(tools::EVENTS_WAIT, Value::Object(a)).await?;
        serde_json::from_value(v).map_err(|e| Error::Protocol(format!("events_wait: {e}")))
    }

    /// Adds the handle's project to a filter that names none.
    fn default_project(&self, filter: &EventFilter, a: &mut Map<String, Value>) {
        if let (None, true, Some(p)) = (&filter.project, filter.projects.is_empty(), &self.project)
        {
            a.insert("project".into(), json!(p));
        }
    }

    /// Every event from now on, as an async stream, until the stream is
    /// dropped. When the server pushes events ([`Operator::pushes_events`])
    /// it holds one `events/subscribe` subscription (unsubscribed on drop);
    /// otherwise it long-polls `events_wait` in a background task. When the
    /// server did not know the cursor and started over, the stream yields
    /// `{"kind": "reset", "cursor": ...}` first: events may have been
    /// missed, so re-read the state. An error ends the stream.
    pub fn events(&self, filter: EventFilter) -> EventStream {
        self.events_at(filter, None)
    }

    /// Like [`Operator::events`], resuming after `cursor` (from
    /// [`EventStream::cursor`] or an [`EventsPage`]), e.g. after a
    /// reconnect. A cursor the server forgot yields a `reset` event.
    pub fn events_from(&self, filter: EventFilter, cursor: impl Into<String>) -> EventStream {
        self.events_at(filter, Some(cursor.into()))
    }

    fn events_at(&self, filter: EventFilter, cursor: Option<String>) -> EventStream {
        let (tx, rx) = mpsc::channel(256);
        let shared = Arc::new(Mutex::new(cursor.clone()));
        let op = self.clone();
        if self.inner.push && filter.output.is_none() {
            let id = format!(
                "sdk-{}",
                self.inner.next_sub.fetch_add(1, Ordering::Relaxed)
            );
            let (sink_tx, sink_rx) = mpsc::unbounded_channel();
            let registered = match self.inner.sinks.lock().unwrap().as_mut() {
                Some(m) => {
                    m.insert(id.clone(), sink_tx);
                    true
                }
                None => false,
            };
            let sub = id.clone();
            let task = tokio::spawn(async move {
                if !registered {
                    let e = op
                        .inner
                        .conn
                        .error(Error::Closed("operator stream ended".into()))
                        .await;
                    let _ = tx.send(Item::Err(e)).await;
                    return;
                }
                push_loop(op, filter, cursor, sub, sink_rx, tx).await;
            });
            return EventStream {
                rx,
                task,
                cursor: shared,
                unsubscribe: Some((self.clone(), id)),
            };
        }
        let task = tokio::spawn(poll_loop(op, filter, cursor, tx));
        EventStream {
            rx,
            task,
            cursor: shared,
            unsubscribe: None,
        }
    }

    /// Closes the stream: the host's operator server exits.
    pub async fn close(&self) {
        let mut s = self.inner.send.lock().await;
        let _ = tokio::io::AsyncWriteExt::shutdown(&mut *s).await;
        drop(s);
        self.inner.conn.close(close::DONE, "done");
    }
}

/// What the event tasks hand to the [`EventStream`]: an event with the
/// cursor to resume after it (`None`: the page is not over yet), a cursor
/// alone (an empty page), or the error that ends the stream.
enum Item {
    Event(Value, Option<String>),
    Cursor(String),
    Err(Error),
}

/// Sends one page (`{cursor, events, reset?}`) as items, the synthetic
/// reset first. False once the stream is dropped.
async fn send_page(tx: &mpsc::Sender<Item>, page: EventsPage) -> bool {
    let EventsPage {
        cursor,
        events,
        reset,
    } = page;
    if reset {
        let after = events.is_empty().then(|| cursor.clone());
        let ev = json!({"kind": "reset", "cursor": cursor});
        if tx.send(Item::Event(ev, after)).await.is_err() {
            return false;
        }
        if events.is_empty() {
            return true;
        }
    }
    if events.is_empty() {
        return tx.send(Item::Cursor(cursor)).await.is_ok();
    }
    let n = events.len();
    for (i, e) in events.into_iter().enumerate() {
        let after = (i + 1 == n).then(|| cursor.clone());
        if tx.send(Item::Event(e, after)).await.is_err() {
            return false;
        }
    }
    true
}

/// The long-poll path of [`Operator::events`].
async fn poll_loop(
    op: Operator,
    filter: EventFilter,
    mut cursor: Option<String>,
    tx: mpsc::Sender<Item>,
) {
    loop {
        match op.events_wait(&filter, cursor.as_deref()).await {
            Ok(page) => {
                cursor = Some(page.cursor.clone());
                if !send_page(&tx, page).await {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Item::Err(e)).await;
                return;
            }
        }
    }
}

/// The push path of [`Operator::events`]: `events/subscribe` with the
/// client-chosen id `sub` (its sink is registered already), then every
/// notification the read loop routes to it.
async fn push_loop(
    op: Operator,
    filter: EventFilter,
    cursor: Option<String>,
    sub: String,
    mut sink: mpsc::UnboundedReceiver<Value>,
    tx: mpsc::Sender<Item>,
) {
    let mut a = obj(serde_json::to_value(&filter).unwrap_or(Value::Null));
    a.remove("timeout");
    a.remove("output");
    a.insert("subscription".into(), json!(sub));
    if let Some(c) = &cursor {
        a.insert("cursor".into(), json!(c));
    }
    op.default_project(&filter, &mut a);
    let r = match op.request("events/subscribe", Value::Object(a)).await {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(Item::Err(e)).await;
            return;
        }
    };
    let first = EventsPage {
        cursor: r
            .get("cursor")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        events: Vec::new(),
        reset: r.get("reset").and_then(Value::as_bool).unwrap_or(false),
    };
    if !send_page(&tx, first).await {
        return;
    }
    while let Some(p) = sink.recv().await {
        let page: EventsPage = match serde_json::from_value(p) {
            Ok(p) => p,
            Err(e) => {
                let e = Error::Protocol(format!("{EVENTS_NOTIFICATION}: {e}"));
                let _ = tx.send(Item::Err(e)).await;
                return;
            }
        };
        if !send_page(&tx, page).await {
            return;
        }
    }
    let e = op
        .inner
        .conn
        .error(Error::Closed("operator stream ended".into()))
        .await;
    let _ = tx.send(Item::Err(e)).await;
}

/// The events of [`Operator::events`]: a [`futures_core::Stream`] of
/// `Result<Value>`. Use [`EventStream::next`] without a stream library.
#[derive(Debug)]
pub struct EventStream {
    rx: mpsc::Receiver<Item>,
    task: tokio::task::JoinHandle<()>,
    cursor: Arc<Mutex<Option<String>>>,
    unsubscribe: Option<(Operator, String)>,
}

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Item::Event(v, c) => f.debug_tuple("Event").field(v).field(c).finish(),
            Item::Cursor(c) => f.debug_tuple("Cursor").field(c).finish(),
            Item::Err(e) => f.debug_tuple("Err").field(e).finish(),
        }
    }
}

impl EventStream {
    /// The next event; `None` after an error was returned.
    pub async fn next(&mut self) -> Option<Result<Value>> {
        std::future::poll_fn(|cx| self.poll_item(cx)).await
    }

    /// The cursor after the last event returned (or the one the stream
    /// started from): pass it to [`Operator::events_from`] to resume
    /// without missing or repeating events. `None` before the server
    /// answered a stream started now.
    pub fn cursor(&self) -> Option<String> {
        self.cursor.lock().unwrap().clone()
    }

    /// Whether this stream is a push subscription (not a long-poll).
    pub fn is_push(&self) -> bool {
        self.unsubscribe.is_some()
    }

    fn poll_item(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Value>>> {
        loop {
            match self.rx.poll_recv(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Ready(Some(Item::Cursor(c))) => {
                    *self.cursor.lock().unwrap() = Some(c);
                }
                Poll::Ready(Some(Item::Event(v, c))) => {
                    if let Some(c) = c {
                        *self.cursor.lock().unwrap() = Some(c);
                    }
                    return Poll::Ready(Some(Ok(v)));
                }
                Poll::Ready(Some(Item::Err(e))) => {
                    self.rx.close();
                    return Poll::Ready(Some(Err(e)));
                }
            }
        }
    }
}

impl futures_core::Stream for EventStream {
    type Item = Result<Value>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.poll_item(cx)
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.task.abort();
        let Some((op, id)) = self.unsubscribe.take() else {
            return;
        };
        let open = match op.inner.sinks.lock().unwrap().as_mut() {
            Some(m) => m.remove(&id).is_some(),
            None => false,
        };
        if !open {
            return;
        }
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = op
                    .request("events/unsubscribe", json!({"subscription": id}))
                    .await;
            });
        }
    }
}

fn obj(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn opt(key: &str, v: Option<&str>) -> Value {
    let mut m = Map::new();
    if let Some(v) = v {
        m.insert(key.into(), json!(v));
    }
    Value::Object(m)
}

async fn write_line(inner: &Inner, msg: &rpc::Request) -> Result<()> {
    let mut s = inner.send.lock().await;
    if let Err(e) = wire::write_json(&mut *s, msg).await {
        drop(s);
        return Err(inner.conn.error(Error::Closed(e.to_string())).await);
    }
    Ok(())
}

async fn notify_on(inner: &Inner, method: &str, params: Value) -> Result<()> {
    write_line(inner, &rpc::Request::notification(method, params)).await
}

async fn request_on(inner: &Inner, method: &str, params: Value) -> Result<Value> {
    request_hooked(inner, method, params, None).await
}

async fn request_hooked(
    inner: &Inner,
    method: &str,
    params: Value,
    on_ok: Option<Hook>,
) -> Result<Value> {
    let id = u64::from(inner.next_id.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = oneshot::channel();
    let open = match inner.pending.lock().unwrap().as_mut() {
        Some(map) => {
            map.insert(id, Waiter { tx, on_ok });
            true
        }
        None => false,
    };
    if !open {
        return Err(inner
            .conn
            .error(Error::Closed("operator stream ended".into()))
            .await);
    }
    let msg = rpc::Request::new(id, method, params);
    if let Err(e) = write_line(inner, &msg).await {
        if let Some(map) = inner.pending.lock().unwrap().as_mut() {
            map.remove(&id);
        }
        return Err(e);
    }
    match rx.await {
        Ok(r) => r,
        Err(_) => Err(inner
            .conn
            .error(Error::Closed("operator stream ended".into()))
            .await),
    }
}

/// The machine codes of a `tools/call` result: `data.code` (stable) and
/// `jonggrang.code` (finer, older hosts send only this one).
fn result_codes(r: &Value) -> (Option<String>, Option<String>) {
    let at = |k: &str| {
        r.get(k)
            .and_then(|j| j.get("code"))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    (at("data"), at("jonggrang"))
}

/// Where the read loop delivers server notifications.
struct Routes {
    confirms: tokio::sync::broadcast::Sender<ConfirmPending>,
    notifications: tokio::sync::broadcast::Sender<Notification>,
    sinks: Sinks,
    panes: Sinks,
}

impl Routes {
    /// Every notification goes to [`Operator::notifications`]; a confirm
    /// notice also to [`Operator::confirms`], and pushed events to their
    /// subscription's stream.
    fn deliver(&self, method: String, params: Value) {
        if method == CONFIRM_PENDING {
            if let Ok(c) = serde_json::from_value::<ConfirmPending>(params.clone()) {
                let _ = self.confirms.send(c);
            }
        } else if method == EVENTS_NOTIFICATION {
            if let Some(sub) = params.get("subscription").and_then(Value::as_str) {
                if let Some(tx) = self.sinks.lock().unwrap().as_ref().and_then(|m| m.get(sub)) {
                    let _ = tx.send(params.clone());
                }
            }
        } else if method == PANE_NOTIFICATION {
            if let Some(id) = params.get("stream").and_then(Value::as_str) {
                if let Some(tx) = self.panes.lock().unwrap().as_ref().and_then(|m| m.get(id)) {
                    let _ = tx.send(params.clone());
                }
            }
        }
        let _ = self.notifications.send(Notification { method, params });
    }
}

/// Reads responses and hands each to its caller, and notifications to
/// [`Routes`]; at the end, fails every call still waiting with the reason
/// the connection closed and ends every push subscription.
async fn read_loop(conn: Conn, recv: StreamRead, pending: Pending, routes: Routes) {
    let mut r = BufReader::new(recv);
    let end = loop {
        let msg: rpc::Message = match wire::read_json(&mut r).await {
            Ok(Some(v)) => v,
            Ok(None) => break "the host ended the operator stream".to_string(),
            Err(e) => break e.to_string(),
        };
        let Some(id) = msg.response_id() else {
            // A notification (no id); server requests (with an id) are
            // not part of the operator protocol and are ignored.
            if let (Some(method), None) = (msg.method, &msg.id) {
                routes.deliver(method, msg.params.unwrap_or(Value::Null));
            }
            continue;
        };
        let result = msg.into_result().map_err(|e| Error::Rpc {
            code: e.code,
            message: e.message,
            host_code: e
                .data
                .as_ref()
                .and_then(|d| d.get("code"))
                .and_then(Value::as_str)
                .map(str::to_string),
        });
        let w = pending.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
        if let Some(Waiter { tx, on_ok }) = w {
            if let (Ok(v), Some(f)) = (&result, on_ok) {
                f(v);
            }
            let _ = tx.send(result);
        }
    };
    routes.sinks.lock().unwrap().take();
    routes.panes.lock().unwrap().take();
    let waiting = pending.lock().unwrap().take().unwrap_or_default();
    if waiting.is_empty() {
        return;
    }
    for (_, Waiter { tx, .. }) in waiting {
        let e = conn.error(Error::Closed(end.clone())).await;
        let _ = tx.send(Err(e));
    }
}
