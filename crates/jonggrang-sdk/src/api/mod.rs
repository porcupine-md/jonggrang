//! Typed coverage of every operator tool, generated from the API spec
//! (`docs/api/jonggrang-api.json`, reference in `docs/api.md`).
//!
//! [`Operator::api`] returns [`Tools`]: one method per tool, named after the
//! tool. Required arguments are the method's parameters; optional ones are
//! setters on the returned [`Call`], which runs when awaited:
//!
//! ```no_run
//! # async fn demo(op: jonggrang_sdk::Operator) -> jonggrang_sdk::Result<()> {
//! use jonggrang_sdk::api::Preset;
//!
//! let board = op.api().team_status().await?;            // typed: BoardStatus
//! for t in &board.tasks {
//!     println!("{} {:?}", t.id, t.status);
//! }
//! let reply = op.api().agent_prompt("worker-1", "run the tests").wait(30).await?;
//! op.api().layout(Preset::Grid, "w1:t1").save(true).await?;
//! # Ok(()) }
//! ```
//!
//! Each tool also has an argument struct (`<Tool>Args`, e.g.
//! [`AgentPromptArgs`]) implementing [`Tool`]; [`Operator::run`] calls one
//! directly. A tool's result is a typed struct where the spec gives its
//! shape ([`BoardStatus`], [`TaskDetail`], [`PaneList`], [`LayoutInfo`],
//! [`ReviewQueue`], [`MemoryView`], [`TeamConfig`], ...), a `String`
//! for tools that answer plain text (`pane_read`, `diff`, `(ok)`, ...), and
//! a [`Value`] otherwise. [`TOOLS`] lists every tool with its group, modes
//! and argument names.
//!
//! Regenerate after the spec changes: `python3 crates/jonggrang-sdk/gen/gen_api.py`
//! (also writes the C SDK's `sdk/c/src/jg_api.[ch]`).

use std::future::{Future, IntoFuture};
use std::pin::Pin;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::operator::Operator;

mod generated;

pub use crate::operator::EventsPage;
pub use generated::*;

/// One operator tool: its argument struct names it and decodes its result.
/// Implemented for every `<Tool>Args` struct in this module.
pub trait Tool: Serialize + Send + Sync {
    /// The tool's name, e.g. `team_status`.
    const NAME: &'static str;
    /// What the tool returns.
    type Output: Send;
    /// The `project` argument, for tools scoped to one project.
    fn project_slot(&mut self) -> Option<&mut Option<String>> {
        None
    }
    /// Decodes the tool's result text.
    fn decode(text: String) -> Result<Self::Output>;
}

/// What the spec says about one tool ([`TOOLS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolInfo {
    /// The tool's name.
    pub name: &'static str,
    /// Its group (`projects`, `sessions`, `board`, `agents`, `reviews`,
    /// `planning`, `candi`, `watching`, `files`, `raw`).
    pub group: &'static str,
    /// The modes that list it (`read-only`, `control`, `full`).
    pub modes: &'static [&'static str],
    /// Whether control mode asks the host user to confirm it: `never`,
    /// `always` or `conditional`.
    pub confirm: &'static str,
    /// Every argument name.
    pub args: &'static [&'static str],
    /// The required ones.
    pub required: &'static [&'static str],
    /// The Rust type of its result.
    pub output: &'static str,
}

impl ToolInfo {
    /// The tool by name.
    pub fn get(name: &str) -> Option<&'static ToolInfo> {
        TOOLS.iter().find(|t| t.name == name)
    }

    /// Whether read-only mode lists it (false: a write tool).
    pub fn read_only(&self) -> bool {
        self.modes.contains(&"read-only")
    }
}

/// The typed tool methods of one [`Operator`] ([`Operator::api`]).
#[derive(Debug, Clone, Copy)]
pub struct Tools<'a> {
    pub(crate) op: &'a Operator,
}

/// One tool call with its arguments, run by awaiting it. Setters for the
/// tool's optional arguments are generated per tool.
#[must_use = "a Call does nothing until it is awaited"]
#[derive(Debug, Clone)]
pub struct Call<'a, P> {
    op: &'a Operator,
    params: P,
}

impl<'a, P: Tool> Call<'a, P> {
    pub(crate) fn new(op: &'a Operator, params: P) -> Self {
        Call { op, params }
    }

    /// The arguments so far.
    pub fn args(&self) -> &P {
        &self.params
    }

    /// Changes the arguments with `f`.
    pub fn map(mut self, f: impl FnOnce(P) -> P) -> Self {
        self.params = f(self.params);
        self
    }

    /// The arguments, without calling.
    pub fn into_args(self) -> P {
        self.params
    }
}

impl<'a, P: Tool + 'a> IntoFuture for Call<'a, P> {
    type Output = Result<P::Output>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<P::Output>> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.op.run(self.params))
    }
}

/// A result that is the tool's text unchanged.
pub(crate) fn decode_text(text: String) -> Result<String> {
    Ok(text)
}

/// A JSON result without a typed shape: the text parsed as JSON, or a JSON
/// string when it is not JSON (as [`Operator::call`]).
pub(crate) fn decode_value(text: String) -> Result<Value> {
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// A JSON result with a typed shape.
pub(crate) fn decode_json<T: DeserializeOwned>(tool: &str, text: String) -> Result<T> {
    serde_json::from_str(&text).map_err(|e| Error::Protocol(format!("{tool} result: {e}: {text}")))
}

// --- typed results (the shapes docs/api.md gives) ---

/// `projects_list`: the projects in scope, newest first.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ProjectList {
    /// The operator's candi session.
    #[serde(default)]
    pub session: Option<String>,
    /// The projects.
    #[serde(default)]
    pub projects: Vec<ProjectInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One project of [`ProjectList`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ProjectInfo {
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// Its root.
    #[serde(default)]
    pub path: String,
    /// Whether its team runs.
    #[serde(default)]
    pub running: bool,
    /// `running` or `stopped`.
    #[serde(default)]
    pub status: Option<String>,
    /// The candi session it runs in.
    #[serde(default)]
    pub session: Option<String>,
    /// Its workspace there.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Unix seconds it was last used.
    #[serde(default)]
    pub last_used: Option<i64>,
    /// The session it last ran in.
    #[serde(default)]
    pub last_session: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `session_list`: candi sessions and the one in scope.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionList {
    /// The session in the operator's scope.
    #[serde(default)]
    pub scope: Option<String>,
    /// The sessions.
    #[serde(default)]
    pub sessions: Vec<SessionInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One session of [`SessionList`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionInfo {
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// Whether its server runs.
    #[serde(default)]
    pub running: bool,
    /// Whether it is the default session.
    #[serde(default)]
    pub default: bool,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `team_status`: one project's board.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BoardStatus {
    /// The project's root.
    #[serde(default)]
    pub project: Option<String>,
    /// Its tasks.
    #[serde(default)]
    pub tasks: Vec<TaskSummary>,
    /// Its agents.
    #[serde(default)]
    pub agents: Vec<AgentSummary>,
    /// The leases held.
    #[serde(default)]
    pub leases: Vec<LeaseInfo>,
    /// Tasks awaiting approval, oldest first (as [`ReviewQueue::approvals`]).
    #[serde(default)]
    pub approvals: Vec<Approval>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A task as `task_list` and `team_status` show it.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TaskSummary {
    /// Its id.
    #[serde(default)]
    pub id: String,
    /// One line.
    #[serde(default)]
    pub title: String,
    /// `queued`, `claimed`, `running`, `waiting`, `review`, `blocked`,
    /// `approval` or `done`.
    #[serde(default)]
    pub status: Option<String>,
    /// The agent working on it.
    #[serde(default)]
    pub assignee: Option<String>,
    /// Task ids that must be done first.
    #[serde(default)]
    pub deps: Option<Vec<String>>,
    /// `team_status` only: unix seconds of its newest claim (none: never
    /// claimed, or an older host).
    #[serde(default)]
    pub claimed_at: Option<i64>,
    /// `team_status` only: the task commit its last passed gate made.
    #[serde(default)]
    pub commit: Option<String>,
    /// `team_status` only: how many files it touched (none: an older host).
    #[serde(default)]
    pub files: Option<u64>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The last gate run of a task ([`TaskDetail::gate`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct GateRun {
    /// Whether it passed.
    #[serde(default)]
    pub passed: bool,
    /// Unix seconds.
    #[serde(default)]
    pub at: i64,
    /// A failed gate's first failing lines (redacted, capped).
    #[serde(default)]
    pub summary: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `lease_requests`: a project's open lease requests.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LeaseRequests {
    /// The project's root.
    #[serde(default)]
    pub project: Option<String>,
    /// Open requests, oldest first.
    #[serde(default)]
    pub requests: Vec<LeaseRequestInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One open lease request ([`LeaseRequests::requests`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LeaseRequestInfo {
    /// Its id (`lease_keep`'s `request_id`).
    #[serde(default)]
    pub id: i64,
    /// The file the requester wants to edit.
    #[serde(default)]
    pub path: String,
    /// Why.
    #[serde(default)]
    pub reason: String,
    /// The requester's task.
    #[serde(default)]
    pub from_task: String,
    /// The requester.
    #[serde(default)]
    pub from_agent: String,
    /// The task holding the lease.
    #[serde(default)]
    pub to_task: String,
    /// Its agent.
    #[serde(default)]
    pub to_agent: String,
    /// The holder's lease glob covering `path`.
    #[serde(default)]
    pub glob: String,
    /// Unix seconds it was asked.
    #[serde(default)]
    pub at: i64,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `task_get`: one task in full.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TaskDetail {
    /// Its id.
    #[serde(default)]
    pub id: String,
    /// One line.
    #[serde(default)]
    pub title: String,
    /// What done looks like.
    #[serde(default)]
    pub goal: Option<String>,
    /// The globs it leases.
    #[serde(default)]
    pub paths: Option<Vec<String>>,
    /// Task ids that must be done first.
    #[serde(default)]
    pub deps: Option<Vec<String>>,
    /// The gate command.
    #[serde(default)]
    pub accept: Option<String>,
    /// `worker`, `reviewer` or `lead`.
    #[serde(default)]
    pub role: Option<String>,
    /// Its status (as [`TaskSummary::status`]).
    #[serde(default)]
    pub status: Option<String>,
    /// The agent working on it.
    #[serde(default)]
    pub assignee: Option<String>,
    /// The latest checkpoint note.
    #[serde(default)]
    pub note: Option<String>,
    /// `task_get`: the task commit its last passed gate made.
    #[serde(default)]
    pub commit: Option<String>,
    /// `task_get`: its last gate run (none: never ran, or an older host).
    #[serde(default)]
    pub gate: Option<GateRun>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An agent as `team_status` shows it.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AgentSummary {
    /// Its stable id, e.g. `a2`.
    #[serde(default)]
    pub id: String,
    /// Its display name, e.g. `worker-1`.
    #[serde(default)]
    pub name: String,
    /// `lead`, `worker` or `reviewer`.
    #[serde(default)]
    pub role: Option<String>,
    /// The harness, e.g. `claude` or `pi`.
    #[serde(default)]
    pub kind: Option<String>,
    /// `working`, `idle`, ...
    #[serde(default)]
    pub status: Option<String>,
    /// Context window used, 0..1.
    #[serde(default)]
    pub context_used: Option<f64>,
    /// Context tokens used (`context_used` times `context_budget`), as
    /// `jonggrang status --json` shows it; `None` when unknown.
    #[serde(default)]
    pub context_tokens: Option<u64>,
    /// Tokens that count as 100 % context; `None` when unknown.
    #[serde(default)]
    pub context_budget: Option<u64>,
    /// Its candi pane id (see [`PaneInfo`]), when it has one.
    #[serde(default)]
    pub pane: Option<String>,
    /// The harness (as `kind`).
    #[serde(default)]
    pub harness: Option<String>,
    /// The model it runs now (Claude: the newest assistant turn's model
    /// id, so it follows `/model`); else the model it was started with.
    #[serde(default)]
    pub model: Option<String>,
    /// The model it was started with (`None`: the harness default).
    #[serde(default)]
    pub launch_model: Option<String>,
    /// The harness's permission mode as its hooks report it (Claude Code:
    /// `default`, `acceptEdits`, `plan`, `bypassPermissions` …); `None`
    /// when the harness reports none.
    #[serde(default)]
    pub permission_mode: Option<String>,
    /// The thinking effort it was started with.
    #[serde(default)]
    pub effort: Option<String>,
    /// The jonggrang.yaml profile it came from.
    #[serde(default)]
    pub profile: Option<String>,
    /// A reviewer's review lane (`None`: `code`).
    #[serde(default)]
    pub focus: Option<String>,
    /// Its current (claimed, running or waiting) task.
    #[serde(default)]
    pub task: Option<String>,
    /// Unix seconds it was last seen.
    #[serde(default)]
    pub last_seen: Option<i64>,
    /// Tokens and cost summed over its tasks (`None`: nothing recorded).
    #[serde(default)]
    pub usage: Option<AgentUsage>,
    /// `working`, `needs_input`, `idle`, `blocked` or `failed`, from its
    /// harness hooks (`None` before any report).
    #[serde(default)]
    pub state: Option<String>,
    /// Unix seconds it entered `state`.
    #[serde(default)]
    pub state_since: Option<i64>,
    /// While `state` is `needs_input`: the question and its answer keys.
    #[serde(default)]
    pub needs_input: Option<NeedsInput>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What an agent waits on ([`AgentSummary::needs_input`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NeedsInput {
    /// `permission`, `question` or `trust_folder`.
    #[serde(default)]
    pub kind: Option<String>,
    /// The question or permission prompt (redacted).
    #[serde(default)]
    pub text: Option<String>,
    /// The tool a permission prompt is about (`Bash`, `Edit` …).
    #[serde(default)]
    pub tool: Option<String>,
    /// What the tool acts on: the command's first line or the file path
    /// (redacted, capped).
    #[serde(default)]
    pub target: Option<String>,
    /// The answers the prompt offers; empty for a free-form question.
    #[serde(default)]
    pub options: Vec<PromptOption>,
    /// `pane` (read from the agent's pane) or `fallback` (the harness's
    /// usual keys, until the board reads the pane).
    #[serde(default)]
    pub options_source: Option<String>,
    /// A startup dialog found on the pane: `trust`, `bypass` or `mcp`.
    #[serde(default)]
    pub dialog: Option<String>,
    /// Deprecated: the keys of [`NeedsInput::options`].
    #[serde(default)]
    pub answer_keys: Vec<String>,
    /// How many tool calls wait on a permission answer (parallel tool
    /// calls stack their prompts and the harness shows them one at a
    /// time); `None` when the hooks name no tool call ids, or an older host.
    #[serde(default)]
    pub pending: Option<u32>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One answer a prompt offers ([`NeedsInput::options`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PromptOption {
    /// The key to press (`1`, `y` …).
    pub key: String,
    /// The row's text (`Yes, and don't ask again …`).
    #[serde(default)]
    pub label: String,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Tokens an agent's harness used and their cost ([`AgentSummary::usage`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AgentUsage {
    /// Input tokens.
    #[serde(default)]
    pub input: u64,
    /// Output tokens.
    #[serde(default)]
    pub output: u64,
    /// Cache-read tokens.
    #[serde(default)]
    pub cache_read: u64,
    /// Cache-write tokens.
    #[serde(default)]
    pub cache_write: u64,
    /// All of them.
    #[serde(default)]
    pub tokens: u64,
    /// US dollars (`None`: the harness gives no cost).
    #[serde(default)]
    pub cost_usd: Option<f64>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `review_list`: the approval queue and the team's reviewers.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReviewQueue {
    /// The project's root.
    #[serde(default)]
    pub project: Option<String>,
    /// Tasks awaiting approval, oldest first.
    #[serde(default)]
    pub approvals: Vec<Approval>,
    /// The live reviewers.
    #[serde(default)]
    pub reviewers: Vec<ReviewerInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A task awaiting approval ([`ReviewQueue::approvals`], [`BoardStatus::approvals`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Approval {
    /// The task's id.
    #[serde(default)]
    pub task: String,
    /// Its title.
    #[serde(default)]
    pub title: String,
    /// The agent that did it.
    #[serde(default)]
    pub assignee: Option<String>,
    /// The task's note: its commit.
    #[serde(default)]
    pub commit: Option<String>,
    /// Its review lanes.
    #[serde(default)]
    pub lanes: Vec<LaneStatus>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One review lane of an [`Approval`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LaneStatus {
    /// The lane, e.g. `code` or `security`.
    #[serde(default)]
    pub lane: String,
    /// Whether it is approved.
    #[serde(default)]
    pub approved: bool,
    /// The reviewer that claimed or approved it (`None`: open).
    #[serde(default)]
    pub reviewer: Option<String>,
    /// Unix seconds of the claim or approval (`None`: open).
    #[serde(default)]
    pub since: Option<i64>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A reviewer of [`ReviewQueue::reviewers`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReviewerInfo {
    /// Its stable id.
    #[serde(default)]
    pub id: String,
    /// Its display name.
    #[serde(default)]
    pub name: String,
    /// The review lane it works.
    #[serde(default)]
    pub lane: String,
    /// Its harness.
    #[serde(default)]
    pub harness: Option<String>,
    /// `working`, `idle`, ...
    #[serde(default)]
    pub status: Option<String>,
    /// Its current task.
    #[serde(default)]
    pub task: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `agent_add` and `agent_restart`: the agent that started.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AgentLaunch {
    /// Its stable id.
    #[serde(default)]
    pub id: String,
    /// Its display name.
    #[serde(default)]
    pub name: String,
    /// `worker`, `reviewer` or `lead`.
    #[serde(default)]
    pub role: Option<String>,
    /// The harness.
    #[serde(default)]
    pub harness: Option<String>,
    /// Its model (`agent_add`).
    #[serde(default)]
    pub model: Option<String>,
    /// Its effort (`agent_add`).
    #[serde(default)]
    pub effort: Option<String>,
    /// Its profile (`agent_add`).
    #[serde(default)]
    pub profile: Option<String>,
    /// A reviewer's lane (`agent_add`).
    #[serde(default)]
    pub focus: Option<String>,
    /// Its tab.
    #[serde(default)]
    pub tab: Option<String>,
    /// Its candi pane.
    #[serde(default)]
    pub pane_id: Option<String>,
    /// Whether it was saved to jonggrang.yaml (`agent_add`).
    #[serde(default)]
    pub saved: bool,
    /// `agent_add`: a gone agent was restarted instead of a new one.
    #[serde(default)]
    pub reused: bool,
    /// The task it holds (restarts).
    #[serde(default)]
    pub task: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `agent_stop`: the agent stopped.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AgentStopped {
    /// Its stable id.
    #[serde(default)]
    pub id: String,
    /// Its display name.
    #[serde(default)]
    pub name: String,
    /// The task put back in the queue.
    #[serde(default)]
    pub requeued: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `agent_prompt`: how the prompt reached the agent.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PromptResult {
    /// The agent's pane.
    #[serde(default)]
    pub pane_id: String,
    /// Whether it was delivered.
    #[serde(default)]
    pub prompted: bool,
    /// How it was delivered, e.g. `typed`.
    #[serde(default)]
    pub via: Option<String>,
    /// It went into the prompt queue instead (the agent was busy, or
    /// `queue: true`).
    #[serde(default)]
    pub queued: bool,
    /// The queued prompt's id (agent_prompt_cancel, agent_prompt_send_now).
    #[serde(default)]
    pub queued_id: Option<i64>,
    /// Its 1-based place in the agent's queue.
    #[serde(default)]
    pub position: Option<u64>,
    /// The agent's id (queued only).
    #[serde(default)]
    pub agent: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `agent_transcript`: one page of an agent's transcript.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TranscriptPage {
    /// The agent's id.
    #[serde(default)]
    pub agent: String,
    /// Its display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Its harness.
    #[serde(default)]
    pub harness: Option<String>,
    /// `false`: the harness keeps no log jonggrang reads (no events).
    #[serde(default)]
    pub supported: bool,
    /// The events, oldest first.
    #[serde(default)]
    pub events: Vec<TranscriptEvent>,
    /// Pass it back as `after` for the next page.
    #[serde(default)]
    pub cursor: String,
    /// The last event's id.
    #[serde(default)]
    pub last_id: Option<String>,
    /// The limit cut this page short: call again.
    #[serde(default)]
    pub more: bool,
    /// The log was rewritten: this page restarted from its start.
    #[serde(default)]
    pub reset: bool,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One transcript event ([`TranscriptPage::events`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TranscriptEvent {
    /// Stable across reads.
    #[serde(default)]
    pub id: String,
    /// When, as the log has it.
    #[serde(default)]
    pub ts: Option<String>,
    /// `user`, `assistant`, `tool_use`, `tool_result`,
    /// `permission_request` or `system`.
    #[serde(default)]
    pub kind: String,
    /// The text (capped).
    #[serde(default)]
    pub text: String,
    /// `text` was cut.
    #[serde(default)]
    pub truncated: bool,
    /// tool_use: the tool.
    #[serde(default)]
    pub name: Option<String>,
    /// tool_use: its input, summarised.
    #[serde(default)]
    pub input_summary: Option<String>,
    /// tool_result: it succeeded.
    #[serde(default)]
    pub ok: Option<bool>,
    /// tool_result: its output, summarised.
    #[serde(default)]
    pub summary: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `agent_prompt_list`: the waiting prompts.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PromptQueue {
    /// The project root.
    #[serde(default)]
    pub project: String,
    /// In delivery order.
    #[serde(default)]
    pub prompts: Vec<QueuedPrompt>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One queued prompt ([`PromptQueue::prompts`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct QueuedPrompt {
    /// Its id.
    #[serde(default)]
    pub id: i64,
    /// The agent's id.
    #[serde(default)]
    pub agent: String,
    /// The agent's display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Who queued it (`operator`, an agent, …).
    #[serde(default)]
    pub sender: String,
    /// The prompt text.
    #[serde(default)]
    pub body: String,
    /// It answers a question (also due while the agent needs input).
    #[serde(default)]
    pub answer: bool,
    /// Sent now: first in line.
    #[serde(default)]
    pub now: bool,
    /// With `now`: esc is pressed first.
    #[serde(default)]
    pub interrupt: bool,
    /// `queued`, `delivering`, `delivered`, `cancelled`, `dropped`.
    #[serde(default)]
    pub status: String,
    /// 1-based place in the queue (0 once it left).
    #[serde(default)]
    pub position: u64,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `harness_status`: the agent harnesses on the host.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HarnessList {
    /// claude, codex, pi and opencode.
    #[serde(default)]
    pub harnesses: Vec<HarnessInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One harness ([`HarnessList::harnesses`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HarnessInfo {
    /// `claude`, `codex`, `pi` or `opencode`.
    #[serde(default)]
    pub harness: String,
    /// Found on `$PATH`.
    #[serde(default)]
    pub installed: bool,
    /// Its path.
    #[serde(default)]
    pub path: Option<String>,
    /// `<bin> --version`'s first line.
    #[serde(default)]
    pub version: Option<String>,
    /// `true`, `false` or `"unknown"`.
    #[serde(default)]
    pub logged_in: Value,
    /// What decided `logged_in`: `credential_file`, `env`, `none` or
    /// `unknown` (`None` from an older host).
    #[serde(default)]
    pub logged_in_source: Option<String>,
    /// What decided `logged_in`, for people (a path or variable name).
    #[serde(default)]
    pub how: Option<String>,
    /// agent_transcript can read its log.
    #[serde(default)]
    pub transcript: bool,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `memory_search`: one hit.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MemoryHit {
    /// The node.
    #[serde(default)]
    pub node: MemoryNode,
    /// For a node linked to a match rather than matching: the match's id.
    #[serde(default)]
    pub via: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One project memory node.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MemoryNode {
    /// Its id (a ULID).
    #[serde(default)]
    pub id: String,
    /// `decision`, `gotcha`, `convention`, `fact`, `module`, ...
    #[serde(default)]
    pub kind: String,
    /// One line.
    #[serde(default)]
    pub title: String,
    /// Paths or globs it is about.
    #[serde(default)]
    pub about: Vec<String>,
    /// Ids of related nodes.
    #[serde(default)]
    pub links: Vec<String>,
    /// Ids of the nodes it replaces.
    #[serde(default)]
    pub supersedes: Vec<String>,
    /// Who wrote it.
    #[serde(default)]
    pub by: MemoryBy,
    /// When, RFC 3339.
    #[serde(default)]
    pub created: String,
    /// The text.
    #[serde(default)]
    pub body: String,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Who wrote a [`MemoryNode`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MemoryBy {
    /// The agent's id.
    #[serde(default)]
    pub agent: Option<String>,
    /// The task.
    #[serde(default)]
    pub task: Option<String>,
    /// The git branch.
    #[serde(default)]
    pub branch: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `memory_get`: one node with its neighbourhood.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MemoryView {
    /// The node.
    #[serde(default)]
    pub node: MemoryNode,
    /// Whether it is current (no node supersedes it).
    #[serde(default)]
    pub head: bool,
    /// The nodes that supersede it.
    #[serde(default)]
    pub superseded_by: Vec<String>,
    /// Older versions it replaces, newest first.
    #[serde(default)]
    pub chain: Vec<MemoryNode>,
    /// Nodes it links to and nodes linking to it.
    #[serde(default)]
    pub links: Vec<MemoryNode>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `team_get`: the team config.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TeamConfig {
    /// The jonggrang.yaml it reads.
    #[serde(default)]
    pub path: String,
    /// `project` or `global`.
    #[serde(default)]
    pub scope: Option<String>,
    /// Whether that file exists (false: the built-in team).
    #[serde(default)]
    pub exists: bool,
    /// The wizard's view of it.
    #[serde(default)]
    pub answers: TeamAnswers,
    /// The resolved team, as jonggrang.yaml holds it.
    #[serde(default)]
    pub team: Value,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// [`TeamConfig::answers`]: agents as `KIND[:MODEL][@EFFORT]`.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TeamAnswers {
    /// The lead.
    #[serde(default)]
    pub lead: String,
    /// The starter workers.
    #[serde(default)]
    pub workers: Vec<String>,
    /// The reviewer, if any.
    #[serde(default)]
    pub reviewer: Option<String>,
    /// Profiles by name.
    #[serde(default)]
    pub profiles: std::collections::BTreeMap<String, String>,
    /// The most agents, the lead included.
    #[serde(default)]
    pub max_agents: Option<u64>,
    /// The team tab layout.
    #[serde(default)]
    pub layout: Option<String>,
    /// Where the board goes (`right`, `bottom`, `none`, `tab`).
    #[serde(default)]
    pub board: Option<String>,
    /// Whether the files viewer opens.
    #[serde(default)]
    pub files: Option<bool>,
    /// Whether the changes viewer opens.
    #[serde(default)]
    pub changes: Option<bool>,
    /// Whether the git viewer opens.
    #[serde(default)]
    pub git: Option<bool>,
    /// Whether `agent add` reuses gone agents first.
    #[serde(default)]
    pub reuse_gone: Option<bool>,
    /// Where agents' panes go (`tab`, `role`, `pane`).
    #[serde(default)]
    pub placement: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A lease as `team_status` shows it.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LeaseInfo {
    /// The glob.
    #[serde(default)]
    pub glob: String,
    /// The agent holding it.
    #[serde(default)]
    pub holder: Option<String>,
    /// The task it belongs to.
    #[serde(default)]
    pub task: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `workspace_list`: candi workspaces in scope.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceList {
    /// The operator's candi session.
    #[serde(default)]
    pub session: Option<String>,
    /// The workspaces.
    #[serde(default)]
    pub workspaces: Vec<WorkspaceInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One workspace of [`WorkspaceList`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceInfo {
    /// Its id, e.g. `w1`.
    #[serde(default)]
    pub id: String,
    /// Its number in candi.
    #[serde(default)]
    pub number: Option<u64>,
    /// Its label.
    #[serde(default)]
    pub label: Option<String>,
    /// Whether it has focus.
    #[serde(default)]
    pub focused: bool,
    /// How many tabs.
    #[serde(default)]
    pub tabs: Option<u64>,
    /// How many panes.
    #[serde(default)]
    pub panes: Option<u64>,
    /// The project root it shows.
    #[serde(default)]
    pub project: Option<String>,
    /// The git branch of its repo (none outside a repo or on a detached
    /// HEAD).
    #[serde(default)]
    pub branch: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `tab_list`: candi tabs in scope.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TabList {
    /// The tabs.
    #[serde(default)]
    pub tabs: Vec<TabInfo>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One tab of [`TabList`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TabInfo {
    /// Its id, e.g. `w1:t1`.
    #[serde(default)]
    pub id: String,
    /// Its workspace.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Its label.
    #[serde(default)]
    pub label: Option<String>,
    /// Whether it has focus.
    #[serde(default)]
    pub focused: bool,
    /// How many panes.
    #[serde(default)]
    pub panes: Option<u64>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `pane_list`: candi panes in scope.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PaneList {
    /// The panes.
    #[serde(default)]
    pub panes: Vec<PaneInfo>,
    /// With `all_sessions`: the sessions in scope that could not be
    /// reached, `{session, error}` each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreachable: Vec<Value>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One pane of [`PaneList`].
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PaneInfo {
    /// Its id as pane tools take it: bare (`w1:p1`) in the operator's own
    /// candi session, else qualified (`jg-api/w1:p1`).
    #[serde(default)]
    pub id: String,
    /// The candi session it lives in.
    #[serde(default)]
    pub session: Option<String>,
    /// `<session>/<pane>`: unique on the host.
    #[serde(default)]
    pub qualified_id: Option<String>,
    /// Its workspace.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Its tab.
    #[serde(default)]
    pub tab: Option<String>,
    /// Its title.
    #[serde(default)]
    pub title: Option<String>,
    /// Its working directory.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Whether it has focus.
    #[serde(default)]
    pub focused: bool,
    /// `agent`, `board` or `shell`.
    #[serde(default)]
    pub kind: Option<String>,
    /// The project root it belongs to.
    #[serde(default)]
    pub project: Option<String>,
    /// The agent in it, for kind `agent`.
    #[serde(default)]
    pub agent: Option<PaneAgent>,
    /// Its agent finished, or it holds an OSC 7501 done/error record, and
    /// nobody has looked at it yet (`mark_seen` clears it).
    #[serde(default)]
    pub unseen: bool,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The agent in a pane ([`PaneInfo::agent`]). A team agent has every field;
/// an agent candi detected outside a team has only `name`, `harness` and
/// `status`.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PaneAgent {
    /// Its stable id, e.g. `a2` (team agents; see [`AgentSummary::id`]).
    #[serde(default)]
    pub id: Option<String>,
    /// Its display name, e.g. `worker-1`.
    #[serde(default)]
    pub name: String,
    /// `lead`, `worker` or `reviewer` (team agents).
    #[serde(default)]
    pub role: Option<String>,
    /// The harness, e.g. `claude` or `pi`.
    #[serde(default)]
    pub harness: Option<String>,
    /// `working`, `idle`, ...
    #[serde(default)]
    pub status: Option<String>,
    /// The project root of its team (team agents).
    #[serde(default)]
    pub project: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `layout_get` and `split_resize`: one tab's split tree.
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LayoutInfo {
    /// The tab's id, e.g. `w1:t1`.
    #[serde(default)]
    pub tab: String,
    /// Its workspace.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Its label (`layout_get` only).
    #[serde(default)]
    pub label: Option<String>,
    /// The focused pane.
    #[serde(default)]
    pub focused_pane: Option<String>,
    /// The zoomed pane, if one is.
    #[serde(default)]
    pub zoomed: Option<String>,
    /// Its pane ids, left to right / top to bottom.
    #[serde(default)]
    pub panes: Vec<String>,
    /// The split tree.
    #[serde(default)]
    pub root: LayoutNode,
    /// A team agents tab's preset (`layout_get` only).
    #[serde(default)]
    pub preset: Option<LayoutPreset>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One node of [`LayoutInfo::root`]: a split (`kind` `split`: `direction`,
/// `ratio`, two `children`) or a pane (`kind` `pane`: `pane`).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LayoutNode {
    /// `split` or `pane`.
    #[serde(rename = "type", default)]
    pub kind: String,
    /// The pane id, for a pane.
    #[serde(default)]
    pub pane: Option<String>,
    /// `right` (side by side) or `down` (stacked), for a split.
    #[serde(default)]
    pub direction: Option<String>,
    /// The first child's share, 0.1..0.9, for a split.
    #[serde(default)]
    pub ratio: Option<f64>,
    /// The first and the second child, for a split.
    #[serde(default)]
    pub children: Vec<LayoutNode>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A team tab's layout preset ([`LayoutInfo::preset`]).
#[non_exhaustive]
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LayoutPreset {
    /// `rows`, `columns`, `grid`, `main-top` or `main-left`.
    #[serde(default)]
    pub layout: String,
    /// Where the board goes: `right`, `bottom` or `none`.
    #[serde(default)]
    pub board: Option<String>,
    /// Fields this SDK does not know yet.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
