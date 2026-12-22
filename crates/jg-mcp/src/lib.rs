//! MCP server over stdio (JSON-RPC 2.0, newline-delimited). See ARCHITECTURE.md.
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

/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Serve until EOF on `input`.
pub fn serve(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
) -> Result<()> {
    let server = Server {
        id,
        ledger,
        inbox,
        deliver,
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
type ToolOut = std::result::Result<String, String>;

struct Server<'a> {
    id: &'a Identity,
    ledger: &'a dyn Ledger,
    inbox: &'a dyn Inbox,
    deliver: Option<Deliver<'a>>,
}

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
                match self.call(name, args) {
                    Some(out) => {
                        let (text, is_error) = match out {
                            Ok(t) => (t, false),
                            Err(t) => (t, true),
                        };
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
            " As lead you plan with task_add and do not edit files yourself."
        } else {
            ""
        };
        format!(
            "Jonggrang coordinates several coding agents sharing one checkout. {who}{lead} \
             Workflow: call task_next to claim a task; edit only files inside its leased paths \
             (lease_extend to add more, lease_list to see who holds what); use link_send to \
             coordinate with other agents (link_list shows them) and read replies with link_inbox; \
             call task_done when finished, which runs the task's gate command. If you are stuck, \
             call task_block with a reason."
        )
    }

    fn me(&self) -> std::result::Result<&str, String> {
        self.id
            .agent
            .as_deref()
            .ok_or_else(|| "JG_AGENT not set".to_string())
    }

    fn current(&self, me: &str) -> std::result::Result<Task, String> {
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
            "task_add" => self.task_add(args),
            "lease_list" => self.lease_list(),
            "lease_extend" => self.lease_extend(args),
            "link_send" => self.link_send(args),
            "link_inbox" => self.link_inbox(),
            "link_list" => self.link_list(),
            "heartbeat" => self.heartbeat(args),
            _ => return None,
        })
    }

    // ───────────── tasks ─────────────

    fn task_next(&self) -> ToolOut {
        let me = self.me()?;
        if let Some(t) = self.ledger.current_task(me).map_err(fmt_err)? {
            return Ok(format!(
                "You already have task {}. Finish it (task_done) or block it (task_block) first.\n{}\n{}",
                t.id,
                pretty(&task_json(&t)),
                task_hint(&t)
            ));
        }
        match self.ledger.next_task(me).map_err(fmt_err)? {
            Some(t) => Ok(format!(
                "Claimed task {}.\n{}\n{}",
                t.id,
                pretty(&task_json(&t)),
                task_hint(&t)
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
            Some(t) => Ok(format!("{}\n{}", pretty(&task_json(&t)), task_hint(&t))),
            None => Ok("no current task; call task_next to claim one".into()),
        }
    }

    fn task_get(&self, args: &Map<String, Value>) -> ToolOut {
        let id = req_str(args, "id")?;
        let t = self.ledger.get_task(&id).map_err(fmt_err)?;
        Ok(pretty(&task_json(&t)))
    }

    fn task_list(&self, args: &Map<String, Value>) -> ToolOut {
        let status = match opt_str(args, "status")? {
            Some(s) => Some(TaskStatus::parse(&s).ok_or_else(|| {
                format!(
                    "invalid status `{s}`; use queued, claimed, running, review, blocked or done"
                )
            })?),
            None => None,
        };
        let tasks = self.ledger.list_tasks(status).map_err(fmt_err)?;
        if tasks.is_empty() {
            return Ok("no tasks".into());
        }
        let rows: Vec<Value> = tasks
            .iter()
            .map(|t| {
                let mut row = json!({"id": t.id, "title": t.title, "status": t.status.as_str()});
                if let Some(a) = &t.assignee {
                    row["assignee"] = json!(a);
                }
                if !t.deps.is_empty() {
                    row["deps"] = json!(t.deps);
                }
                row
            })
            .collect();
        Ok(pretty(&Value::Array(rows)))
    }

    fn task_done(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let task_id = match opt_str(args, "id")? {
            Some(id) => id,
            None => self.current(me)?.id,
        };
        // Refuse a non-assignee before touching the caller's inbox.
        let t = self.ledger.get_task(&task_id).map_err(fmt_err)?;
        if t.assignee.as_deref() != Some(me) {
            return Err(format!(
                "task_done refused: task {task_id} is assigned to {}, not {me}",
                t.assignee.as_deref().unwrap_or("nobody")
            ));
        }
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
        let (t, gate) = self.ledger.finish(&task_id, me).map_err(fmt_err)?;
        let has_gate = t.accept.is_some();
        if gate.passed {
            let what = if has_gate { "gate passed" } else { "no gate" };
            Ok(format!(
                "{what}: task {} is now {}. Leases released; call task_next for more work.",
                t.id,
                t.status.as_str()
            ))
        } else {
            Err(format!(
                "gate failed: task {} is now {} and its leases were released.\nGate output (tail):\n{}",
                t.id,
                t.status.as_str(),
                tail(&gate.output, 40, 2000)
            ))
        }
    }

    fn task_block(&self, args: &Map<String, Value>) -> ToolOut {
        let me = self.me()?;
        let reason = req_str(args, "reason")?;
        let cur = self.current(me)?;
        let t = self
            .ledger
            .set_status(&cur.id, TaskStatus::Blocked, Some(&reason))
            .map_err(fmt_err)?;
        Ok(format!(
            "task {} is now {}; leases released. The lead will see the reason.",
            t.id,
            t.status.as_str()
        ))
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
        let nt = NewTask {
            id: None,
            title,
            goal: opt_str(args, "goal")?.unwrap_or_default(),
            role,
            paths: str_list(args, "paths")?,
            deps: str_list(args, "deps")?,
            agent: opt_str(args, "agent")?,
            graph: None,
            accept: opt_str(args, "accept")?,
            preview: None,
        };
        let t = self.ledger.add_task(nt).map_err(fmt_err)?;
        Ok(format!("added task {}\n{}", t.id, pretty(&task_json(&t))))
    }

    // ───────────── leases ─────────────

    fn lease_list(&self) -> ToolOut {
        let leases = self.ledger.leases().map_err(fmt_err)?;
        if leases.is_empty() {
            return Ok("no leases held".into());
        }
        let me = self.id.agent.as_deref();
        let rows: Vec<Value> = leases
            .iter()
            .map(|l| {
                let mut row = json!({"glob": l.glob, "task": l.task_id, "holder": l.holder});
                if Some(l.holder.as_str()) == me {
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
        let to = req_str(args, "to")?;
        let body = req_str(args, "message")?;
        if to == me {
            return Err("cannot send a message to yourself".into());
        }
        let unknown = matches!(self.ledger.get_agent(&to), Err(Error::NotFound(_)));
        let msg = self.inbox.send(me, &to, &body).map_err(fmt_err)?;
        let _ = self.ledger.emit(
            "link.sent",
            None,
            Some(me),
            json!({"to": to, "message_id": msg.id}),
        );
        let delivered = match self.deliver {
            Some(d) => d(&to, &format_batch(std::slice::from_ref(&msg))).is_ok(),
            None => false,
        };
        let warn = if unknown {
            format!(
                "\nwarning: no such agent yet: {to:?} is not registered; the message is stored \
                 and will be delivered if an agent with that name joins. Check the name with link_list."
            )
        } else {
            String::new()
        };
        if delivered {
            Ok(format!(
                "sent to {to} (message {}), delivered now{warn}",
                msg.id
            ))
        } else {
            Ok(format!(
                "sent to {to} (message {}): queued; will be delivered on their next tool call{warn}",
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
        if agents.is_empty() {
            return Ok("no agents registered".into());
        }
        let me = self.id.agent.as_deref();
        let mut rows = Vec::with_capacity(agents.len());
        for a in &agents {
            let task = self
                .ledger
                .current_task(&a.name)
                .ok()
                .flatten()
                .map(|t| t.id);
            let mut row = json!({
                "name": a.name,
                "role": a.role.as_str(),
                "kind": a.kind,
                "status": a.status,
                "task": task,
                "context_used": a.context_used.map(round2),
            });
            if Some(a.name.as_str()) == me {
                row["me"] = json!(true);
            }
            rows.push(row);
        }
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
        let mut s = String::from("ok");
        if let Some(c) = ctx {
            if c > CONTEXT_LIMIT {
                s.push_str(&format!(
                    "; context use {:.0}% is above the {:.0}% limit: compact before task_done",
                    c * 100.0,
                    CONTEXT_LIMIT * 100.0
                ));
            }
        }
        Ok(s)
    }
}

// ───────────── helpers ─────────────

fn fmt_err(e: Error) -> String {
    format!("error: {e}")
}

fn round2(f: f32) -> f64 {
    ((f as f64) * 100.0).round() / 100.0
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// Task as JSON without nulls, empty lists and timestamps (compact context).
fn task_json(t: &Task) -> Value {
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

fn task_hint(t: &Task) -> String {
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

/// Last `max_lines` lines, at most `max_chars` chars.
fn tail(s: &str, max_lines: usize, max_chars: usize) -> String {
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

fn opt_str(args: &Map<String, Value>, key: &str) -> std::result::Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("argument `{key}` must be a string")),
    }
}

fn req_str(args: &Map<String, Value>, key: &str) -> std::result::Result<String, String> {
    match opt_str(args, key)? {
        Some(s) if !s.trim().is_empty() => Ok(s),
        _ => Err(format!("missing required argument `{key}`")),
    }
}

fn str_list(args: &Map<String, Value>, key: &str) -> std::result::Result<Vec<String>, String> {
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

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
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
    vec![
        tool(
            "task_next",
            "Claim the next ready task for you and lease its paths. Returns the task and the paths you may edit. Call this when you have no current task.",
            json!({}),
            &[],
        ),
        tool(
            "task_current",
            "Show the task you are working on now (claimed or running), with its leased paths and gate.",
            json!({}),
            &[],
        ),
        tool(
            "task_get",
            "Show one task by id.",
            json!({"id": {"type": "string", "description": "Task id, e.g. \"t3\"."}}),
            &["id"],
        ),
        tool(
            "task_list",
            "List tasks on the board (id, title, status, assignee).",
            json!({"status": {
                "type": "string",
                "enum": ["queued", "claimed", "running", "review", "blocked", "done"],
                "description": "Only list tasks in this status. Omit for all tasks.",
            }}),
            &[],
        ),
        tool(
            "task_done",
            "Finish a task: runs its gate command. Pass: task becomes done. Fail: task goes to review and the gate output is shown. Refused while you have unread link messages or your context use is too high.",
            json!({"id": {"type": "string", "description": "Task id. Omit to finish your current task."}}),
            &[],
        ),
        tool(
            "task_block",
            "Mark your current task as blocked (releases its leases). Use when you cannot continue without help.",
            json!({"reason": {"type": "string", "description": "What blocks you and what you need to continue."}}),
            &["reason"],
        ),
        tool(
            "task_add",
            "Add a task to the board. Lead only.",
            json!({
                "title": {"type": "string", "description": "Short task title."},
                "goal": {"type": "string", "description": "What must be true when the task is done."},
                "paths": {"type": "array", "items": {"type": "string"}, "description": "File globs the task may edit, relative to the project root, e.g. [\"src/todos/**\"]."},
                "deps": {"type": "array", "items": {"type": "string"}, "description": "Ids of tasks that must be done first."},
                "agent": {"type": "string", "enum": ["claude", "pi"], "description": "Route to this agent kind only. Omit for any."},
                "accept": {"type": "string", "description": "Gate shell command run from the project root by task_done, e.g. \"npm test -- todos\"."},
                "role": {"type": "string", "enum": ["lead", "worker", "reviewer"], "description": "Role that may take the task. Default worker."},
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
                "to": {"type": "string", "description": "Recipient agent name, e.g. \"worker-2\" or \"lead\" (see link_list)."},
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
            "List agents with role, status, current task and context use.",
            json!({}),
            &[],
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
