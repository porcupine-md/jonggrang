//! Policies. Order matters: the first Block wins and later policies do not run.

use crate::security;
use jg_proto::*;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// Project memory directory (root-relative); see jg_core::memory.
const MEMORY_DIR: &str = ".jonggrang/memory";
/// Size of the memory block in the session-start context.
const MEMORY_CONTEXT_CHARS: usize = 1500;

/// Inbox batch limits for inbox-inject and stop-gate.
pub const BATCH_MAX_MSGS: usize = 20;
pub const BATCH_MAX_CHARS: usize = 16_000;

/// A decision plus diagnostic notes (internal errors that failed open). The
/// CLI prints notes on stderr.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub decision: HookDecision,
    /// Name of the policy that blocked, if any.
    pub policy: Option<&'static str>,
    pub notes: Vec<String>,
}

type Block = Option<(&'static str, String)>;

struct St<'a> {
    input: &'a HookInput,
    id: &'a Identity,
    ledger: &'a dyn Ledger,
    inbox: &'a dyn Inbox,
    notes: Vec<String>,
    contexts: Vec<String>,
}

impl St<'_> {
    fn note(&mut self, policy: &str, e: impl std::fmt::Display) {
        self.notes
            .push(format!("jonggrang hook: {policy} skipped (fail open): {e}"));
    }
    /// Directory relative tool paths resolve against.
    fn base(&self) -> PathBuf {
        self.input
            .cwd
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.id.root.clone())
    }
    /// The current display name of agent `id` (for messages).
    fn name(&self, id: &str) -> String {
        self.ledger
            .get_agent(id)
            .map(|a| a.name)
            .unwrap_or_else(|_| id.to_string())
    }
    fn tool(&self) -> Option<&Tool> {
        self.input.tool.as_ref()
    }
    fn is_edit(&self) -> bool {
        matches!(self.tool(), Some(Tool::Edit | Tool::Write))
    }
    /// Files this call writes, checked before it runs: every path of a
    /// multi-file edit (`file_paths`, any tool), else an edit's `file_path`.
    fn targets(&self) -> Vec<String> {
        if !self.input.file_paths.is_empty() {
            self.input.file_paths.clone()
        } else if self.is_edit() {
            self.input.file_path.iter().cloned().collect()
        } else {
            Vec::new()
        }
    }
    /// The agent's tools, from its harness spec.
    fn tools(&self) -> crate::harness::Tools {
        crate::harness::tools_of(&self.input.kind)
    }
    /// Appended when an edit is blocked by another task's lease. Harnesses
    /// with `lease_request` (MCP ones) also get that suggestion.
    fn wait_hint(&self, task: &str, path: &str) -> String {
        let tools = self.tools();
        let t = tools.hint_name("task_wait");
        let ask = if !tools.has_lease_request() {
            String::new()
        } else {
            let lr = tools.hint_name("lease_request");
            format!(
                " If {task} may not need it, call {lr} {{path: \"{path}\", reason: \"…\"}} to ask its holder to release it (you get a link message when they do)."
            )
        };
        format!(
            " If you need {task}'s work first, call {t} {{on: \"{task}\"}} (or {t} {{path: \"{path}\"}}) and stop; you'll be woken when it's done.{ask}"
        )
    }
}

/// Run every policy for the event. See [`Outcome`].
pub fn decide_with_notes(
    input: &HookInput,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
) -> Outcome {
    // JG_AGENT may be an id (agents started by `jonggrang up`), or a name or
    // alias (older sessions): policies work with the id.
    let mut canon = id.clone();
    if let Some(a) = &id.agent {
        canon.agent = Some(canon_agent(ledger, a));
    }
    let id = &canon;
    let mut st = St {
        input,
        id,
        ledger,
        inbox,
        notes: Vec::new(),
        contexts: Vec::new(),
    };
    let blocked = match input.event {
        HookEvent::PreTool => pre_tool(&mut st),
        HookEvent::PostTool => post_tool(&mut st),
        HookEvent::PromptSubmit => prompt_submit(&mut st),
        HookEvent::Stop => stop(&mut st),
        HookEvent::SessionStart => session_start(&mut st),
    };
    match blocked {
        Some((policy, reason)) => {
            emit_blocked(&mut st, policy, &reason);
            Outcome {
                decision: HookDecision::Block { reason },
                policy: Some(policy),
                notes: st.notes,
            }
        }
        None => {
            let ctx: Vec<String> = st
                .contexts
                .into_iter()
                .filter(|c| !c.trim().is_empty())
                .collect();
            Outcome {
                decision: HookDecision::Allow {
                    context: (!ctx.is_empty()).then(|| ctx.join("\n\n")),
                },
                policy: None,
                notes: st.notes,
            }
        }
    }
}

fn emit_blocked(st: &mut St, policy: &str, reason: &str) {
    let agent = st.id.agent.as_deref();
    let task = agent.and_then(|a| st.ledger.current_task(a).ok().flatten());
    let data = serde_json::json!({
        "policy": policy,
        "reason": reason,
        "event": st.input.event,
        "kind": st.input.kind,
        "tool": st.input.tool,
        "path": st.input.file_path,
        "paths": st.input.file_paths,
    });
    if let Err(e) = st.ledger.emit(
        "hook.blocked",
        task.as_ref().map(|t| t.id.as_str()),
        agent,
        data,
    ) {
        st.note("hook.blocked event", e);
    }
}

// ───────────────────────────── pre_tool ─────────────────────────────

fn pre_tool(st: &mut St) -> Block {
    let base = st.base();
    // Managed agents get the strict `.env` rule (never readable).
    let managed = st.id.agent.is_some();
    // 1. block-sensitive-files
    if matches!(
        st.tool(),
        Some(Tool::Read | Tool::Edit | Tool::Write | Tool::Grep | Tool::Glob)
    ) {
        if let Some(r) = security::check_sensitive_file_for(
            st.input.file_path.as_deref(),
            st.input.pattern.as_deref(),
            &base,
            managed,
        ) {
            return Some(("block-sensitive-files", r));
        }
    }
    // 1b. A managed Grep over a directory that holds secret files.
    if managed && st.tool() == Some(&Tool::Grep) {
        if let Some(r) = security::check_search_tool(
            st.input.file_path.as_deref(),
            st.input.pattern.as_deref(),
            &base,
        ) {
            return Some(("block-sensitive-files", r));
        }
    }
    for path in &st.input.file_paths {
        if let Some(r) = security::check_sensitive_file_for(Some(path), None, &base, managed) {
            return Some(("block-sensitive-files", r));
        }
    }
    // 1c. Credential stores in the jonggrang config dir, every session: the
    // repository bot's (docs/bot.md) and the local MCP registry
    // (docs/local-mcp.md). See `crate::protected`.
    if matches!(
        st.tool(),
        Some(Tool::Read | Tool::Edit | Tool::Write | Tool::Grep | Tool::Glob)
    ) {
        let search = matches!(st.tool(), Some(Tool::Grep | Tool::Glob));
        if let Some(r) = crate::protected::check_path(
            st.input.file_path.as_deref(),
            st.input.pattern.as_deref(),
            &base,
            search,
        ) {
            return Some(("block-sensitive-files", r));
        }
    }
    for path in &st.input.file_paths {
        if let Some(r) = crate::protected::check_path(Some(path), None, &base, false) {
            return Some(("block-sensitive-files", r));
        }
    }
    let command = if st.tool() == Some(&Tool::Bash) {
        st.input.command.clone()
    } else {
        None
    };
    if let Some(cmd) = &command {
        // 2. block-secret-commands
        if let Some(r) = security::check_secret_command(cmd) {
            return Some(("block-secret-commands", r));
        }
        if let Some(r) = crate::protected::check_command(cmd, &base) {
            return Some(("block-secret-commands", r));
        }
        // 2b. block-secret-commands: reading a sensitive file through Bash
        if let Some(r) = security::check_secret_file_read_for(cmd, &base, managed) {
            return Some(("block-secret-commands", r));
        }
        // 3. commit-convention
        if let Some(r) = security::check_commit_convention(cmd, &base) {
            return Some(("commit-convention", r));
        }
    }

    // 3b. local-mcp: forwarded local MCP servers (docs/local-mcp.md).
    if let Some(b) = local_mcp(st) {
        return Some(b);
    }

    let Some(agent) = st.id.agent.clone() else {
        return None; // unmanaged: security only
    };

    // report-state: cheap heartbeat (no transcript parse; Pi sends its use).
    let pi_used = st
        .input
        .raw
        .get("context_used")
        .and_then(|v| v.as_f64())
        .map(|v| v as f32);
    if let Err(e) = st.ledger.heartbeat(&agent, Some("working"), pi_used) {
        st.note("report-state", e);
    }

    // 4. no worktrees
    if let Some(cmd) = &command {
        if security::split_segments(cmd)
            .iter()
            .any(|s| WORKTREE_ADD.is_match(s))
        {
            return Some((
                "no-worktree",
                "BLOCKED: `git worktree add` is not used here — jonggrang uses file leases, not worktrees. Edit files in this checkout; your task's leases protect them.".into(),
            ));
        }
        // 4a. candi-scope: candi only through the space-checked tools.
        if security::split_segments(cmd)
            .iter()
            .any(|s| RAW_CANDI.is_match(s))
        {
            return Some((
                "candi-scope",
                "CANDI SCOPE: raw `jonggrang runtime` / `candi` pane, agent, tab and workspace commands (and the e2e helpers `jonggrang e2e api|screen`) are not for agents: they skip the team-space checks and can reach another project's panes. Use the pane tools (pane_list, pane_read, pane_wait_output; send/keys to your own pane; the lead also pane_run, pane_send/pane_keys anywhere, agent_prompt, pane_split/close/move/focus, tab_create/close/rename) or `jonggrang pane …`.".into(),
            ));
        }
        // 4c. identity-guard: no clearing or overriding JG_AGENT & co.
        // before running jonggrang (it would grant the human's rights).
        if let Some(r) = security::check_identity_override(cmd) {
            return Some(("identity-guard", r));
        }
        // `--agent <other>` on a jonggrang command poses as another agent
        // (compared by ledger id, so the own name or alias passes).
        for other in security::jonggrang_agent_flags(cmd) {
            if canon_agent(st.ledger, &other) != agent {
                return Some((
                    "identity-guard",
                    security::agent_flag_denial(&other, &agent),
                ));
            }
        }
    }

    let role = st.id.role.unwrap_or(Role::Worker);
    let targets = st.targets();

    // 4d. security-review: a reviewer holding a security review works
    // read-only (the skill's rule for its reviewer): reads, its reply
    // files, and a few read-only shell commands.
    if role == Role::Reviewer {
        if let Some(task) = security_claim(st, &agent) {
            return security_review_guard(st, &task, &targets, command.as_deref(), &base);
        }
    }

    // 4b. memory-guard: project memory changes only through the tools
    // (task_done learnings / mem_add), which validate, never overwrite and
    // commit the nodes with the task.
    for path in &targets {
        let in_mem = |r: Option<String>| {
            r.is_some_and(|r| r == MEMORY_DIR || r.starts_with(&format!("{MEMORY_DIR}/")))
        };
        if in_mem(rel_to_root(path, &base, &st.id.root))
            || in_mem(real_rel(path, &base, &st.id.root))
        {
            return Some((
                "memory-guard",
                format!(
                    "MEMORY GUARD: '{path}' is project memory; do not edit it directly. Record learnings with `task_done` (its `learnings` argument) or `mem_add`; to change a node, add a new one that `supersedes` it."
                ),
            ));
        }
    }

    // 5. agent-first: the lead plans and delegates; it edits only .jonggrang/.
    if role == Role::Lead {
        for path in &targets {
            // Both the given path and where a write really lands (symlinks).
            let in_jg = |r: Option<String>| {
                r.is_some_and(|r| r == ".jonggrang" || r.starts_with(".jonggrang/"))
            };
            let inside = in_jg(rel_to_root(path, &base, &st.id.root))
                && in_jg(real_rel(path, &base, &st.id.root));
            if !inside {
                return Some((
                    "agent-first",
                    format!(
                        "AGENT-FIRST: the lead may not edit '{path}'. Only files under .jonggrang/ are editable by the lead. Add or update a task (`jonggrang task add`) and let a worker do the edit."
                    ),
                ));
            }
        }
    }

    // 7 + 8. lease-guard and change-capture (workers and reviewers). A
    // shell command that applies a patch (Codex) also gets the bash guard.
    if role != Role::Lead && !targets.is_empty() {
        let b = lease_guard(st, &agent, &targets, &base);
        if b.is_some() || command.is_none() {
            return b;
        }
    }

    // 9. bash-guard (pre half): a managed agent may not change project
    // memory from the shell (redirect, tee, cp, mv, sed -i, rm, …). Reads
    // stay allowed. Then snapshot `git status` so post_tool can see what
    // the command actually changed.
    if let Some(cmd) = &command {
        let root = st.ledger.root().to_path_buf();
        if let Some(path) = crate::bashwatch::memory_write(cmd, &base, &root) {
            return Some(("bash-guard", memory_bash_reason(&path)));
        }
        if let Err(e) = crate::bashwatch::save_pre(&root, &agent, &bash_key(st.input)) {
            st.note("bash-guard snapshot", e);
        }
    }
    None
}

/// The local MCP guard ([`crate::localmcp`]): a `mcp__local-<name>__<tool>`
/// call must be registered for the session and allowed by the name's
/// allowlist (confirmation happens on the user's machine). Every
/// allowed call is recorded as a `localmcp.call` event.
fn local_mcp(st: &mut St) -> Option<(&'static str, String)> {
    use crate::localmcp as lm;
    let name = match st.tool() {
        Some(Tool::Other(n)) => n.clone(),
        _ => return None,
    };
    lm::parse_tool(&name)?;
    let root = st.id.root.clone();
    let session = lm::session_of(&root);
    let reg = lm::runtime_dir().and_then(|b| lm::load(&b, &session));
    let raw = &st.input.raw;
    let args = raw
        .get("tool_input")
        .or_else(|| raw.get("arguments"))
        .or_else(|| raw.get("input")) // opencode
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let agent = st.id.agent.clone();
    let task = agent
        .as_deref()
        .and_then(|a| st.ledger.current_task(a).ok().flatten())
        .map(|t| t.id);
    // Confirmation is the user's machine's job (the local bridge holds
    // the call), so a call is never asked twice.
    let verdict = lm::check(&name, &args, reg.as_ref(), &lm::Call { session: &session });
    match verdict {
        lm::Verdict::NotLocal => None,
        lm::Verdict::Deny(r) => Some(("local-mcp", r)),
        lm::Verdict::Allow { server, tool, args } => {
            let data = lm::event_data(&server, &tool, &args);
            if let Err(e) = st
                .ledger
                .emit(lm::CALL_EVENT, task.as_deref(), agent.as_deref(), data)
            {
                st.note("local-mcp event", e);
            }
            None
        }
    }
}

/// The task whose security lane `agent` has claimed and not yet approved.
fn security_claim(st: &mut St, agent: &str) -> Option<String> {
    match st.ledger.review_claims() {
        Ok(cs) => cs
            .into_iter()
            .find(|c| c.reviewer == agent && c.lane == crate::review_guard::SECURITY_LANE)
            .map(|c| c.task_id),
        Err(e) => {
            st.note("security-review", e);
            None
        }
    }
}

/// The read-only policy of a security review of `task` (see
/// `crate::review_guard`). Edits only to its reply files (which skip the
/// lease guard: a reviewer holds no task); Bash only the allowlist.
fn security_review_guard(
    st: &mut St,
    task: &str,
    targets: &[String],
    command: Option<&str>,
    base: &Path,
) -> Block {
    let why = |what: String| {
        format!(
            "SECURITY REVIEW: you hold the security review of {task}, which is read-only: {what}. \
             Read and search with your tools, write your JSON reply to {}, then run \
             `jonggrang security gate {task}`.",
            crate::review_guard::reply_file(task)
        )
    };
    for path in targets {
        let ok = |r: Option<String>| r.is_some_and(|r| crate::review_guard::may_write(task, &r));
        if !(ok(rel_to_root(path, base, &st.id.root)) && ok(real_rel(path, base, &st.id.root))) {
            return Some(("security-review", why(format!("you may not edit '{path}'"))));
        }
    }
    if let Some(cmd) = command {
        if let Err(e) = crate::review_guard::check_bash(cmd) {
            return Some((
                "security-review",
                why(format!("`{cmd}` is not allowed ({e})")),
            ));
        }
    }
    if st.is_edit() && targets.is_empty() {
        return Some(("security-review", why("this edit names no file".into())));
    }
    None
}

/// Task id from `extend_lease`'s overlap error: `` `g` overlaps `o` leased by task t9 (holder) ``.
fn overlap_task(msg: &str) -> Option<&str> {
    const KEY: &str = "leased by task ";
    let rest = msg.split(KEY).nth(1)?.trim_start();
    let id = rest
        .split(|c: char| c.is_whitespace() || c == '(' || c == '`' || c == ',')
        .next()?;
    (!id.is_empty()).then_some(id)
}

/// The memory changes a Bash command is blamed for. Another agent's
/// `task_done` / `mem_add` may write nodes while a command runs (e.g. a
/// lead's `sleep 90; jonggrang task list`): a node file that appeared
/// (not modified, not removed) and whose id jonggrang's memory writer
/// announced in a `memory.added` event is jonggrang's, as are the
/// directories that then changed. A command with a write-shaped token
/// aimed at memory is blamed for everything.
fn memory_blame(
    st: &mut St,
    command: &str,
    root: &Path,
    hits: Vec<(String, crate::bashwatch::Change)>,
) -> Vec<String> {
    use crate::bashwatch::Change;
    if hits.is_empty() {
        return vec![];
    }
    let all = || hits.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>();
    if crate::bashwatch::memory_write(command, &st.base(), root).is_some() {
        return all();
    }
    let candidate = |(p, how): &(String, Change)| {
        *how == Change::Added && crate::bashwatch::memory_node_id(p).is_some()
    };
    if !hits.iter().any(candidate) {
        return all();
    }
    let written: std::collections::HashSet<String> = match st.ledger.events_since(0) {
        Ok(evs) => evs
            .into_iter()
            .filter(|e| e.kind == "memory.added")
            .flat_map(|e| {
                e.data["ids"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
            .collect(),
        Err(e) => {
            st.note("memory-guard events", e);
            return all();
        }
    };
    let is_jonggrangs = |h: &(String, Change)| {
        candidate(h)
            && crate::bashwatch::memory_node_id(&h.0).is_some_and(|id| written.contains(id))
    };
    let legit: Vec<&String> = hits
        .iter()
        .filter(|h| is_jonggrangs(h))
        .map(|(p, _)| p)
        .collect();
    hits.iter()
        .filter(|h| {
            if is_jonggrangs(h) {
                return false;
            }
            // A directory still there whose change is a jonggrang node
            // appearing inside it (its mtime moved).
            let dir = &h.0;
            let is_dir = h.1 != Change::Removed && root.join(dir).is_dir();
            !(is_dir
                && legit
                    .iter()
                    .any(|p| p.starts_with(&format!("{}/", dir.trim_end_matches('/')))))
        })
        .map(|(p, _)| p.clone())
        .collect()
}

fn memory_bash_reason(path: &str) -> String {
    format!(
        "MEMORY GUARD: '{path}' is project memory; do not change it from Bash (redirect, tee, cp, mv, sed -i, rm, or any other write). Record learnings with `task_done` (its `learnings` argument) or `mem_add`; to change a node, add a new one that `supersedes` it. Reading memory is fine."
    )
}

/// Key pairing a Bash pre_tool snapshot with its post_tool: Claude
/// `tool_use_id`, Pi `tool_call_id`, else "last".
fn bash_key(input: &HookInput) -> String {
    ["tool_use_id", "tool_call_id"]
        .iter()
        .find_map(|k| input.raw.get(*k).and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .unwrap_or("last")
        .to_string()
}

/// Raw candi control (`jonggrang runtime|candi … pane|agent|tab|workspace|
/// api …`, or a `candi` binary): it skips the team-space checks the
/// `pane_*` tools make, so it could reach another project's panes.
static RAW_CANDI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"^(?:\w+=\S*\s+)*(?:\S*/)?(?:(?:jonggrang\s+(?:runtime|candi)|candi)\b.*\s(?:pane|agent|tab|workspace|api)\b|jonggrang\s+e2e\s+(?:api|screen)\b)",
    )
    .expect("static regex")
});

static WORKTREE_ADD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^git\b.*\bworktree\s+add\b").expect("static regex")
});

/// One edit target: the path as given, and the file a write really lands in
/// (a symlink in one lease may point into another): both must be allowed.
struct Target<'a> {
    path: &'a str,
    given: Option<String>,
    real: Option<String>,
}

impl Target<'_> {
    fn cands(&self) -> Vec<&String> {
        let mut c: Vec<&String> = self.given.iter().collect();
        if let Some(r) = &self.real {
            if Some(r) != self.given.as_ref() {
                c.push(r);
            }
        }
        c
    }
    /// Where the write lands: the resolved target when inside the project.
    fn lands(&self) -> Option<&String> {
        self.real.as_ref().or(self.given.as_ref())
    }
}

/// Every path is checked before anything changes: one path in another
/// task's lease denies the whole call, and no lease is extended for it.
fn lease_guard(st: &mut St, agent: &str, paths: &[String], base: &Path) -> Block {
    let root = st.ledger.root().to_path_buf();
    // Paths outside the project have no leases.
    let targets: Vec<Target> = paths
        .iter()
        .map(|p| Target {
            path: p,
            given: rel_to_root(p, base, &root).filter(|r| !r.is_empty()),
            real: real_rel(p, base, &root).filter(|r| !r.is_empty()),
        })
        .filter(|t| !t.cands().is_empty())
        .collect();
    let first = targets.first()?;
    let shown = first.cands()[0].clone();
    let task = match st.ledger.current_task(agent) {
        Ok(Some(t)) => t,
        Ok(None) => {
            return Some((
                "lease-guard",
                format!(
                    "LEASE GUARD: you have no current task, so you may not edit '{shown}'. Claim one first with the `task_next` tool (or `jonggrang task next`), then edit within its leased paths."
                ),
            ))
        }
        Err(e) => {
            st.note("lease-guard", e);
            return None;
        }
    };
    let several = if targets.len() > 1 {
        " This call edits several files and none of them is changed."
    } else {
        ""
    };
    let mut free: Vec<String> = Vec::new();
    for t in &targets {
        for rel in t.cands() {
            let via = if Some(rel) != t.given.as_ref() {
                format!(" (the target of symlink '{}')", t.path)
            } else {
                String::new()
            };
            match st.ledger.check_path(Some(&task.id), rel) {
                Ok(LeaseCheck::Own) => {}
                Ok(LeaseCheck::Other(l)) => {
                    let hint = st.wait_hint(&l.task_id, rel);
                    return Some((
                        "lease-guard",
                        format!(
                            "LEASE GUARD: '{rel}'{via} is leased by task {} (held by {}). Do not edit it.{several} Send {} a message with `link_send` to coordinate (ask them to make the change or release the file), or pick another approach that stays within your task {}'s paths.{hint}",
                            l.task_id, st.name(&l.holder), st.name(&l.holder), task.id
                        ),
                    ));
                }
                Ok(LeaseCheck::Free) => free.push(rel.clone()),
                Err(e) => st.note("lease-guard", e),
            }
        }
    }
    for t in &targets {
        let Some(rel) = t.lands().cloned() else {
            continue;
        };
        if free.contains(&rel) {
            match st.ledger.extend_lease(&task.id, &glob_escape(&rel)) {
                Ok(_) => {}
                Err(Error::Conflict(m)) => {
                    let hint = overlap_task(&m)
                        .map(|id| st.wait_hint(id, &rel))
                        .unwrap_or_default();
                    return Some((
                        "lease-guard",
                        format!(
                            "LEASE GUARD: could not extend task {}'s lease to '{rel}': {m}. Coordinate with the holder via `link_send`, or pick another approach.{hint}",
                            task.id
                        ),
                    ));
                }
                Err(e) => st.note("lease-guard extend", e),
            }
        }

        // 8. change-capture: remember the pre-edit content once per task+path.
        let abs = root.join(&rel);
        let base_content = match std::fs::read(&abs) {
            Ok(b) => Some(Some(String::from_utf8_lossy(&b).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(None),
            Err(e) => {
                st.note("change-capture", e);
                None
            }
        };
        if let Some(content) = base_content {
            if let Err(e) = st.ledger.record_base(&task.id, &rel, content) {
                st.note("change-capture", e);
            }
        }
    }
    // touch log: the Bash guard of an agent whose command runs meanwhile
    // must not be blamed for this edit.
    let landed: Vec<String> = targets.iter().filter_map(|t| t.lands().cloned()).collect();
    if let Err(e) = crate::bashwatch::record_touch(&root, agent, &landed) {
        st.note("touch-log", e);
    }
    if task.status != TaskStatus::Running {
        if let Err(e) = st.ledger.mark_running(&task.id) {
            st.note("change-capture mark_running", e);
        }
    }
    None
}

/// Follow symlinks (chains and dangling ones too) to where a write to `path`
/// lands; directories are canonicalized, a missing final file is kept.
fn real_target(path: &str, base: &Path) -> PathBuf {
    let p = Path::new(path);
    let mut cur = canon_dir_part(&if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    });
    for _ in 0..40 {
        let is_link = std::fs::symlink_metadata(&cur)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            break;
        }
        let Ok(t) = std::fs::read_link(&cur) else {
            break;
        };
        let next = if t.is_absolute() {
            t
        } else {
            cur.parent().map(|d| d.join(&t)).unwrap_or(t)
        };
        cur = canon_dir_part(&next);
    }
    cur
}

/// Root-relative path of the file a write to `path` really lands in. None
/// when that is outside root.
pub fn real_rel(path: &str, base: &Path, root: &Path) -> Option<String> {
    let real = real_target(path, base);
    rel_to_root(&real.to_string_lossy(), base, root)
}

/// Escape glob metacharacters so the lease covers exactly this path.
pub fn glob_escape(p: &str) -> String {
    let mut out = String::with_capacity(p.len());
    for c in p.chars() {
        match c {
            '*' | '?' | '[' | ']' | '{' | '}' => {
                out.push('[');
                out.push(c);
                out.push(']');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Lexically clean `.`/`..` components.
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Canonicalize the longest existing ancestor (not the final component, so a
/// symlink inside the project keeps its own path), then re-append the rest.
fn canon_dir_part(p: &Path) -> PathBuf {
    let p = clean(p);
    let (mut head, mut tail) = match (p.parent(), p.file_name()) {
        (Some(parent), Some(name)) => (parent.to_path_buf(), vec![name.to_os_string()]),
        _ => return p,
    };
    loop {
        if let Ok(c) = std::fs::canonicalize(&head) {
            let mut out = c;
            for t in tail.iter().rev() {
                out.push(t);
            }
            return out;
        }
        match (head.parent(), head.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                head = parent.to_path_buf();
            }
            _ => return p,
        }
    }
}

/// `path` (absolute, or relative to `base`) relative to `root`, with `/`
/// separators. None when outside root.
pub fn rel_to_root(path: &str, base: &Path, root: &Path) -> Option<String> {
    let p = Path::new(path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    let root_c = std::fs::canonicalize(root).unwrap_or_else(|_| clean(root));
    let abs_c = canon_dir_part(&abs);
    let rel = abs_c
        .strip_prefix(&root_c)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            clean(&abs)
                .strip_prefix(clean(root))
                .ok()
                .map(Path::to_path_buf)
        })?;
    Some(
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

// ───────────────────────────── post_tool / prompt ─────────────────────────────

fn take_batch(msgs: Vec<Message>) -> Vec<Message> {
    let mut out = Vec::new();
    let mut chars = 0;
    for m in msgs {
        let n = m.body.chars().count();
        if out.len() >= BATCH_MAX_MSGS || (!out.is_empty() && chars + n > BATCH_MAX_CHARS) {
            break;
        }
        chars += n;
        out.push(m);
    }
    out
}

/// Take, ack and format the next unread batch for `agent`.
fn pull_batch(st: &mut St, agent: &str, policy: &str) -> Option<String> {
    let unread = match st.inbox.unread(agent) {
        Ok(u) => u,
        Err(e) => {
            st.note(policy, e);
            return None;
        }
    };
    if unread.is_empty() {
        return None;
    }
    let batch = take_batch(unread);
    let ids: Vec<i64> = batch.iter().map(|m| m.id).collect();
    if let Err(e) = st.inbox.ack(&ids) {
        st.note(policy, e);
    }
    Some(format_batch(&batch))
}

/// `agent`'s context use from this payload ([`crate::identity::context_report`]),
/// keyed by its id so the budget is its own model's.
fn agent_context_used(st: &St, agent: &str) -> Option<f32> {
    let id = st.ledger.resolve_agent(agent).ok().flatten();
    let id = id.as_deref().unwrap_or(agent);
    let model = st.ledger.agent_model_id(id).ok().flatten();
    crate::identity::context_report(st.input, &st.id.root, Some(id), model.as_deref())
}

fn heartbeat(st: &mut St, agent: &str, status: &str) {
    let used = agent_context_used(st, agent);
    if let Err(e) = st.ledger.heartbeat(agent, Some(status), used) {
        st.note("report-state", e);
    }
    if let Err(e) = record_usage(st, agent) {
        st.note("usage", e);
    }
    if let Err(e) = record_session(st, agent) {
        st.note("session", e);
    }
}

/// Record the harness session this payload names as `agent`'s own, so a
/// restart can resume exactly it (see `crate::resume`).
fn record_session(st: &St, agent: &str) -> Result<()> {
    let Some(s) = crate::resume::session_ref(&st.input.kind, st.input, &st.id.root) else {
        return Ok(());
    };
    let id = st
        .ledger
        .resolve_agent(agent)?
        .unwrap_or_else(|| agent.to_string());
    st.ledger.record_agent_session(&id, &s)
}

/// Add the tokens and cost appended to the harness's session file since the
/// last call to `agent`'s current task (see `crate::usage`).
fn record_usage(st: &St, agent: &str) -> Result<()> {
    let Some(src) = crate::usage::source(&st.input.raw).map(str::to_string) else {
        return Ok(());
    };
    let id = st
        .ledger
        .resolve_agent(agent)?
        .unwrap_or_else(|| agent.to_string());
    let stored = st.ledger.usage_cursor(&id, &src)?;
    let cur = crate::usage::Cursor::parse(stored.as_deref());
    let Some((delta, next)) = crate::usage::read_new(Path::new(&src), &cur) else {
        return Ok(());
    };
    if next == cur {
        return Ok(());
    }
    let task = st.ledger.current_task(&id)?.map(|t| t.id);
    st.ledger
        .record_usage(
            &id,
            task.as_deref(),
            &src,
            stored.as_deref(),
            &next.to_json(),
            &delta,
        )
        // `false`: a parallel hook recorded these lines first.
        .map(|_| ())
}

fn post_tool(st: &mut St) -> Block {
    if let Some(out) = st.input.output.as_deref() {
        if let Some(w) = security::sanitize_output(out) {
            st.contexts.push(w);
        }
    }
    if let Some(agent) = st.id.agent.clone() {
        if let Some((tool, sig)) = failed_call(st.input) {
            // The board's watchdog counts repeats of the same failing call.
            if let Err(e) = st.ledger.emit(
                "tool.failed",
                None,
                Some(&agent),
                serde_json::json!({"tool": tool, "sig": sig}),
            ) {
                st.note("tool-failed", e);
            }
        }
        if st.tool() == Some(&Tool::Bash) {
            if let Some(b) = bash_guard(st, &agent) {
                heartbeat(st, &agent, "working");
                return Some(b);
            }
        }
        large_read_hint(st, &agent);
        if let Some(b) = pull_batch(st, &agent, "inbox-inject") {
            st.contexts.push(b);
        }
        heartbeat(st, &agent, "working");
    }
    None
}

/// large-read-hint: a whole read of a large file gets a context hint (never a
/// block), at most once per file per task. See crate::largeread.
fn large_read_hint(st: &mut St, agent: &str) {
    if !matches!(st.tool(), Some(Tool::Read) | Some(Tool::Bash)) || failed_call(st.input).is_some()
    {
        return;
    }
    let task = match st.ledger.current_task(agent) {
        Ok(t) => t.map(|t| t.id),
        Err(e) => {
            st.note("large-read-hint", e);
            return;
        }
    };
    let base = st.base();
    let root = st.id.root.clone();
    if let Some(h) = crate::largeread::hint(st.input, &base, &root, agent, task.as_deref()) {
        st.contexts.push(h);
    }
}

/// A post_tool payload for a failed call: (tool name, a short signature of
/// the call: tool plus its command, path or pattern). Claude and its kin
/// send `PostToolUseFailure`; others put a non-empty `error` in the payload.
pub fn failed_call(input: &HookInput) -> Option<(String, String)> {
    let raw = &input.raw;
    let named = raw.get("hook_event_name").and_then(|v| v.as_str()) == Some("PostToolUseFailure");
    let error = raw
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !named && !error {
        return None;
    }
    let tool = raw
        .get("tool_name")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| input.tool.as_ref().map(|t| format!("{t:?}")))
        .unwrap_or_else(|| "tool".into());
    let arg = input
        .command
        .as_deref()
        .or(input.file_path.as_deref())
        .or(input.pattern.as_deref())
        .unwrap_or("");
    let arg: String = arg.split_whitespace().collect::<Vec<_>>().join(" ");
    let arg: String = arg.chars().take(160).collect();
    let sig = if arg.is_empty() {
        tool.clone()
    } else {
        format!("{tool}: {arg}")
    };
    Some((tool, sig))
}

/// bash-guard (post half): which git-visible paths changed while the Bash
/// command ran (vs the pre_tool snapshot)? Own/free paths are captured like an
/// Edit (base = `HEAD` content, or absent; free paths are added to the lease).
/// A changed path in another task's lease that the command names is a
/// violation: block (the agent must restore it) and emit `lease.violation`.
/// Changes the command does not name are most likely the holder's own
/// concurrent edits: only `lease.suspect` is emitted.
/// A change under `.jonggrang/memory` is never captured: memory is written
/// only by `mem_add` / `task_done` learnings. It is blamed on the command
/// unless jonggrang wrote it meanwhile (see [`memory_blame`]).
fn bash_guard(st: &mut St, agent: &str) -> Block {
    let root = st.ledger.root().to_path_buf();
    let crate::bashwatch::Changes {
        pre_at,
        paths: changed,
    } = match crate::bashwatch::changes_since_pre(&root, agent, &bash_key(st.input)) {
        Ok(Some(c)) => c,
        Ok(None) => return None,
        Err(e) => {
            st.note("bash-guard", e);
            return None;
        }
    };
    if changed.is_empty() {
        return None;
    }
    let command = st.input.command.clone().unwrap_or_default();
    let task = match st.ledger.current_task(agent) {
        Ok(t) => t,
        Err(e) => {
            st.note("bash-guard", e);
            return None;
        }
    };
    let tid = task.as_ref().map(|t| t.id.clone());
    let base = st.base();
    // Computed once: does the command write local files at all?
    let mut remote_only: Option<bool> = None;
    let mut captured_paths: Vec<String> = Vec::new();
    let mut violations: Vec<(String, Lease)> = Vec::new();
    let mut untracked: Vec<String> = Vec::new();
    let mut memory_hits: Vec<(String, crate::bashwatch::Change)> = Vec::new();
    let mut captured = false;
    for (path, how) in changed {
        // Build output (bytecode, deps, dist dirs) appears as a side effect
        // of running tests or gates: never a task's change.
        if crate::bashwatch::is_build_artifact(&path) {
            continue;
        }
        if crate::bashwatch::is_memory_path(&path) {
            memory_hits.push((path, how));
            continue;
        }
        let named = crate::bashwatch::mentions(&command, &path);
        match st.ledger.check_path(tid.as_deref(), &path) {
            Ok(LeaseCheck::Other(l)) => {
                // An explicit local write (redirect, cp/mv/sed -i/…) into the
                // file is this command's, whoever else touched it.
                let writes = crate::bashwatch::writes_path(&command, &base, &root, &path);
                // The holder recorded changing it during the command: the
                // holder's concurrent edit. Not reported, not attributed.
                if !writes && crate::bashwatch::touched_since(&root, &l.holder, &path, pre_at) {
                    continue;
                }
                let local = !*remote_only
                    .get_or_insert_with(|| crate::bashwatch::no_local_writes(&command));
                let violation = writes || (named && local);
                let kind = if violation {
                    "lease.violation"
                } else {
                    "lease.suspect"
                };
                let mut data = serde_json::json!({
                    "path": path, "owner_task": l.task_id, "holder": l.holder,
                    "command": command, "via": "bash",
                });
                if !violation {
                    data["reason"] = serde_json::json!(if local {
                        "not named"
                    } else {
                        "concurrent change"
                    });
                }
                if let Err(e) = st.ledger.emit(kind, tid.as_deref(), Some(agent), data) {
                    st.note("bash-guard", e);
                }
                if violation {
                    violations.push((path, l));
                }
            }
            Ok(check) => {
                let Some(t) = &task else {
                    if named {
                        untracked.push(path);
                    }
                    continue;
                };
                if check == LeaseCheck::Free {
                    // An unleased file the command did not name is a side
                    // effect (e.g. a test writing a fixture): leave it alone
                    // rather than pulling it into this task's commit.
                    if !named {
                        continue;
                    }
                    match st.ledger.extend_lease(&t.id, &glob_escape(&path)) {
                        Ok(_) => {}
                        Err(e) => {
                            st.note("bash-guard extend", e);
                            continue;
                        }
                    }
                }
                let head = crate::bashwatch::head_content(&root, &path);
                if let Err(e) = st.ledger.record_base(&t.id, &path, head) {
                    st.note("bash-guard capture", e);
                }
                captured_paths.push(path);
                captured = true;
            }
            Err(e) => st.note("bash-guard", e),
        }
    }
    if let Err(e) = crate::bashwatch::record_touch(&root, agent, &captured_paths) {
        st.note("bash-guard touch", e);
    }
    if captured {
        if let Some(t) = task.as_ref().filter(|t| t.status != TaskStatus::Running) {
            if let Err(e) = st.ledger.mark_running(&t.id) {
                st.note("bash-guard mark_running", e);
            }
        }
    }
    let memory_hits = memory_blame(st, &command, &root, memory_hits);
    if !memory_hits.is_empty() {
        let list = memory_hits.join(", ");
        return Some((
            "bash-guard",
            format!(
                "MEMORY GUARD: your Bash command changed project memory ({list}). Undo exactly that change (do NOT `git checkout`/`git restore` — other agents share this checkout). Do not edit .jonggrang/memory directly. Record learnings with `task_done` (its `learnings` argument) or `mem_add`; to change a node, add a new one that `supersedes` it."
            ),
        ));
    }
    if !violations.is_empty() {
        let list: String = violations
            .iter()
            .map(|(p, l)| {
                format!(
                    "  ✗ {p}  (task {}, held by {})\n",
                    l.task_id,
                    st.name(&l.holder)
                )
            })
            .collect();
        let (p0, l0) = &violations[0];
        let hint = st.wait_hint(&l0.task_id, p0);
        return Some((
            "bash-guard",
            format!(
                "LEASE VIOLATION: your Bash command modified file(s) leased by other tasks:\n{list}\nRestore them now: undo exactly what your command changed (do NOT `git checkout`/`git restore` them — the holder may have uncommitted work there). Then coordinate with the holder via `link_send` instead of editing their files.{hint}"
            ),
        ));
    }
    if !untracked.is_empty() {
        st.contexts.push(format!(
            "[jonggrang] Your Bash command changed {} without a current task, so the change is not tracked or committed by jonggrang. Claim a task (`task_next`) before changing project files.",
            untracked.join(", ")
        ));
    }
    None
}

fn prompt_submit(st: &mut St) -> Block {
    if let Some(agent) = st.id.agent.clone() {
        if let Some(b) = pull_batch(st, &agent, "inbox-inject") {
            st.contexts.push(b);
        }
        heartbeat(st, &agent, "working");
    }
    None
}

// ───────────────────────────── stop ─────────────────────────────

fn stop(st: &mut St) -> Block {
    let agent = st.id.agent.clone()?;
    if let Some(b) = pull_batch(st, &agent, "stop-gate") {
        heartbeat(st, &agent, "working");
        return Some((
            "stop-gate",
            format!("You have unread messages. Read them and act on them before stopping.\n\n{b}"),
        ));
    }
    let stop_active = st
        .input
        .raw
        .get("stop_hook_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !stop_active {
        let task = match st.ledger.current_task(&agent) {
            Ok(t) => t,
            Err(e) => {
                st.note("stop-gate", e);
                None
            }
        };
        if let Some(t) = &task {
            // A waiting task may stop: the board wakes it when its wait ends.
            if t.status.is_active() && t.status != TaskStatus::Waiting {
                heartbeat(st, &agent, "working");
                return Some((
                    "stop-gate",
                    format!(
                        "STOP GATE: task {} (\"{}\") is not finished: call `task_done` to run the gate, or `task_block` with a reason.",
                        t.id, t.title
                    ),
                ));
            }
        }
        let stray = stray_markdown(st, task.as_ref());
        if !stray.is_empty() {
            heartbeat(st, &agent, "working");
            let list: String = stray.iter().map(|f| format!("  ✗ {f}\n")).collect();
            return Some((
                "stop-gate",
                format!(
                    "OUTPUT GATE: new untracked .md file(s) outside approved locations:\n{list}\nMove notes/reports under .jonggrang/ (or docs/ if they are real documentation), or delete them, before stopping."
                ),
            ));
        }
    }
    heartbeat(st, &agent, "idle");
    None
}

fn md_allowed(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or("");
    if matches!(
        first,
        ".jonggrang" | ".claude" | ".opencode" | ".pi" | "docs"
    ) {
        return true;
    }
    if path.split('/').any(|c| c == "docs") {
        return true;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(
        name,
        "AGENTS.md" | "CLAUDE.md" | "SKILL.md" | "CHANGELOG.md" | "CONTRIBUTING.md"
    ) || name.starts_with("README")
}

/// quality-gate/output-enforcement (from the JavaScript line): untracked `.md` files outside approved
/// places. Files another task leases, and files the current task planned
/// (its `paths` globs), are not this agent's stray output.
fn stray_markdown(st: &mut St, task: Option<&Task>) -> Vec<String> {
    let root = st.id.root.clone();
    let Ok(o) = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "--others", "--exclude-standard", "-z"])
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return vec![];
    };
    if !o.status.success() {
        return vec![];
    }
    let planned = task.and_then(|t| {
        let mut b = globset::GlobSetBuilder::new();
        for p in &t.paths {
            if let Ok(g) = globset::GlobBuilder::new(p).literal_separator(true).build() {
                b.add(g);
            }
        }
        b.build().ok()
    });
    let mut out = Vec::new();
    for f in String::from_utf8_lossy(&o.stdout).split('\0') {
        if f.is_empty() || !f.ends_with(".md") || md_allowed(f) {
            continue;
        }
        if planned.as_ref().is_some_and(|g| g.is_match(f)) {
            continue;
        }
        if let Ok(LeaseCheck::Other(_)) = st.ledger.check_path(task.map(|t| t.id.as_str()), f) {
            continue;
        }
        out.push(f.to_string());
        if out.len() >= 10 {
            break;
        }
    }
    out
}

// ───────────────────────────── session_start ─────────────────────────────

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The one-line pointer to the playbook (`jonggrang skill`).
pub fn skill_pointer() -> String {
    let cmd = crate::install::skill_command();
    format!(
        "Run `{cmd}` first and follow it (`{cmd} <topic>` for details, `{cmd} --list` for topics)."
    )
}

fn session_start(st: &mut St) -> Block {
    let Some(agent) = st.id.agent.clone() else {
        // Unmanaged session in a jonggrang project: just the pointer.
        st.contexts.push(format!(
            "[jonggrang] This project is coordinated by jonggrang (tasks, file leases, guardrail hooks). {}",
            skill_pointer()
        ));
        return None;
    };
    let role = st.id.role.unwrap_or(Role::Worker);
    // The session it runs, before any tool call: a crash right after start
    // still resumes this conversation, not the one before it.
    let registered = st.ledger.get_agent(&agent).is_ok();
    if registered {
        if let Err(e) = record_session(st, &agent) {
            st.note("session", e);
        }
    }
    match st.ledger.get_agent(&agent) {
        Ok(_) => {}
        Err(Error::NotFound(_)) => {
            // An unknown JG_AGENT becomes the agent's id (a running process
            // can't change its env), and its first name.
            let info = AgentInfo {
                id: agent.clone(),
                name: agent.clone(),
                aliases: vec![],
                role,
                kind: st.input.kind.clone(),
                pane_id: std::env::var("CANDI_PANE_ID")
                    .ok()
                    .filter(|s| !s.is_empty()),
                status: "idle".into(),
                context_used: agent_context_used(st, &agent),
                last_seen: now(),
            };
            if let Err(e) = st.ledger.register_agent(info) {
                st.note("session-start register", e);
            }
        }
        Err(e) => st.note("session-start", e),
    }
    heartbeat(st, &agent, "idle");

    let shown = st.name(&agent);
    let mut o = format!(
        "[jonggrang] You are agent \"{shown}\" with role {} in a jonggrang-managed project ({}). Several agents edit this same checkout at once; there are no worktrees.\n",
        role.as_str(),
        st.id.root.display()
    );
    match st.ledger.current_task(&agent) {
        Ok(Some(t)) => {
            o.push_str(&format!(
                "Current task: {} \"{}\" ({}).",
                t.id,
                t.title,
                t.status.as_str()
            ));
            if !t.goal.is_empty() {
                o.push_str(&format!(" Goal: {}", t.goal));
            }
            if !t.paths.is_empty() {
                o.push_str(&format!(" Leased paths: {}.", t.paths.join(", ")));
            }
            if let Some(a) = &t.accept {
                o.push_str(&format!(" Gate: `{a}`."));
            }
            if t.status == TaskStatus::Waiting {
                o.push_str(
                    " It is waiting (task_wait): you will be woken with a `▶ resume` prompt when the wait ends; editing a file resumes it now.",
                );
            }
            o.push('\n');
            match st.ledger.mem_context(&t.paths, MEMORY_CONTEXT_CHARS) {
                Ok(Some(m)) => {
                    o.push_str(&m);
                    o.push('\n');
                }
                Ok(None) => {}
                Err(e) => st.note("session-start memory", e),
            }
        }
        Ok(None) if role == Role::Lead => {
            o.push_str("You plan and delegate: add tasks for workers; do not edit project files yourself (only .jonggrang/).\n")
        }
        Ok(None) => o.push_str("You have no task yet: call `task_next` to claim one.\n"),
        Err(e) => st.note("session-start", e),
    }
    o.push_str(&skill_pointer());
    o.push('\n');
    let wait = st.tools().hint_name("task_wait");
    o.push_str(&format!(
        "File leases are enforced by hooks: you may edit only paths your task leases (unleased files are auto-added to your lease; files leased by another task are blocked — coordinate with `link_send`). Edits without a task are blocked. If you need another task's work first, call `{wait}` {{on: \"tN\"}} (or {{path: \"...\"}}) and stop: you keep your task and leases and are woken when it is done. Messages from other agents arrive as `[Link: ...]` blocks; check `link_inbox`. When finished call `task_done` (runs the gate; pass `learnings` — decisions, gotchas, conventions others must know, not a diary — to record them in project memory), or `task_block` with a reason if you are stuck. `mem_search` / `mem_get` read project memory.",
    ));
    st.contexts.push(o);
    if let Some(b) = pull_batch(st, &agent, "inbox-inject") {
        st.contexts.push(b);
    }
    None
}
