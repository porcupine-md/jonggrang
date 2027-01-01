//! The operator's curated tools (docs/operator-mcp.md). Project and session
//! tools run the jonggrang CLI as the user (`--root <project>`, no `JG_*`
//! identity); board tools reuse the agent server's code in-process with the
//! lead's authority.
use crate::operator::{Operator, ToolSpec, OPERATOR};
use crate::{fmt_err, opt_str, pretty, req_str, tool, Server, ToolOut};
use jg_proto::{AgentNames, Identity, Ledger, Role};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn project_prop() -> Value {
    json!({"type": "string", "description": "Project name (as projects_list shows it) or root path. Optional when only one project is in scope."})
}

/// `props` with `project` added.
fn with_project(props: Value) -> Value {
    let mut p = props;
    if let Value::Object(o) = &mut p {
        o.insert("project".into(), project_prop());
    }
    p
}

fn spec(name: &'static str, read_only: bool, def: Value) -> ToolSpec {
    ToolSpec {
        name,
        read_only,
        def,
    }
}

/// Every operator tool, read-only ones marked.
pub fn defs() -> Vec<ToolSpec> {
    let s = |p: &str| json!({"type": "string", "description": p});
    vec![
        spec("projects_list", true, tool(
            "projects_list",
            "Projects in scope, newest first: name, path, running/stopped, session and workspace (like `jonggrang projects --json`).",
            json!({}), &[])),
        spec("project_open", false, tool(
            "project_open",
            "Open a project in the operator's candi session: starts its team (`jonggrang up`), or focuses its workspace when it already runs, as the candi picker does.",
            json!({"project": s("Project name or root path (a directory).")}), &["project"])),
        spec("project_clone", false, tool(
            "project_clone",
            "Clone a git repository into the projects folder (like `jonggrang projects clone`) and print its path. A clone of the same remote already there is reused.",
            json!({"url": s("https://…, ssh://…, git@host:owner/repo or owner/repo (GitHub).")}), &["url"])),
        spec("project_new", false, tool(
            "project_new",
            "Create a project folder `<projects folder>/<name>` with `git init` (like `jonggrang projects new <name>`) and print its path.",
            json!({"name": s("Folder name (one path component).")}), &["name"])),
        spec("team_up", false, tool(
            "team_up",
            "Start a project's team in the operator's candi session (focuses it when it already runs).",
            with_project(json!({})), &[])),
        spec("team_down", false, tool(
            "team_down",
            "Stop a project's team: close its space (agents, board, viewers); tasks and leases are kept. Needs the user's confirm in control mode.",
            with_project(json!({})), &[])),
        spec("session_list", true, tool(
            "session_list",
            "candi sessions on this machine (name, running, default) and the one in the operator's scope.",
            json!({}), &[])),
        spec("session_move", false, tool(
            "session_move",
            "Move a project's team to another candi session (its space closes here and starts there; tasks and leases are kept). Needs the user's confirm in control mode.",
            with_project(json!({"target": s("The session to move to (`default` is the shared one).")})), &["target"])),
        spec("session_create", false, tool(
            "session_create",
            "Create a named candi session (stopped; it starts when a team is opened in it or someone attaches). Refused for `default`, a name that exists or a session outside the operator's scope.",
            json!({"name": s("Session name: ASCII letters, numbers, '.', '_' and '-'.")}), &["name"])),
        spec("session_rename", false, tool(
            "session_rename",
            "Rename a stopped named candi session. Refused for `default`, the operator's own session, a running session or a new name that exists or is outside the scope.",
            json!({"session": s("The session to rename."), "name": s("Its new name.")}), &["session", "name"])),
        spec("session_kill", false, tool(
            "session_kill",
            "Kill a candi session: its server stops and every pane in it exits (teams there stop; tasks and leases are kept). `delete: true` also removes a named session's directory. Always needs the user's confirm on the host; the default session and the operator's own are asked every time, also in full mode.",
            json!({
                "session": s("The session to kill (`default` is the shared one)."),
                "delete": {"type": "boolean", "description": "Also delete the named session after it stopped (never `default`). Default false."}
            }), &["session"])),
        spec("team_status", true, tool(
            "team_status",
            "A project's board as JSON: tasks, agents, leases and tasks awaiting approval with their review lanes.",
            with_project(json!({})), &[])),
        spec("task_list", true, tool(
            "task_list",
            "A project's tasks (id, title, status, assignee, deps).",
            with_project(json!({"status": s("Only this status: queued, claimed, running, waiting, review, blocked, approval or done.")})), &[])),
        spec("task_get", true, tool(
            "task_get",
            "One task of a project, in full.",
            with_project(json!({"id": s("Task id.")})), &["id"])),
        spec("task_add", false, tool(
            "task_add",
            "Add a task to a project's board (as its lead would): a short kebab-case id, disjoint paths, a real gate in accept, deps for order.",
            with_project(json!({
                "id": s("Short kebab-case id, e.g. \"sidebar-menu\"."),
                "title": s("One line."),
                "goal": s("What done looks like."),
                "paths": {"type": "array", "items": {"type": "string"}, "description": "Globs the task leases."},
                "deps": {"type": "array", "items": {"type": "string"}, "description": "Task ids that must be done first."},
                "accept": s("Gate command run by task_done."),
                "role": s("worker (default), reviewer or lead."),
                "agent": s("Reserve it for this agent."),
                "profile": s("Harness profile."),
                "reviews": {"type": "array", "items": {"type": "string"}, "description": "Review lanes it needs (default: the configured ones)."}
            })), &["title"])),
        spec("task_cancel", false, tool(
            "task_cancel",
            "Drop a task that is no longer needed: its leases are released, its agent goes idle and is told.",
            with_project(json!({
                "task": s("Task id."),
                "reason": s("Why (the agent is told)."),
                "replaced_by": s("The task that replaces it, if any.")
            })), &["task", "reason"])),
        spec("agent_add", false, tool(
            "agent_add",
            "Add an agent to a project's running team.",
            with_project(json!({
                "role": s("worker (default) or reviewer."),
                "harness": s("Agent harness, e.g. claude, pi, codex."),
                "name": s("Display name."),
                "model": s("Model."),
                "effort": s("Effort.")
            })), &[])),
        spec("agent_stop", false, tool(
            "agent_stop",
            "Stop an agent of a project: its pane closes, its task goes back to the queue.",
            with_project(json!({"agent": s("Agent name or id.")})), &["agent"])),
        spec("agent_restart", false, tool(
            "agent_restart",
            "Re-spawn a gone agent with the same id, name, harness and role; a task it holds stays its own.",
            with_project(json!({"agent": s("Agent name or id.")})), &["agent"])),
        spec("agent_prompt", false, tool(
            "agent_prompt",
            "Send a prompt to an agent of a project (typed once it waits idle at its prompt; never into a dialog or a busy agent). With `queue` (the default while the agent is working or waiting on a question) it goes into the project's prompt queue instead and the board types it once the agent is idle: the result names its queued_id (agent_prompt_list, agent_prompt_cancel, agent_prompt_send_now).",
            with_project(json!({
                "agent": s("Agent name or id."),
                "text": s("The prompt."),
                "queue": {"type": "boolean", "description": "Queue it for delivery when the agent is idle. Default: true while the agent is working or needs input, else false (typed now)."},
                "answer": {"type": "boolean", "description": "With queue: it answers the agent's question, so it is also delivered while the agent needs input. Default false."},
                "wait": {"type": "integer", "description": "Seconds to wait for a starting agent. Default 20."}
            })), &["agent", "text"])),
        spec("review_list", true, tool(
            "review_list",
            "A project's approval queue: tasks awaiting approval (oldest first) with their review lanes and the reviewer of each lane, and the team's reviewers with the lane each works.",
            with_project(json!({})), &[])),
        spec("review_approve", false, tool(
            "review_approve",
            "Approve a task awaiting approval: it becomes done (every lane counted approved), with the user's authority.",
            with_project(json!({"task": s("Task id."), "note": s("Optional note.")})), &["task"])),
        spec("review_reject", false, tool(
            "review_reject",
            "Reject a task awaiting approval: it is queued again for its assignee (commit kept), who is told the reason.",
            with_project(json!({"task": s("Task id."), "reason": s("What to fix.")})), &["task", "reason"])),
    ]
}

/// Run tool `name` (already gated).
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> ToolOut {
    match name {
        "projects_list" => Ok(pretty(&json!({
            "session": op.cfg.session,
            "projects": projects_in_scope(op)?,
        }))),
        "session_list" => session_list(op),
        "project_open" => {
            let root = resolve(op, args, true)?;
            up(op, &root)
        }
        "team_up" => {
            let root = resolve(op, args, false)?;
            up(op, &root)
        }
        "team_down" => {
            let root = resolve(op, args, false)?;
            op.confirm(name, crate::operator::confirm_reason(name, args))?;
            cli_at(op, &root, &["down", "--yes", "--json"])
        }
        "session_move" => {
            let root = resolve(op, args, false)?;
            let target = req_str(args, "target")?;
            if !op.cfg.allows_session(target.trim()) {
                return Err(format!("session {target} is not shared by this operator"));
            }
            op.confirm(name, crate::operator::confirm_reason(name, args))?;
            cli_at(
                op,
                &root,
                &["session", "move", "--yes", "--json", "--", target.as_str()],
            )
        }
        "session_create" => session_create(op, args),
        "session_rename" => session_rename(op, args),
        "session_kill" => session_kill(op, args),
        "project_clone" => project_clone(op, args),
        "project_new" => project_new(op, args),
        "agent_add" => agent_add(op, args),
        "agent_stop" | "agent_restart" => {
            let root = resolve(op, args, false)?;
            let agent = req_str(args, "agent")?;
            let cmd = name.trim_start_matches("agent_");
            // The project's own candi session, not the connection's.
            crate::operator_candi::root_session(op, &root)?;
            cli_at(op, &root, &["agent", cmd, "--json", "--", agent.as_str()])
        }
        "agent_prompt" => {
            let root = resolve(op, args, false)?;
            let agent = req_str(args, "agent")?;
            let text = req_str(args, "text")?;
            let queue = match crate::operator_agents::opt_bool(args, "queue")? {
                Some(q) => q,
                None => crate::operator_agents::busy(&root, &agent),
            };
            if queue {
                return crate::operator_agents::enqueue(&Board::open(&root)?, args);
            }
            // Typed in now: the project's candi session must run (a queued
            // prompt waits in the ledger and needs none).
            crate::operator_candi::root_session(op, &root)?;
            let wait = match args.get("wait") {
                None | Some(Value::Null) => 20,
                Some(v) => v.as_u64().ok_or("wait must be a whole number of seconds")?,
            };
            let wait = wait.to_string();
            cli_at(
                op,
                &root,
                &[
                    "pane",
                    "prompt",
                    "--json",
                    "--wait",
                    wait.as_str(),
                    "--",
                    agent.as_str(),
                    text.as_str(),
                ],
            )
        }
        "team_status" => board(op, args, |p| team_status(&p.ledger)),
        "review_list" => board(op, args, |p| review_list(&p.ledger)),
        "task_list" => board(op, args, |p| {
            p.with_server(|srv| {
                let mut a = args.clone();
                a.remove("project");
                Ok(pretty(&Value::Array(srv.task_rows(&a)?)))
            })
        }),
        "task_get" | "task_add" | "task_cancel" => {
            board(op, args, |p| p.with_server(|srv| reuse(srv, name, args)))
        }
        "review_approve" => board(op, args, |p| {
            use crate::tools_review as rv;
            let id = req_str(args, "task")?;
            let note = opt_str(args, "note")?;
            let who = rv::Reviewer::Lead(OPERATOR.into());
            let a = rv::approve(&p.ledger, &who, &id, None, note.as_deref())?;
            Ok(rv::approved_text(&a))
        }),
        "review_reject" => board(op, args, |p| {
            use crate::tools_review as rv;
            let id = req_str(args, "task")?;
            let reason = req_str(args, "reason")?;
            let who = rv::Reviewer::Lead(OPERATOR.into());
            let r = rv::reject(&p.ledger, &p.inbox, &who, &id, None, &reason)?;
            Ok(rv::rejected_text(&r))
        }),
        _ => crate::operator_plan::call(op, name, args)
            .or_else(|| crate::operator_candi::call(op, name, args))
            .or_else(|| crate::operator_files::call(op, name, args))
            .or_else(|| crate::operator_host::call(op, name, args))
            .or_else(|| crate::operator_agents::call(op, name, args))
            .or_else(|| crate::operator_leases::call(op, name, args))
            .unwrap_or_else(|| Err(format!("unknown tool: {name}"))),
    }
}

/// The agent server's own tool code, run as the team's lead.
fn reuse(srv: &Server, name: &str, args: &Map<String, Value>) -> ToolOut {
    let mut a = args.clone();
    a.remove("project");
    srv.call(name, &a)
        .unwrap_or_else(|| Err(format!("unknown tool: {name}")))
}

/// `jonggrang --root <root> args…`.
fn cli_at(op: &Operator, root: &Path, args: &[&str]) -> ToolOut {
    let mut argv = vec!["--root".to_string(), root.display().to_string()];
    argv.extend(args.iter().map(|s| s.to_string()));
    (op.cli)(&argv)
}

fn up(op: &Operator, root: &Path) -> ToolOut {
    cli_at(
        op,
        root,
        &[
            "up",
            "--session",
            op.cfg.session.as_str(),
            "--no-interactive",
            "--json",
        ],
    )
}

fn json_out(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("unexpected output from jonggrang: {e}"))
}

/// `jonggrang projects --json`: every recorded project.
fn all_projects(op: &Operator) -> Result<Vec<Value>, String> {
    let v = json_out(&(op.cli)(&["projects".into(), "--json".into()])?)?;
    Ok(v.get("projects")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// `jonggrang projects --json`, only the projects in scope: in the project
/// allowlist and, with allowed sessions, living in one of them.
pub(crate) fn projects_in_scope(op: &Operator) -> Result<Vec<Value>, String> {
    Ok(all_projects(op)?
        .into_iter()
        .filter(|p| {
            p.get("path")
                .and_then(Value::as_str)
                .is_some_and(|path| op.cfg.allows(Path::new(path)))
                && op.cfg.allows_project_session(p)
        })
        .collect())
}

/// With allowed sessions: is `root` a recorded project, and is it in scope?
/// `None`: not recorded (or no session limit).
fn recorded_in_scope(op: &Operator, root: &Path) -> Result<Option<bool>, String> {
    if op.cfg.sessions.is_empty() {
        return Ok(None);
    }
    let same = |p: &Value| {
        p.get("path").and_then(Value::as_str).is_some_and(|path| {
            std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path)) == root
        })
    };
    let all = all_projects(op)?;
    Ok(all
        .iter()
        .find(|p| same(p))
        .map(|p| op.cfg.allows_project_session(p)))
}

fn session_list(op: &Operator) -> ToolOut {
    let argv: Vec<String> = ["runtime", "session", "list", "--json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let v = json_out(&(op.cli)(&argv)?)?;
    // Only what an operator needs: no socket or config paths.
    let sessions: Vec<Value> = v
        .get("sessions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|s| {
            s.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| op.cfg.allows_session(n))
        })
        .map(|s| {
            json!({
                "name": s.get("name"),
                "running": s.get("running"),
                "default": s.get("default"),
            })
        })
        .collect();
    Ok(pretty(
        &json!({"scope": op.cfg.session, "sessions": sessions}),
    ))
}

/// `jonggrang runtime session <args…> --json`, its JSON reply.
fn runtime_session(op: &Operator, args: &[&str]) -> Result<Value, String> {
    let mut argv: Vec<String> = vec!["runtime".into(), "session".into()];
    argv.extend(args.iter().map(|s| s.to_string()));
    json_out(&(op.cli)(&argv)?)
}

/// A `SessionInfo` as an operator sees it: no socket or config paths.
fn session_view(s: Option<&Value>) -> Value {
    let s = s.cloned().unwrap_or(Value::Null);
    json!({"name": s.get("name"), "running": s.get("running"), "default": s.get("default")})
}

/// A session name argument, trimmed and in the operator's scope.
fn session_arg(op: &Operator, args: &Map<String, Value>, key: &str) -> Result<String, String> {
    let name = req_str(args, key)?.trim().to_string();
    if name.is_empty() {
        return Err(format!("{key} must not be empty"));
    }
    if !op.cfg.allows_session(&name) {
        return Err(format!("session {name} is not shared by this operator"));
    }
    Ok(name)
}

/// With a project allowlist: refuse when session `name` hosts a project
/// outside it (running there, or stopped with it as `last_session`), so a
/// project-scoped operator cannot stop or rename another project's team.
fn session_holds_only_scoped_projects(op: &Operator, name: &str) -> Result<(), String> {
    if op.cfg.projects.is_empty() {
        return Ok(());
    }
    for p in all_projects(op)? {
        let running = p.get("running").and_then(Value::as_bool) == Some(true);
        let host = if running {
            p.get("session")
        } else {
            p.get("last_session")
        };
        if host.and_then(Value::as_str) != Some(name) {
            continue;
        }
        let path = p.get("path").and_then(Value::as_str);
        if path.is_some_and(|path| op.cfg.allows(Path::new(path))) {
            continue;
        }
        let label = p
            .get("name")
            .and_then(Value::as_str)
            .or(path)
            .unwrap_or("(unnamed)");
        return Err(format!(
            "session {name} holds project {label} outside this operator's scope"
        ));
    }
    Ok(())
}

fn session_create(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let name = session_arg(op, args, "name")?;
    if name == DEFAULT_SESSION {
        return Err("the default session always exists".into());
    }
    let v = runtime_session(op, &["create", "--json", "--", name.as_str()])?;
    Ok(pretty(
        &json!({"created": true, "session": session_view(v.get("session"))}),
    ))
}

fn session_rename(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let from = session_arg(op, args, "session")?;
    let to = session_arg(op, args, "name")?;
    if from == DEFAULT_SESSION || to == DEFAULT_SESSION {
        return Err("the default session cannot be renamed".into());
    }
    if from == op.cfg.session {
        return Err(format!(
            "session {from} is this operator's own session; it cannot be renamed through it"
        ));
    }
    session_holds_only_scoped_projects(op, &from)?;
    let v = runtime_session(op, &["rename", "--json", "--", from.as_str(), to.as_str()])?;
    Ok(pretty(&json!({
        "renamed": true,
        "from": from,
        "session": session_view(v.get("session")),
    })))
}

fn session_kill(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let name = session_arg(op, args, "session")?;
    let delete = match args.get("delete") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or("delete must be true or false")?,
    };
    if delete && name == DEFAULT_SESSION {
        return Err("the default session cannot be deleted".into());
    }
    session_holds_only_scoped_projects(op, &name)?;
    if name == DEFAULT_SESSION {
        op.confirm_always("session_kill", "kills the user's default candi session")?;
    } else if name == op.cfg.session {
        op.confirm_always("session_kill", "kills the operator's own candi session")?;
    } else {
        op.confirm(
            "session_kill",
            crate::operator::confirm_reason("session_kill", args),
        )?;
    }
    let stopped = runtime_session(op, &["stop", "--json", "--", name.as_str()]);
    if !delete {
        let v = stopped?;
        return Ok(pretty(
            &json!({"killed": true, "session": session_view(v.get("session"))}),
        ));
    }
    // With delete, a session that was not running is deleted all the same
    // (delete itself refuses a running one).
    let deleted =
        runtime_session(op, &["delete", "--json", "--", name.as_str()]).map_err(
            |e| match &stopped {
                Err(s) => format!("{s}; {e}"),
                Ok(_) => e,
            },
        )?;
    Ok(pretty(&json!({
        "killed": stopped.is_ok(),
        "deleted": true,
        "session": session_view(deleted.get("session")),
    })))
}

/// The default candi session's name.
const DEFAULT_SESSION: &str = "default";

/// The project a call names (`project`: name or path), in scope. Without
/// one: the only allowlisted project, else the only in-scope project
/// running in the operator's session. `any_dir`: a path need not be a
/// recorded project (project_open).
pub(crate) fn resolve(
    op: &Operator,
    args: &Map<String, Value>,
    any_dir: bool,
) -> Result<PathBuf, String> {
    let root = match opt_str(args, "project")?.filter(|s| !s.trim().is_empty()) {
        Some(p) if p.contains('/') || p.starts_with('~') => {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let path = match (p.strip_prefix("~/"), home) {
                (Some(rest), Some(h)) => h.join(rest),
                _ => PathBuf::from(&p),
            };
            let path = std::fs::canonicalize(&path).map_err(|_| refuse_unknown(&p))?;
            if !path.is_dir() {
                return Err(format!("{p} is not a directory"));
            }
            if !any_dir && !path.join(".jonggrang").is_dir() && !op.cfg.allows(&path) {
                return Err(refuse_unknown(&p));
            }
            match recorded_in_scope(op, &path)? {
                Some(false) => return Err(refuse_unknown(&p)),
                None if !any_dir && !op.cfg.sessions.is_empty() => return Err(refuse_unknown(&p)),
                _ => {}
            }
            path
        }
        Some(name) => {
            let hits: Vec<PathBuf> = projects_in_scope(op)?
                .iter()
                .filter(|v| v.get("name").and_then(Value::as_str) == Some(name.as_str()))
                .filter_map(|v| v.get("path").and_then(Value::as_str).map(PathBuf::from))
                .collect();
            match hits.as_slice() {
                [one] => one.clone(),
                [] => return Err(refuse_unknown(&name)),
                _ => {
                    return Err(format!(
                        "more than one project is named {name}: pass its path ({})",
                        hits.iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                }
            }
        }
        None => default_project(op)?,
    };
    if !op.cfg.allows(&root) {
        return Err(refuse_unknown(&root.display().to_string()));
    }
    op.touched.replace(Some(root.clone()));
    Ok(root)
}

fn refuse_unknown(what: &str) -> String {
    format!("no project {what} in this operator's scope (see projects_list)")
}

fn default_project(op: &Operator) -> Result<PathBuf, String> {
    if let [one] = op.cfg.projects.as_slice() {
        if recorded_in_scope(op, one)? == Some(false) {
            return Err(refuse_unknown(&one.display().to_string()));
        }
        return Ok(one.clone());
    }
    let running: Vec<PathBuf> = projects_in_scope(op)?
        .iter()
        .filter(|v| v.get("session").and_then(Value::as_str) == Some(op.cfg.session.as_str()))
        .filter(|v| v.get("running").and_then(Value::as_bool) == Some(true))
        .filter_map(|v| v.get("path").and_then(Value::as_str).map(PathBuf::from))
        .collect();
    match running.as_slice() {
        [one] => Ok(one.clone()),
        _ => Err("pass project: more than one project (or none) is in scope".into()),
    }
}

/// One project's ledger and inbox.
pub(crate) struct Board {
    pub(crate) root: PathBuf,
    pub(crate) ledger: jg_core::SqliteLedger,
    pub(crate) inbox: jg_link::SqliteInbox,
}

impl Board {
    pub(crate) fn open(root: &Path) -> Result<Board, String> {
        if !root.join(".jonggrang").is_dir() {
            return Err(format!(
                "{} has no jonggrang board yet: team_up / project_open sets it up",
                root.display()
            ));
        }
        Ok(Board {
            root: root.to_path_buf(),
            ledger: jg_core::SqliteLedger::open(root).map_err(fmt_err)?,
            inbox: jg_link::SqliteInbox::open(root).map_err(fmt_err)?,
        })
    }

    /// The agent server over this board, as the team's lead.
    pub(crate) fn with_server<T>(&self, f: impl FnOnce(&Server) -> T) -> T {
        let id = Identity {
            agent: Some(OPERATOR.into()),
            role: Some(Role::Lead),
            root: self.root.clone(),
        };
        let srv = Server {
            id: &id,
            ledger: &self.ledger,
            inbox: &self.inbox,
            deliver: None,
            probe: None,
            watch: crate::stale::ExeWatch::current(),
        };
        f(&srv)
    }
}

pub(crate) fn board(
    op: &Operator,
    args: &Map<String, Value>,
    f: impl FnOnce(&Board) -> ToolOut,
) -> ToolOut {
    let root = resolve(op, args, false)?;
    f(&Board::open(&root)?)
}

/// The board as JSON: tasks, agents, leases, approvals.
pub(crate) fn team_status(l: &jg_core::SqliteLedger) -> ToolOut {
    let names = AgentNames::of(l);
    let tasks = l.list_tasks(None).map_err(fmt_err)?;
    let usage = agent_usage(l)?;
    let states: std::collections::HashMap<String, jg_core::agentstate::AgentStateRow> = l
        .agent_states()
        .map_err(fmt_err)?
        .into_iter()
        .map(|r| (r.agent.clone(), r))
        .collect();
    let last_tools = l.last_tools().map_err(fmt_err)?;
    let runtimes = l.agent_runtimes().map_err(fmt_err)?;
    let agents: Vec<Value> = l
        .list_agents()
        .map_err(fmt_err)?
        .iter()
        .map(|a| {
            let m = l.agent_model(&a.id).unwrap_or_default();
            let budget = jg_hook::agent_budget(l.root(), &a.id, m.model.as_deref()).tokens as f32;
            let task = tasks
                .iter()
                .find(|t| t.status.is_active() && t.assignee.as_deref() == Some(a.id.as_str()))
                .map(|t| t.id.clone());
            let tokens = context_tokens(a, budget);
            let st = states.get(&a.id);
            let needs_input = st
                .filter(|r| r.state == jg_core::agentstate::AgentState::NeedsInput)
                .map(|r| needs_input_json(&r.detail));
            let rt = runtimes.get(&a.id).cloned().unwrap_or_default();
            let model = rt.live_model.clone().or_else(|| m.model.clone());
            json!({"id": a.id, "name": a.name, "role": a.role.as_str(), "kind": a.kind,
                   "harness": a.kind, "model": model, "launch_model": m.model,
                   "permission_mode": rt.permission_mode, "effort": m.effort,
                   "profile": m.profile, "focus": m.focus,
                   "status": a.status, "context_used": a.context_used,
                   "context_tokens": tokens,
                   "context_budget": tokens.map(|_| budget as u64),
                   "pane": a.pane_id,
                   "task": task, "last_seen": a.last_seen,
                   "state": st.map(|r| r.state.as_str()),
                   "state_since": st.map(|r| r.since),
                   "needs_input": needs_input,
                   "last_tool": last_tools.get(&a.id),
                   "usage": usage.get(&a.id).map(usage_json)})
        })
        .collect();
    let leases: Vec<Value> = l
        .leases()
        .map_err(fmt_err)?
        .iter()
        .map(|x| json!({"glob": x.glob, "task": x.task_id, "holder": names.name(&x.holder)}))
        .collect();
    let approvals = crate::tools_review::awaiting(l)?;
    let metas = l.task_metas().map_err(fmt_err)?;
    let tasks: Vec<Value> = tasks
        .iter()
        .map(|t| {
            let m = metas.get(&t.id).cloned().unwrap_or_default();
            let mut v = json!({"id": t.id, "title": t.title, "status": t.status.as_str(),
                               "claimed_at": m.claimed_at, "commit": m.commit, "files": m.files});
            if let Some(a) = &t.assignee {
                v["assignee"] = json!(names.name(a));
            }
            if !t.deps.is_empty() {
                v["deps"] = json!(t.deps);
            }
            v
        })
        .collect();
    Ok(pretty(&json!({
        "project": l.root().display().to_string(),
        "tasks": tasks,
        "agents": agents,
        "leases": leases,
        "approvals": approvals,
    })))
}

/// Context tokens a Claude agent has used: `context_used` times the
/// project's budget, as `jonggrang status --json` (jg-cli board.rs
/// `context_tokens`) computes it. `None` for other harnesses or when
/// nothing was reported.
fn context_tokens(a: &jg_proto::AgentInfo, budget: f32) -> Option<u64> {
    let c = a.context_used?;
    (a.kind == "claude").then(|| (c.max(0.0) * budget).round() as u64)
}

/// Tokens and cost per agent id, summed over its tasks.
fn agent_usage(
    l: &dyn Ledger,
) -> Result<std::collections::HashMap<String, jg_proto::Usage>, String> {
    let mut m: std::collections::HashMap<String, jg_proto::Usage> = Default::default();
    for r in l.usage_totals().map_err(fmt_err)? {
        let e = m.entry(r.agent).or_default();
        *e = e.add(&r.usage);
    }
    Ok(m)
}

fn usage_json(u: &jg_proto::Usage) -> Value {
    json!({"input": u.input, "output": u.output, "cache_read": u.cache_read,
           "cache_write": u.cache_write, "tokens": u.tokens(), "cost_usd": u.cost_usd})
}

/// `review_list`: the approval queue (oldest first, each task's lanes with
/// the reviewer that claimed or approved each) and the team's reviewers
/// with the lane each works.
pub(crate) fn review_list(l: &jg_core::SqliteLedger) -> ToolOut {
    let approvals = crate::tools_review::awaiting(l)?;
    let tasks = l.list_tasks(None).map_err(fmt_err)?;
    let reviewers: Vec<Value> = l
        .list_agents()
        .map_err(fmt_err)?
        .iter()
        .filter(|a| a.role == Role::Reviewer && a.status != "gone")
        .map(|a| {
            let m = l.agent_model(&a.id).unwrap_or_default();
            let task = tasks
                .iter()
                .find(|t| t.status.is_active() && t.assignee.as_deref() == Some(a.id.as_str()))
                .map(|t| t.id.clone());
            json!({"id": a.id, "name": a.name, "lane": m.focus(), "harness": a.kind,
                   "status": a.status, "task": task})
        })
        .collect();
    Ok(pretty(&json!({
        "project": l.root().display().to_string(),
        "approvals": approvals,
        "reviewers": reviewers,
    })))
}

/// Refuse a destination outside the allowlist.
fn check_dest(op: &Operator, dest: &Path) -> Result<(), String> {
    if op.cfg.projects.is_empty() || op.cfg.projects.iter().any(|p| p == dest) {
        Ok(())
    } else {
        Err(format!(
            "refused: {} is outside this operator's project allowlist",
            dest.display()
        ))
    }
}

fn project_clone(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let url = req_str(args, "url")?;
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    if !op.cfg.projects.is_empty() {
        let plan = json_out(&(op.cli)(&s(&[
            "projects",
            "clone",
            "--dry-run",
            "--json",
            "--",
            &url,
        ]))?)?;
        let dest = plan
            .get("path")
            .and_then(Value::as_str)
            .ok_or("unexpected output from jonggrang: no path")?;
        check_dest(op, Path::new(dest))?;
    }
    (op.cli)(&s(&["projects", "clone", "--json", "--", &url]))
}

fn project_new(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let name = req_str(args, "name")?;
    if name.is_empty() || name.contains('/') || name == "." || name == ".." || name.starts_with('-')
    {
        return Err("name must be one folder name".into());
    }
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    if !op.cfg.projects.is_empty() {
        let dir = json_out(&(op.cli)(&s(&["projects", "dir", "--json"]))?)?;
        let dir = dir
            .get("dir")
            .and_then(Value::as_str)
            .ok_or("unexpected output from jonggrang: no dir")?;
        check_dest(op, &Path::new(dir).join(&name))?;
    }
    (op.cli)(&s(&["projects", "new", "--json", "--", &name]))
}

fn agent_add(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let role = opt_str(args, "role")?.unwrap_or_else(|| "worker".into());
    if role != "worker" && role != "reviewer" {
        return Err("role must be worker or reviewer".into());
    }
    let mut argv: Vec<String> = vec!["agent".into(), "add".into(), "--role".into(), role];
    if let Some(h) = opt_str(args, "harness")?.filter(|s| !s.trim().is_empty()) {
        if !jg_hook::harness::KINDS.contains(&h.as_str()) {
            return Err(format!("harness must be {}", jg_hook::harness::or_list()));
        }
        argv.push("--harness".into());
        argv.push(h);
    }
    for key in ["name", "model", "effort"] {
        if let Some(v) = opt_str(args, key)?.filter(|s| !s.trim().is_empty()) {
            argv.push(format!("--{key}"));
            argv.push(v);
        }
    }
    argv.push("--json".into());
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    cli_at(op, &root, &refs)
}

/// team_status's `needs_input` for a needs_input agent: the question, its
/// kind, the tool call it is about and the answers (`answer_keys`:
/// deprecated, the keys of `options`).
pub(crate) fn needs_input_json(d: &jg_core::agentstate::StateDetail) -> Value {
    json!({"kind": d.kind.as_deref().unwrap_or("question"), "text": d.text,
           "tool": d.tool, "target": d.target, "options": d.options,
           "options_source": d.options_source, "dialog": d.dialog,
           "answer_keys": d.answer_keys, "pending": d.pending})
}
