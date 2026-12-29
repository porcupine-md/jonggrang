//! The operator API: MCP JSON-RPC lines on an operator stream, with typed
//! methods for the operator tools (docs/operator-mcp.md) and a raw
//! [`Operator::call`].

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::BufReader;
use tokio::sync::{mpsc, oneshot};

use crate::client::conn_error;
use crate::error::{close, tool_error, Error, Result};
use crate::wire;

/// MCP protocol versions this SDK speaks, newest first.
pub const MCP_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

type Pending = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Result<Value>>>>>>;

struct Inner {
    conn: Connection,
    send: tokio::sync::Mutex<SendStream>,
    pending: Pending,
    next_id: AtomicU64,
    server: Value,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.reader.abort();
        self.conn.close(close::DONE.into(), b"done");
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
    /// Only these kinds or kind prefixes, e.g. `["task", "pane.agent_status_changed"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
    /// Only events of this pane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<String>,
    /// With `pane`: wait until its output matches this regular expression.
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
        conn: Connection,
        send: SendStream,
        recv: RecvStream,
        client_name: &str,
    ) -> Result<Operator> {
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let reader = tokio::spawn(read_loop(conn.clone(), recv, pending.clone()));
        let mut inner = Inner {
            conn,
            send: tokio::sync::Mutex::new(send),
            pending,
            next_id: AtomicU64::new(1),
            server: Value::Null,
            reader,
        };
        let init = request_on(
            &inner,
            "initialize",
            json!({
                "protocolVersion": MCP_VERSIONS[0],
                "capabilities": {},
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
        inner.server = init;
        Ok(Operator {
            inner: Arc::new(inner),
            project: None,
        })
    }

    /// The `initialize` result: `serverInfo`, `instructions`, `protocolVersion`.
    pub fn server_info(&self) -> &Value {
        &self.inner.server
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
        let text = r
            .get("content")
            .and_then(Value::as_array)
            .map(|c| {
                c.iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(tool_error(tool, text));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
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
        self.call("projects_list", json!({})).await
    }

    /// `session_list`: candi sessions and the one in scope.
    pub async fn sessions(&self) -> Result<Value> {
        self.call("session_list", json!({})).await
    }

    // --- the board ---

    /// `team_status`: tasks, agents, leases and tasks awaiting approval.
    pub async fn team_status(&self) -> Result<Value> {
        self.scoped("team_status", Map::new()).await
    }

    /// `task_list`, optionally only tasks in `status` (`queued`, `claimed`,
    /// `running`, `waiting`, `review`, `blocked`, `approval`, `done`).
    pub async fn tasks(&self, status: Option<&str>) -> Result<Value> {
        let mut a = Map::new();
        if let Some(s) = status {
            a.insert("status".into(), json!(s));
        }
        self.scoped("task_list", a).await
    }

    /// `task_get`: one task in full.
    pub async fn task(&self, id: &str) -> Result<Value> {
        self.scoped("task_get", obj(json!({"id": id}))).await
    }

    /// `task_add`: add a task as the project's lead would.
    pub async fn task_add(&self, task: &NewTask) -> Result<Value> {
        let v = serde_json::to_value(task).map_err(|e| Error::Invalid(e.to_string()))?;
        self.scoped("task_add", obj(v)).await
    }

    /// `task_cancel`: drop a task; its agent is told `reason`.
    pub async fn task_cancel(&self, task: &str, reason: &str) -> Result<Value> {
        self.scoped("task_cancel", obj(json!({"task": task, "reason": reason})))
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
        self.scoped("review_approve", a).await
    }

    /// `review_reject`: back to its assignee with `reason`.
    pub async fn review_reject(&self, task: &str, reason: &str) -> Result<Value> {
        self.scoped(
            "review_reject",
            obj(json!({"task": task, "reason": reason})),
        )
        .await
    }

    // --- candi ---

    /// `workspace_list`: workspaces in scope.
    pub async fn workspaces(&self) -> Result<Value> {
        self.call("workspace_list", json!({})).await
    }

    /// `tab_list`: tabs in scope, or of one workspace.
    pub async fn tabs(&self, workspace: Option<&str>) -> Result<Value> {
        self.call("tab_list", opt("workspace", workspace)).await
    }

    /// `pane_list`: panes in scope, or of one workspace.
    pub async fn panes(&self, workspace: Option<&str>) -> Result<Value> {
        self.call("pane_list", opt("workspace", workspace)).await
    }

    /// `pane_read`: the last `lines` lines with scrollback (default 200),
    /// or with `screen` only the visible screen.
    pub async fn pane_read(&self, pane: &str, lines: Option<u32>, screen: bool) -> Result<Value> {
        let mut a = obj(json!({"pane": pane, "screen": screen}));
        if let Some(n) = lines {
            a.insert("lines".into(), json!(n));
        }
        self.call("pane_read", Value::Object(a)).await
    }

    /// `pane_send`: type `text` into a pane, then Enter when `enter`.
    pub async fn pane_send(&self, pane: &str, text: &str, enter: bool) -> Result<Value> {
        self.call(
            "pane_send",
            json!({"pane": pane, "text": text, "enter": enter}),
        )
        .await
    }

    /// `pane_keys`: key names in order, e.g. `["ctrl+c"]`.
    pub async fn pane_keys(&self, pane: &str, keys: &[&str]) -> Result<Value> {
        self.call("pane_keys", json!({"pane": pane, "keys": keys}))
            .await
    }

    // --- files ---

    /// `diff`: the working-tree diff against HEAD, or `task`'s changeset.
    pub async fn diff(&self, task: Option<&str>) -> Result<Value> {
        let mut a = Map::new();
        if let Some(t) = task {
            a.insert("task".into(), json!(t));
        }
        self.scoped("diff", a).await
    }

    /// `files_read`: a text file inside the project.
    pub async fn files_read(&self, path: &str) -> Result<Value> {
        self.scoped("files_read", obj(json!({"path": path}))).await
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
        if let (None, Some(p)) = (&filter.project, &self.project) {
            a.insert("project".into(), json!(p));
        }
        let v = self.call("events_wait", Value::Object(a)).await?;
        serde_json::from_value(v).map_err(|e| Error::Protocol(format!("events_wait: {e}")))
    }

    /// Every event from now on, as an async stream (long-polls
    /// `events_wait` in a background task until the stream is dropped). An
    /// error ends the stream.
    pub fn events(&self, filter: EventFilter) -> EventStream {
        let (tx, rx) = mpsc::channel(256);
        let op = self.clone();
        let task = tokio::spawn(async move {
            let mut cursor: Option<String> = None;
            loop {
                match op.events_wait(&filter, cursor.as_deref()).await {
                    Ok(page) => {
                        cursor = Some(page.cursor);
                        for e in page.events {
                            if tx.send(Ok(e)).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                }
            }
        });
        EventStream { rx, task }
    }

    /// Closes the stream: the host's operator server exits.
    pub async fn close(&self) {
        let mut s = self.inner.send.lock().await;
        let _ = s.finish();
        drop(s);
        self.inner.conn.close(close::DONE.into(), b"done");
    }
}

/// The events of [`Operator::events`]: a [`futures_core::Stream`] of
/// `Result<Value>`. Use [`EventStream::next`] without a stream library.
#[derive(Debug)]
pub struct EventStream {
    rx: mpsc::Receiver<Result<Value>>,
    task: tokio::task::JoinHandle<()>,
}

impl EventStream {
    /// The next event; `None` after an error was returned.
    pub async fn next(&mut self) -> Option<Result<Value>> {
        self.rx.recv().await
    }
}

impl futures_core::Stream for EventStream {
    type Item = Result<Value>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.task.abort();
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

async fn write_line(inner: &Inner, msg: &Value) -> Result<()> {
    let mut s = inner.send.lock().await;
    if let Err(e) = wire::write_json(&mut *s, msg).await {
        drop(s);
        return Err(conn_error(&inner.conn, Error::Closed(e.to_string())).await);
    }
    Ok(())
}

async fn notify_on(inner: &Inner, method: &str, params: Value) -> Result<()> {
    write_line(
        inner,
        &json!({"jsonrpc": "2.0", "method": method, "params": params}),
    )
    .await
}

async fn request_on(inner: &Inner, method: &str, params: Value) -> Result<Value> {
    let id = inner.next_id.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    let open = match inner.pending.lock().unwrap().as_mut() {
        Some(map) => {
            map.insert(id, tx);
            true
        }
        None => false,
    };
    if !open {
        return Err(conn_error(&inner.conn, Error::Closed("operator stream ended".into())).await);
    }
    let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    if let Err(e) = write_line(inner, &msg).await {
        if let Some(map) = inner.pending.lock().unwrap().as_mut() {
            map.remove(&id);
        }
        return Err(e);
    }
    match rx.await {
        Ok(r) => r,
        Err(_) => Err(conn_error(&inner.conn, Error::Closed("operator stream ended".into())).await),
    }
}

/// Reads responses and hands each to its caller; at the end, fails every
/// call still waiting with the reason the connection closed.
async fn read_loop(conn: Connection, recv: RecvStream, pending: Pending) {
    let mut r = BufReader::new(recv);
    let end = loop {
        let msg: Value = match wire::read_json(&mut r).await {
            Ok(Some(v)) => v,
            Ok(None) => break "the host ended the operator stream".to_string(),
            Err(e) => break e.to_string(),
        };
        // Requests and notifications from the server: none in protocol 1.
        let Some(id) = msg.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if msg.get("method").is_some() {
            continue;
        }
        let result = match msg.get("error") {
            Some(e) => Err(Error::Rpc {
                code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: e
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            }),
            None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
        };
        let tx = pending.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
        if let Some(tx) = tx {
            let _ = tx.send(result);
        }
    };
    let waiting = pending.lock().unwrap().take().unwrap_or_default();
    if waiting.is_empty() {
        return;
    }
    let reason = match conn.close_reason() {
        Some(r) => Some(r),
        None => tokio::time::timeout(std::time::Duration::from_millis(500), conn.closed())
            .await
            .ok(),
    };
    for (_, tx) in waiting {
        let e = match &reason {
            Some(r) => Error::from_close(r),
            None => Error::Closed(end.clone()),
        };
        let _ = tx.send(Err(e));
    }
}
