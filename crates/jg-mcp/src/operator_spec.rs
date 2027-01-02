//! The operator API as data (docs/api.md, docs/api/jonggrang-api.json):
//! for every operator tool what `tools/list` does not say — its group, the
//! shape of its result, the modes that allow it, its confirm rule in
//! control mode and the errors it returns. [`tools_spec`] joins this table
//! with the live tool definitions; `jonggrang mcp --operator --dump-spec`
//! writes the whole spec and a jg-cli test fails when the committed copy
//! drifts. A tool without an entry here fails this crate's tests.
use crate::operator::{tool_defs_all, ToolSpec};
use serde_json::{json, Value};

#[path = "operator_schema.rs"]
pub mod schema;

/// When a tool needs the user's confirm in control mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// Never.
    Never,
    /// Every call; the reason shown in the prompt.
    Always(&'static str),
    /// Only some calls: when.
    When(&'static str),
}

/// What one tool returns and how it fails, beyond its input schema.
pub struct ToolDoc {
    pub name: &'static str,
    /// projects, sessions, board, agents, reviews, planning, candi,
    /// watching, files or raw.
    pub group: &'static str,
    /// `json`: the text is one JSON document; `text`: plain text.
    pub format: &'static str,
    /// What the result holds.
    pub returns: &'static str,
    /// An example result text (JSON when `format` is json), trimmed;
    /// empty: none (the result is the named command's `--json` document).
    pub example: &'static str,
    pub confirm: Confirm,
    /// Errors this tool adds to the common ones ([`COMMON_ERRORS`]).
    pub errors: &'static [&'static str],
}

/// Tool groups, in the order the docs show them.
pub const GROUPS: &[(&str, &str)] = &[
    ("projects", "Projects in scope: list, open, clone, create, start and stop their teams."),
    ("sessions", "candi sessions on the host: list, create, rename and kill them, and move a team between them."),
    ("board", "One project's board: tasks, with the lead's authority."),
    ("agents", "One project's agents: size the team and prompt agents."),
    ("reviews", "Tasks awaiting approval: approve or reject with the user's authority."),
    ("planning", "The lead's planning commands; each returns the matching `jonggrang <command> --json` document unchanged."),
    ("candi", "The operator's candi session: workspaces, tabs and panes of the projects in scope."),
    ("watching", "Long-poll for what changed."),
    ("files", "Diffs, files, folder listings and search of a project in scope, size-limited."),
    ("git", "A project's git: status, log, branches and a structured paged diff; staging, commit and branch switch in control mode."),
    ("host", "Read-only views of the host's own features: peers, the tunnel, autostart, disk use and settings. Changing them stays local (see Feature → API)."),
    ("raw", "The raw candi API escape hatch (off by default)."),
];

/// Errors any tool call can return, as `isError: true` results (never as
/// JSON-RPC errors). `<tool>` stands for the tool's name.
pub const COMMON_ERRORS: &[(&str, &str)] = &[
    ("unknown tool: <tool>", "No such tool (or not listed in this mode)."),
    ("<tool> refused: this operator server runs in read-only mode", "A write tool called in read-only mode."),
    ("no project <name> in this operator's scope (see projects_list)", "The project is outside the allowlist or unknown."),
    ("pass project: more than one project (or none) is in scope", "`project` omitted while it is ambiguous."),
    ("more than one project is named <name>: pass its path (…)", "Two projects share a name."),
    ("<path> has no jonggrang board yet: team_up / project_open sets it up", "A board tool on a folder without `.jonggrang/`."),
    ("argument `<key>` must be a string", "An argument of the wrong type; other tools say e.g. `wait must be a whole number of seconds`."),
    ("missing required argument `<key>`", "A required argument is absent."),
    ("refused: <why>", "An argument names a protected store (env files, credentials, the bot store, local-mcp.toml), or the target is outside the allowlist."),
    ("<tool> denied by the user in candi", "Control mode: the user pressed Esc on the confirm prompt. The action did not run."),
    ("<tool> denied: timed out after <N>s waiting for the user's confirm in candi", "Control mode: no answer within `operator.confirm_timeout`. The action did not run."),
    ("<tool> denied: nobody attached to confirm (…)", "Control mode: no candi client is attached to the session. The action did not run."),
    ("unsupported: this host's candi (<version>) lacks <method>; upgrade jonggrang on the host", "A tool that forwards a candi API method (e.g. mark_seen's pane.mark_seen) reached a host whose candi is older and does not know the method. Nothing ran."),
    ("unexpected output from jonggrang: …", "The underlying `jonggrang` command printed something that is not its JSON document."),
];

/// The table. Order does not matter; [`tools_spec`] follows tools/list.
pub fn docs() -> Vec<ToolDoc> {
    use Confirm::*;
    let d = |name, group, format, returns, example, confirm, errors| ToolDoc {
        name,
        group,
        format,
        returns,
        example,
        confirm,
        errors,
    };
    let mut v = vec![
        // projects
        d("projects_list", "projects", "json",
          "`{session, projects: [...]}`: the projects in scope, newest first, each as `jonggrang projects --json` prints it (name, path, running, status, session, workspace, last_used, last_session).",
          r#"{"session": "default", "projects": [{"name": "app", "path": "/home/me/code/app", "running": true, "status": "running", "session": "default", "workspace": "w1", "last_used": 1798532197, "last_session": "default"}]}"#,
          Never, &[]),
        d("project_open", "projects", "json",
          "The `jonggrang up --json` document: the team that started, or the workspace focused when it already ran. Returns once every new agent is ready (about 90 s per agent at worst).",
          "",
          Never, &["<path> is not a directory"]),
        d("project_clone", "projects", "json",
          "The `jonggrang projects clone --json` document: the clone's path (an existing clone of the same remote is reused).",
          "",
          Never, &["refused: <path> is outside this operator's project allowlist"]),
        d("project_new", "projects", "json",
          "The `jonggrang projects new --json` document: the new folder's path.",
          "",
          Never, &["name must be one folder name", "refused: <path> is outside this operator's project allowlist"]),
        d("team_up", "projects", "json",
          "The `jonggrang up --json` document, as project_open.",
          "",
          Never, &[]),
        d("team_down", "projects", "json",
          "The `jonggrang down --json` document: what closed. Tasks and leases are kept.",
          "",
          Always("stops a project's team"), &[]),
        // sessions
        d("host_info", "sessions", "json",
          "`{host, version, path, os, arch, uptime_secs, harnesses, mode, device?, paired_devices?}`: the host's name, its jonggrang version, `path`: the running jonggrang binary (canonical absolute path; `null` where the OS does not tell), OS and architecture, system uptime in seconds (Linux: /proc/uptime, macOS: sysctl kern.boottime; `null` on other OSes), `harnesses`: harness_status's summary `[{harness, installed, logged_in, logged_in_source}]` (no version: no command is run), the operator's mode; in control and full mode also this tunnel device (`device`, when the call comes over the tunnel) and the names of the other paired devices.",
          r#"{"host": "workbox", "version": "0.9.0", "path": "/home/me/.local/bin/jonggrang", "os": "linux", "arch": "x86_64", "uptime_secs": 86400, "harnesses": [{"harness": "claude", "installed": true, "logged_in": true, "logged_in_source": "credential_file"}, {"harness": "pi", "installed": false, "logged_in": false, "logged_in_source": "none"}], "mode": "control", "device": "phone (k3x9…)", "paired_devices": ["laptop"]}"#,
          Never, &[]),
        d("ping", "host", "json",
          "`{server_time_ms, version}`: the server's clock when it answered (Unix milliseconds) and its jonggrang version. Runs nothing and is not logged: time the round trip to measure latency. (The JSON-RPC `ping` method answers `{}` for MCP keep-alives.)",
          r#"{"server_time_ms": 1798786100123, "version": "0.9.0"}"#,
          Never, &[]),
        d("session_list", "sessions", "json",
          "`{scope, sessions: [{name, running, default}]}`: candi sessions on the host and the one in the operator's scope.",
          r#"{"scope": "default", "sessions": [{"name": "default", "running": true, "default": true}, {"name": "work", "running": false, "default": false}]}"#,
          Never, &[]),
        d("session_move", "sessions", "json",
          "The `jonggrang session move --json` document: `moved`, `from`, `to`, `workspace`, `up_exit`.",
          r#"{"moved": true, "from": "default", "to": "work", "workspace": "w1", "up_exit": 0}"#,
          Always("moves a team to another candi session"), &[]),
        d("session_create", "sessions", "json",
          "`{created, session: {name, running, default}}`: the new named session, stopped until a team opens in it or someone attaches.",
          r#"{"created": true, "session": {"name": "work", "running": false, "default": false}}"#,
          Never, &["the default session always exists", "session <name> already exists", "session <name> is not shared by this operator"]),
        d("session_rename", "sessions", "json",
          "`{renamed, from, session: {name, running, default}}`: the session under its new name. Projects that last ran there keep the old name as their last session.",
          r#"{"renamed": true, "from": "work", "session": {"name": "client-a", "running": false, "default": false}}"#,
          Never, &["the default session cannot be renamed", "session <name> is this operator's own session; it cannot be renamed through it", "session <name> is running; stop it before renaming", "session <name> already exists", "no session named <name>"]),
        d("session_kill", "sessions", "json",
          "`{killed, deleted?, session: {name, running, default}}`: the session after its server stopped (`running: false`); `deleted: true` when `delete` removed it. With `delete`, a session that was not running is deleted all the same (`killed: false`).",
          r#"{"killed": true, "session": {"name": "work", "running": false, "default": false}}"#,
          Always("kills a candi session and every pane in it"), &["the default session cannot be deleted", "session <name> is not running or cannot be reached at <socket>: ...", "session_kill denied by the user in candi"]),
        // board
        d("team_status", "board", "json",
          "`{project, tasks, agents, leases, approvals}`: tasks (id, title, status, assignee, deps, claimed_at: unix seconds of its newest claim or null, commit: the task commit its last passed gate made or null, files: how many files it touched, 0 when none), agents (id, name, role, kind and harness (both the harness), model: the model it runs now (Claude: the newest assistant turn's model id in its transcript, so it follows /model; else its launch model), launch_model: the model it was started with (null: the harness default), permission_mode: the harness's permission mode as its hooks report it (Claude Code: default, acceptEdits, plan, bypassPermissions …; null when the harness reports none), effort, profile, focus (a reviewer's lane; null: code) as it was started, status, context_used 0..1, context_tokens (tokens used: context_used × context_budget, as `jonggrang status --json`) and context_budget (the tokens that count as 100 %: of the live model's window, so it changes after /model), both null when unknown (no report yet, or a harness other than claude), pane: its candi pane id or null, task: its current (claimed, running or waiting) task or null, last_seen unix seconds, state: working, needs_input, idle, blocked or failed from its harness hooks (null before any report), state_since: unix seconds it entered that state, needs_input while state is needs_input, else null: `{kind, text, tool, target, options, options_source, dialog, answer_keys, pending}`: kind permission, question or trust_folder; text the question; tool (Bash, Edit …) and target (the command's first line or the file path, redacted, capped) of the tool call a permission prompt is about, else null; options `[{key, label}]` the answers the prompt offers (the key to press and the row's text; empty for a free-form question); options_source pane (read from the agent's pane) or fallback (the harness's usual keys, until the board reads the pane), null without options; dialog trust, bypass or mcp for a startup dialog found on the pane, else null; answer_keys deprecated: the keys of options; pending how many tool calls wait on a permission answer (parallel tool calls stack their prompts and the harness shows them one at a time), null when the hooks name no tool call ids, last_tool: its activity line, the latest tool call its hooks reported (PreToolUse and PostToolUse), or null before any: `{name, input_summary, at, added, removed}`: name the harness's tool name (Edit, Bash, apply_patch, edit …), input_summary the tool's main argument as agent_transcript summarises it (a path, the command's first line, a pattern …; redacted, capped at 200 bytes), at unix seconds, added and removed the lines an edit-like tool (Edit, MultiEdit, Write, apply_patch …) adds and removes, counted from the hook payload (a whole-file write counts its lines as added, 0 removed), null for other tools, usage: `{input, output, cache_read, cache_write, tokens, cost_usd}` summed over its tasks, or null before any was recorded; cost_usd null when the harness gives no cost), leases (glob, task, holder) and approvals: tasks awaiting approval as review_list shows them.",
          r#"{"project": "/home/me/code/app", "tasks": [{"id": "login-form", "title": "Login form", "status": "running", "claimed_at": 1798786000, "commit": null, "files": 3, "assignee": "worker-1"}], "agents": [{"id": "a2", "name": "worker-1", "role": "worker", "kind": "claude", "harness": "claude", "model": "claude-opus-5-5", "launch_model": "opus", "permission_mode": "default", "effort": "high", "profile": null, "focus": null, "status": "working", "context_used": 0.38, "context_tokens": 76000, "context_budget": 200000, "pane": "w1:p2", "task": "login-form", "last_seen": 1798786100, "state": "working", "state_since": 1798786090, "needs_input": null, "last_tool": {"name": "Edit", "input_summary": "/home/me/code/app/src/login/form.rs", "at": 1798786099, "added": 12, "removed": 3}, "usage": {"input": 1200, "output": 3400, "cache_read": 52000, "cache_write": 8000, "tokens": 64600, "cost_usd": 0.42}}, {"id": "a3", "name": "worker-2", "role": "worker", "kind": "claude", "harness": "claude", "model": "claude-haiku-5-5", "launch_model": "opus", "permission_mode": "plan", "effort": "high", "profile": null, "focus": null, "status": "idle", "context_used": 0.12, "context_tokens": 24000, "context_budget": 200000, "pane": "w1:p3", "task": "api-routes", "last_seen": 1798786100, "state": "needs_input", "state_since": 1798786095, "needs_input": {"kind": "permission", "text": "Claude needs your permission to use Bash", "tool": "Bash", "target": "cargo clean -p app", "options": [{"key": "1", "label": "Yes"}, {"key": "2", "label": "Yes, and don't ask again for cargo clean commands in /home/me/code/app"}, {"key": "3", "label": "Yes, and switch to auto mode"}, {"key": "4", "label": "No, and tell Claude what to do differently (esc)"}], "options_source": "pane", "dialog": null, "answer_keys": ["1", "2", "3", "4"], "pending": 2}, "last_tool": {"name": "Bash", "input_summary": "cargo clean -p app", "at": 1798786094, "added": null, "removed": null}, "usage": null}], "leases": [{"glob": "src/login/**", "task": "login-form", "holder": "worker-1"}], "approvals": []}"#,
          Never, &[]),
        d("task_list", "board", "json",
          "An array of tasks: id, title, status, assignee, deps (only the ones with `status` when given); `[]` when there are none.",
          r#"[{"id": "login-form", "title": "Login form", "status": "claimed", "assignee": "worker-1"}]"#,
          Never, &[]),
        d("task_get", "board", "json",
          "One task in full: id, title, goal, paths, deps, accept, role, status, assignee, note, ..., plus `commit`: the task commit its last passed gate made (null: none) and `gate`: its last gate run `{passed, at, summary}` (at: unix seconds; summary: for a failed gate, its first failing lines, redacted and capped at 20 lines / 2000 chars, null when passed or unknown), null when task_done never ran its gate.",
          r#"{"id": "login-form", "title": "Login form", "goal": "A login form with validation.", "paths": ["src/login/**"], "accept": "npm test", "role": "worker", "status": "done", "assignee": "worker-1", "commit": "3f2a9c1d7e", "gate": {"passed": true, "at": 1798786100, "summary": null}}"#,
          Never, &["no task <id>"]),
        d("task_add", "board", "text",
          "`added task <id>` and the task as JSON on the following lines.",
          "added task login-form\n{\n  \"id\": \"login-form\",\n  \"title\": \"Login form\",\n  \"status\": \"queued\"\n}",
          Never, &["invalid role `<r>`; use lead, worker or reviewer"]),
        d("task_cancel", "board", "text",
          "One line: what was cancelled and how many leases were released.",
          "⊘ login-form cancelled (was running); 1 lease(s) released.",
          Never, &[]),
        d("lease_requests", "board", "json",
          "`{project, requests}`: the open lease requests, oldest first: `{id, path, reason, from_task, from_agent, to_task, to_agent, glob, at}` (from_*: the asker, to_*: the task holding the lease and its agent, glob: the holder's lease glob covering path, at: unix seconds). Requests whose holder no longer leases the path are closed first.",
          r#"{"project": "/home/me/code/app", "requests": [{"id": 4, "path": "src/api/routes.rs", "reason": "add the /login route", "from_task": "login-form", "from_agent": "worker-1", "to_task": "api-routes", "to_agent": "worker-2", "glob": "src/api/**", "at": 1798786100}]}"#,
          Never, &[]),
        d("lease_release", "board", "json",
          "`{released, task, holder, globs, commit, paths, answered}`: the lease globs released for the holder, the partial commit (with commit: true and a change to commit; else null) and its files, and the ids of the open requests it answered (their requesters and the holder are told over the link bus; event lease.released).",
          r#"{"released": true, "task": "api-routes", "holder": "worker-2", "globs": ["src/api/**"], "commit": null, "paths": [], "answered": [4]}"#,
          When("when commit is true (commits a running task's change as a partial commit)"),
          &["task <id> is <status>: only a claimed, running or waiting task's lease can be released for its holder", "task <id> is not its holder's current task", "not released: the task <id> already touched `<file>` under `<glob>`; … call lease_release {glob, commit: true} …", "`<glob>` is part of your lease `<lease>`; lease_release gives up whole lease globs only: …", "the task <id> leases nothing matching `<glob>`; its leases: …"]),
        d("lease_keep", "board", "json",
          "`{kept, request, reason}`: the request (lease_requests' shape), now declined; the requester is told the reason and the holder that it need not answer (event lease.kept).",
          r#"{"kept": true, "request": {"id": 4, "path": "src/api/routes.rs", "reason": "add the /login route", "from_task": "login-form", "from_agent": "worker-1", "to_task": "api-routes", "to_agent": "worker-2", "glob": "src/api/**", "at": 1798786100}, "reason": "worker-2 finishes the routes first"}"#,
          Never, &["missing required argument `request_id`", "request_id must be a whole number", "missing required argument `reason`", "lease request #<id> is <status>, not open: nothing to keep", "lease request #<id> not found"]),
        // agents
        d("agent_add", "agents", "json",
          "The `jonggrang agent add --json` document: the new agent (id, name, role, harness, model, effort, profile, focus, tab, pane_id, saved, reused). `reused: true` when a gone agent was restarted instead (then also `task`, the task it holds).",
          r#"{"id": "a7", "name": "worker-3", "role": "worker", "harness": "claude", "model": null, "effort": null, "profile": null, "focus": null, "tab": "worker-3", "pane_id": "w1:p9", "saved": false, "reused": false}"#,
          Never, &["role must be worker or reviewer", "harness must be …"]),
        d("agent_stop", "agents", "json",
          "The `jonggrang agent stop --json` document: id, name and `requeued`, the task put back in the queue (null: none).",
          r#"{"id": "a7", "name": "worker-3", "requeued": "login-form"}"#,
          Never, &[]),
        d("agent_restart", "agents", "json",
          "The `jonggrang agent restart --json` document: id, name, role, harness, tab, pane_id and task (the task it holds, or null).",
          r#"{"id": "a7", "name": "worker-3", "role": "worker", "harness": "claude", "tab": "worker-3", "pane_id": "w1:p9", "task": "login-form"}"#,
          Never, &[]),
        d("agent_prompt", "agents", "json",
          "Typed now (queue false): the `jonggrang pane prompt --json` document: `pane_id`, `prompted` (true) and `via`, how the prompt was delivered. Queued (queue true, the default while the agent is working or needs input): `{queued: true, queued_id, position, agent, name}`: the prompt's id in the project's prompt queue and its 1-based place there; the board types it once the agent is idle (events `agent.prompt` follow it: queued, delivered, cancelled, dropped).",
          r#"{"queued": true, "queued_id": 12, "position": 1, "agent": "a2", "name": "worker-1"}"#,
          Never, &["wait must be a whole number of seconds", "queue must be true or false", "no agent <name> in this project", "an empty prompt"]),
        d("agent_transcript", "agents", "json",
          "`{agent, name, harness, supported, events, cursor, last_id, more, reset}`: one page of the agent's transcript. events: `{id, ts, kind, text, truncated?}` plus per kind: tool_use `name, input_summary`; tool_result `ok, summary`; permission_request `text`; kinds user, assistant and system carry only text. id is stable across reads. cursor: pass it back as `after` for the next page; more: the limit cut this page short; reset: the log was rewritten and this page restarted from its start. supported false: the harness keeps no log jonggrang reads (opencode, …; events empty). A log that does not exist yet gives no events with supported true. Text is redacted and capped (4 KiB per event, 200 bytes per summary).",
          r#"{"agent": "a2", "name": "worker-1", "harness": "claude", "supported": true, "events": [{"id": "5f2c…", "ts": "2026-12-31T10:00:00Z", "kind": "tool_use", "name": "Edit", "input_summary": "src/login.rs", "text": ""}], "cursor": "48213.0", "last_id": "5f2c…", "more": false, "reset": false}"#,
          Never, &["no agent <name> in this project", "after must be a cursor agent_transcript returned (`<offset>.<skip>`)", "limit must be a whole number"]),
        d("agent_prompt_list", "agents", "json",
          "`{project, prompts}`: the waiting (queued) prompts in delivery order, one agent's or every agent's: `{id, agent, name, sender, body, answer, now, interrupt, status, position, created_at, updated_at, delivered_at, note}`.",
          r#"{"project": "/home/me/code/app", "prompts": [{"id": 12, "agent": "a2", "name": "worker-1", "sender": "operator", "body": "also add a test", "answer": false, "now": false, "interrupt": false, "status": "queued", "position": 1, "created_at": 1798786100, "updated_at": 1798786100, "delivered_at": null, "note": null}]}"#,
          Never, &["no agent <name> in this project"]),
        d("agent_prompt_cancel", "agents", "json",
          "`{cancelled: true, prompt}`: the prompt (agent_prompt_list's shape) with status cancelled.",
          r#"{"cancelled": true, "prompt": {"id": 12, "agent": "a2", "name": "worker-1", "status": "cancelled", "position": 0}}"#,
          Never, &["missing required argument `id`", "id must be a whole number", "prompt <id> is <status>, not queued: nothing to cancel"]),
        d("agent_prompt_send_now", "agents", "json",
          "`{sent_now: true, prompt}`: the prompt, now first in its agent's queue (`now: true`); the board types it on its next round whatever the agent's state.",
          r#"{"sent_now": true, "prompt": {"id": 12, "agent": "a2", "name": "worker-1", "status": "queued", "now": true, "interrupt": true, "position": 1}}"#,
          Never, &["missing required argument `id`", "id must be a whole number", "interrupt must be true or false", "prompt <id> is <status>, not queued"]),
        d("agent_interrupt", "agents", "json",
          "`{interrupted: true, agent, name, pane}`: esc was pressed in the agent's pane.",
          r#"{"interrupted": true, "agent": "a2", "name": "worker-1", "pane": "w1:p3"}"#,
          Never, &["no agent <name> in this project", "agent <name> has no pane (gone or not started)"]),
        d("harness_status", "host", "json",
          "`{harnesses: [{harness, installed, path, version, logged_in, logged_in_source, how, transcript}]}` for claude, codex, pi and opencode: path on $PATH or null; version: the first line of `<bin> --version` (5 s timeout, cached 10 minutes; null when it fails); logged_in true, false or \"unknown\", a local guess (no network call) from the harness's credential file and the provider API-key variables it reads: claude `~/.claude/.credentials.json`, Claude Code's macOS keychain entry, or ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN / CLAUDE_CODE_OAUTH_TOKEN; codex `~/.codex/auth.json` holding a token or API key, or OPENAI_API_KEY / CODEX_API_KEY; pi `~/.pi/agent/auth.json` with a provider, or a provider key variable pi reads; opencode `~/.local/share/opencode/auth.json` with a provider, or a provider key variable opencode reads. The credential file wins over the environment; nothing found: false. \"unknown\": a credential file that is not readable JSON, or (no provider found) a pi models.json or opencode global config that may hold keys and is not inspected. Secret values are never returned or logged: only presence is checked. logged_in_source: what decided it, credential_file, env, none or unknown; how: that file or variable name (never a value); transcript: agent_transcript can read its log.",
          r#"{"harnesses": [{"harness": "claude", "installed": true, "path": "/home/me/.local/bin/claude", "version": "2.1.0 (Claude Code)", "logged_in": true, "logged_in_source": "credential_file", "how": "credential file /home/me/.claude/.credentials.json", "transcript": true}]}"#,
          Never, &[]),
        // reviews
        d("review_list", "reviews", "json",
          "`{project, approvals, reviewers}`: approvals are the tasks awaiting approval, oldest first: task, title, assignee, commit (the task's note: its commit) and lanes `[{lane, approved, reviewer, since}]` (reviewer: the agent that claimed or approved the lane, null while open; since: unix seconds of that, null while open). reviewers: the team's live reviewers (id, name, lane: the review lane each works, harness, status, task: the task it reviews or works on, or null).",
          r#"{"project": "/home/me/code/app", "approvals": [{"task": "login-form", "title": "Login form", "assignee": "worker-1", "commit": "login-form: Login form", "lanes": [{"lane": "code", "approved": false, "reviewer": "reviewer-1", "since": 1798786100}, {"lane": "security", "approved": false, "reviewer": null, "since": null}]}], "reviewers": [{"id": "a5", "name": "reviewer-1", "lane": "code", "harness": "claude", "status": "working", "task": null}]}"#,
          Never, &[]),
        d("review_approve", "reviews", "text",
          "One line: the task's new status (and lanes still open, if any).",
          "approved (every lane): task login-form is now done.",
          Never, &[]),
        d("review_reject", "reviews", "text",
          "One line: the task is queued again and whether its assignee was told.",
          "rejected: task login-form is queued again. worker-1 was told.",
          Never, &[]),
        // planning
        d("task_retry", "planning", "json",
          "The `jonggrang task retry --json` document: the task, queued again, as task_get shows it.",
          r#"{"id": "login-form", "title": "Login form", "goal": "A login form with validation.", "paths": ["src/login/**"], "deps": [], "accept": "npm test", "role": "worker", "status": "queued", "assignee": "worker-1"}"#,
          Never, &[]),
        d("task_revert", "planning", "json",
          "The `jonggrang task revert --json` document: the commits and files reverted (or that would be, with dry_run).",
          "",
          When("unless dry_run is true (reverts a done task's commit)"), &[]),
        d("task_import", "planning", "json",
          "The `jonggrang task import --json` document: the tasks added (or that would be, with dry_run).",
          "",
          Never, &["no plan file <plan>", "refused: the plan file must be inside the project (<root>)"]),
        d("memory_search", "planning", "json",
          "The `jonggrang memory search --json` document: an array of `{node, via?}` hits: node (id, kind, title, body, about, links, supersedes, by `{agent?, task?, branch?}`, created: RFC 3339); via: for a node linked to a match rather than matching, the match's id.",
          r#"[{"node": {"id": "01MB08ZCTN9EQT78H3Y3WMKNKS", "kind": "gotcha", "title": "Tests must use a temp TODO_FILE", "about": ["tests/**"], "links": [], "supersedes": [], "by": {"agent": "a3", "task": "store-tests", "branch": "main"}, "created": "2026-12-29T06:49:32Z", "body": "Otherwise tests clobber ./todo.json."}}]"#,
          Never, &["pass query and/or path"]),
        d("memory_get", "planning", "json",
          "The `jonggrang memory show --json` document: `node` (id, kind, title, about, links, supersedes, by, created, body), `head` (whether it is current), `superseded_by`, `chain` (older versions) and `links` (the linked nodes).",
          r#"{"node": {"id": "01MB0DYTQ648FEGQB2YP48XBS4", "kind": "gotcha", "title": "Store writes the JSON file on every call", "about": ["todo/store.py"], "links": [], "supersedes": [], "by": {"agent": "a2", "task": "store-tests"}, "created": "2026-12-29T06:49:32Z", "body": "Tests must use a temp TODO_FILE."}, "head": true, "superseded_by": [], "chain": [], "links": []}"#,
          Never, &[]),
        d("team_get", "planning", "json",
          "The `jonggrang team show --json` document: path, scope (project or global), exists, the resolved `team` (the jonggrang.yaml structure; team.ask is always present: `{allow_jonggrang_tools}`, whether `up --ask` agents run jonggrang's own MCP tools without a permission prompt, default true) and the wizard `answers` (lead, workers, reviewer as KIND[:MODEL][@EFFORT], profiles, max_agents, layout, board, files, changes, git, reuse_gone, placement).",
          r#"{"path": "/home/me/code/app/jonggrang.yaml", "scope": "project", "exists": true, "team": {"agents": [{"harness": "claude", "name": "lead", "role": "lead", "tab": "team"}], "max_agents": 6, "ask": {"allow_jonggrang_tools": true}}, "answers": {"lead": "claude", "workers": [], "reviewer": null, "max_agents": 6, "layout": "main-top"}}"#,
          Never, &[]),
        d("team_set", "planning", "json",
          "The `jonggrang team set --json` document: the file written and what changed.",
          "",
          Always("changes the team config"), &[]),
        d("layout", "planning", "json",
          "The `jonggrang layout --json` document.",
          "",
          Never, &["tab must be a team tab (layout_apply does apply and reset)"]),
        d("board_hide", "planning", "json",
          "The `jonggrang board hide --json` document.",
          "",
          Never, &[]),
        d("board_show", "planning", "json",
          "The `jonggrang board show --json` document.",
          "",
          Never, &[]),
        d("compact", "planning", "json",
          "The `jonggrang compact --json` document: `compact` (on/off), `changed`, and the panes hidden or shown.",
          r#"{"compact": false, "changed": false, "hid": []}"#,
          Never, &["action must be on, off or status"]),
        d("branch", "planning", "json",
          "The `jonggrang branch … --json` document: list (an array of branch teams; `base` is the branch one was started from, or null), show (one row), create (name, branch, base, path, session) or close (closed, branch, path, pushed).",
          "[]",
          When("action is close (closes a branch team and deletes its worktree)"),
          &["action must be list, show, create or close", "branch <action> needs name", "branch <action> refused: this operator server runs in read-only mode (list and show only)"]),
        d("report", "planning", "json",
          "The `jonggrang report --json` document since the last `up` (or `since`, or `all`): `session` (the span), `tasks` (per task: times, gate runs and failures, waits, handoffs, commit), `agents` (tasks done, busy time), `totals` and `usage` (tokens and cost per agent and task).",
          "",
          Never, &[]),
        // candi
        d("workspace_list", "candi", "json",
          "`{session, workspaces: [{id, number, label, focused, tabs, panes, project?, branch?}]}`; `branch`: the git branch of the workspace's repo (absent outside a repo or on a detached HEAD).",
          r#"{"session": "default", "workspaces": [{"id": "w1", "number": 1, "label": "jonggrang:app", "focused": true, "tabs": 4, "panes": 6, "project": "/home/me/code/app", "branch": "main"}]}"#,
          Never, &["not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("workspace_focus", "candi", "text", "`(ok)`.", "(ok)", Never,
          &["no workspace <x> in this operator's scope (see workspace_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("workspace_close", "candi", "text", "`(ok)`.", "(ok)",
          Always("closes a whole workspace and every pane in it"),
          &["no workspace <x> in this operator's scope (see workspace_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_list", "candi", "json",
          "`{tabs: [{id, workspace, label, focused, panes}]}`.",
          r#"{"tabs": [{"id": "w1:t1", "workspace": "w1", "label": "team", "focused": true, "panes": 2}]}"#,
          Never, &["not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_create", "candi", "json",
          "candi's `tab.create` result: the new tab (and its shell pane, root_pane; with name its label is the name).",
          "",
          Never, &["name must be at most 64 characters, without control characters", "unsupported: this host's candi (<version>) lacks pane.rename; upgrade jonggrang on the host", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_close", "candi", "text", "`(ok)`.", "(ok)",
          When("the tab holds a shell pane or the board"),
          &["no tab <x> in this operator's scope (see tab_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_focus", "candi", "text", "`(ok)`.", "(ok)", Never,
          &["no tab <x> in this operator's scope (see tab_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_rename", "candi", "text", "`(ok)`.", "(ok)", Never,
          &["no tab <x> in this operator's scope (see tab_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("tab_move", "candi", "text", "`(ok)` (also when the tab is already there).", "(ok)", Never,
          &["no tab <x> in this operator's scope (see tab_list)", "position must be 1 to <n> (the workspace's tab count)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("layout_get", "candi", "json",
          "`{tab, workspace, label, focused_pane, zoomed, panes, root, preset}`: `root` is the split tree, each node `{type: \"split\", direction, ratio, children: [first, second]}` or `{type: \"pane\", pane}`; direction `right` (side by side) or `down` (stacked); ratio is the first child's share, 0.1..0.9. `panes`: the pane ids left to right / top to bottom. `zoomed`: the zoomed pane's id, or null. `preset`: `{layout, board}` for a team's agents tab (as `jonggrang layout <tab>` prints it), else null.",
          r#"{"tab": "w1:t1", "workspace": "w1", "label": "team", "focused_pane": "w1:p1", "zoomed": null, "panes": ["w1:p1", "w1:p2", "w1:p3"], "root": {"type": "split", "direction": "right", "ratio": 0.7, "children": [{"type": "split", "direction": "down", "ratio": 0.5, "children": [{"type": "pane", "pane": "w1:p1"}, {"type": "pane", "pane": "w1:p2"}]}, {"type": "pane", "pane": "w1:p3"}]}, "preset": {"layout": "main-left", "board": "right"}}"#,
          Never, &["no tab <x> in this operator's scope (see tab_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("split_resize", "candi", "json",
          "The tab's new layout, as layout_get shows it (without label and preset). The pane's share is kept within 0.1..0.9.",
          r#"{"tab": "w1:t1", "workspace": "w1", "focused_pane": "w1:p1", "zoomed": null, "panes": ["w1:p1", "w1:p2"], "root": {"type": "split", "direction": "right", "ratio": 0.6, "children": [{"type": "pane", "pane": "w1:p1"}, {"type": "pane", "pane": "w1:p2"}]}}"#,
          Never, &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session", "pass ratio or delta (one of them)", "ratio must be 0.1 to 0.9, not <r>", "pane <id> fills its tab: there is no split to resize"]),
        d("pane_list", "candi", "json",
          "`{panes: [{id, session, qualified_id, workspace, tab, title, name, cwd, focused, kind, project, agent?, program_status, unseen, process?}]}`; `name`: the pane's own title (candi's pane label: set with the name argument of tab_create, pane_split or pane_open_shell, or by the user), null without one; `title` is that name, else the program's terminal title; `unseen`: the pane's agent finished, or it holds an OSC 7501 done/error record, and nobody has looked at it yet (mark_seen clears it); kind is `agent`, `board` or `shell`; `agent` (kind agent): a team agent has id, name, role, harness, status and project; an agent candi detected outside a team has only name, harness and status. `program_status` (every pane): `{state, seen, source, kind?, msg?, progress?, app?}` — source `osc7501` (the pane's OSC 7501 root record: state idle, working, blocked, done or error; kind permission, question or auth when blocked; progress 0..100; seen false for a done/error nobody looked at), `agent` (the detected agent's status) or `process` (`working` while a program other than the shell runs in the foreground, else `idle`; `unknown` without process info). `process`: the foreground program other than the shell, `{pid, name, cmdline}`. `session`: the candi session the pane lives in; `qualified_id`: `<session>/<pane>`, unique on the host; `id`: the bare candi id in the operator's own session, else the qualified id, so it always works passed back to a pane tool. With all_sessions, `unreachable: [{session, error}]` names the sessions in scope that could not be reached (absent when none).",
          r#"{"panes": [{"id": "w1:p1", "session": "jg-app", "qualified_id": "jg-app/w1:p1", "workspace": "w1", "tab": "w1:t1", "title": "lead · claude", "name": null, "cwd": "/home/me/code/app", "focused": true, "kind": "agent", "project": "/home/me/code/app", "agent": {"id": "a1", "name": "lead", "role": "lead", "harness": "claude", "status": "idle", "project": "/home/me/code/app"}, "program_status": {"state": "idle", "app": "claude", "seen": true, "source": "agent"}, "unseen": false}, {"id": "w1:p2", "session": "jg-app", "qualified_id": "jg-app/w1:p2", "workspace": "w1", "tab": "w1:t2", "title": "tests", "name": "tests", "cwd": "/home/me/code/app", "focused": false, "kind": "shell", "project": "/home/me/code/app", "program_status": {"state": "working", "app": "cargo", "seen": true, "source": "process"}, "unseen": false, "process": {"pid": 4242, "name": "cargo", "cmdline": "cargo test"}}]}"#,
          Never, &["all_sessions lists every session in scope: not with session or project", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("pane_read", "candi", "text",
          "The pane's last `lines` lines of output with scrollback, after skipping the newest `offset` lines (or only the visible screen with `screen: true`), plain text or with ANSI escapes (`ansi: true`), at most 256 KiB. Fewer lines than asked: the top of the history. It only reads what candi holds: a full-screen agent (pi, Claude Code) shows its screen, and the read never scrolls the agent or changes any view.",
          "$ cargo test\n   Compiling app v0.1.0\ntest result: ok. 12 passed",
          Never, &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("pane_send", "candi", "text", "`(ok)`.", "(ok)",
          When("the pane is not an agent's (input to a shell pane or the board) and not one this connection opened with pane_open_shell"),
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("pane_keys", "candi", "text", "`(ok)`.", "(ok)",
          When("the pane is not an agent's (input to a shell pane or the board) and not one this connection opened with pane_open_shell"),
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session", "unsupported key <key>"]),
        d("pane_split", "candi", "json",
          "candi's `pane.split` result: the new pane (with name its label is the name).",
          "",
          Never, &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session", "name must be at most 64 characters, without control characters", "unsupported: this host's candi (<version>) lacks pane.rename; upgrade jonggrang on the host"]),
        d("pane_close", "candi", "text", "`(ok)`.", "(ok)",
          When("the pane is not an agent's (closes a shell pane or the board) and not one this connection opened with pane_open_shell"),
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("pane_open_shell", "candi", "json",
          "`{pane, qualified_id, session, workspace, tab, cwd, name, owned: true}`: the new shell pane (pane: as pane_list's id), owned by this connection (by the tunnel device across reconnects); name: its title (the name argument; null without one: the tab is labelled shell and pane_list shows the program).",
          r#"{"pane": "w1:p7", "qualified_id": "jg-app/w1:p7", "session": "jg-app", "workspace": "w1", "tab": "w1:t4", "cwd": "/home/me/code/app", "name": "dev server", "owned": true}"#,
          Never, &["refused: cwd <path> is outside the projects in scope", "cwd <path> does not exist", "project <name> is not running in a candi session", "not running: project <path> has no workspace in its candi session <s> (bring its team up with team_up or `jonggrang up`)", "no tab <x> in this operator's scope (see tab_list)", "name must be at most 64 characters, without control characters", "unsupported: this host's candi (<version>) lacks pane.rename; upgrade jonggrang on the host"]),
        d("pane_write", "candi", "text", "`(ok)`.", "(ok)",
          When("the pane is a shell of the local user or the board (not an agent's, not opened by this connection with pane_open_shell)"),
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session", "data is not valid base64 (or pass encoding: utf8)", "data is <n> bytes: pane_write takes at most 65536 per call", "unsupported: this host's candi (<version>) lacks pane.write; upgrade jonggrang on the host"]),
        d("pane_resize", "candi", "json", "`{pane, cols, rows}`: the size now set.",
          r#"{"pane": "w1:p7", "cols": 120, "rows": 40}"#, Never,
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session", "refused: pane shared with the local UI (…)", "cols must be a whole number, 2 to 1000", "unsupported: this host's candi (<version>) lacks pane.set_size; upgrade jonggrang on the host"]),
        d("pane_focus", "candi", "text", "`(ok)`.", "(ok)", Never,
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("pane_zoom", "candi", "text", "`(ok)`.", "(ok)", Never,
          &["no pane <id> in this operator's scope (see pane_list)", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "project <name> is not running in a candi session"]),
        d("layout_apply", "candi", "json",
          "The `jonggrang layout --json` document (without preset: the tab's current preset).",
          "",
          Never, &[]),
        d("notify", "candi", "text", "`(ok)`.", "(ok)", Never, &["not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("notifications", "candi", "json",
          "`{panes: [...], notifications: [...], unseen_notifications}`. `panes`: the unseen panes in scope in pane_list's shape plus `agent_status` and `records` (their unseen OSC 7501 done/error records). `notifications`: the last `n` toasts, oldest first: host.notify (`title, body?, client, at_ms`) and the board's notify.* ledger events (`project, seq, at, title?, data`), each with `seen` (true once a mark_seen with notifications covering it came after it). `unseen_notifications` counts the unseen ones among them (before `unseen_only` drops the rest).",
          r#"{"panes": [{"id": "w1:p3", "workspace": "w1", "tab": "w1:t1", "title": "worker-1 · claude", "focused": false, "kind": "agent", "project": "/home/me/code/app", "agent_status": "done", "unseen": true, "records": []}], "notifications": [{"kind": "host.notify", "title": "Build done", "client": "an MCP client", "at_ms": 1798786150000, "seen": false}], "unseen_notifications": 1}"#,
          Never, &["n must be a positive whole number", "unseen_only must be true or false", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
        d("mark_seen", "candi", "json",
          "`{panes: [ids], notifications: n}`: the panes marked seen (bare ids in the own session, else qualified `<session>/<pane>`) (the one named, or the unseen ones of the workspace / in scope) and how many unseen toasts became seen. candi then emits pane.agent_status_changed (done → idle) and pane.program_status_changed for each pane that changed; a host.seen event records the call.",
          r#"{"panes": ["w1:p3"], "notifications": 2}"#,
          Never, &["pass pane, workspace, notifications: true or all: true", "no pane <id> in this operator's scope (see pane_list)", "no workspace <x> in this operator's scope (see workspace_list)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session", "pane <id> is in session <a>, not in session <b>"]),
        // watching
        d("events_wait", "watching", "json",
          "`{cursor, events: [...], reset?}`: pass `cursor` to the next call. Each event has `kind`; the data of every kind is in the spec's event list (Events). candi events (workspace.*, tab.*, layout.*, pane.*) carry `workspace`, `project` and the ids involved; host events (host.notify, host.seen, host.confirm_pending, host.confirm_resolved) carry `at_ms` (host.notify also `source`: `notify` or `candi`); project.opened / project.closed carry `project`, `session` and `workspace`; ledger events (task.*, review.*, agent.*, lease.*, operator.*) carry `project`, `seq`, `at`, and `task`, `agent`, `data` when set. `reset: true` when the cursor was unknown and the wait started over (also when it came from a wait on another candi session). candi events come from the one session `session`, a qualified `pane` or a single `project` names, else from the operator's own session while it runs; when it is stopped, from the one running session of a project in scope (with several running, pass `session` or `project`; none: `not running: …`). Events of a session other than the own of another session also carry `session`, and their `pane` is qualified (`<session>/<pane>`).",
          r#"{"cursor": "c2", "events": [{"kind": "pane.agent_status_changed", "workspace": "w1", "project": "/home/me/code/app", "pane": "w1:p3", "tab": "w1:t1", "from": "working", "agent_status": "idle"}, {"kind": "task.done", "project": "/home/me/code/app", "seq": 412, "at": "2026-12-29T06:49:32Z", "task": "login-form", "agent": "a2"}]}"#,
          Never, &["output needs pane: the pane whose output to match", "session <name> is outside this operator's scope (no project in scope runs there)", "pane <id> is in session <a>, not in session <b>", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "project <name> is not running in a candi session"]),
        d("events_history", "watching", "json",
          "`{events: [...]}`: the last `n` events of the projects in scope, oldest first, in events_wait's shapes: ledger events (task.*, review.*, agent.*, lease.*, operator.*, ci.*, notify.*; events_wait's and events_history's own operator.call entries left out) and host events (host.*) the operator may see. No cursor: start events_wait or events/subscribe without one to go on from now.",
          r#"{"events": [{"kind": "task.claimed", "project": "/home/me/code/app", "seq": 410, "at": 1798786100, "task": "login-form", "agent": "a2"}, {"kind": "host.notify", "title": "Build done", "client": "an MCP client", "at_ms": 1798786150000}]}"#,
          Never, &["n must be a positive whole number", "events_history takes no pane: it returns ledger and host events"]),
        d("gate_log", "board", "json",
          "`{task, source, path, bytes, truncated, text}`: the end of the task's newest gate log (`source: \"log\"`: `.jonggrang/gates/<task>-<n>.log`, root-relative `path`), `bytes` the whole log's size, `truncated` when only the last `max_bytes` (from a line start) are in `text`. Without a log file (cleaned, or the gate ran in another checkout) the ledger's copy answers (`source: \"ledger\"`, `path: null`): the last 64 KiB of the task's last gate output, kept with the gate result, plus `passed`, `run` (`shared` or `isolated`), `exit` and `at`. Secrets in `text` are redacted.",
          r#"{"task": "login-form", "source": "log", "path": ".jonggrang/gates/login-form-2.log", "bytes": 1834, "truncated": false, "text": "$ npm test\n1 failing\n"}"#,
          Never, &["no gate log for task <id>", "max_bytes must be a positive whole number"]),
        // files
        d("diff", "files", "text",
          "A unified diff (working tree against HEAD, or the task's changeset), cut at `max_bytes`; `(no changes against HEAD)` when clean.",
          "diff --git a/src/login/form.ts b/src/login/form.ts\n--- a/src/login/form.ts\n+++ b/src/login/form.ts\n@@ -1 +1,2 @@\n+export const MIN = 8;",
          Never, &["max_bytes must be a positive whole number", "cannot run git: …"]),
        d("files_read", "files", "text",
          "The file's text, cut at `max_bytes`.",
          "[toolchain]\nchannel = \"1.100.1\"",
          Never, &["refused: <why> (a protected file, also through a symlink)", "refused: <path> is outside the project", "path must be relative to the project root", "no file <path> in <root>", "<path> is a directory", "<path> is not a text file", "max_bytes must be a positive whole number"]),
        // raw
        d("candi_call", "raw", "json",
          "candi's own result for `method` (docs/agent-control.md), or `(ok)`.",
          "",
          Never,
          &["candi_call refused: it needs `candi_call: true` in the operator config and --mode full", "candi_call refuses <method>: `<prefix>` is never exposed (docs/agent-control.md)", "not running: candi session <s> is stopped (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped and no project in scope runs in another (start it with session_create or jonggrang up)", "not running: this operator's candi session <s> is stopped; pass project or session (running in scope: <a>, <b>)", "session <name> is outside this operator's scope (no project in scope runs there)", "project <name> is not running in a candi session"]),
    ];
    v.extend(crate::operator_files::docs());
    v.extend(host_docs());
    v
}

fn modes(t: &ToolSpec) -> Value {
    if t.name == "candi_call" {
        json!(["full"])
    } else if t.read_only {
        json!(["read-only", "control", "full"])
    } else {
        json!(["control", "full"])
    }
}

fn confirm_json(c: Confirm) -> Value {
    match c {
        Confirm::Never => json!({"control": "never"}),
        Confirm::Always(why) => json!({"control": "always", "reason": why}),
        Confirm::When(when) => json!({"control": "conditional", "when": when}),
    }
}

fn example_value(d: &ToolDoc) -> Value {
    if d.example.is_empty() {
        Value::Null
    } else if d.format == "json" {
        serde_json::from_str(d.example).unwrap_or_else(|e| {
            panic!("example of {} is not JSON: {e}", d.name);
        })
    } else {
        json!(d.example)
    }
}

/// Every operator tool, in tools/list order, as the spec's `tools` array.
pub fn tools_spec() -> Vec<Value> {
    let docs = docs();
    tool_defs_all()
        .iter()
        .map(|t| {
            let d = docs
                .iter()
                .find(|d| d.name == t.name)
                .unwrap_or_else(|| panic!("operator tool {} has no ToolDoc", t.name));
            let mut v = json!({
                "name": t.name,
                "group": d.group,
                "description": t.def["description"],
                "inputSchema": t.def["inputSchema"],
                "modes": modes(t),
                "confirm": confirm_json(d.confirm),
                "result": {
                    "content": d.format,
                    "description": d.returns,
                    "example": example_value(d),
                },
                "errors": d.errors,
            });
            if let Some(s) = schema::output_schema(t.name) {
                v["result"]["schema"] = s;
            }
            if t.name == "branch" {
                v["read_only_note"] = json!("read-only mode allows only action list and show");
            }
            if t.name == "pane_keys" {
                v["key_names"] = crate::operator_candi::pane_key_names();
            }
            if t.name == "candi_call" {
                v["listed_when"] = json!("operator.candi_call: true and mode full");
            }
            v
        })
        .collect()
}

/// The host tools' docs (crate::operator_host).
fn host_docs() -> Vec<ToolDoc> {
    use Confirm::Never;
    let d = |name, returns, example| ToolDoc {
        name,
        group: "host",
        format: "json",
        returns,
        example,
        confirm: Never,
        errors: &[],
    };
    vec![
        d("peer_list",
          "The `jonggrang peer list --json` array: one row per paired peer (name, id, granted and received mode, projects = the project names shared with it, received_projects = those it shares with us, agents = whether we share our agents with it, received_agents = whether it shares its agents with us, transport, online, queued, state: active, expired, revoked by peer or removing (revoke pending) (such a row also has revoke: pending and removed), added, expires). With `project`, each row also has messages {queued, delivered, refused, expired} (that project's counts with the peer) and shared_agents (the `<agent>@peer` rows {address, role, status, task} it shares, or a string saying why none). An operator limited to some projects or sessions sees only those project names in both lists, and no peer that shares none of them (so no removing row).",
          r#"[{"name": "box", "id": "ab12…", "granted": "read-only", "received": "control", "projects": ["app"], "received_projects": ["api"], "agents": false, "received_agents": true, "transport": "iroh", "online": "iroh", "queued": 0, "daemon": true, "state": "active", "added": 1798723244, "expires": null, "messages": {"queued": 0, "delivered": 4, "refused": 0, "expired": 1}, "shared_agents": [{"address": "worker-1@box", "role": "worker", "status": "working", "task": "t3"}]}]"#),
        d("peer_log",
          "The `jonggrang peer log --json` events, oldest first: {ts, event (pair, connect, disconnect, message, refuse, revoke, mode …), device (the peer id), name (the peer), kind: peer, mode?, reason?}. limit (default 50, at most 500) events, before the newest offset. A scoped operator gets only the events of the peers peer_list shows it.",
          r#"[{"ts": 1798723244, "event": "connect", "device": "ab12…", "name": "box", "kind": "peer"}]"#),
        d("link_list",
          "`{project, rows}`: `rows` as `jonggrang link list --json` prints it: agent rows {name, kind, role, status, task, context_used …}, then peer rows {peer, id (first 10 characters), status (paired, expired or revoked, removed), address, queued, delivered, refused, expired (this project's message counts), agents: the `<agent>@peer` rows it shares or \"not shared\"}. A scoped operator sees only the peers peer_list shows it (and removed rows, which are this project's own counts).",
          r#"{"project": "/home/me/code/app", "rows": [{"name": "worker-1", "kind": "claude", "role": "worker", "status": "working", "task": "t3"}, {"peer": "box", "id": "ab12cd34ef", "status": "paired", "address": "<agent>@box", "queued": 0, "delivered": 4, "refused": 0, "expired": 1, "agents": "not shared"}]}"#),
        d("link_send",
          "The queued outbox row as `jonggrang link send --json` prints it (id: the envelope ULID, peer: its host id, peer_name, sender, recipient (`*`: each agent there), project (empty: its only project in scope), body (secrets redacted), at, seq, status: queued, reason, kind: msg). The tunnel daemon delivers it when the peer is reachable; after peers.outbox_expiry (default 7d) undelivered it expires. Refused: an address that is not name@peer, a peer not in this operator's peer_list, an expired or revoked peer.",
          r#"{"id": "01JH…", "peer": "ab12…", "peer_name": "box", "sender": "human", "recipient": "worker-1", "project": "", "body": "please rebase on main", "at": 1798723244, "seq": 0, "status": "queued", "reason": "", "kind": "msg"}"#),
        d("peer_status",
          "`{project, peers}`: `peers` as `jonggrang status --peers --json` prints it: per peer its board (tasks, approvals; agents only if shared) within the scope it gives us, the proxy tasks delegated to it, or offline with when it was last seen and what is queued.",
          r#"{"project": "/home/me/code/app", "peers": []}"#),
        d("tunnel_status",
          "The `jonggrang tunnel status --json` document without `ticket`: running, node_id, relay, mdns, lite (addresses), connections [{device, name, kind, mode, since, transport}; in read-only mode without device and name, like host_info's device names], pairing_offers (a count), ssh and scope {projects (only those in this operator's scope), sessions}.",
          r#"{"running": true, "node_id": "1289…", "relay": "default (n0)", "mdns": "on", "lite": ["127.0.0.1:7394"], "connections": [{"device": "e6db…", "name": "phone", "kind": "operator", "mode": "control", "since": 1798723244, "transport": "iroh"}], "pairing_offers": 0, "ssh": false, "scope": {"projects": [], "sessions": []}}"#),
        d("tunnel_devices",
          "The `jonggrang tunnel devices --json` array: id, name, mode, connected, added, expires, expired.",
          r#"[{"id": "e6db…", "name": "phone", "mode": "control", "connected": false, "added": 1798723244, "expires": 1798809644, "expired": false}]"#),
        d("autostart_status",
          "The `jonggrang autostart status --json` document: installed, service (the unit or agent file), projects (only those in scope: path, skip = why it would not start, or null).",
          r#"{"installed": false, "service": "/home/me/.config/systemd/user/jonggrang-autostart.service", "projects": [{"path": "/home/me/code/app", "skip": null}]}"#),
        d("disk_status",
          "The `jonggrang clean --dry-run --json` document (dry_run, target_dir, older_than, gates, units, unit_bytes, skipped_target?, freed_bytes: what clean would free) plus disk {total_bytes, free_bytes} of the project's disk (null where df cannot tell).",
          r#"{"dry_run": true, "target_dir": "/home/me/code/app/target", "older_than": "3d", "gates": [], "units": 12, "unit_bytes": 1048576, "freed_bytes": 1048576, "disk": {"total_bytes": 500000000000, "free_bytes": 120000000000}}"#),
        d("settings_get",
          "`{project, resume_agents, resume_agents_set, open: {local, remote, schemes, max_url_bytes, links_per_minute_per_pane}}`: whether `up` resumes agents' own conversations (jonggrang.yaml, default true) and `jonggrang open`'s link policy (candi's config.toml `[open]`, defaults allow and ask).",
          r#"{"project": "/home/me/code/app", "resume_agents": true, "resume_agents_set": false, "open": {"local": "allow", "remote": "ask", "schemes": ["http", "https"], "max_url_bytes": 2048, "links_per_minute_per_pane": 5}}"#),
    ]
}

/// Every user-facing feature and its API: (feature, docs page, operator
/// tools or other API, what stays local and why). docs/api.md renders it;
/// a test checks every tool named here exists. A new feature adds a row in
/// the same task (AGENTS.md).
pub const FEATURES: &[(&str, &str, &str, &str)] = &[
    ("Projects: list, open, clone, create, start, stop", "sessions.md", "projects_list, project_open, project_clone, project_new, team_up, team_down", ""),
    ("candi sessions", "sessions.md", "session_list, session_create, session_rename, session_kill, session_move", ""),
    ("The board: tasks, leases, gate", "teams.md", "team_status, task_list, task_get, task_add, task_cancel, task_retry, task_revert, task_import, gate_log", ""),
    ("Lease requests: list, release for the holder, keep", "operator-mcp.md", "lease_requests, lease_release, lease_keep, events_wait / events/subscribe (lease.requested, lease.released, lease.kept)", ""),
    ("Task detail: claim time, commit, files, last gate run", "operator-mcp.md", "team_status (claim time, commit, files), task_get (commit, gate), gate_log", ""),
    ("Agents (add, stop, restart, prompt; harness, model, usage)", "teams.md", "agent_add, agent_stop, agent_restart, agent_prompt, team_status", ""),
    ("Agent transcript (claude, codex session logs)", "operator-mcp.md", "agent_transcript, events_wait / events/subscribe (agent.transcript)", ""),
    ("Agent state (working, needs input, idle, blocked, failed)", "teams.md", "team_status (agent state and question), events_wait / events/subscribe (agent.state)", ""),
    ("Agent activity line: last tool call, lines added/removed", "agents.md", "team_status (each agent's last tool call), events_wait / events/subscribe (agent.state)", ""),
    ("Agent live model (follows /model) and permission mode", "agents.md", "team_status (each agent's model, launch model and permission mode), events_wait / events/subscribe (agent.state)", ""),
    ("Prompt queue for busy agents, interrupt", "teams.md", "agent_prompt (queue), agent_prompt_list, agent_prompt_cancel, agent_prompt_send_now, agent_interrupt, events_wait (agent.prompt)", ""),
    ("Harnesses installed and logged in", "operator-mcp.md", "harness_status, host_info (harnesses)", "Logging a harness in or out: done on the host by its user (credentials are never read or sent)."),
    ("Reviews and approval lanes", "teams.md", "review_list, review_approve, review_reject", ""),
    ("Project memory", "memory.md", "memory_search, memory_get", "Adding memory: only agents, through task_done (it is committed with their code)."),
    ("Team config, layout, board, compact mode", "teams.md", "team_get, team_set, layout, board_hide, board_show, compact", ""),
    ("--ask mode: pre-allowed jonggrang tools", "config.md", "team_get (team.ask)", "not settable remotely: it decides what agents run without a human's yes; edit jonggrang.yaml locally"),
    ("Branch teams", "branches.md", "branch", ""),
    ("Session report", "commands.md", "report", ""),
    ("candi workspaces, tabs, panes, layout", "sessions.md", "workspace_list, workspace_focus, workspace_close, tab_list, tab_create, tab_close, tab_focus, tab_rename, tab_move, layout_get, split_resize, pane_list, pane_read, pane_send, pane_keys, pane_split, pane_close, pane_focus, pane_zoom, layout_apply, candi_call; pane stream", ""),
    ("Panes of every candi session in scope (one operator connection for every project on the host)", "operator-mcp.md", "pane_list (session, project, every session), pane_read, pane_send, pane_keys and every pane tool (session, project, qualified `<session>/<pane>` ids), events_wait / events/subscribe (session, qualified pane), pane stream (qualified id)", ""),
    ("Interactive terminal (a real TTY for a remote client): shell panes the connection owns, raw input, resize", "operator-mcp.md", "pane_open_shell, pane_write, pane_resize, pane_close; pane stream (output); on an owned pane input, resize and close need no confirm", ""),
    ("Pane titles: name a new shell pane instead of showing its program", "operator-mcp.md", "tab_create, pane_split, pane_open_shell (name, via candi's pane.rename); pane_list (name, title)", ""),
    ("Program status (OSC 7501), activity", "notifications.md", "pane_list (program_status), events_wait (pane.program_status_changed)", ""),
    ("Notifications, toasts, seen flags", "notifications.md", "notify, notifications, mark_seen, events_wait (host.*, notify.*); webhook", ""),
    ("Events and history", "operator-mcp.md", "events_wait, events_history, events/subscribe", ""),
    ("Files and git", "files-and-git.md", "diff, files_read, files_list, grep, git_status, git_log, git_branches, git_diff, git_stage, git_unstage, git_commit, git_branch_switch", ""),
    ("Host info", "operator-mcp.md", "host_info", ""),
    ("Latency probe", "operator-mcp.md", "ping (the tool: the server clock and version); the JSON-RPC ping method for keep-alives", ""),
    ("Machine error codes", "operator-mcp.md", "data.code on every isError result and JSON-RPC error (spec operator.error_codes)", ""),
    ("Startup failure reason (`jonggrang mcp --operator` that cannot start)", "operator-mcp.md#startup-failures", "one JSON line on stderr (code, message, hint) and exit status 80-88 (spec rpc.startupErrors); Rust SDK Error::Startup", ""),
    ("Peers (server-to-server)", "peers.md", "peer_list, peer_status, peer_log, link_list, link_send (to name@peer)", "Pairing (peer invite, peer add), rename and remove (the revoke): pairing needs a human on each side, so a remote client must not pair or unpair servers."),
    ("Peer trust: mode and scope (`peer mode`, `peer scope`, `peer scope --agents`)", "peers.md", "none: never remote", "They set what a paired server may do and see here (its authority, the projects and whether our agents are shared): a remote client must not raise its own or a peer's trust, so they are run on the host by its user."),
    ("Tunnel and paired devices", "tunnel.md", "tunnel_status, tunnel_devices", "tunnel pair, join, revoke and mode, and the ticket: a client must not pair, promote or revoke devices (itself included). tunnel up and down: the operator runs over the tunnel."),
    ("Reading pane history never scrolls an agent (candi `scroll_history` opt-in)", "agent-control.md#reading-history-never-scrolls-an-agent", "pane_read; pane stream", "candi's wheel-scroll history harvest is a local CLI opt-in (`pane read --scroll-history`): it moves the agent for every viewer, so operator reads never ask for it."),
    ("A second view that never resizes panes (`attach --follow-size`)", "sessions.md#a-second-view-follow-size", "term stream (protocol.md: the host always attaches with --follow-size); pane stream and pane_read never resize", "attach is a candi terminal client, not an operator action: a remote client gets it through the term stream."),
    ("Port forwarding, file copy, ssh", "tunnel.md", "tunnel streams (protocol.md), not operator tools", "tunnel forward, cp and connect are client-side commands over their own streams; there is nothing on the host to list."),
    ("Autostart at login", "sessions.md", "autostart_status", "autostart enable and disable install a user service on the host: done by the user there."),
    ("Disk use and jonggrang clean", "guards.md", "disk_status", "clean itself deletes build output and gate dirs on the host: run it there."),
    ("jonggrang open (links to the machine you sit at)", "remote.md", "settings_get (open policy)", "open acts on the machine you sit at; a remote client opens its own links."),
    ("Install jonggrang on a remote host", "remote.md#installing-jonggrang-on-the-host", "-", "not remote: it copies a binary and runs it on another machine over the user's own ssh; run `jonggrang machine install` locally"),
    ("Automatic agent resume", "teams.md", "settings_get (resume_agents); team_up resumes", ""),
    ("Agent messages and link bus", "teams.md", "agent_prompt, events_wait, link_list, link_send (to name@peer only)", "link_send to a local agent as a team member: only agents (the operator is not one); agent_prompt types into an agent's pane."),
];

/// [`FEATURES`] as spec JSON.
pub fn features_spec() -> Value {
    Value::Array(
        FEATURES
            .iter()
            .map(|(f, page, api, local)| {
                json!({"feature": f, "docs": page, "api": api, "local_only": local})
            })
            .collect(),
    )
}

/// Every `events_wait` event kind: where it comes from and its fields
/// (beyond `kind`). (kind, source, fields, notes)
pub const EVENTS: &[(&str, &str, &str, &str)] = &[
    ("workspace.created", "candi", "workspace, project?, label", ""),
    ("workspace.renamed", "candi", "workspace, project?, label", ""),
    ("workspace.focused", "candi", "workspace, project?", ""),
    ("workspace.closed", "candi", "workspace, project?", ""),
    ("tab.created", "candi", "workspace, project?, tab, label", ""),
    ("tab.renamed", "candi", "workspace, project?, tab, label", ""),
    ("tab.focused", "candi", "workspace, project?, tab", ""),
    ("tab.closed", "candi", "workspace, project?, tab", ""),
    ("tab.moved", "candi", "workspace, project?, tab, position",
     "The tab's place among its workspace's tabs changed (position 1 = first); a tab closing or opening does not move the others."),
    ("layout.changed", "candi", "workspace, project?, tab",
     "The tab's split tree changed: a split, a close, a resize or a zoom. Read it with layout_get."),
    ("pane.created", "candi", "workspace, project?, pane, tab", ""),
    ("pane.focused", "candi", "workspace, project?, pane, tab", ""),
    ("pane.closed", "candi", "workspace, project?, pane, tab", ""),
    ("pane.agent_status_changed", "candi", "workspace, project?, pane, tab, from, agent_status",
     "Agent status: idle, working, blocked, done or unknown."),
    ("pane.program_status_changed", "candi", "workspace, project?, pane, tab, from, program_status",
     "`from` and `program_status` have pane_list's program_status shape. Not sent when both are only the agent's status (pane.agent_status_changed says it)."),
    ("pane.title", "candi", "workspace, project?, pane, tab, from, title", "The title pane_list shows."),
    ("pane.cwd", "candi", "workspace, project?, pane, tab, from, cwd", ""),
    ("pane.process", "candi", "workspace, project?, pane, tab, state, pid, name, cmdline",
     "state `started` or `exited`: the foreground program other than the shell. A switch from one program to another is an exited then a started. No exit code: the program is the shell's child and the shell reaps it, so candi never sees its exit status."),
    ("pane.output", "candi", "workspace, project?, pane, tab",
     "The pane's screen changed: new output, no content (read it with pane_read). At most one per pane per 250 ms; screens are read only when the kinds filter lets pane.output through."),
    ("pane.output_matched", "candi", "pane, matched_line", "Only with `output` (and `pane`)."),
    ("host.notify", "host", "title, body?, client, source, at_ms, toast?, workspace?, pane?",
     "A toast. source `notify`: a notify tool call by an operator connection of the session whose project scope overlaps yours (a whole-session operator sees every one); client is that connection's client. source `candi`: a toast candi itself showed (client `candi`): its in-UI toast (toast delivery `candi`) or one it handed the attached client to show (delivery `terminal` or `system`), such as an agent that finished or needs attention, a config reload or an update; toast is needs_attention, finished or info, workspace and pane the candi ids it is about when it has them. A candi toast about a workspace is shown to the operators whose scope holds that workspace's root; one without a workspace only to whole-session operators. candi does not repeat the notify tool's own toast. Only the operator's own session's toasts are read."),
    ("project.opened", "projects", "project, session, workspace",
     "A project in scope whose team came up: its board's workspace now runs in candi session `session` (as projects_list shows it running). Looked at every 2 s."),
    ("project.closed", "projects", "project, session, workspace",
     "A project in scope whose team went down (jonggrang down, its workspace closed, or its session stopped). A move to another session is a project.closed then a project.opened."),
    ("host.seen", "host", "panes, notifications, client, at_ms",
     "A mark_seen call: the panes it marked seen and whether it marked toasts seen (notifications: true covers every toast in its caller's scope up to at_ms). Same scope rule as host.notify."),
    ("host.confirm_pending", "host", "id, tool, why, pane?, client, secs, at_ms",
     "A control-mode action waits for the user's confirm in candi; secs is its timeout, pane the target pane id when the tool has one. Shown only when its project (the call's target, else the asking operator's allowlist) is in your scope; a whole-session operator sees every one. The call's arguments are never included."),
    ("host.confirm_resolved", "host", "id, tool, outcome, at_ms",
     "The confirm with that id ended: outcome confirmed, confirmed_kind, denied or timed_out. Same scope rule as host.confirm_pending."),
    ("task.*, review.*, agent.*, lease.*", "ledger", "project, seq, at, task?, agent?, data?",
     "The project's ledger events as `jonggrang events --json` shows them. data.delta is the state the event's write left behind: {task (id, title, status, assignee, role, paths, deps, updated_at; null when deleted), leases (that task's: glob, holder, acquired_at), agent (id, name, role, kind, status, pane_id, context_used, last_seen; when the event names one)}, so a client need not re-read team_status."),
    ("agent.state", "ledger", "project, seq, at, agent, data: {state, from, since, detail: {text?, kind?, tool?, target?, options?, options_source?, dialog?, answer_keys, pending?}, last_tool: {name, input_summary, at, added, removed} | null, model, launch_model, permission_mode}",
     "An agent's state changed (working, needs_input, idle, blocked, failed), from its harness hooks or from the board's pane scan; team_status shows the same state. from is null for the first report. detail carries the needs_input fields team_status shows: kind (permission, question or trust_folder), tool and target of the pending tool call, options [{key, label}] with options_source pane or fallback, dialog (a blocking startup dialog on the pane: trust, bypass or mcp), pending (how many tool calls wait on a permission answer when parallel calls stack their prompts; absent when the hooks name no tool call ids); answer_keys is deprecated, derived from options. A pane-scan update (options read from the pane, or a startup dialog appearing or clearing) is also an agent.state event, not only hook reports. last_tool is the agent's activity line as team_status shows it (null before any tool call); a tool call alone also emits agent.state with from equal to state, at most one per agent per second (team_status always has the latest, and the next event carries it). model, launch_model and permission_mode are as team_status shows them; a change of the live model (after /model) or of the permission mode also emits agent.state with from equal to state."),
    ("agent.prompt", "ledger", "project, seq, at, agent, data: {id, status, sender, answer, now, body, position?}",
     "A queued prompt moved: status queued (with position), delivered, cancelled or dropped. body is a redacted, shortened preview."),
    ("agent.transcript", "host", "project, agent, data: {harness, cursor, from?, reset?}",
     "The agent's transcript grew (claude and codex): fetch the new events with agent_transcript after your last cursor. No text is carried; cursor is where the log's complete lines end now, from where they ended at the last look; reset: the log was rewritten (read again without after). Checked each time the events are polled (one stat per agent)."),
    ("ci.*", "ledger", "project, seq, at, task?, agent?, data?",
     "The project's CI watch: ci.watch (a pushed commit is watched: sha, branch), ci.run (a workflow run's state), ci.settled (every run of sha finished), ci.fix (a fix task was added for a red run), ci.limit (the fix limit was hit)."),
    ("notify.*", "ledger", "project, seq, at, task?, agent?, data?",
     "notify.sent: a notification the board sent the user (its toast): data {kinds, title, channel, results (channel → sent / not sent: why)}."),
    ("operator.call", "ledger", "project, seq, at, agent, data: {tool, mode, session, client, args, ok, outcome, error?, device?}",
     "One operator tool call (events_wait's and events_history's own are left out). args are redacted; outcome is ok, error, confirmed, confirmed_kind, denied, timed_out or no_confirmer; device is the tunnel device."),
];

/// [`EVENTS`] as spec JSON.
pub fn events_spec() -> Value {
    Value::Array(
        EVENTS
            .iter()
            .map(|(k, src, f, n)| json!({"kind": k, "source": src, "fields": f, "notes": n}))
            .collect(),
    )
}

/// The groups and common errors, as spec JSON.
pub fn groups_spec() -> Value {
    Value::Array(
        GROUPS
            .iter()
            .map(|(n, d)| json!({"name": n, "description": d}))
            .collect(),
    )
}

/// The JSON-RPC side of the operator server: methods, MCP versions, error
/// codes and the server's name.
pub fn rpc_spec() -> Value {
    json!({
        "framing": "one JSON-RPC 2.0 message per line (newline-delimited JSON), both directions, as MCP's stdio transport",
        "protocolVersions": crate::PROTOCOL_VERSIONS,
        "serverName": "jonggrang-operator",
        "startupErrors": crate::operator_startup::StartupCode::ALL
            .iter()
            .map(|c| json!({"code": c.as_str(), "exit": c.exit_code()}))
            .collect::<Vec<_>>(),
        "methods": [
            {"method": "initialize", "params": "{protocolVersion, capabilities, clientInfo: {name, version}}",
             "result": "{protocolVersion, capabilities: {tools: {}, experimental?: {\"jonggrang/events\": {push: true}}}, serverInfo: {name, version}, instructions}",
             "notes": "An unknown protocolVersion negotiates the newest one the server speaks. clientInfo.name is shown in confirm prompts and logged. A client that sends capabilities.experimental[\"jonggrang/events\"] = {} opts in to server push: the reply advertises it and events/subscribe is accepted."},
            {"method": "notifications/initialized", "params": "none", "result": "none (a notification: no reply)",
             "notes": "Send it after initialize, as MCP clients do; the server ignores notifications."},
            {"method": "ping", "params": "none", "result": "{}", "notes": "The MCP keep-alive. To measure latency call the ping tool: it returns the server's clock and version."},
            {"method": "events/subscribe", "params": "{subscription?, cursor?, project?, projects?, kinds?, pane?}",
             "result": "{subscription, cursor, reset?}",
             "notes": "Push opt-in only (else a JSON-RPC error -32601). Subscribes to events_wait's events with its filters: the server then sends notifications/jonggrang/events whenever some pass. subscription is the client's id for it (the server assigns s<n> when absent); with a known cursor the events since it come first, an unknown one sets reset: true. At most 8 per connection (-32602 past that, for a duplicate id or a bad filter)."},
            {"method": "events/unsubscribe", "params": "{subscription}", "result": "{}",
             "notes": "Ends a subscription; -32602 for an unknown one."},
            {"method": "notifications/jonggrang/events", "params": "{subscription, cursor, events, reset?}", "result": "none (a server notification)",
             "notes": "Sent by the server for a subscription, between replies: events and cursor exactly as events_wait returns them (the cursor works for events_wait too). Polled every 500 ms while subscriptions exist; not while a tools/call runs."},
            {"method": "tools/list", "params": "none", "result": "{tools: [{name, description, inputSchema}]}",
             "notes": "Only the tools the server's mode allows."},
            {"method": "tools/call", "params": "{name, arguments}",
             "result": "{content: [{type: \"text\", text}], isError, data?: {code}, jonggrang?: {code?, confirm?}}",
             "notes": "A refusal or failure is isError: true with the reason in text, never a JSON-RPC error; data.code is its machine code (operator.error_codes), jonggrang.code the older finer one."}
        ],
        "errors": [
            {"code": PARSE_ERROR_CODE, "message": "parse error: …", "when": "a line that is not JSON (id null)", "data_code": "invalid_args"},
            {"code": INVALID_REQUEST_CODE, "message": "invalid request: expected a JSON object", "when": "a JSON line that is not an object", "data_code": "invalid_args"},
            {"code": METHOD_NOT_FOUND_CODE, "message": "method not found: <method>", "when": "an unknown method", "data_code": "not_found"},
            {"code": INVALID_PARAMS_CODE, "message": "tools/call: missing tool name", "when": "tools/call without params.name", "data_code": "invalid_args"}
        ]
    })
}

const PARSE_ERROR_CODE: i64 = crate::PARSE_ERROR;
const INVALID_REQUEST_CODE: i64 = crate::INVALID_REQUEST;
const METHOD_NOT_FOUND_CODE: i64 = crate::METHOD_NOT_FOUND;
const INVALID_PARAMS_CODE: i64 = crate::INVALID_PARAMS;

/// [`crate::operator::HOST_ERROR_CODES`] as spec JSON: the `data.code`
/// enum.
pub fn error_codes_spec() -> Value {
    json!({
        "enum": crate::operator::HOST_ERROR_CODES.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        "codes": crate::operator::HOST_ERROR_CODES
            .iter()
            .map(|(c, w)| json!({"code": c, "when": w}))
            .collect::<Vec<_>>(),
        "where": "data.code of an isError: true tools/call result and of a JSON-RPC error's error object; jonggrang.code keeps the older, finer code",
    })
}

pub fn common_errors_spec() -> Value {
    Value::Array(
        COMMON_ERRORS
            .iter()
            .map(|(t, m)| json!({"text": t, "meaning": m}))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn every_tool_has_exactly_one_doc_and_a_known_group() {
        let docs = docs();
        let tools = tool_defs_all();
        for t in &tools {
            let n = docs.iter().filter(|d| d.name == t.name).count();
            assert_eq!(n, 1, "{}: {n} ToolDoc entries", t.name);
        }
        for d in &docs {
            assert!(
                tools.iter().any(|t| t.name == d.name),
                "ToolDoc for unknown tool {}",
                d.name
            );
            assert!(
                GROUPS.iter().any(|(g, _)| *g == d.group),
                "{}: group {}",
                d.name,
                d.group
            );
            assert!(d.format == "json" || d.format == "text", "{}", d.name);
            let _ = example_value(d);
        }
        assert_eq!(tools_spec().len(), tools.len());
    }

    #[test]
    fn output_schemas_fit_their_examples() {
        let spec = tools_spec();
        let mut n = 0;
        for t in &spec {
            let Some(s) = t["result"].get("schema") else {
                continue;
            };
            n += 1;
            assert_eq!(t["result"]["content"], "json", "{}", t["name"]);
            let ex = &t["result"]["example"];
            assert!(
                !ex.is_null(),
                "{}: a typed result needs an example",
                t["name"]
            );
            assert_eq!(schema::violation(ex, s, "$"), None, "{}", t["name"]);
            assert!(s["title"].is_string(), "{}", t["name"]);
        }
        assert_eq!(n, 13);
        // The checker catches a missing key and a wrong type.
        let s = schema::output_schema("grep").unwrap();
        assert!(schema::violation(&json!({"pattern": "x"}), &s, "$").is_some());
        let bad = json!({"pattern": "x", "path": "", "matches": [{"path": "a", "line": "1", "text": ""}], "truncated": false});
        assert!(schema::violation(&bad, &s, "$").unwrap().contains("line"));
    }

    #[test]
    fn confirm_rules_match_the_server() {
        let empty = Map::new();
        for d in docs() {
            use crate::operator::{candi_confirm, PaneKind, Target};
            // candi tools decide per target: the riskiest one counts.
            let server = crate::operator::confirm_reason(d.name, &empty)
                .or_else(|| candi_confirm(d.name, Target::Workspace))
                .or_else(|| candi_confirm(d.name, Target::Tab { holds_other: true }))
                .or_else(|| candi_confirm(d.name, Target::Pane(PaneKind::Shell)));
            let agent_only = candi_confirm(d.name, Target::Tab { holds_other: false })
                .or_else(|| candi_confirm(d.name, Target::Pane(PaneKind::Agent)));
            if d.name == "workspace_close" {
                assert!(agent_only.is_some());
            } else if let Confirm::When(_) = d.confirm {
                assert!(
                    agent_only.is_none(),
                    "{}: conditional, yet always asks",
                    d.name
                );
            }
            match d.confirm {
                Confirm::Always(why) => assert_eq!(server, Some(why), "{}", d.name),
                // conditional ones depend on args or the target pane.
                Confirm::When(_) => {}
                Confirm::Never => assert_eq!(server, None, "{} needs a confirm", d.name),
            }
        }
        let mut dry = Map::new();
        dry.insert("dry_run".into(), json!(true));
        assert!(crate::operator::confirm_reason("task_revert", &dry).is_none());
        assert!(crate::operator::confirm_reason("task_revert", &empty).is_some());
        let mut close = Map::new();
        close.insert("action".into(), json!("close"));
        assert!(crate::operator::confirm_reason("branch", &close).is_some());
        for t in [
            "workspace_close",
            "tab_close",
            "pane_send",
            "pane_keys",
            "pane_write",
            "pane_close",
        ] {
            let d = docs().into_iter().find(|d| d.name == t).unwrap();
            assert_ne!(d.confirm, Confirm::Never, "{t}");
        }
    }

    #[test]
    fn feature_table_names_real_tools() {
        let tools: Vec<&str> = tool_defs_all().iter().map(|t| t.name).collect();
        let mut named = std::collections::HashSet::new();
        for (f, _, api, _) in FEATURES {
            for word in api.split([',', ';', '(', ')', ' ']) {
                let w = word.trim();
                if tools.contains(&w) {
                    named.insert(w.to_string());
                } else if w.contains('_') && !w.contains('.') && !w.contains('/') {
                    assert!(
                        matches!(w, "program_status" | "resume_agents"),
                        "{f}: no tool {w}"
                    );
                }
            }
        }
        for t in tools {
            assert!(named.contains(t), "tool {t} is in no FEATURES row");
        }
    }

    #[test]
    fn modes_follow_read_only_flags() {
        for t in tool_defs_all() {
            let m = modes(&t);
            let listed = crate::operator::list_tools(crate::operator::Mode::ReadOnly)
                .iter()
                .any(|d| d["name"] == t.name);
            assert_eq!(
                m.as_array().unwrap().contains(&json!("read-only")),
                listed,
                "{}",
                t.name
            );
        }
    }
}
