//! Universal hook: normalise -> policies -> render. See docs/architecture.md "Hooks".
//!
//! Policies by event (first Block wins; contexts are joined):
//! - pre_tool: block-sensitive-files, block-secret-commands, commit-convention,
//!   local-mcp (allowlist, registration, confirm; records `localmcp.call`)
//!   (all sessions); no-worktree, candi-scope, agent-first, lease-guard,
//!   change-capture, bash-guard memory writes (managed sessions, i.e. `JG_AGENT` set).
//! - post_tool: sanitize-output (all); large-read-hint, inbox-inject +
//!   heartbeat (managed).
//! - prompt_submit: inbox-inject + heartbeat (managed).
//! - stop: stop-gate (unread messages, unfinished task, stray `.md`) + heartbeat.
//! - session_start: register agent, heartbeat, orientation context.
//!
//! Non-security policies fail open on internal errors (notes go to stderr).
use jg_proto::*;
use std::path::Path;

mod bashwatch;
pub mod botcreds;
mod decide;
pub mod harness;
mod identity;
mod install;
pub mod largeread;
pub mod localmcp;
mod normalize;
pub mod protected;
mod render;
pub mod resume;
pub mod review_guard;
pub mod security;
pub mod transcript;
pub mod usage;

pub use bashwatch::TOUCH_SLACK_MS;
pub use decide::{
    decide_with_notes, glob_escape, real_rel, rel_to_root, skill_pointer, Outcome, BATCH_MAX_CHARS,
    BATCH_MAX_MSGS,
};
pub use identity::{
    agent_budget, agent_context, budget_from, claude_session_id, claude_transcript_context,
    claude_transcript_tokens, claude_transcript_usage, context_budget, context_report,
    context_used, explicit_budget, explicit_from, fmt_tokens, identity_from_env,
    identity_from_env_for_payload, identity_from_lookup, model_window, reported_window,
    resolve_budget, Budget, ContextState, DEFAULT_CONTEXT_BUDGET, KNOWN_WINDOWS, MODEL_WINDOWS,
};
pub use install::{
    claude_command, config_home, hook_bin, on_path, pi_extension_source, self_bin, skill_command,
    PI_EXTENSION_TS,
};
pub use normalize::normalize;
pub use render::render;

/// What the CLI must do after a hook ran: print `stdout`, print `stderr`, exit.
#[derive(Debug, Clone, PartialEq)]
pub struct HookOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Run all policies for `input`. Internal errors fail open and are printed on
/// stderr; use [`decide_with_notes`] to collect them instead.
pub fn decide(
    input: &HookInput,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
) -> HookDecision {
    let o = decide_with_notes(input, id, ledger, inbox);
    for n in &o.notes {
        eprintln!("{n}");
    }
    o.decision
}

/// Full hook run. `kind` is a harness name ([`harness::KINDS`]); `event` is the
/// universal event; `raw` is the agent's native stdin JSON.
pub fn run(
    kind: &str,
    event: HookEvent,
    raw: &str,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
) -> HookOutput {
    let input = match normalize(kind, event, raw) {
        Ok(i) => i,
        Err(e) => {
            // Unparseable payload: nothing to check. Fail open, say why.
            let mut o = render(kind, event, &HookDecision::Allow { context: None });
            o.stderr = format!("jonggrang hook: {e}\n");
            return o;
        }
    };
    let o = decide_with_notes(&input, id, ledger, inbox);
    let mut out = render(kind, event, &o.decision);
    harness::retarget(kind, &mut out, &input.raw);
    out.stderr = o.notes.iter().map(|n| format!("{n}\n")).collect();
    out
}

/// Install hook wiring for `kind` into the project at `root`, pointing at the
/// `jonggrang` binary `bin`. Dispatches to [`harness`].
///
/// - claude: merges `<root>/.claude/settings.json` (hooks +
///   `enabledMcpjsonServers`) and `<root>/.mcp.json`. Idempotent.
/// - pi: writes `<root>/.pi/extensions/jonggrang.ts`.
pub fn install(kind: &str, root: &Path, bin: &Path) -> Result<Vec<std::path::PathBuf>> {
    harness::install(kind, root, bin)
}

/// A ledger that fails every call. For sessions without a `.jonggrang/`
/// database: security policies still run, everything else fails open.
pub struct NoLedger {
    pub root: std::path::PathBuf,
}

/// An inbox that fails every call (see [`NoLedger`]).
pub struct NoInbox;

fn unavailable<T>() -> Result<T> {
    Err(Error::Other("no jonggrang ledger".into()))
}

impl Ledger for NoLedger {
    fn root(&self) -> &Path {
        &self.root
    }
    fn add_task(&self, _: NewTask) -> Result<Task> {
        unavailable()
    }
    fn get_task(&self, _: &str) -> Result<Task> {
        unavailable()
    }
    fn list_tasks(&self, _: Option<TaskStatus>) -> Result<Vec<Task>> {
        unavailable()
    }
    fn ready_tasks(&self) -> Result<Vec<Task>> {
        unavailable()
    }
    fn current_task(&self, _: &str) -> Result<Option<Task>> {
        unavailable()
    }
    fn next_task(&self, _: &str) -> Result<Option<Task>> {
        unavailable()
    }
    fn mark_running(&self, _: &str) -> Result<Task> {
        unavailable()
    }
    fn set_status(&self, _: &str, _: TaskStatus, _: Option<&str>) -> Result<Task> {
        unavailable()
    }
    fn finish(&self, _: &str, _: &str) -> Result<(Task, GateResult)> {
        unavailable()
    }
    fn retry(&self, _: &str) -> Result<Task> {
        unavailable()
    }
    fn leases(&self) -> Result<Vec<Lease>> {
        unavailable()
    }
    fn check_path(&self, _: Option<&str>, _: &str) -> Result<LeaseCheck> {
        unavailable()
    }
    fn extend_lease(&self, _: &str, _: &str) -> Result<Lease> {
        unavailable()
    }
    fn record_base(&self, _: &str, _: &str, _: Option<String>) -> Result<()> {
        unavailable()
    }
    fn touched(&self, _: &str) -> Result<Vec<Touched>> {
        unavailable()
    }
    fn register_agent(&self, _: AgentInfo) -> Result<()> {
        unavailable()
    }
    fn get_agent(&self, _: &str) -> Result<AgentInfo> {
        unavailable()
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        unavailable()
    }
    fn heartbeat(&self, _: &str, _: Option<&str>, _: Option<f32>) -> Result<()> {
        unavailable()
    }
    fn emit(&self, _: &str, _: Option<&str>, _: Option<&str>, _: serde_json::Value) -> Result<i64> {
        unavailable()
    }
    fn events_since(&self, _: i64) -> Result<Vec<Event>> {
        unavailable()
    }
}

impl Inbox for NoInbox {
    fn send(&self, _: &str, _: &str, _: &str) -> Result<Message> {
        unavailable()
    }
    fn unread(&self, _: &str) -> Result<Vec<Message>> {
        unavailable()
    }
    fn ack(&self, _: &[i64]) -> Result<()> {
        unavailable()
    }
    fn history(&self, _: &str, _: usize) -> Result<Vec<Message>> {
        unavailable()
    }
}
