//! Shared contract for every jonggrang crate.
//!
//! Types and traits only. No I/O. Every other crate codes against this file,
//! so a change here is a change to the contract: coordinate before editing.

pub mod palette;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type TaskId = String;
pub type AgentName = String;

/// Context use above this fraction is drawn as a warning (red context bar on
/// the board and in `status`). Display only: it gates nothing. Compaction is
/// each agent harness's job (Claude Code auto-compact, pi's own), since an
/// agent cannot compact itself on demand.
pub const CONTEXT_WARN: f32 = 0.85;

// ───────────────────────────── errors ─────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("refused: {0}")]
    Refused(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

// ───────────────────────────── tasks ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Lead,
    Worker,
    Reviewer,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Lead => "lead",
            Role::Worker => "worker",
            Role::Reviewer => "reviewer",
        }
    }
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "lead" => Some(Role::Lead),
            "worker" => Some(Role::Worker),
            "reviewer" => Some(Role::Reviewer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Claimed,
    Running,
    /// The assignee called `task_wait`: it keeps its task and leases and
    /// sleeps until the wait condition is met (see [`Wait`]).
    Waiting,
    /// The gate passed and the commit is made, but a reviewer must approve
    /// it before it is `done` (only while the team has a live reviewer).
    /// Not active: no leases, and dependents still wait.
    Approval,
    Review,
    Blocked,
    Done,
    /// Dropped by the lead (`task cancel`): terminal like `done`, but its
    /// dependents become blocked. No leases, no assignee.
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Queued => "queued",
            TaskStatus::Claimed => "claimed",
            TaskStatus::Running => "running",
            TaskStatus::Waiting => "waiting",
            TaskStatus::Approval => "approval",
            TaskStatus::Review => "review",
            TaskStatus::Blocked => "blocked",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> Option<TaskStatus> {
        Some(match s {
            "queued" => TaskStatus::Queued,
            "claimed" => TaskStatus::Claimed,
            "running" => TaskStatus::Running,
            "waiting" => TaskStatus::Waiting,
            "approval" => TaskStatus::Approval,
            "review" => TaskStatus::Review,
            "blocked" => TaskStatus::Blocked,
            "done" => TaskStatus::Done,
            "cancelled" => TaskStatus::Cancelled,
            _ => return None,
        })
    }
    /// Claimed, running or waiting: the task holds leases and an assignee
    /// (it is the assignee's current task).
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting
        )
    }
    /// Every status, in lifecycle order.
    pub const ALL: [TaskStatus; 9] = [
        TaskStatus::Queued,
        TaskStatus::Claimed,
        TaskStatus::Running,
        TaskStatus::Waiting,
        TaskStatus::Approval,
        TaskStatus::Review,
        TaskStatus::Blocked,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ];
    /// Done or cancelled: nothing more will happen to the task.
    pub fn is_finished(&self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }
}

/// Optional call graph from OPT_GRAPH_PROTOCOL: what the task must implement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<String>,
    /// "a -> b" strings.
    #[serde(default)]
    pub edges: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<String>,
}

/// What a plan file or `task add` provides. This is also the YAML task format:
/// a plan file is either a list of `NewTask` or `{ tasks: [NewTask] }`.
/// Unknown fields are rejected (a typo like `pathz:` must not silently drop
/// the task's leases).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTask {
    /// Optional; the ledger assigns `t<N>` when absent.
    #[serde(default)]
    pub id: Option<TaskId>,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default = "default_role")]
    pub role: Role,
    /// Lease globs, relative to the project root.
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub deps: Vec<TaskId>,
    /// Route to an agent kind: "claude" | "pi". None = any.
    #[serde(default)]
    pub agent: Option<String>,
    /// Route to agents started with this profile (jonggrang.yaml
    /// `profiles:`). None = any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default)]
    pub graph: Option<Graph>,
    /// Gate command run from the project root. None = no gate.
    #[serde(default)]
    pub accept: Option<String>,
    #[serde(default)]
    pub preview: Option<Preview>,
    /// Review lanes this task needs (e.g. `[code, security]`), overriding
    /// the team's `review:` block. None = the team's rule. A lane still
    /// counts only while a live reviewer of that focus exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews: Option<Vec<String>>,
}

fn default_role() -> Role {
    Role::Worker
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    pub goal: String,
    pub role: Role,
    pub paths: Vec<String>,
    pub deps: Vec<TaskId>,
    pub agent: Option<String>,
    /// Only agents of this profile claim it ([`NewTask::profile`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub graph: Option<Graph>,
    pub accept: Option<String>,
    pub preview: Option<Preview>,
    /// Review lanes override ([`NewTask::reviews`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews: Option<Vec<String>>,
    pub status: TaskStatus,
    /// Agent id (see [`AgentInfo`]); show it with [`AgentNames`].
    pub assignee: Option<AgentName>,
    /// Last status note (gate output tail, block reason, ...).
    pub note: Option<String>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
}

/// Why a task is `waiting` (`task_wait`): on another task and/or a path
/// leased by another task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    pub task_id: TaskId,
    /// Agent id.
    pub agent: AgentName,
    /// Wake when this task is done (or blocked / in review / reclaimed).
    pub on_task: Option<TaskId>,
    /// Wake when no other task's lease covers this path or glob.
    pub on_path: Option<String>,
    pub reason: String,
    /// Unix seconds.
    pub since: i64,
    /// Status of `on_task` when the wait began (to tell a reclaim from a
    /// task that simply has not started yet).
    pub on_status: Option<TaskStatus>,
}

/// Result of `Ledger::wait_task`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum WaitResult {
    /// The task is now `waiting`.
    Waiting { wait: Wait },
    /// Nothing to wait for (target already done, path already free): carry on.
    Ready { message: String },
}

/// A reviewer's claim on one review lane of a task in
/// [`TaskStatus::Approval`] (`review_next`), not yet approved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewClaim {
    pub task_id: TaskId,
    /// The lane (a reviewer focus) the claim is for.
    #[serde(default = "default_lane")]
    pub lane: String,
    /// Agent id of the reviewer.
    pub reviewer: AgentName,
    /// Unix seconds.
    pub since: i64,
}

/// Is `a` a reviewer that counts for the review flow (registered with role
/// reviewer and not stopped)?
pub fn is_live_reviewer(a: &AgentInfo) -> bool {
    a.role == Role::Reviewer && a.status != "gone"
}

/// The review lane, and reviewer focus, when none is given.
pub const DEFAULT_LANE: &str = "code";

fn default_lane() -> String {
    DEFAULT_LANE.into()
}

fn default_required() -> Vec<String> {
    vec![default_lane()]
}

fn is_default_required(v: &[String]) -> bool {
    v.len() == 1 && v[0] == DEFAULT_LANE
}

/// A lane / focus name: lowercase letters, digits, `-`, `_` (at most 32).
pub fn valid_lane(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// One lane of the `review:` block.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewLane {
    /// The lane applies only to tasks whose touched paths match one of
    /// these globs. Empty = every task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Lane `security` (the security-audit skill's diff-review gate): the
    /// lowest severity that blocks, `critical|high|medium|low|never`
    /// (default `never` while the threat model is new; then `high`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_on: Option<String>,
    /// Lane `security`: the lowest confidence that blocks,
    /// `high|medium|low` (default `medium`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_confidence: Option<String>,
}

/// Values of [`ReviewLane::fail_on`].
pub const FAIL_ON: &[&str] = &["critical", "high", "medium", "low", "never"];
/// Values of [`ReviewLane::min_confidence`].
pub const MIN_CONFIDENCE: &[&str] = &["high", "medium", "low"];

/// The team file's `review:` block: which lanes a task in `approval` needs.
/// A lane is required only while a live reviewer with that focus exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewConfig {
    /// Lanes every task needs (default `[code]`).
    #[serde(
        default = "default_required",
        skip_serializing_if = "is_default_required"
    )]
    pub required: Vec<String>,
    /// Per-lane options (path filters).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lanes: BTreeMap<String, ReviewLane>,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        ReviewConfig {
            required: default_required(),
            lanes: BTreeMap::new(),
        }
    }
}

impl ReviewConfig {
    pub fn is_default(&self) -> bool {
        *self == ReviewConfig::default()
    }

    /// Check lane names. (Globs are checked by the ledger.)
    pub fn validate(&self) -> Result<()> {
        for l in self.required.iter().chain(self.lanes.keys()) {
            if !valid_lane(l) {
                return Err(Error::Invalid(format!(
                    "review lane {l:?}: use lowercase letters, digits, `-` or `_`"
                )));
            }
        }
        for (name, l) in &self.lanes {
            if let Some(v) = l.fail_on.as_deref().filter(|v| !FAIL_ON.contains(v)) {
                return Err(Error::Invalid(format!(
                    "review lane {name}: fail_on {v:?}: use {}",
                    FAIL_ON.join(", ")
                )));
            }
            if let Some(v) = l
                .min_confidence
                .as_deref()
                .filter(|v| !MIN_CONFIDENCE.contains(v))
            {
                return Err(Error::Invalid(format!(
                    "review lane {name}: min_confidence {v:?}: use {}",
                    MIN_CONFIDENCE.join(", ")
                )));
            }
        }
        Ok(())
    }
}

/// Where one review lane of a task awaiting approval stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaneState {
    pub lane: String,
    /// Agent id of the reviewer that claimed or approved it.
    pub reviewer: Option<AgentName>,
    pub approved: bool,
    /// Unix seconds of the claim or approval (0 when open).
    pub since: i64,
}

// ───────────────────────────── leases ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lease {
    pub glob: String,
    pub task_id: TaskId,
    /// Agent id of the task's assignee.
    pub holder: AgentName,
    pub acquired_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LeaseCheck {
    /// The path is covered by a lease of this task.
    Own,
    /// The path is covered by a lease of another task.
    Other(Lease),
    /// No lease covers the path.
    Free,
}

// ───────────────────────────── agents ─────────────────────────────

/// A display name: lowercase ASCII letters, digits and `-`, starting with a
/// letter or digit, at most 32 chars. `*` (broadcast) is never a name, nor
/// is an id-shaped `a<digits>` (it would be ambiguous with agent ids).
pub fn valid_agent_name(s: &str) -> bool {
    let ok_chars = !s.is_empty()
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-');
    ok_chars && !is_agent_id_shaped(s)
}

/// `a<digits>`: the shape of ids jonggrang allocates.
pub fn is_agent_id_shaped(s: &str) -> bool {
    s.len() > 1 && s.starts_with('a') && s[1..].chars().all(|c| c.is_ascii_digit())
}

/// The recipient that means "every registered agent except the sender".
pub const BROADCAST: &str = "*";

/// The id `who` (id, name or alias) resolves to, else `who` itself (an
/// unregistered agent keeps the string it was given).
pub fn canon_agent(l: &dyn Ledger, who: &str) -> AgentName {
    l.resolve_agent(who)
        .ok()
        .flatten()
        .unwrap_or_else(|| who.to_string())
}

/// Id → current name for showing agents; unknown ids show as themselves.
#[derive(Debug, Clone, Default)]
pub struct AgentNames(pub std::collections::HashMap<AgentName, AgentName>);

impl AgentNames {
    pub fn of(l: &dyn Ledger) -> Self {
        AgentNames(
            l.list_agents()
                .unwrap_or_default()
                .into_iter()
                .map(|a| (a.id, a.name))
                .collect(),
        )
    }
    pub fn from_agents(agents: &[AgentInfo]) -> Self {
        AgentNames(
            agents
                .iter()
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect(),
        )
    }
    /// The current name of `id` (or `id` when unknown).
    pub fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.0.get(id).map(String::as_str).unwrap_or(id)
    }
}

/// Tokens an agent's harness used, and their cost when the harness reports
/// it. Summed per agent and task in the ledger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// US dollars; `None` when the harness gave no cost.
    pub cost_usd: Option<f64>,
}

impl Usage {
    /// All tokens: input, output and both cache kinds.
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn is_empty(&self) -> bool {
        self.tokens() == 0 && self.cost_usd.unwrap_or(0.0) == 0.0
    }

    /// `self + o`; the cost is known when either side knows it.
    pub fn add(&self, o: &Usage) -> Usage {
        Usage {
            input: self.input + o.input,
            output: self.output + o.output,
            cache_read: self.cache_read + o.cache_read,
            cache_write: self.cache_write + o.cache_write,
            cost_usd: match (self.cost_usd, o.cost_usd) {
                (None, None) => None,
                (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
            },
        }
    }
}

/// An agent's own harness session, as its hooks reported it: what
/// `agent restart --resume` and automatic resume on `up` bring back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    /// The harness that runs it (`claude`, `codex`, `pi`, `opencode`).
    pub harness: String,
    /// `id` (a session id) or `path` (a session file).
    pub kind: String,
    /// The id or the file path.
    pub value: String,
    /// The project root the agent ran in.
    pub root: String,
}

/// Usage summed for one agent (by id) and the task it held then (`None`:
/// no task).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    pub agent: String,
    pub task_id: Option<TaskId>,
    pub usage: Usage,
}

/// An agent's identity is split from its label:
/// - `id` is stable, made once when the agent is registered (`a1`, `a2`, …;
///   agents from ledgers made before ids existed keep their old name as id).
///   `JG_AGENT` carries it, because a running process's env can't change.
///   Tasks (`assignee`), leases (`holder`), link messages (`from`/`to`) and
///   events store the id.
/// - `name` is the unique, editable display name (see [`valid_agent_name`]);
///   former names stay in `aliases`.
///
/// Everything that takes an agent accepts id, name or alias
/// ([`Ledger::resolve_agent`]); everything that shows one shows `name`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// Stable id. Empty in [`Ledger::register_agent`] = allocate one (or
    /// update the agent `name` resolves to).
    #[serde(default)]
    pub id: AgentName,
    /// Current display name.
    pub name: AgentName,
    /// Former names (oldest first); they still resolve to this agent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<AgentName>,
    pub role: Role,
    /// "claude" | "pi"
    pub kind: String,
    pub pane_id: Option<String>,
    /// "idle" | "working" | "blocked" | "done" | "unknown"
    pub status: String,
    pub context_used: Option<f32>,
    pub last_seen: i64,
}

// ───────────────────────────── changeset ─────────────────────────────

/// A path a task touched, with its content before the task's first edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Touched {
    /// Relative to the project root.
    pub path: String,
    /// None = the file did not exist before the task touched it.
    pub base: Option<String>,
}

// ───────────────────────────── events ─────────────────────────────

/// Append-only log; streamed by `jonggrang events` as NDJSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub seq: i64,
    pub at: i64,
    /// e.g. "task.added", "task.claimed", "task.done", "lease.blocked",
    /// "link.sent", "hook.blocked".
    pub kind: String,
    pub task_id: Option<TaskId>,
    /// Agent id (or a pseudo-agent such as `jonggrang`).
    pub agent: Option<AgentName>,
    pub data: serde_json::Value,
}

// ───────────────────────────── project memory ─────────────────────────────

/// Kinds an agent may record. `retracted` (a tombstone) is also accepted, but
/// only together with `supersedes`.
pub const MEMORY_KINDS: &[&str] = &["fact", "decision", "convention", "gotcha", "module"];
/// Tombstone kind: a node of this kind retracts the nodes it supersedes.
pub const MEMORY_RETRACTED: &str = "retracted";
/// Most learnings one `task_done` / `mem_add` call may record.
pub const MAX_LEARNINGS: usize = 5;

/// The repo's commit convention fields an agent may pass to `task_done`.
/// Rendered into the task commit body as `Context:` … `Caveats:` lines (in
/// [`CommitFields::LABELS`] order) after the goal; empty fields are skipped.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tradeoff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caveats: Option<String>,
}

impl CommitFields {
    /// Field keys and their commit-body labels, in the convention's order.
    pub const LABELS: [(&'static str, &'static str); 5] = [
        ("context", "Context"),
        ("what", "What"),
        ("why", "Why"),
        ("tradeoff", "Tradeoff"),
        ("caveats", "Caveats"),
    ];

    /// `(label, text)` for each non-blank field, in convention order.
    pub fn entries(&self) -> Vec<(&'static str, &str)> {
        let vals = [
            &self.context,
            &self.what,
            &self.why,
            &self.tradeoff,
            &self.caveats,
        ];
        Self::LABELS
            .iter()
            .zip(vals)
            .filter_map(|((_, label), v)| {
                v.as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(|v| (*label, v))
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }
}

/// What an agent passes to `task_done` / `mem_add`. Becomes a [`MemNode`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Learning {
    /// fact | decision | convention | gotcha | module | retracted
    pub kind: String,
    pub title: String,
    /// Short text and why.
    pub body: String,
    /// Root-relative paths or globs the node is about.
    #[serde(default)]
    pub about: Vec<String>,
    /// Ids of related nodes.
    #[serde(default)]
    pub links: Vec<String>,
    /// Ids of nodes this one replaces (append-only revision).
    #[serde(default)]
    pub supersedes: Vec<String>,
}

/// Who wrote a memory node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemBy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// One node of the project memory graph: `.jonggrang/memory/nodes/<id>.md`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MemNode {
    /// ULID (26 chars, Crockford base32): sortable by creation time.
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub about: Vec<String>,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub supersedes: Vec<String>,
    #[serde(default)]
    pub by: MemBy,
    /// RFC 3339 UTC.
    pub created: String,
    pub body: String,
}

/// A search hit: a matching node, or a 1-hop neighbour of one (`via`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemHit {
    pub node: MemNode,
    /// The matching node this neighbour is linked to/from; None for a match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// A node with its neighbourhood (`mem_get`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemView {
    pub node: MemNode,
    /// Not superseded by any node.
    pub head: bool,
    /// Nodes that supersede this one (two or more heads = a fork).
    pub superseded_by: Vec<String>,
    /// Older versions this node replaces, transitively, newest first.
    pub chain: Vec<MemNode>,
    /// Nodes this one links to and nodes linking to it.
    pub links: Vec<MemNode>,
}

// ───────────────────────────── ledger ─────────────────────────────

/// Result of `Ledger::finish`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GateResult {
    pub passed: bool,
    /// Last ~4 KiB of combined output (of the run that decided the outcome).
    pub output: String,
    /// Touched paths left out of the task commit because another task
    /// leases them now, each as `path (leased by task tN)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Set when the gate failed in the shared tree and ran again in an
    /// isolated copy (`gate.isolate_on_fail`). None: the shared run decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolated: Option<IsolatedGate>,
}

/// The isolated re-run of a gate that failed in the shared tree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IsolatedGate {
    /// The isolated run passed: the shared failure came from other work in
    /// the tree, and this run decided the outcome.
    pub passed: bool,
    /// Last ~4 KiB of the shared run's output.
    pub shared_output: String,
    /// Changed files outside this task's leases, each as `path` or
    /// `path (task tN)` when another task leases it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dirty: Vec<String>,
    /// The tasks that lease those files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holders: Vec<String>,
    /// The isolated copy could not be set up (or cleaned up): why. The
    /// shared run then decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The board, leases, changesets, agents and events. Implemented by
/// `jg_core::SqliteLedger`. Every method is one transaction; many processes
/// (hooks, MCP server, CLI) use the same database at once.
pub trait Ledger {
    /// Project root this ledger belongs to.
    fn root(&self) -> &std::path::Path;

    // tasks
    fn add_task(&self, t: NewTask) -> Result<Task>;
    /// [`Ledger::add_task`] for an agent (`by`, its id): the `task.added`
    /// event carries it as its agent, so the log shows who planned the
    /// task. The default (for fakes) drops `by`.
    fn add_task_by(&self, t: NewTask, by: Option<&str>) -> Result<Task> {
        let _ = by;
        self.add_task(t)
    }
    /// Add a whole plan. `jg_core::SqliteLedger` validates everything first
    /// (unique ids, deps in the plan or on the board, forward references
    /// allowed, no cycles) and inserts all tasks in one transaction: an
    /// invalid plan adds nothing. The default (for fakes) is a non-atomic
    /// loop over `add_task`.
    fn add_tasks(&self, ts: Vec<NewTask>) -> Result<Vec<Task>> {
        ts.into_iter().map(|t| self.add_task(t)).collect()
    }
    fn get_task(&self, id: &str) -> Result<Task>;
    fn list_tasks(&self, status: Option<TaskStatus>) -> Result<Vec<Task>>;
    /// Queued tasks whose deps are all done.
    fn ready_tasks(&self) -> Result<Vec<Task>>;
    /// The claimed/running task assigned to `agent`, if any.
    fn current_task(&self, agent: &str) -> Result<Option<Task>>;
    /// Claim the oldest ready task this agent may take (role matches the
    /// agent's registered role; `agent` routing matches its kind) whose globs
    /// do not overlap another task's lease. Acquires the task's leases in the
    /// same transaction. Refused if the agent already has a current task.
    fn next_task(&self, agent: &str) -> Result<Option<Task>>;
    /// Claimed -> running. No-op when already running.
    fn mark_running(&self, id: &str) -> Result<Task>;
    /// Set status + note. Leaving an active state releases the task's leases.
    fn set_status(&self, id: &str, status: TaskStatus, note: Option<&str>) -> Result<Task>;
    /// The `done` path: run the gate (if any). Pass -> done (leases released).
    /// Fail -> review with the output tail as note (leases released).
    fn finish(&self, id: &str, agent: &str) -> Result<(Task, GateResult)>;
    /// [`Ledger::finish`] with commit convention fields for the task commit
    /// body. The default (fakes) ignores them.
    fn finish_with(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
    ) -> Result<(Task, GateResult)> {
        let _ = commit;
        self.finish(id, agent)
    }
    /// Files changed since `task_id` was claimed that lie outside its leases
    /// and outside every other task's: `task_done` would leave them out of
    /// the commit, so it refuses while there are any. The default (fakes)
    /// finds none.
    fn stray_paths(&self, task_id: &str) -> Result<Vec<String>> {
        let _ = task_id;
        Ok(Vec::new())
    }
    /// [`Ledger::finish_with`] that refuses while [`Ledger::stray_paths`]
    /// finds files, unless `allow_stray` gives a reason (recorded in the
    /// event log). The default (fakes) ignores `allow_stray`.
    fn finish_opts(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
        allow_stray: Option<&str>,
    ) -> Result<(Task, GateResult)> {
        let _ = allow_stray;
        self.finish_with(id, agent, commit)
    }
    /// review/blocked -> queued, clears assignee.
    fn retry(&self, id: &str) -> Result<Task>;

    // waiting (`task_wait`). The defaults are for fakes: not supported.
    /// Put `agent`'s current task to sleep until `on` (a task id) is done
    /// and/or `path` is no longer leased by another task. Refused when the
    /// caller has no active task, the target is its own task, or the wait
    /// would close a cycle of waits (the cycle is named). Returns
    /// [`WaitResult::Ready`] when there is nothing to wait for. Leases are
    /// kept; emits `task.waiting`.
    fn wait_task(
        &self,
        agent: &str,
        on: Option<&str>,
        path: Option<&str>,
        reason: &str,
    ) -> Result<WaitResult> {
        let _ = (agent, on, path, reason);
        Err(Error::Other("task_wait is not available".into()))
    }
    /// Every current wait, oldest first.
    fn waits(&self) -> Result<Vec<Wait>> {
        Ok(vec![])
    }
    /// waiting -> running (clears the wait); emits `task.resumed` with `why`.
    /// Refused when the task is not waiting (e.g. someone else woke it).
    fn resume(&self, id: &str, why: &str) -> Result<Task> {
        let _ = why;
        Err(Error::Refused(format!("task {id} is not waiting")))
    }

    // review flow (only while the team has a live reviewer, see
    // [`is_live_reviewer`]: then a passed gate ends in `approval`, not
    // `done`). The defaults are for fakes: not supported.
    /// Every current reviewer claim, oldest first.
    fn review_claims(&self) -> Result<Vec<ReviewClaim>> {
        Ok(vec![])
    }
    /// Claim a task awaiting approval for `reviewer` (an agent with role
    /// reviewer): its existing claim if it has one, else the oldest
    /// unclaimed `approval` task. `None` when there is nothing to review.
    fn review_next(&self, reviewer: &str) -> Result<Option<Task>> {
        let _ = reviewer;
        Err(Error::Other("review is not available".into()))
    }
    /// approval -> done (the commit stays the note). Refused when the task is
    /// not awaiting approval or another reviewer claimed it.
    fn review_approve(&self, id: &str, reviewer: &str, note: Option<&str>) -> Result<Task> {
        let _ = (id, reviewer, note);
        Err(Error::Other("review is not available".into()))
    }
    /// approval -> queued, kept for its previous assignee (only that agent
    /// may claim it while it is registered and not gone), with `reason` in
    /// the note. Same refusals as [`Ledger::review_approve`].
    fn review_reject(&self, id: &str, reviewer: &str, reason: &str) -> Result<Task> {
        let _ = (id, reviewer, reason);
        Err(Error::Other("review is not available".into()))
    }
    /// [`Ledger::review_next`] with the lane claimed (the reviewer's focus).
    /// The default (fakes) claims lane `code`.
    fn review_next_lane(&self, reviewer: &str) -> Result<Option<(Task, String)>> {
        Ok(self.review_next(reviewer)?.map(|t| (t, default_lane())))
    }
    /// Approve one lane (`None` = the reviewer's focus). The task becomes
    /// `done` once every required lane is approved; until then it stays in
    /// `approval`. The default (fakes) ignores the lane.
    fn review_approve_lane(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        note: Option<&str>,
    ) -> Result<Task> {
        let _ = lane;
        self.review_approve(id, reviewer, note)
    }
    /// Reject in one lane: the task goes back to its assignee and every
    /// lane's approval is cleared. The default (fakes) ignores the lane.
    fn review_reject_lane(
        &self,
        id: &str,
        reviewer: &str,
        lane: Option<&str>,
        reason: &str,
    ) -> Result<Task> {
        let _ = lane;
        self.review_reject(id, reviewer, reason)
    }
    /// The review lanes of a task awaiting approval: the required ones
    /// (in order) and any other lane already claimed or approved.
    fn review_lanes(&self, id: &str) -> Result<Vec<LaneState>> {
        let _ = id;
        Ok(vec![])
    }
    /// Approve a task awaiting approval with the lead's authority (an agent
    /// with role lead, the human at the terminal, the operator; `by` is its
    /// label): it becomes `done` at once, every lane counted as approved.
    fn lead_approve(&self, id: &str, by: &str, note: Option<&str>) -> Result<Task> {
        let _ = (id, by, note);
        Err(Error::Other("review is not available".into()))
    }
    /// Reject a task awaiting approval with the lead's authority: it is
    /// queued again for its assignee with `reason` in its note.
    fn lead_reject(&self, id: &str, by: &str, reason: &str) -> Result<Task> {
        let _ = (id, by, reason);
        Err(Error::Other("review is not available".into()))
    }

    // leases
    fn leases(&self) -> Result<Vec<Lease>>;
    /// Who covers `path` (relative to root), from the point of view of `task_id`.
    fn check_path(&self, task_id: Option<&str>, path: &str) -> Result<LeaseCheck>;
    /// Add a lease glob to an active task. Conflict if it overlaps another
    /// task's lease.
    fn extend_lease(&self, task_id: &str, glob: &str) -> Result<Lease>;

    // changeset
    /// Record `base` as the task's pre-edit content for `path`, only on the
    /// task's first touch of that path. Later calls are no-ops.
    fn record_base(&self, task_id: &str, path: &str, base: Option<String>) -> Result<()>;
    fn touched(&self, task_id: &str) -> Result<Vec<Touched>>;

    // agents
    /// Upsert an agent. With `info.id` set: that agent (created with
    /// `info.name`, or the id as name, when new). With `info.id` empty: the
    /// agent `info.name` resolves to, else a new one with a fresh `a<N>` id.
    /// An existing agent keeps its name and aliases.
    fn register_agent(&self, info: AgentInfo) -> Result<()>;
    /// By id, name or alias.
    fn get_agent(&self, name: &str) -> Result<AgentInfo>;
    /// The id of the agent `who` names: its id, current name or an alias
    /// (in that order). `None` when no agent matches.
    fn resolve_agent(&self, who: &str) -> Result<Option<AgentName>> {
        let all = self.list_agents()?;
        let hit = all
            .iter()
            .find(|a| a.id == who)
            .or_else(|| all.iter().find(|a| a.name == who))
            .or_else(|| all.iter().find(|a| a.aliases.iter().any(|x| x == who)));
        Ok(hit.map(|a| a.id.clone()))
    }
    /// Give the agent `who` (id, name or alias) the display name `new_name`;
    /// the old name becomes an alias. Refused when `new_name` is invalid
    /// ([`valid_agent_name`]) or is another agent's id, name or alias.
    fn rename_agent(&self, who: &str, new_name: &str) -> Result<AgentInfo> {
        let _ = (who, new_name);
        Err(Error::Other("rename not supported".into()))
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>>;
    /// Update status and/or context use; also bumps last_seen.
    fn heartbeat(&self, name: &str, status: Option<&str>, context_used: Option<f32>) -> Result<()>;

    // usage (tokens and cost). The defaults are for fakes: nothing recorded.
    /// Where the usage reader stopped in `source` (a transcript or session
    /// file) for `agent`: an opaque cursor, `None` before the first read.
    fn usage_cursor(&self, _agent: &str, _source: &str) -> Result<Option<String>> {
        Ok(None)
    }
    /// Add `delta` to `agent`'s total for `task` and move the cursor for
    /// `source` from `expected` to `cursor`, in one transaction. A
    /// compare-and-set: when the stored cursor is no longer `expected`
    /// (another hook of the same agent read the same lines first), nothing
    /// changes and it returns `false`, so parallel hooks never count a line
    /// twice.
    fn record_usage(
        &self,
        _agent: &str,
        _task: Option<&str>,
        _source: &str,
        _expected: Option<&str>,
        _cursor: &str,
        _delta: &Usage,
    ) -> Result<bool> {
        Ok(false)
    }
    /// Every agent/task total.
    fn usage_totals(&self) -> Result<Vec<UsageRow>> {
        Ok(vec![])
    }

    // harness sessions (automatic resume). The defaults are for fakes.
    /// Record `agent`'s current harness session (from its hooks), so a
    /// restart can resume exactly that conversation. Unchanged: no write.
    fn record_agent_session(&self, _agent: &str, _s: &AgentSession) -> Result<()> {
        Ok(())
    }
    /// `agent`'s recorded harness session; `None` when none is recorded or
    /// it was forgotten (the agent started fresh since).
    fn agent_session(&self, _agent: &str) -> Result<Option<AgentSession>> {
        Ok(None)
    }
    /// The model id `agent` was started with (`--model`, e.g. `opus[1m]`),
    /// if jonggrang recorded one: the hook sizes its context budget by it.
    /// The default is for fakes: none.
    fn agent_model_id(&self, _agent: &str) -> Result<Option<String>> {
        Ok(None)
    }

    // events
    fn emit(
        &self,
        kind: &str,
        task_id: Option<&str>,
        agent: Option<&str>,
        data: serde_json::Value,
    ) -> Result<i64>;
    fn events_since(&self, seq: i64) -> Result<Vec<Event>>;

    // project memory (files under `.jonggrang/memory/nodes/`, committed with
    // the code). The defaults are for fakes: no memory.
    /// Validate and write `learnings` as new nodes (all or nothing). With
    /// `by.task`, the files are recorded as touched by that task, so `finish`
    /// commits them with the task's code; re-adding a node with the same task,
    /// kind and title returns the existing node.
    fn mem_add(&self, by: &MemBy, learnings: &[Learning]) -> Result<Vec<MemNode>> {
        let _ = (by, learnings);
        Err(Error::Other("project memory is not available".into()))
    }
    /// Head nodes matching `query` (text) and/or `path` (`about` overlaps it),
    /// best first, at most `limit`, then their 1-hop neighbours.
    fn mem_search(
        &self,
        query: Option<&str>,
        path: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemHit>> {
        let _ = (query, path, limit);
        Ok(vec![])
    }
    /// One node by id (or unique id prefix) with links and supersede chain.
    fn mem_get(&self, id: &str) -> Result<MemView> {
        Err(Error::NotFound(format!("memory node {id}")))
    }
    /// Compact "Project memory for these paths" text for an agent claiming a
    /// task with these lease globs; None when nothing matches.
    fn mem_context(&self, paths: &[String], max_chars: usize) -> Result<Option<String>> {
        let _ = (paths, max_chars);
        Ok(None)
    }
}

// ───────────────────────────── link bus ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: i64,
    /// Stored as agent ids; [`Inbox`] reads return current names.
    pub from: AgentName,
    pub to: AgentName,
    pub body: String,
    pub at: i64,
    pub read: bool,
}

/// Durable inbox. Implemented by `jg_link::SqliteInbox` on the same
/// `.jonggrang/state.db`. Messages store agent ids; `from`, `to` and the
/// `to` of `unread`/`history` accept id, name or alias, and returned
/// messages carry the agents' current names.
pub trait Inbox {
    /// `to` = [`BROADCAST`] (`*`): one copy to every registered agent except
    /// the sender; the returned message has `to: "*"` and the first copy's id.
    fn send(&self, from: &str, to: &str, body: &str) -> Result<Message>;
    /// Unread messages for `to`, oldest first.
    fn unread(&self, to: &str) -> Result<Vec<Message>>;
    fn ack(&self, ids: &[i64]) -> Result<()>;
    /// All messages to or from `agent`, newest last, at most `limit`.
    fn history(&self, agent: &str, limit: usize) -> Result<Vec<Message>>;
}

/// pi-link compatible batch text. Shared so hooks, MCP and runtime delivery
/// all render the same thing.
pub fn format_batch(msgs: &[Message]) -> String {
    let mut s = format!("[Link: {} message(s) received]\n", msgs.len());
    for m in msgs {
        s.push_str(&format!("\nFrom \"{}\":\n{}\n", m.from, m.body));
    }
    s
}

// ───────────────────────────── hooks ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    PreTool,
    PostTool,
    PromptSubmit,
    Stop,
    SessionStart,
}

impl HookEvent {
    pub fn parse(s: &str) -> Option<HookEvent> {
        Some(match s {
            "pre_tool" => HookEvent::PreTool,
            "post_tool" => HookEvent::PostTool,
            "prompt_submit" => HookEvent::PromptSubmit,
            "stop" => HookEvent::Stop,
            "session_start" => HookEvent::SessionStart,
            _ => return None,
        })
    }
}

/// Tool families after normalisation. Claude `Edit|MultiEdit|Write|NotebookEdit`
/// and Pi `edit|write` map to Edit/Write; Claude `Task|Agent` map to Spawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Read,
    Edit,
    Write,
    Bash,
    Grep,
    Glob,
    Spawn,
    Other(String),
}

/// Agent-neutral hook input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookInput {
    pub event: HookEvent,
    /// "claude" | "pi"
    pub kind: String,
    pub tool: Option<Tool>,
    /// Absolute or root-relative path the tool targets.
    pub file_path: Option<String>,
    /// Every file an edit touches when it may touch several in one call
    /// (Codex `apply_patch`). Empty for single-path tools: then `file_path`
    /// is the target. When set, policies check each path before the tool runs.
    #[serde(default)]
    pub file_paths: Vec<String>,
    /// Glob/pattern argument (Grep/Glob).
    pub pattern: Option<String>,
    /// Bash command.
    pub command: Option<String>,
    /// Tool output (post_tool).
    pub output: Option<String>,
    /// User prompt (prompt_submit).
    pub prompt: Option<String>,
    pub cwd: Option<String>,
    pub session_id: Option<String>,
    /// The raw native payload, for adapter-specific needs.
    pub raw: serde_json::Value,
}

/// Who is calling, from env (JG_AGENT, JG_ROLE, JG_KIND, JG_ROOT).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    /// `JG_AGENT`: an agent id (from `jonggrang up`), or a name/alias for
    /// sessions started before ids; resolve with [`canon_agent`].
    pub agent: Option<AgentName>,
    pub role: Option<Role>,
    pub root: std::path::PathBuf,
}

/// What policies decided, merged across policies: the first Block wins;
/// otherwise all context strings are joined.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum HookDecision {
    Allow { context: Option<String> },
    Block { reason: String },
}

// ───────────────────────────── runtime ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneSpec {
    pub cwd: std::path::PathBuf,
    pub env: BTreeMap<String, String>,
}

/// The terminal runtime (herdr). Implemented by `jg_runtime::Herdr`.
pub trait Runtime {
    /// Create a workspace whose first pane runs in `pane.cwd` with `pane.env`.
    /// Returns (workspace_id, first pane_id).
    fn create_workspace(&self, label: &str, pane: &PaneSpec) -> Result<(String, String)>;
    /// Split `target` pane; returns the new pane id. `direction`: "right" | "down".
    fn split(&self, target: &str, direction: &str, pane: &PaneSpec) -> Result<String>;
    /// Start an agent kind ("claude" | "pi") in an existing pane.
    fn start_agent(&self, pane_id: &str, name: &str, kind: &str, args: &[String]) -> Result<()>;
    /// Submit a prompt to an agent (by pane id or agent name).
    fn prompt(&self, target: &str, text: &str) -> Result<()>;
    /// "idle" | "working" | "blocked" | "done" | "unknown".
    fn agent_status(&self, target: &str) -> Result<String>;
    /// Block until the agent reaches one of `until`, or timeout. Returns the state.
    fn wait(&self, target: &str, until: &[&str], timeout_ms: u64) -> Result<String>;
    /// Recent terminal text of a pane.
    fn read(&self, target: &str, lines: usize) -> Result<String>;
    fn notify(&self, title: &str, body: &str) -> Result<()>;
}
