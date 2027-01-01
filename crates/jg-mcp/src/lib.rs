//! MCP server over stdio (JSON-RPC 2.0, newline-delimited). See docs/architecture.md.
//!
//! Hand-rolled: one JSON-RPC message per line on `input`, one reply per line on
//! `output`. Notifications (no `id`) get no reply. Tool failures are reported
//! as `isError: true` tool results so the agent sees them; only protocol
//! problems become JSON-RPC errors.
use jg_proto::*;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

/// Optional live delivery: when a message is sent to an idle agent, prompt it.
pub type Deliver<'a> = &'a dyn Fn(&str, &str) -> Result<()>;

/// Optional runtime access for liveness: called on each `link_list`, it
/// returns the runtime (candi) when reachable, `None` otherwise. Asked per
/// call because candi may start or stop while the server runs.
pub type Probe<'a> = &'a dyn Fn() -> Option<Box<dyn jg_runtime::PaneProbe>>;

/// Protocol versions this server speaks, newest first.
// Feature tool modules: each has `defs()` (appended to `tool_defs`) and
// `call()` (tried after the core tools), so features do not share this file.
mod stale;
pub use stale::build_commit_label;
pub mod operator;
mod operator_agents;
mod operator_candi;
pub mod operator_confirm;
mod operator_events;
mod operator_files;
mod operator_host;
mod operator_leases;
pub mod operator_pane_stream;
mod operator_plan;
mod operator_seen;
pub mod operator_spec;
pub mod operator_startup;
mod operator_tools;
mod operator_tty;
mod tools_agent;
mod tools_cancel;
mod tools_handoff;
mod tools_lease;
mod tools_note;
mod tools_pane;
mod tools_peer;
pub mod tools_review;
pub mod webhook;

pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// How long a rename waits for a just-started agent before candi accepts
/// its new name (`agent_launch_pending`).
pub const RENAME_READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

/// What [`rename_and_tell`] did: the renamed agent, and a warning when the
/// candi label could not be updated (the rename itself still holds).
pub struct Renamed {
    pub info: AgentInfo,
    pub warning: Option<String>,
}

/// Ledger rename plus the two announcements: the ledger is the source of
/// truth, so they always happen first. `candi`, when the team is running,
/// then renames the pane label and the candi agent name, waiting up to
/// [`RENAME_READY_TIMEOUT`] for an agent that is still starting; failing
/// that is a warning, not an error. The old name stays an alias (that is
/// `Ledger::rename_agent`).
pub fn rename_and_tell(
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    from: &str,
    who: &str,
    new_name: &str,
    candi: Option<&jg_runtime::Candi>,
) -> Result<Renamed> {
    rename_and_tell_within(
        ledger,
        inbox,
        from,
        who,
        new_name,
        candi,
        RENAME_READY_TIMEOUT,
    )
}

/// [`rename_and_tell`] with the candi wait bounded by `ready_timeout`.
pub fn rename_and_tell_within(
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    from: &str,
    who: &str,
    new_name: &str,
    candi: Option<&jg_runtime::Candi>,
    ready_timeout: std::time::Duration,
) -> Result<Renamed> {
    let before = ledger.get_agent(who)?;
    let old = before.name.clone();
    let info = ledger.rename_agent(who, new_name)?;
    if old != info.name {
        let team = format!(
            "{old} is now {} (id {}); messages to {old} still arrive",
            info.name, info.id
        );
        let _ = inbox.send(from, BROADCAST, &team);
        let self_msg = format!(
            "You were renamed: your name is now {} (id {} unchanged). Sign messages and refer to yourself as {}.",
            info.name, info.id, info.name
        );
        inbox.send(from, &info.id, &self_msg)?;
    }
    let warning = match (candi, info.pane_id.as_deref()) {
        (Some(h), Some(pane)) => h
            .relabel_agent(
                pane,
                &info.name,
                ready_timeout,
                std::time::Duration::from_millis(500),
            )
            .err()
            .map(|e| format!("candi label of pane {pane} not updated: {e}")),
        _ => None,
    };
    Ok(Renamed { info, warning })
}

/// Serve until EOF on `input`, without runtime liveness (`link_list` shows
/// the ledger's statuses).
pub fn serve(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
) -> Result<()> {
    serve_live(input, output, id, ledger, inbox, deliver, None)
}

/// [`serve`] with `probe`: `link_list` then reports candi's live status
/// (`gone` for a closed pane), exactly like the board and `jonggrang link list`.
pub fn serve_live(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
    probe: Option<Probe>,
) -> Result<()> {
    let watch = stale::ExeWatch::current();
    serve_watched(input, output, id, ledger, inbox, deliver, probe, watch)
}

/// The caller's role is its agent's ledger row, whatever the caller was
/// given (e.g. a spoofed `JG_ROLE`). An agent without a row keeps the given
/// role: the CLI already took it from the ledger, or there is none.
fn ledger_role(id: &Identity, ledger: &dyn Ledger) -> Identity {
    let mut id = id.clone();
    if let Some(row) = id.agent.as_deref().and_then(|a| ledger.get_agent(a).ok()) {
        id.role = Some(row.role);
    }
    id
}

/// [`serve_live`] watching `watch` for a replaced binary (tests inject one).
#[allow(clippy::too_many_arguments)]
pub(crate) fn serve_watched(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
    probe: Option<Probe>,
    watch: stale::ExeWatch,
) -> Result<()> {
    let id = &ledger_role(id, ledger);
    let server = Server {
        id,
        ledger,
        inbox,
        deliver,
        probe,
        watch,
    };
    let mut line = String::new();
    loop {
        line.clear();
        let n = input
            .read_line(&mut line)
            .map_err(|e| Error::Other(format!("stdin: {e}")))?;
        if n == 0 {
            return Ok(());
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(text) {
            Ok(msg) => server.handle(msg),
            Err(e) => Some(error_reply(
                Value::Null,
                PARSE_ERROR,
                &format!("parse error: {e}"),
            )),
        };
        if let Some(reply) = reply {
            let mut s =
                serde_json::to_string(&reply).map_err(|e| Error::Other(format!("encode: {e}")))?;
            s.push('\n');
            output
                .write_all(s.as_bytes())
                .and_then(|_| output.flush())
                .map_err(|e| Error::Other(format!("stdout: {e}")))?;
        }
    }
}

fn ok_reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error_reply(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Outcome of one tool: Ok text, or Err text shown with `isError: true`.
pub(crate) type ToolOut = std::result::Result<String, String>;

/// Binary the lead tools shell out to. Tests set `JONGGRANG_BIN` to a script.
/// After a reinstall Linux reports the running exe as "/…/jonggrang
/// (deleted)": the new file at the same path is used, else `jonggrang` on PATH.
pub(crate) fn jonggrang_exe() -> std::path::PathBuf {
    std::env::var_os("JONGGRANG_BIN")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| stale::live_exe(&p))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("jonggrang"))
}

pub(crate) fn run_jonggrang(args: &[impl AsRef<std::ffi::OsStr>]) -> ToolOut {
    run_exe(
        &jonggrang_exe(),
        Some(std::path::Path::new("jonggrang")),
        args,
        &[],
    )
}

/// Run `exe args` with `env` added and turn its output into a [`ToolOut`].
/// When `exe` cannot be found (the binary was moved or deleted after this
/// server started) `fallback` (`jonggrang` on PATH) is tried once. A spawn
/// error names every path tried, so a missing binary is visible.
pub(crate) fn run_exe(
    exe: &std::path::Path,
    fallback: Option<&std::path::Path>,
    args: &[impl AsRef<std::ffi::OsStr>],
    env: &[(&str, &str)],
) -> ToolOut {
    let run = |p: &std::path::Path| {
        let mut c = std::process::Command::new(p);
        c.args(args.iter().map(|a| a.as_ref()));
        for (k, v) in env {
            c.env(k, v);
        }
        c.output()
    };
    let out = match run(exe) {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let first = format!("cannot run {}: {e}", exe.display());
            match fallback.filter(|f| *f != exe) {
                Some(f) => run(f).map_err(|e2| {
                    format!(
                        "jonggrang: {first}; nor {}: {e2}. The jonggrang binary was moved or \
                         deleted after this MCP server started: reinstall it, or restart this \
                         agent's MCP server (Claude Code: /mcp)",
                        f.display()
                    )
                })?,
                None => return Err(format!("jonggrang: {first}")),
            }
        }
        Err(e) => return Err(format!("jonggrang: cannot run {}: {e}", exe.display())),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if stdout.is_empty() {
            "(ok)".into()
        } else {
            stdout
        })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}

pub(crate) struct Server<'a> {
    pub(crate) id: &'a Identity,
    pub(crate) ledger: &'a dyn Ledger,
    pub(crate) inbox: &'a dyn Inbox,
    pub(crate) deliver: Option<Deliver<'a>>,
    pub(crate) probe: Option<Probe<'a>>,
    pub(crate) watch: stale::ExeWatch,
}

/// Appended to a `task_wait {on}` reply: the gate re-runs isolated, so
/// another task's uncommitted work is no reason to wait.
const WAIT_ISOLATED_HINT: &str = "\nNote: your gate runs isolated; other tasks' WIP doesn't \
     affect it. If you're waiting only because a local check fails in their files, call \
     task_done instead.";

impl Server<'_> {
    fn handle(&self, msg: Value) -> Option<Value> {
        let Value::Object(obj) = msg else {
            return Some(error_reply(
                Value::Null,
                INVALID_REQUEST,
                "invalid request: expected a JSON object",
            ));
        };
        let rpc_id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // A response from the client (result/error without method): ignore.
            if rpc_id.is_some() && (obj.contains_key("result") || obj.contains_key("error")) {
                return None;
            }
            return Some(error_reply(
                rpc_id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "invalid request: missing method",
            ));
        };
        // Notification: never reply.
        let rpc_id = rpc_id?;
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => ok_reply(rpc_id, self.initialize(&params)),
            "ping" => ok_reply(rpc_id, json!({})),
            "tools/list" => ok_reply(rpc_id, json!({ "tools": tool_defs() })),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error_reply(
                        rpc_id,
                        INVALID_PARAMS,
                        "tools/call: missing tool name",
                    ));
                };
                let empty = Map::new();
                let args = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                let stale = self.watch.is_stale();
                if stale && self.watch.first_notice() {
                    self.tell_lead_stale();
                }
                // A stale server's task_done runs when the installed binary is
                // this release or newer (its gate/commit code is not behind);
                // an older or unknown one is refused unless allow_stale.
                let mut accepted = None;
                let out = if stale
                    && name == "task_done"
                    && args.get("allow_stale").and_then(Value::as_bool) != Some(true)
                {
                    match self.watch.installed_verdict(self.ledger.root()) {
                        stale::Verdict::Accept(why) => {
                            accepted = Some(why);
                            self.call(name, args)
                        }
                        stale::Verdict::Refuse(why) => Some(Err(format!(
                            "task_done refused: {why}, so this agent's gate/commit code may \
                             differ from the installed one. Ask the lead to restart you, or pass \
                             allow_stale: true to run it anyway."
                        ))),
                    }
                } else {
                    self.call(name, args)
                };
                match out {
                    Some(out) => {
                        let (mut text, is_error) = match out {
                            Ok(t) => (t, false),
                            Err(t) => (t, true),
                        };
                        if let Some(why) = accepted {
                            text = format!("task_done ran on the old server: {why}.\n{text}");
                        }
                        if stale {
                            text = format!("{}\n{text}", stale::STALE_WARNING);
                        }
                        ok_reply(
                            rpc_id,
                            json!({
                                "content": [{"type": "text", "text": text}],
                                "isError": is_error,
                            }),
                        )
                    }
                    None => error_reply(rpc_id, INVALID_PARAMS, &format!("unknown tool: {name}")),
                }
            }
            _ => error_reply(
                rpc_id,
                METHOD_NOT_FOUND,
                &format!("method not found: {method}"),
            ),
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = requested
            .filter(|v| PROTOCOL_VERSIONS.contains(v))
            .unwrap_or(PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "jonggrang", "version": env!("CARGO_PKG_VERSION")},
            "instructions": self.instructions(),
        })
    }

    fn instructions(&self) -> String {
        let who = match (&self.id.agent, self.id.role) {
            (Some(a), Some(r)) => format!("You are agent \"{a}\" with role {}.", r.as_str()),
            (Some(a), None) => format!("You are agent \"{a}\"."),
            (None, _) => {
                "JG_AGENT is not set, so task and link tools that need a caller will fail.".into()
            }
        };
        let lead = if self.id.role == Some(Role::Lead) {
            " As lead you plan with task_add (give every task a short descriptive kebab-case id, \
             e.g. id: \"sidebar-menu\", not the default t<N>), size the team with agent_add / agent_stop (or an \
             autoscale: block in jonggrang.yaml; agent_add restarts a gone worker of that role \
             and harness holding no task before adding a new one, fresh: true forces new), \
             restart or forget dead agents with agent_restart / agent_forget, drop a task that is \
             no longer needed with task_cancel {task, reason}, and do not edit files yourself."
        } else {
            ""
        };
        let reviewer = if self.id.role == Some(Role::Reviewer) {
            " As reviewer you get prompts when a task awaits approval: review_next, then \
             review_approve or review_reject."
        } else {
            ""
        };
        format!(
            "Jonggrang coordinates several coding agents sharing one checkout. {who}{lead}{reviewer} {} \
             Workflow: call task_next to claim a task; edit only files inside its leased paths \
             (lease_extend to add more, lease_list to see who holds what); when a file you need is \
             leased by another task, lease_request asks its holder to release it (keep working or \
             task_wait {{path}} meanwhile); if you get a lease_request, answer it with lease_release \
             or link_send why not. A task too big: task_split; one you cannot finish: task_handoff. \
             Use link_send to coordinate with other agents (link_list shows them) and read replies \
             with link_inbox; call task_done when finished, which runs the task's gate command (run \
             the gate yourself first: a failed gate moves the task to review and releases its \
             leases; a passed one is done, or waits in approval while the team has a reviewer). If \
             you are stuck, call task_block with a reason. If you need another task's work first, \
             call task_wait {{on: \"tN\"}} (or {{path: \"...\"}}) with a reason and end your turn: you keep \
             your task and leases and are woken with a `▶ resume` prompt when it is done. Project \
             memory: task_next shows what earlier tasks learned about your paths; mem_search / \
             mem_get find more. When you finish, pass learnings to task_done: decisions, gotchas, \
             conventions others must know — not a diary (mem_add records one mid-task). Memory is \
             committed with your task's code. Also pass task_done a `commit` object {{context, what, \
             why, tradeoff, caveats}}: it becomes the Context:/What:/Why:/Tradeoff:/Caveats: lines of \
             the task commit.",
            jg_hook::skill_pointer()
        )
    }

    /// Tell the lead (once per stale server) which agent runs an old binary.
    fn tell_lead_stale(&self) {
        let Ok(agents) = self.ledger.list_agents() else {
            return;
        };
        let Some(lead) = agents.iter().find(|a| a.role == Role::Lead) else {
            return;
        };
        let me = self.me_id().unwrap_or_else(|_| "?".into());
        if lead.id == me {
            return; // the lead sees the warning on its own tool results
        }
        let name = AgentNames::of(self.ledger).name(&me).to_string();
        let body = format!(
            "[jonggrang] agent {name} (id {me}) still runs the jonggrang binary that was \
             replaced by a reinstall; its task_done still runs (with a warning) when the \
             installed binary is a newer release or the same release at the same or a later \
             commit, and is refused when it is older, from another branch or unknown. \
             The board restarts it on the new binary once it is idle (unless \
             `auto_restart_stale: false`); to do it now: agent_stop then \
             agent_restart {{agent: \"{name}\"}}."
        );
        if let Ok(msg) = self.inbox.send("jonggrang", &lead.id, &body) {
            if let Some(d) = self.deliver {
                let _ = d(&lead.id, &format_batch(std::slice::from_ref(&msg)));
            }
        }
    }

    pub(crate) fn me(&self) -> std::result::Result<&str, String> {
        self.id.agent.as_deref().ok_or_else(|| {
            "JG_AGENT not set: this MCP server runs without the agent's JG_* environment \
                 and no ancestor process runs as an agent of this project. The harness \
                 started it with a stripped environment; launch the agent with `jonggrang up` \
                 / `jonggrang agent add`, or pass JG_AGENT, JG_ROLE and JG_ROOT in the \
                 harness's MCP server config."
                .to_string()
        })
    }

    /// The caller's agent id: JG_AGENT may be an id, a name or an alias.
    pub(crate) fn me_id(&self) -> std::result::Result<String, String> {
        Ok(canon_agent(self.ledger, self.me()?))
    }

    /// A task as JSON, with the assignee shown by its current name.
    pub(crate) fn task_json(&self, t: &Task) -> Value {
        let mut v = task_json(t);
        if let Some(a) = &t.assignee {
            v["assignee"] = json!(AgentNames::of(self.ledger).name(a));
        }
        // The latest checkpoint note (task_note), for whoever holds it next.
        if let Some(n) = tools_note::latest(self, &t.id) {
            v["checkpoint"] = tools_note::note_json(self, &n);
        }
        v
    }

    pub(crate) fn current(&self, me: &str) -> std::result::Result<Task, String> {
        self.ledger
            .current_task(me)
            .map_err(fmt_err)?
            .ok_or_else(|| "you have no current task; call task_next first".to_string())
    }

    /// None = unknown tool.
    fn call(&self, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
        Some(match name {
            "task_next" => self.task_next(),
            "task_current" => self.task_current(),
            "task_get" => self.task_get(args),
            "task_list" => self.task_list(args),
            "task_done" => self.task_done(args),
            "task_block" => self.task_block(args),
            "task_wait" => self.task_wait(args),
            "task_add" => self.task_add(args),
            "lease_list" => self.lease_list(),
            "lease_extend" => self.lease_extend(args),
            "link_send" => self.link_send(args),
            "link_inbox" => self.link_inbox(),
            "link_list" => self.link_list(),
            "heartbeat" => self.heartbeat(args),
            "mem_search" => self.mem_search(args),
            "mem_get" => self.mem_get(args),
            "mem_add" => self.mem_add(args),
            _ => {
                return tools_agent::call(self, name, args)
                    .or_else(|| tools_review::call(self, name, args))
                    .or_else(|| tools_handoff::call(self, name, args))
                    .or_else(|| tools_note::call(self, name, args))
                    .or_else(|| tools_lease::call(self, name, args))
                    .or_else(|| tools_cancel::call(self, name, args))
                    .or_else(|| tools_pane::call(self, name, args))
            }
        })
    }

    // ───────────── tasks ─────────────

    fn task_next(&self) -> ToolOut {
        let me = self.me()?;
        if let Some(t) = self.ledger.current_task(me).map_err(fmt_err)? {
            if t.status == TaskStatus::Waiting {
                return Ok(format!(
                    "Your task {} is waiting (task_wait). End your turn; you will be woken when \
                     the wait ends. Editing one of its files resumes it now.",
                    t.id
                ));
            }
            return Ok(format!(
                "You already have task {}. Finish it (task_done) or block it (task_block) first.\n{}\n{}",
                t.id,
                pretty(&self.task_json(&t)),
                task_hint(&t)
            ));
        }
        match self.ledger.next_task(me).map_err(fmt_err)? {
            Some(t) => Ok(format!(
                "Claimed task {}.\n{}\n{}{}",
                t.id,
                pretty(&self.task_json(&t)),
                task_hint(&t),
                self.memory_for(&t)
            )),
            None => {
                let queued = self
                    .ledger
                    .list_tasks(Some(TaskStatus::Queued))
                    .map_err(fmt_err)?
                    .len();
                let blocked = self
                    .ledger
                    .list_tasks(Some(TaskStatus::Blocked))
                    .map_err(fmt_err)?
                    .len();
                Ok(format!(
                    "no task ready ({queued} queued, {blocked} blocked). Queued tasks may wait on \
                     dependencies or on leases held by others; check link_inbox or try again later."
                ))
            }
        }
    }

    fn task_current(&self) -> ToolOut {
        let me = self.me()?;
        match self.ledger.current_task(me).map_err(fmt_err)? {
            Some(t) => Ok(format!(
                "{}\n{}{}",
                pretty(&self.task_json(&t)),
                task_hint(&t),
                self.memory_for(&t)
            )),
            None => Ok("no current task; call task_next to claim one".into()),
        }
    }

    fn task_get(&self, args: &Map<String, Value>) -> ToolOut {
        let id = req_str(args, "id")?;
        if jg_core::peertask::split_proxy(&id).is_some() {
            return self.task_get_peer(&id);
        }
        let t = self.ledger.get_task(&id).map_err(fmt_err)?;
        let mut v = self.task_json(&t);
        if let Some((commit, gate)) = self.task_gate(&t) {
            v["commit"] = commit;
            v["gate"] = gate;
        }
        Ok(pretty(&v))
    }

    /// task_get's `commit` (the task commit of its last passed gate, or
    /// null) and `gate` (`{passed, at, summary}` of its last gate run, or
    /// null). None when the ledger is not a project's SQLite ledger.
    fn task_gate(&self, t: &Task) -> Option<(Value, Value)> {
        let root = self.ledger.root();
        if root.as_os_str().is_empty() || !root.join(".jonggrang").is_dir() {
            return None;
        }
        let m = jg_core::SqliteLedger::open(root)
            .ok()?
            .task_meta(&t.id)
            .ok()?;
        let gate = match &m.gate {
            Some(g) => {
                let summary = (!g.passed)
                    .then(|| gate_summary(root, t))
                    .flatten()
                    .map(|s| jg_hook::security::redact(&s).into_owned());
                json!({"passed": g.passed, "at": g.at, "summary": summary})
            }
            None => Value::Null,
        };
        Some((json!(m.commit), gate))
    }

    fn task_list(&self, args: &Map<String, Value>) -> ToolOut {
        let rows = self.task_rows(args)?;
        if rows.is_empty() {
            return Ok("no tasks".into());
        }
        Ok(pretty(&Value::Array(rows)))
    }

    /// task_list's rows (id, title, status, assignee, deps), `status` filtered.
    /// The operator answers `[]` for none; agents get the text "no tasks".
    pub(crate) fn task_rows(
        &self,
        args: &Map<String, Value>,
    ) -> std::result::Result<Vec<Value>, String> {
        let status = match opt_str(args, "status")? {
            Some(s) => Some(TaskStatus::parse(&s).ok_or_else(|| {
                format!(
                    "invalid status `{s}`; use queued, claimed, running, waiting, review, blocked or done"
                )
            })?),
            None => None,
        };
        let tasks = self.ledger.list_tasks(status).map_err(fmt_err)?;
        let names = AgentNames::of(self.ledger);
        Ok(tasks
            .iter()
            .map(|t| {
                let mut row = json!({"id": t.id, "title": t.title, "status": t.status.as_str()});
                if let Some(a) = &t.assignee {
                    row["assignee"] = json!(names.name(a));
                }
                if !t.deps.is_empty() {
                    row["deps"] = json!(t.deps);
                }
                row
            })
            .collect())
    }

    fn task_done(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let task_id = match opt_str(args, "id")? {
            Some(id) => id,
            None => self.current(me)?.id,
        };
        // Refuse a non-assignee before touching the caller's inbox.
        let t = self.ledger.get_task(&task_id).map_err(fmt_err)?;
        let my_id = self.me_id()?;
        if t.assignee.as_deref() != Some(my_id.as_str()) {
            let names = AgentNames::of(self.ledger);
            return Err(format!(
                "task_done refused: task {task_id} is assigned to {}, not {}",
                t.assignee
                    .as_deref()
                    .map(|a| names.name(a))
                    .unwrap_or("nobody"),
                names.name(&my_id)
            ));
        }
        let learnings = learnings_arg(args)?;
        let commit = commit_arg(args)?;
        let unread = self.inbox.unread(me).map_err(fmt_err)?;
        if !unread.is_empty() {
            let ids: Vec<i64> = unread.iter().map(|m| m.id).collect();
            self.inbox.ack(&ids).map_err(fmt_err)?;
            return Err(format!(
                "task_done refused: you had unread messages (now marked read). Act on them, \
                 then call task_done again.\n\n{}",
                format_batch(&unread)
            ));
        }
        // Before the learnings are written: a refusal must leave nothing behind.
        let allow_stray = opt_str(args, "allow_stray")?.filter(|r| !r.trim().is_empty());
        if allow_stray.is_none() {
            let stray = self.ledger.stray_paths(&task_id).map_err(fmt_err)?;
            if !stray.is_empty() {
                return Err(format!(
                    "task_done refused: {}",
                    jg_core::stray::refusal(&task_id, &stray)
                ));
            }
        }
        // Written (and recorded as touched) before finish, so the commit of
        // the task's code includes them.
        let nodes = if learnings.is_empty() {
            vec![]
        } else {
            let by = MemBy {
                agent: Some(me.to_string()),
                task: Some(task_id.clone()),
                branch: None,
            };
            self.ledger.mem_add(&by, &learnings).map_err(|e| {
                format!("task_done refused: learnings: {e}. Fix them and call task_done again.")
            })?
        };
        let mem = if nodes.is_empty() {
            String::new()
        } else {
            let ids: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
            format!(
                "\nRecorded {} memory node(s): {}.",
                nodes.len(),
                ids.join(", ")
            )
        };
        let (t, gate) = self
            .ledger
            .finish_opts(&task_id, me, &commit, allow_stray.as_deref())
            .map_err(fmt_err)?;
        let has_gate = t.accept.is_some();
        self.webhook_task(
            if gate.passed {
                "task.done"
            } else {
                "task.failed"
            },
            &t,
            me,
        );
        if gate.passed {
            let what = if has_gate { "gate passed" } else { "no gate" };
            let left = if gate.left_out.is_empty() {
                String::new()
            } else {
                format!(
                    "\n⚠ Not committed, another task leases them now: {}. Their changes stay \
                     in the working tree for that task.",
                    gate.left_out.join(", ")
                )
            };
            let iso = match &gate.isolated {
                Some(i) if i.passed => format!(
                    "\nThe gate failed in the shared tree and passed in an isolated copy with \
                     only this task's files: the failure came from other work in the tree ({}).",
                    if i.dirty.is_empty() {
                        "no other changed files".to_string()
                    } else {
                        i.dirty.join(", ")
                    }
                ),
                _ => String::new(),
            };
            Ok(format!(
                "{what}: task {} is now {}. Leases released. End your turn now: the board prompts you with the next task (in a fresh session when fresh_after_task is on).{mem}{left}{iso}",
                t.id,
                t.status.as_str()
            ))
        } else {
            let mem = if mem.is_empty() {
                mem
            } else {
                format!("{mem} They stay with the task and are committed when it is done.")
            };
            let iso = match &gate.isolated {
                Some(i) if i.error.is_none() => {
                    "\nIt also failed in an isolated copy with only this task's files: \
                     the failure is the task's own. Output below is from the isolated run."
                        .to_string()
                }
                Some(i) => format!(
                    "\nThe isolated re-run could not be set up ({}).",
                    i.error.as_deref().unwrap_or("")
                ),
                None => String::new(),
            };
            Err(format!(
                "gate failed: task {} is now {} and its leases were released.{mem}{iso}\nGate output (summary; the full output is in the log it names):\n{}",
                t.id,
                t.status.as_str(),
                tail(&gate.output, GATE_SUMMARY_LINES, GATE_SUMMARY_CHARS)
            ))
        }
    }

    /// The needs-you webhook for task `t` (no-op without `operator.webhook`).
    fn webhook_task(&self, event: &str, t: &Task, agent: &str) {
        let Some(cfg) = webhook::current().filter(|c| c.wants(event)) else {
            return;
        };
        let names = AgentNames::of(self.ledger);
        webhook::notify_with(
            &cfg,
            event,
            json!({
                "project": webhook::project_of(self.ledger.root()),
                "task": {
                    "id": t.id,
                    "title": webhook::safe_title(&t.title),
                    "status": t.status.as_str(),
                },
                "agent": names.name(agent),
            }),
            None,
        );
    }

    fn task_block(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let reason = req_str(args, "reason")?;
        let cur = self.current(me)?;
        let t = self
            .ledger
            .set_status(&cur.id, TaskStatus::Blocked, Some(&reason))
            .map_err(fmt_err)?;
        // The reason stays out of the payload: titles only.
        self.webhook_task("task.blocked", &t, me);
        Ok(format!(
            "task {} is now {}; leases released. The lead will see the reason.",
            t.id,
            t.status.as_str()
        ))
    }

    fn task_wait(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let on = opt_str(args, "on")?;
        let path = opt_str(args, "path")?;
        let reason = opt_str(args, "reason")?.unwrap_or_default();
        if on.as_deref().is_none_or(|s| s.trim().is_empty())
            && path.as_deref().is_none_or(|s| s.trim().is_empty())
        {
            return Err(
                "task_wait needs `on` (a task id, e.g. \"t2\") and/or `path` (a file or glob)"
                    .into(),
            );
        }
        let cur = self.current(me)?;
        match self
            .ledger
            .wait_task(me, on.as_deref(), path.as_deref(), &reason)
            .map_err(fmt_err)?
        {
            WaitResult::Ready { message } => Ok(format!(
                "not waiting: {message} Your task {} goes on.",
                cur.id
            )),
            WaitResult::Waiting { wait } => {
                let what = match (&wait.on_task, &wait.on_path) {
                    (Some(t), Some(p)) => format!("{t} and `{p}`"),
                    (Some(t), None) => t.clone(),
                    (None, Some(p)) => format!("`{p}`"),
                    (None, None) => "?".into(),
                };
                // A current task has not failed its gate (a failed gate moves it
                // to review), so waiting on a task may be a misread local check.
                let hint = if wait.on_task.is_some() {
                    WAIT_ISOLATED_HINT
                } else {
                    ""
                };
                Ok(format!(
                    "task {} is now waiting on {what}. Your leases are kept. End your turn now \
                     (stop): you will be woken with a `▶ resume` prompt when the wait ends \
                     (or if {what} gets blocked or reclaimed). Do not start other work.{hint}",
                    wait.task_id
                ))
            }
        }
    }

    pub(crate) fn lead_only(&self, tool: &str) -> std::result::Result<(), String> {
        if self.id.role == Some(Role::Lead) {
            Ok(())
        } else {
            Err(format!(
                "{tool} refused: only the lead may do this; link_send the lead to ask"
            ))
        }
    }

    fn task_add(&self, args: &Map<String, Value>) -> ToolOut {
        if self.id.role != Some(Role::Lead) {
            return Err(
                "task_add refused: only the lead may add tasks; link_send the lead to propose one"
                    .into(),
            );
        }
        let title = req_str(args, "title")?;
        let role = match opt_str(args, "role")? {
            Some(r) => Role::parse(&r)
                .ok_or_else(|| format!("invalid role `{r}`; use lead, worker or reviewer"))?,
            None => Role::Worker,
        };
        let id = opt_str(args, "id")?.filter(|s| !s.trim().is_empty());
        let nt = NewTask {
            id,
            title,
            goal: opt_str(args, "goal")?.unwrap_or_default(),
            role,
            paths: str_list(args, "paths")?,
            deps: str_list(args, "deps")?,
            agent: opt_str(args, "agent")?,
            profile: opt_str(args, "profile")?.filter(|s| !s.trim().is_empty()),
            graph: None,
            accept: opt_str(args, "accept")?,
            preview: None,
            reviews: match args.get("reviews") {
                None | Some(Value::Null) => None,
                Some(_) => Some(str_list(args, "reviews")?),
            },
        };
        if let Some(board) = opt_str(args, "board")?.filter(|s| !s.trim().is_empty()) {
            return self.task_add_peer(&board, nt);
        }
        let size = jg_core::tasksize::size_warnings(self.ledger.root(), &nt.paths, &nt.goal);
        let by = self.me_id().ok();
        let t = self
            .ledger
            .add_task_by(nt, by.as_deref())
            .map_err(fmt_err)?;
        let mut out = format!("added task {}\n{}", t.id, pretty(&self.task_json(&t)));
        // A hint, never a refusal: the task is added either way.
        if let Some(w) = jg_core::tasksize::warning_text(&t.id, &size) {
            out.push_str("\n\n");
            out.push_str(&w);
        }
        Ok(out)
    }

    // ───────────── leases ─────────────

    fn lease_list(&self) -> ToolOut {
        let leases = self.ledger.leases().map_err(fmt_err)?;
        if leases.is_empty() {
            return Ok("no leases held".into());
        }
        let me = self.me_id().ok();
        let names = AgentNames::of(self.ledger);
        let rows: Vec<Value> = leases
            .iter()
            .map(|l| {
                let mut row =
                    json!({"glob": l.glob, "task": l.task_id, "holder": names.name(&l.holder)});
                if Some(&l.holder) == me.as_ref() {
                    row["mine"] = json!(true);
                }
                row
            })
            .collect();
        Ok(pretty(&Value::Array(rows)))
    }

    fn lease_extend(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let glob = req_str(args, "glob")?;
        let cur = self.current(me)?;
        let l = self.ledger.extend_lease(&cur.id, &glob).map_err(fmt_err)?;
        Ok(format!("task {} now leases `{}`", l.task_id, l.glob))
    }

    // ───────────── link ─────────────

    fn link_send(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let my_id = self.me_id()?;
        let to = req_str(args, "to")?;
        let body = req_str(args, "message")?;
        if let Some(addr) = jg_core::peermsg::parse_peer_addr(&to) {
            return self.link_send_peer(addr.map_err(fmt_err)?, &body);
        }
        let broadcast = to == BROADCAST;
        // Recipients by id; `to` may be an id, a name or an alias.
        let to_id = canon_agent(self.ledger, &to);
        if !broadcast && to_id == my_id {
            return Err("cannot send a message to yourself".into());
        }
        let unknown = !broadcast && matches!(self.ledger.get_agent(&to), Err(Error::NotFound(_)));
        let msg = self.inbox.send(me, &to, &body).map_err(fmt_err)?;
        let _ = self.ledger.emit(
            "link.sent",
            None,
            Some(&my_id),
            json!({"to": if broadcast { BROADCAST } else { to_id.as_str() }, "message_id": msg.id}),
        );
        let recipients: Vec<AgentInfo> = if broadcast {
            self.ledger
                .list_agents()
                .unwrap_or_default()
                .into_iter()
                .filter(|a| a.id != my_id)
                .collect()
        } else {
            vec![]
        };
        let batch = format_batch(std::slice::from_ref(&msg));
        let delivered = match self.deliver {
            Some(d) if broadcast => recipients
                .iter()
                .filter(|a| d(&a.id, &batch).is_ok())
                .count(),
            Some(d) => usize::from(d(&to_id, &batch).is_ok()),
            None => 0,
        };
        if broadcast {
            let names: Vec<&str> = recipients.iter().map(|a| a.name.as_str()).collect();
            return Ok(format!(
                "sent to all {} agents ({}): {delivered} delivered now, the rest on their next tool call",
                names.len(),
                names.join(", ")
            ));
        }
        let shown = msg.to.clone();
        let warn = if unknown {
            format!(
                "\nwarning: no such agent yet: {to:?} is not registered; the message is stored \
                 and will be delivered if an agent with that name joins. Check the name with link_list."
            )
        } else {
            String::new()
        };
        if delivered > 0 {
            Ok(format!(
                "sent to {shown} (message {}), delivered now{warn}",
                msg.id
            ))
        } else {
            Ok(format!(
                "sent to {shown} (message {}): queued; will be delivered on their next tool call{warn}",
                msg.id
            ))
        }
    }

    fn link_inbox(&self) -> ToolOut {
        let me = self.me()?;
        let unread = self.inbox.unread(me).map_err(fmt_err)?;
        if unread.is_empty() {
            return Ok("inbox empty".into());
        }
        let ids: Vec<i64> = unread.iter().map(|m| m.id).collect();
        self.inbox.ack(&ids).map_err(fmt_err)?;
        Ok(format_batch(&unread))
    }

    fn link_list(&self) -> ToolOut {
        let agents = self.ledger.list_agents().map_err(fmt_err)?;
        let peers = self.peer_rows();
        if agents.is_empty() && peers.is_empty() {
            return Ok("no agents registered".into());
        }
        let rt = self.probe.and_then(|p| p());
        let (live, _) = jg_runtime::live_view(rt.as_deref(), &agents);
        let me = self.me_id().ok();
        let mut rows = Vec::with_capacity(agents.len());
        for a in &agents {
            let task = self.ledger.current_task(&a.id).ok().flatten().map(|t| t.id);
            let mut row = json!({
                "name": a.name,
                "id": a.id,
                "role": a.role.as_str(),
                "kind": a.kind,
                "status": jg_runtime::shown_status(a, &live),
                "task": task,
                "context_used": a.context_used.map(round2),
            });
            if Some(&a.id) == me.as_ref() {
                row["me"] = json!(true);
            }
            rows.push(row);
        }
        rows.extend(peers);
        Ok(pretty(&Value::Array(rows)))
    }

    fn heartbeat(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let ctx = match args.get("context_used") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let f = v
                    .as_f64()
                    .ok_or("context_used must be a number between 0 and 1")?;
                if !(0.0..=1.0).contains(&f) {
                    return Err("context_used must be a number between 0 and 1".into());
                }
                Some(f as f32)
            }
        };
        let status = opt_str(args, "status")?;
        self.ledger
            .heartbeat(me, status.as_deref(), ctx)
            .map_err(fmt_err)?;
        Ok("ok".into())
    }
}

impl Server<'_> {
    // ───────────── project memory ─────────────

    /// "Project memory for these paths" block for a claimed task, or "".
    pub(crate) fn memory_for(&self, t: &Task) -> String {
        match self.ledger.mem_context(&t.paths, MEMORY_CONTEXT_CHARS) {
            Ok(Some(m)) => format!("\n\n{m}"),
            _ => String::new(),
        }
    }

    fn mem_search(&self, args: &Map<String, Value>) -> ToolOut {
        let query = opt_str(args, "query")?;
        let path = opt_str(args, "path")?;
        let limit = match args.get("limit") {
            None | Some(Value::Null) => 10,
            Some(v) => v
                .as_u64()
                .filter(|n| (1..=50).contains(n))
                .ok_or("argument `limit` must be a number from 1 to 50")?
                as usize,
        };
        let hits = self
            .ledger
            .mem_search(query.as_deref(), path.as_deref(), limit)
            .map_err(fmt_err)?;
        if hits.is_empty() {
            return Ok("no memory nodes match".into());
        }
        let rows: Vec<Value> = hits
            .iter()
            .map(|h| {
                let mut v = node_json(&h.node);
                if let Some(via) = &h.via {
                    v["linked_from"] = json!(via);
                }
                v
            })
            .collect();
        Ok(pretty(&Value::Array(rows)))
    }

    fn mem_get(&self, args: &Map<String, Value>) -> ToolOut {
        let id = req_str(args, "id")?;
        let v = self.ledger.mem_get(&id).map_err(fmt_err)?;
        let brief = |n: &MemNode| json!({"id": n.id, "kind": n.kind, "title": n.title});
        let mut out = node_json(&v.node);
        out["head"] = json!(v.head);
        if !v.superseded_by.is_empty() {
            out["superseded_by"] = json!(v.superseded_by);
        }
        if !v.chain.is_empty() {
            out["older_versions"] = Value::Array(v.chain.iter().map(brief).collect());
        }
        if !v.links.is_empty() {
            out["linked"] = Value::Array(v.links.iter().map(brief).collect());
        }
        Ok(pretty(&out))
    }

    fn mem_add(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let cur = self.current(me)?;
        let l: Learning = serde_json::from_value(Value::Object(args.clone()))
            .map_err(|e| format!("mem_add: {e}"))?;
        let by = MemBy {
            agent: Some(me.to_string()),
            task: Some(cur.id.clone()),
            branch: None,
        };
        let n = self
            .ledger
            .mem_add(&by, std::slice::from_ref(&l))
            .map_err(fmt_err)?;
        let id = n.first().map(|n| n.id.as_str()).unwrap_or("?");
        Ok(format!(
            "recorded memory node {id}; it is committed with task {} when the task is done",
            cur.id
        ))
    }
}

/// Size of the memory block attached when a task is claimed.
pub const MEMORY_CONTEXT_CHARS: usize = 1500;

/// A node as compact JSON (no empty lists).
fn node_json(n: &MemNode) -> Value {
    let mut v = serde_json::to_value(n).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.retain(|_, v| match v {
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
            _ => true,
        });
    }
    v
}

/// The optional `learnings` argument of `task_done`.
fn learnings_arg(args: &Map<String, Value>) -> std::result::Result<Vec<Learning>, String> {
    match args.get("learnings") {
        None | Some(Value::Null) => Ok(vec![]),
        Some(v @ Value::Array(_)) => serde_json::from_value(v.clone())
            .map_err(|e| format!("argument `learnings`: {e}")),
        Some(_) => Err("argument `learnings` must be a list of {kind, title, body, about?, links?, supersedes?}".into()),
    }
}

fn commit_arg(args: &Map<String, Value>) -> std::result::Result<CommitFields, String> {
    match args.get("commit") {
        None | Some(Value::Null) => Ok(CommitFields::default()),
        Some(v @ Value::Object(_)) => {
            serde_json::from_value(v.clone()).map_err(|e| format!("argument `commit`: {e}"))
        }
        Some(_) => Err(
            "argument `commit` must be an object {context?, what?, why?, tradeoff?, caveats?}"
                .into(),
        ),
    }
}

// ───────────── helpers ─────────────

pub(crate) fn fmt_err(e: Error) -> String {
    format!("error: {e}")
}

pub(crate) fn round2(f: f32) -> f64 {
    ((f as f64) * 100.0).round() / 100.0
}

pub(crate) fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// Task as JSON without nulls, empty lists and timestamps (compact context).
pub(crate) fn task_json(t: &Task) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.remove("created_at");
        m.remove("updated_at");
        m.retain(|_, v| match v {
            Value::Null => false,
            Value::Array(a) => !a.is_empty(),
            Value::String(s) => !s.is_empty(),
            _ => true,
        });
    }
    v
}

/// Lines and chars a failed gate's `summary` (task_get) keeps.
const GATE_HEAD_LINES: usize = 20;
const GATE_HEAD_CHARS: usize = 2000;

/// The first lines of `s`, at most `lines` lines and `chars` chars.
fn head(s: &str, lines: usize, chars: usize) -> String {
    let mut out = String::new();
    for l in s.trim().lines().take(lines) {
        if out.chars().count() + l.chars().count() + 1 > chars {
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// The first failing lines of task `t`'s last (failed) gate: its status note
/// while the task is still in review (task_done's summary of the output:
/// command, exit code, failing tests), else the error lines of its newest
/// gate log. Capped; None when neither is there.
pub(crate) fn gate_summary(root: &std::path::Path, t: &Task) -> Option<String> {
    if t.status == TaskStatus::Review {
        if let Some(n) = t.note.as_deref().filter(|n| !n.trim().is_empty()) {
            return Some(head(n, GATE_HEAD_LINES, GATE_HEAD_CHARS));
        }
    }
    let log = jg_core::gate::summary::tail_log(root, &t.id, 256 * 1024)?;
    let failing: Vec<&str> = log
        .text
        .lines()
        .filter(|l| {
            let l = l.to_ascii_lowercase();
            l.contains("error") || l.contains("fail") || l.contains("panicked")
        })
        .collect();
    let s = head(&failing.join("\n"), GATE_HEAD_LINES, GATE_HEAD_CHARS);
    (!s.is_empty()).then_some(s)
}

pub(crate) fn task_hint(t: &Task) -> String {
    let paths = if t.paths.is_empty() {
        "none (use lease_extend before editing)".to_string()
    } else {
        t.paths.join(", ")
    };
    let gate = match &t.accept {
        Some(a) => format!("`{a}` (run by task_done)"),
        None => "none".into(),
    };
    format!(
        "Your leased paths: {paths}. Edit only inside them. Gate: {gate}. \
         Call task_done when finished."
    )
}

/// Cap of a failed gate's output in the `task_done` reply. The ledger
/// already sends a summary of about 150 lines (jg_core::gate::summary);
/// this only bounds an output that is not one.
const GATE_SUMMARY_LINES: usize = 170;
const GATE_SUMMARY_CHARS: usize = 16_000;

/// Last `max_lines` lines, at most `max_chars` chars.
pub(crate) fn tail(s: &str, max_lines: usize, max_chars: usize) -> String {
    let s = s.trim_end();
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    let joined = lines[start..].join("\n");
    let n = joined.chars().count();
    if n <= max_chars {
        joined
    } else {
        let skip = n - max_chars;
        format!("…{}", joined.chars().skip(skip).collect::<String>())
    }
}

pub(crate) fn opt_str(
    args: &Map<String, Value>,
    key: &str,
) -> std::result::Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("argument `{key}` must be a string")),
    }
}

pub(crate) fn req_str(args: &Map<String, Value>, key: &str) -> std::result::Result<String, String> {
    match opt_str(args, key)? {
        Some(s) if !s.trim().is_empty() => Ok(s),
        _ => Err(format!("missing required argument `{key}`")),
    }
}

/// A required string carried byte-exact (terminal input): refused only when
/// missing or empty, never trimmed, so `"\r"`, `" "` or `"\t"` pass.
pub(crate) fn req_raw_str(
    args: &Map<String, Value>,
    key: &str,
) -> std::result::Result<String, String> {
    match opt_str(args, key)? {
        Some(s) if !s.is_empty() => Ok(s),
        _ => Err(format!("missing required argument `{key}`")),
    }
}

pub(crate) fn str_list(
    args: &Map<String, Value>,
    key: &str,
) -> std::result::Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("argument `{key}` must be a list of strings"))
            })
            .collect(),
        Some(_) => Err(format!("argument `{key}` must be a list of strings")),
    }
}

pub(crate) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
    })
}

/// The MCP tool definitions.
pub fn tool_defs() -> Vec<Value> {
    let mut defs = core_tool_defs();
    defs.extend(tools_agent::defs());
    defs.extend(tools_review::defs());
    defs.extend(tools_handoff::defs());
    defs.extend(tools_note::defs());
    defs.extend(tools_lease::defs());
    defs.extend(tools_cancel::defs());
    defs.extend(tools_pane::defs());
    defs
}

/// The tools defined in this file (feature modules append theirs in
/// [`tool_defs`]).
fn core_tool_defs() -> Vec<Value> {
    vec![
        tool(
            "task_next",
            "Claim the next ready task for you and lease its paths. Returns the task and the paths you may edit. Call this when you have no current task.",
            json!({}),
            &[],
        ),
        tool(
            "task_current",
            "Show the task you are working on now (claimed, running or waiting), with its leased paths and gate.",
            json!({}),
            &[],
        ),
        tool(
            "task_get",
            "Show one task by id.",
            json!({"id": {"type": "string", "description": "Task id, e.g. \"t3\", or `id@peer` for a task delegated to a peer (its remote status and result)."}}),
            &["id"],
        ),
        tool(
            "task_list",
            "List tasks on the board (id, title, status, assignee).",
            json!({"status": {
                "type": "string",
                "enum": ["queued", "claimed", "running", "waiting", "approval", "review", "blocked", "done", "cancelled"],
                "description": "Only list tasks in this status. Omit for all tasks.",
            }}),
            &[],
        ),
        tool(
            "task_done",
            "Finish a task: runs its gate command. Pass: task becomes done. Fail: task goes to review and the gate output is shown. Refused while you have unread link messages or your context use is too high.",
            json!({
                "id": {"type": "string", "description": "Task id. Omit to finish your current task."},
                "learnings": {
                    "type": "array",
                    "maxItems": 5,
                    "items": learning_schema(),
                    "description": "What later tasks must know: decisions, gotchas, conventions (not a diary). Written to project memory and committed with this task's code.",
                },
                "commit": commit_schema(),
                "allow_stray": {"type": "string", "description": "Finish even though files changed since the task was claimed lie outside every lease (task_done refuses then: they would be left out of the commit). Give the reason, e.g. \"another agent's generator wrote them\"; it is recorded in the event log. Prefer lease_extend for files this task changed (through Bash or a generator) and reverting the rest."},
                "allow_stale": {"type": "boolean", "description": "Run the gate and commit even though jonggrang was reinstalled after this agent started (its old binary may commit wrongly). Default false: a stale agent's task_done still runs, with a warning, when the installed binary is a newer release, or the same release built from the same or a later commit; it is refused when that binary is older, from another branch, or reports no jonggrang version (ask the lead to restart you instead)."},
            }),
            &[],
        ),
        tool(
            "task_block",
            "Mark your current task as blocked (releases its leases). Use when you cannot continue without help.",
            json!({"reason": {"type": "string", "description": "What blocks you and what you need to continue."}}),
            &["reason"],
        ),
        tool(
            "task_wait",
            "Wait for another task's work: your task becomes `waiting` (you keep it and its leases) until task `on` is done and/or no other task leases `path`. Then end your turn; you are woken with a resume prompt (also if the task gets blocked or reclaimed). Returns at once when there is nothing to wait for. Refused if it would deadlock.",
            json!({
                "on": {"type": "string", "description": "Id of the task whose work you need, e.g. \"t2\", or `id@peer` for a task delegated to a peer."},
                "path": {"type": "string", "description": "File or glob another task leases that you need to edit, e.g. \"src/api/routes.rs\"."},
                "reason": {"type": "string", "description": "What you need from it (shown to the lead and on the board)."},
            }),
            &["reason"],
        ),
        tool(
            "task_add",
            "Add a task to the board. Lead only.",
            json!({
                "id": {"type": "string", "description": "Task id: a short descriptive kebab-case name, e.g. \"hidden-show\" (letters, digits, `-`, `_`, `.`; starts with a letter or digit). Refused if a task already has it. Omit for the next t<N>."},
                "title": {"type": "string", "description": "Short task title."},
                "goal": {"type": "string", "description": "What must be true when the task is done."},
                "paths": {"type": "array", "items": {"type": "string"}, "description": "File globs the task may edit, relative to the project root, e.g. [\"src/todos/**\"]."},
                "deps": {"type": "array", "items": {"type": "string"}, "description": "Ids of tasks that must be done first."},
                "agent": {"type": "string", "enum": jg_hook::harness::KINDS, "description": "Route to this agent kind only. Omit for any."},
                "profile": {"type": "string", "description": "Route to agents started with this jonggrang.yaml profile only (see `profiles:`). Omit for any."},
                "accept": {"type": "string", "description": "Gate shell command run from the project root by task_done, e.g. \"npm test -- todos\"."},
                "role": {"type": "string", "enum": ["lead", "worker", "reviewer"], "description": "Role that may take the task. Default worker."},
                "reviews": {"type": "array", "items": {"type": "string"}, "description": "Review lanes this task needs, e.g. [\"code\", \"security\"], instead of the team's `review:` block ([] = no review). A lane counts only while a live reviewer of that focus exists. Omit for the team's rule."},
                "board": {"type": "string", "description": "Delegate the task to a paired server's board instead: `@peer` or `@peer/project` (needs mode control there; `id` required, no `deps`). It waits there for a human or that lead to accept it; here it shows as `id@peer` (task_get, task_wait)."},
            }),
            &["title"],
        ),
        tool(
            "lease_list",
            "List all file leases: which task and agent holds which glob.",
            json!({}),
            &[],
        ),
        tool(
            "lease_extend",
            "Add a file glob to your current task's leases so you may edit it. Fails if another task holds an overlapping lease.",
            json!({"glob": {"type": "string", "description": "Glob relative to the project root, e.g. \"src/util/date.rs\" or \"docs/**\"."}}),
            &["glob"],
        ),
        tool(
            "link_send",
            "Send a message to another agent (e.g. to ask for a file another task leases, or to hand over information).",
            json!({
                "to": {"type": "string", "description": "Recipient agent name (or id or former name), e.g. \"worker-2\" or \"lead\" (see link_list); \"*\" sends one copy to every other agent. An agent on a paired server: \"name@peer\", \"*@peer\" or \"name@peer/project\" (store and forward)."},
                "message": {"type": "string", "description": "Message text. Be specific and self-contained."},
            }),
            &["to", "message"],
        ),
        tool(
            "link_inbox",
            "Read your unread messages and mark them read.",
            json!({}),
            &[],
        ),
        tool(
            "link_list",
            "List agents with role, status, current task and context use, then paired servers (peers) with their queued/delivered/refused/expired message counts and, when the peer shares them (`peer scope --agents on` there), its agents as `<agent>@peer` rows (name, role, status, current task id); otherwise `agents: not shared`.",
            json!({}),
            &[],
        ),
        tool(
            "mem_search",
            "Search project memory (what earlier tasks learned): text query and/or a path; returns current nodes plus nodes linked to them.",
            json!({
                "query": {"type": "string", "description": "Words to search in titles and bodies."},
                "path": {"type": "string", "description": "File path or glob; matches nodes whose `about` covers it."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "description": "Most matches to return (default 10)."},
            }),
            &[],
        ),
        tool(
            "mem_get",
            "Show one project memory node with its links and older versions.",
            json!({"id": {"type": "string", "description": "Node id (ULID) or a unique prefix."}}),
            &["id"],
        ),
        tool(
            "mem_add",
            "Record one learning in project memory now (it is committed with your current task). Prefer passing learnings to task_done.",
            learning_schema()["properties"].clone(),
            &["kind", "title", "body"],
        ),
        tool(
            "heartbeat",
            "Report your state to the board.",
            json!({
                "context_used": {"type": "number", "minimum": 0, "maximum": 1, "description": "Fraction of your context window in use, 0 to 1."},
                "status": {"type": "string", "description": "Short status, e.g. \"working\", \"idle\", \"blocked\"."},
            }),
            &[],
        ),
    ]
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_agent;
#[cfg(test)]
mod tests_cancel;
#[cfg(test)]
mod tests_handoff;
#[cfg(test)]
mod tests_lease;
#[cfg(test)]
mod tests_note;
#[cfg(test)]
mod tests_operator;
#[cfg(test)]
mod tests_operator_agents;
#[cfg(test)]
mod tests_operator_candi;
#[cfg(test)]
mod tests_operator_host;
#[cfg(test)]
mod tests_operator_leases;
#[cfg(test)]
mod tests_operator_plan;
#[cfg(test)]
mod tests_operator_pool;
#[cfg(test)]
mod tests_operator_seen;
#[cfg(test)]
mod tests_operator_sessions;
#[cfg(test)]
mod tests_operator_tty;
#[cfg(test)]
mod tests_pane;
#[cfg(test)]
mod tests_peer;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_stale;
#[cfg(test)]
mod tests_webhook;

/// JSON schema of one learning (task_done `learnings` item, mem_add input).
fn commit_schema() -> Value {
    let field = |d: &str| json!({"type": "string", "description": d});
    json!({
        "type": "object",
        "description": "The repo's commit convention lines for this task's commit, rendered after the goal as Context:/What:/Why:/Tradeoff:/Caveats:. Pass all five; omitted ones are left out.",
        "properties": {
            "context": field("Where this change sits: the task, plan or problem it answers."),
            "what": field("What changed, in a sentence or two."),
            "why": field("Why it changed this way."),
            "tradeoff": field("What was given up or chosen against, and why."),
            "caveats": field("Known limits, follow-ups, risks (\"none\" if none)."),
        },
        "additionalProperties": false,
    })
}

fn learning_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kind": {"type": "string", "enum": ["fact", "decision", "convention", "gotcha", "module", "retracted"], "description": "decision / gotcha / convention / fact / module; retracted (with supersedes) withdraws a node."},
            "title": {"type": "string", "description": "One line, at most 120 characters."},
            "body": {"type": "string", "description": "Short text and why."},
            "about": {"type": "array", "items": {"type": "string"}, "description": "Paths or globs this is about, e.g. [\"src/todos/**\"]. Agents claiming those paths will see it."},
            "links": {"type": "array", "items": {"type": "string"}, "description": "Ids of related memory nodes."},
            "supersedes": {"type": "array", "items": {"type": "string"}, "description": "Ids of nodes this one replaces (revisions are new nodes)."},
        },
        "required": ["kind", "title", "body"],
        "additionalProperties": false,
    })
}
