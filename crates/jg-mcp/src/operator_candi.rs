//! The operator's candi tools (docs/operator-mcp.md): workspaces, tabs,
//! panes, layout, notifications and the raw `candi_call` escape hatch,
//! limited to the operator's session and to the workspaces of the projects
//! in scope (with an empty allowlist: every workspace of the session, plain
//! shell workspaces included).
//!
//! Risky actions go through [`candi_confirm`] (the single classification)
//! and [`Operator::confirm`] (the hook: control mode refuses for now, full
//! mode allows).
use crate::operator::{Operator, ToolSpec};
use crate::operator_tools::{projects_in_scope, resolve};
use crate::{opt_str, pretty, req_str, str_list, tool, ToolOut};
use jg_proto::Ledger;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Calls one candi socket API method (tests replace it).
pub type CandiFn<'a> = &'a dyn Fn(&str, Value) -> Result<Value, String>;

/// Calls one candi socket API method of a named session (tests replace
/// it): `(session, method, params)`.
pub type SessionCandiFn<'a> = &'a dyn Fn(&str, &str, Value) -> Result<Value, String>;

/// Lines `pane_read` returns by default, and at most.
pub const READ_LINES: u32 = 200;
pub const READ_LINES_MAX: u32 = 2000;

/// The named keys `pane_keys` takes (candi's `pane.send_keys` parser,
/// candi/src/config/keybinds.rs `parse_key_combo`): name and aliases.
pub const PANE_KEYS: &[(&str, &[&str])] = &[
    ("enter", &["return"]),
    ("esc", &["escape"]),
    ("tab", &[]),
    ("backspace", &["bs"]),
    ("space", &[]),
    ("up", &[]),
    ("down", &[]),
    ("left", &[]),
    ("right", &[]),
    ("menu", &[]),
    ("plus", &["+"]),
    ("minus", &[]),
    ("comma", &[]),
    ("period", &[]),
    ("slash", &[]),
    ("backslash", &[]),
    ("quote", &[]),
    ("double_quote", &["double-quote"]),
    ("semicolon", &[]),
    ("colon", &[]),
    ("percent", &[]),
    ("ampersand", &[]),
    ("backtick", &[]),
];

/// The modifiers a `pane_keys` key combines with (`ctrl+c`): name and aliases.
pub const PANE_KEY_MODIFIERS: &[(&str, &[&str])] = &[
    ("ctrl", &["control"]),
    ("shift", &[]),
    ("alt", &["option", "meta"]),
    ("cmd", &["command", "super"]),
    ("hyper", &[]),
];

/// How `pane_keys` names are built, for the spec and the tool description.
pub const PANE_KEY_RULES: &str = "A key is a named key, a single character (`a`, `7`, `?`; an uppercase letter means shift+letter) or a function key `f1` to `f12`, optionally after modifiers joined with `+` (`ctrl+c`, `alt+left`, `shift+tab`, `ctrl+shift+a`). Names are case-insensitive. `C-c` is an alias of `ctrl+c`. There is no home, end, page up/down, insert or delete key. An unknown name fails the whole call before anything is sent.";

/// The `pane_keys` key names as spec JSON (`key_names` on the tool).
pub fn pane_key_names() -> Value {
    let rows = |t: &[(&str, &[&str])]| -> Value {
        t.iter()
            .map(|(n, a)| json!({"name": n, "aliases": a}))
            .collect()
    };
    json!({
        "keys": rows(PANE_KEYS),
        "modifiers": rows(PANE_KEY_MODIFIERS),
        "function_keys": "f1 to f12",
        "characters": "any single character",
        "rules": PANE_KEY_RULES,
    })
}

/// What a pane is, for the confirm rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneKind {
    /// An agent's pane (a team agent, or one candi detected).
    Agent,
    /// The project's board.
    Board,
    /// A plain shell (or any other program).
    Shell,
}

/// The target of a candi action, for [`candi_confirm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Pane(PaneKind),
    /// A tab; `holds_other`: it holds a non-agent pane or the board.
    Tab {
        holds_other: bool,
    },
    Workspace,
    Other,
}

/// Does this candi action need the user's confirm? `Some(why)` when it does.
pub fn candi_confirm(tool: &str, target: Target) -> Option<&'static str> {
    match (tool, target) {
        ("workspace_close", _) => Some("closes a whole workspace and every pane in it"),
        ("tab_close", Target::Tab { holds_other: true }) => {
            Some("the tab holds a shell pane or the board")
        }
        ("pane_send" | "pane_keys" | "pane_write", Target::Pane(k)) if k != PaneKind::Agent => {
            Some("input to a pane that is not an agent's")
        }
        ("pane_close", Target::Pane(k)) if k != PaneKind::Agent => {
            Some("closes a pane that is not an agent's")
        }
        _ => None,
    }
}

/// candi API methods `candi_call` never runs (docs/agent-control.md, "Not
/// exposed"): dangerous, secret, identity or client-only.
pub const CANDI_CALL_DENIED: &[&str] = &[
    "server.stop",
    "server.live_handoff",
    "server.ssh_agent.register",
    "client.",
    "client_shell.",
    "session.delete",
    "workspace.report_metadata",
    "pane.input.set",
    "pane.link.",
    "pane.report_",
    "pane.clear_agent_authority",
    "pane.release_agent",
    "events.subscribe",
    "integration.install",
    "integration.uninstall",
    "plugin.link",
    "plugin.unlink",
    "plugin.enable",
    "plugin.disable",
    "plugin.action.invoke",
    "jonggrang.exec",
];

/// Why `candi_call` refuses `method`, if it does.
pub fn candi_call_refusal(method: &str) -> Option<String> {
    CANDI_CALL_DENIED
        .iter()
        .find(|d| {
            if d.ends_with('.') || d.ends_with('_') {
                method.starts_with(*d)
            } else {
                method == **d || method.starts_with(&format!("{d}."))
            }
        })
        .map(|d| {
            format!("candi_call refuses {method}: `{d}` is never exposed (docs/agent-control.md)")
        })
}

/// A project's `.jonggrang/runtime.json`: (session, workspace, board pane).
fn runtime_of(root: &Path) -> Option<(String, String, Option<String>)> {
    let text = std::fs::read_to_string(root.join(".jonggrang").join("runtime.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let session = v
        .get("session")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    let ws = v.get("workspace").and_then(Value::as_str)?.to_string();
    let board = v
        .get("board_pane")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some((session, ws, board))
}

fn list(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The part of the candi session the operator may see, loaded per call.
pub(crate) struct Space {
    /// The candi session these workspaces live in.
    pub(crate) session: String,
    /// Is it the operator's own session?
    pub(crate) own: bool,
    /// In-scope workspaces (candi `WorkspaceInfo`).
    pub(crate) workspaces: Vec<Value>,
    /// Workspace id → project root.
    pub(crate) project_of: HashMap<String, PathBuf>,
    pub(crate) boards: HashSet<String>,
    /// Pane id → the team agent in it.
    pub(crate) agents: HashMap<String, Value>,
}

impl Space {
    /// The operator's own session.
    pub(crate) fn load(op: &Operator) -> Result<Space, String> {
        let own = op.cfg.session.clone();
        Space::load_in(op, &own)
    }

    /// Candi session `session` (the caller checked it is in scope:
    /// [`session_in_scope`]).
    pub(crate) fn load_in(op: &Operator, session: &str) -> Result<Space, String> {
        let all = list(
            &op.candi_in(session, "workspace.list", json!({}))?,
            "workspaces",
        );
        let roots: Vec<PathBuf> = if op.cfg.projects.is_empty() {
            projects_in_scope(op)
                .unwrap_or_default()
                .iter()
                .filter_map(|p| p.get("path").and_then(Value::as_str).map(PathBuf::from))
                .collect()
        } else {
            op.cfg.projects.clone()
        };
        let mut project_of = HashMap::new();
        let mut boards = HashSet::new();
        let mut agents = HashMap::new();
        for root in roots {
            let Some((ws_session, ws, board)) = runtime_of(&root) else {
                continue;
            };
            if ws_session != session {
                continue;
            }
            boards.extend(board);
            if let Ok(l) = jg_core::SqliteLedger::open(&root) {
                for a in l.list_agents().unwrap_or_default() {
                    if let Some(p) = &a.pane_id {
                        agents.insert(
                            p.clone(),
                            json!({"id": a.id, "name": a.name, "role": a.role.as_str(), "harness": a.kind,
                                   "status": a.status, "project": root.display().to_string()}),
                        );
                    }
                }
            }
            project_of.insert(ws, root);
        }
        let open = op.cfg.projects.is_empty();
        let workspaces = all
            .into_iter()
            .filter(|w| open || project_of.contains_key(s(w, "workspace_id")))
            .collect();
        Ok(Space {
            session: session.to_string(),
            own: session == op.cfg.session,
            workspaces,
            project_of,
            boards,
            agents,
        })
    }

    /// Log the call to the project that owns workspace `ws`, if any: its
    /// event log then records the action (outcome of a confirm included).
    pub(crate) fn touch(&self, op: &Operator, ws: &str) {
        if let Some(root) = self.project_of.get(ws) {
            op.touched.replace(Some(root.clone()));
        }
    }

    pub(crate) fn ws_ids(&self) -> Vec<String> {
        self.workspaces
            .iter()
            .map(|w| s(w, "workspace_id").to_string())
            .collect()
    }

    /// A workspace by id or label, in scope. None given: the only one.
    pub(crate) fn workspace(&self, want: Option<&str>) -> Result<String, String> {
        let want = want.map(str::trim).filter(|w| !w.is_empty());
        let hits: Vec<&Value> = self
            .workspaces
            .iter()
            .filter(|w| match want {
                Some(x) => s(w, "workspace_id") == x || s(w, "label") == x,
                None => true,
            })
            .collect();
        match hits.as_slice() {
            [one] => Ok(s(one, "workspace_id").to_string()),
            [] => Err(match want {
                Some(x) => {
                    format!("no workspace {x} in this operator's scope (see workspace_list)")
                }
                None => "no workspace in this operator's scope".into(),
            }),
            _ => Err("pass workspace: more than one matches (see workspace_list)".into()),
        }
    }

    pub(crate) fn tabs(&self, op: &Operator) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        for ws in self.ws_ids() {
            out.extend(list(
                &self.call(op, "tab.list", json!({"workspace_id": ws}))?,
                "tabs",
            ));
        }
        Ok(out)
    }

    pub(crate) fn panes(&self, op: &Operator) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        for ws in self.ws_ids() {
            out.extend(list(
                &self.call(op, "pane.list", json!({"workspace_id": ws}))?,
                "panes",
            ));
        }
        Ok(out)
    }

    /// One candi call in this space's session.
    pub(crate) fn call(&self, op: &Operator, method: &str, params: Value) -> Result<Value, String> {
        op.candi_in(&self.session, method, params)
    }

    /// `id` as a client passes it back: bare in the own session, else
    /// qualified `<session>/<id>`.
    pub(crate) fn client_id(&self, id: &str) -> String {
        if self.own {
            id.to_string()
        } else {
            format!("{}/{id}", self.session)
        }
    }

    pub(crate) fn kind(&self, pane: &Value) -> PaneKind {
        let id = s(pane, "pane_id");
        if self.boards.contains(id) {
            PaneKind::Board
        } else if self.agents.contains_key(id) || !s(pane, "agent").is_empty() {
            PaneKind::Agent
        } else {
            PaneKind::Shell
        }
    }

    /// A tab by id or label, in scope.
    pub(crate) fn tab(&self, op: &Operator, want: &str) -> Result<Value, String> {
        let tabs = self.tabs(op)?;
        let hits: Vec<&Value> = tabs
            .iter()
            .filter(|t| s(t, "tab_id") == want || s(t, "label") == want)
            .collect();
        match hits.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(format!(
                "no tab {want} in this operator's scope (see tab_list)"
            )),
            _ => Err(format!("more than one tab is labelled {want}: pass its id")),
        }
    }

    /// A pane by id, in scope.
    pub(crate) fn pane(&self, op: &Operator, id: &str) -> Result<Value, String> {
        self.panes(op)?
            .into_iter()
            .find(|p| s(p, "pane_id") == id)
            .ok_or_else(|| {
                format!(
                    "no pane {} in this operator's scope (see pane_list)",
                    self.client_id(id)
                )
            })
    }

    /// One pane as `pane_list` shows it.
    pub(crate) fn pane_view(&self, p: &Value) -> Value {
        let id = s(p, "pane_id");
        let title = crate::operator_events::pane_title(p);
        let mut v = json!({
            "id": self.client_id(id),
            "session": self.session,
            "qualified_id": format!("{}/{id}", self.session),
            "workspace": s(p, "workspace_id"),
            "tab": s(p, "tab_id"),
            "title": title,
            "name": p.get("label").and_then(Value::as_str).filter(|l| !l.is_empty()),
            "focused": p.get("focused").and_then(Value::as_bool).unwrap_or(false),
            "kind": match self.kind(p) { PaneKind::Agent => "agent", PaneKind::Board => "board", PaneKind::Shell => "shell" },
        });
        if let Some(cwd) = p.get("cwd").filter(|c| !c.is_null()) {
            v["cwd"] = cwd.clone();
        }
        if let Some(a) = self.agents.get(id) {
            v["agent"] = a.clone();
        } else if !s(p, "agent").is_empty() {
            // An agent candi detected, not one of a team: no id or role.
            v["agent"] = json!({"name": s(p, "agent"), "harness": s(p, "agent"),
                                "status": s(p, "agent_status")});
        }
        if let Some(root) = self.project_of.get(s(p, "workspace_id")) {
            v["project"] = json!(root.display().to_string());
        }
        v
    }
}

/// The candi sessions the pane tools may reach, the operator's own first:
/// its own session, the sessions running a project in scope, and the
/// sessions the operator config names (`operator.sessions`,
/// `--allow-session`). Other sessions (the user's `default`, say) are out.
pub(crate) fn pane_sessions(op: &Operator) -> Vec<String> {
    let mut out = vec![op.cfg.session.clone()];
    for p in projects_in_scope(op).unwrap_or_default() {
        let running = p.get("running").and_then(Value::as_bool).unwrap_or(false);
        if let (true, Some(name)) = (running, p.get("session").and_then(Value::as_str)) {
            if op.cfg.allows_session(name) && !out.iter().any(|s| s == name) {
                out.push(name.to_string());
            }
        }
    }
    for name in &op.cfg.sessions {
        if !out.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

/// Refuse a session the pane tools may not reach ([`pane_sessions`]).
pub(crate) fn session_in_scope(op: &Operator, name: &str) -> Result<(), String> {
    if name == op.cfg.session || pane_sessions(op).iter().any(|s| s == name) {
        Ok(())
    } else {
        Err(format!(
            "session {name} is outside this operator's scope (no project in scope runs there)"
        ))
    }
}

/// The candi session running project `project` (name or path, in scope).
pub(crate) fn project_session(op: &Operator, project: &str) -> Result<String, String> {
    let mut one = Map::new();
    one.insert("project".into(), json!(project));
    let root = resolve(op, &one, false)?;
    let same = |p: &Value| {
        p.get("path").and_then(Value::as_str).is_some_and(|path| {
            std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path)) == root
        })
    };
    let entry = projects_in_scope(op)?.into_iter().find(same);
    let running = entry
        .as_ref()
        .filter(|p| p.get("running").and_then(Value::as_bool).unwrap_or(false))
        .and_then(|p| p.get("session").and_then(Value::as_str))
        .map(str::to_string);
    running.ok_or_else(|| format!("project {project} is not running in a candi session"))
}

/// The session a call names: `session`, else `project`'s, else the
/// operator's own; checked against the scope.
pub(crate) fn session_arg(op: &Operator, args: &Map<String, Value>) -> Result<String, String> {
    let session = opt_str(args, "session")?.filter(|s| !s.trim().is_empty());
    let project = opt_str(args, "project")?.filter(|s| !s.trim().is_empty());
    let name = match (session, project) {
        (Some(s), _) => s.trim().to_string(),
        (None, Some(p)) => project_session(op, &p)?,
        (None, None) => return default_session(op),
    };
    session_in_scope(op, &name)?;
    Ok(name)
}

/// How to bring a stopped candi session back, for `not running: …` errors.
const START_HINT: &str = "start it with session_create or jonggrang up";

/// The session a call that names none (no `session`, `project` or
/// qualified id) goes to: the operator connection's own session while it
/// runs. When it is stopped: the one running session in scope that runs
/// a project in scope, so a connection bound to a stale session still
/// works with a single running team. Err `not running: …` when none runs,
/// or when several do (pass `project` or `session` then).
pub(crate) fn default_session(op: &Operator) -> Result<String, String> {
    let own = op.cfg.session.clone();
    match op.candi_in(&own, "workspace.list", json!({})) {
        Ok(_) => return Ok(own),
        Err(e) if !session_down(&e) => return Err(e),
        Err(_) => {}
    }
    let mut running: Vec<String> = vec![];
    for p in projects_in_scope(op).unwrap_or_default() {
        let Some(name) = p.get("session").and_then(Value::as_str) else {
            continue;
        };
        let live = p.get("running").and_then(Value::as_bool).unwrap_or(false);
        if !live || name == own || !op.cfg.allows_session(name) || running.iter().any(|s| s == name)
        {
            continue;
        }
        if op.candi_in(name, "workspace.list", json!({})).is_ok() {
            running.push(name.to_string());
        }
    }
    match running.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!(
            "not running: this operator's candi session {own} is stopped and no project in scope runs in another ({START_HINT})"
        )),
        many => Err(format!(
            "not running: this operator's candi session {own} is stopped; pass project or session (running in scope: {})",
            many.join(", ")
        )),
    }
}

/// [`Space::load_in`], with a stopped session said plainly.
pub(crate) fn load_running(op: &Operator, session: &str) -> Result<Space, String> {
    Space::load_in(op, session).map_err(|e| {
        if session_down(&e) {
            format!("not running: candi session {session} is stopped ({START_HINT})")
        } else {
            e
        }
    })
}

/// The space of the session a call names ([`session_arg`]: `session`,
/// else `project`'s, else [`default_session`]).
pub(crate) fn space_arg(op: &Operator, args: &Map<String, Value>) -> Result<Space, String> {
    let session = session_arg(op, args)?;
    load_running(op, &session)
}

/// Split a pane id a client passed: `<session>/<pane>` or a bare pane id
/// (no session).
pub(crate) fn split_pane_id(id: &str) -> (Option<&str>, &str) {
    match id.split_once('/') {
        Some((s, p)) if !s.is_empty() && !p.is_empty() => (Some(s), p),
        _ => (None, id),
    }
}

/// The target of a pane tool: its session (from a qualified `pane`, else
/// `session`, else `project`, else the operator's own), checked against
/// the scope, and the bare candi pane id.
pub(crate) fn pane_target(
    op: &Operator,
    args: &Map<String, Value>,
) -> Result<(String, String), String> {
    let raw = req_str(args, "pane")?;
    let (qualified, bare) = split_pane_id(raw.trim());
    let session = match qualified {
        Some(q) => {
            if let Some(s) = opt_str(args, "session")?.filter(|s| !s.trim().is_empty()) {
                if s.trim() != q {
                    return Err(format!(
                        "pane {raw} is in session {q}, not in session {}",
                        s.trim()
                    ));
                }
            }
            session_in_scope(op, q)?;
            q.to_string()
        }
        None => session_arg(op, args)?,
    };
    Ok((session, bare.to_string()))
}

/// [`pane_target`], then the pane's space and the pane (in scope).
pub(crate) fn pane_in_scope(
    op: &Operator,
    args: &Map<String, Value>,
) -> Result<(Space, String, Value), String> {
    let (session, id) = pane_target(op, args)?;
    let sp = Space::load_in(op, &session)?;
    let p = sp.pane(op, &id)?;
    Ok((sp, id, p))
}

/// Does this candi error say the session's server is down?
fn session_down(e: &str) -> bool {
    let e = e.to_ascii_lowercase();
    e.contains("not running") || e.contains("not reachable")
}

/// The candi session an agent-scoped call on the project at `root` (in
/// scope) goes to: the session the project's `.jonggrang/runtime.json`
/// records, else the `session` (running) or `last_session` that
/// `jonggrang projects` has for it. Never the connection's own session
/// unless the project runs there: a connection bound to a stale, stopped
/// session still reaches the agents of a running project. Err
/// `not running: …` when that session is stopped.
pub(crate) fn root_session(op: &Operator, root: &Path) -> Result<String, String> {
    let label = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());
    let recorded = runtime_of(root).map(|(s, _, _)| s).or_else(|| {
        let same = |p: &Value| {
            p.get("path").and_then(Value::as_str).is_some_and(|path| {
                std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path)) == root
            })
        };
        let entry = projects_in_scope(op).ok()?.into_iter().find(same)?;
        ["session", "last_session"]
            .iter()
            .find_map(|k| entry.get(*k).and_then(Value::as_str).map(str::to_string))
    });
    let start = START_HINT;
    let Some(session) = recorded.filter(|s| !s.trim().is_empty()) else {
        return Err(format!(
            "not running: project {label} has no candi session ({start})"
        ));
    };
    match op.candi_in(&session, "workspace.list", json!({})) {
        Ok(_) => Ok(session),
        Err(e) if session_down(&e) => Err(format!(
            "not running: project {label}'s candi session {session} is stopped ({start})"
        )),
        Err(e) => Err(e),
    }
}

/// An agent's pane for an agent-scoped call: the project's running
/// session ([`root_session`]), its space and the pane (which must exist
/// there). `pane` is the bare candi pane id the ledger records.
pub(crate) fn agent_pane(
    op: &Operator,
    root: &Path,
    pane: &str,
) -> Result<(Space, String, Value), String> {
    let session = root_session(op, root)?;
    let sp = Space::load_in(op, &session)?;
    let p = sp.pane(op, pane)?;
    Ok((sp, pane.to_string(), p))
}

fn prop(d: &str) -> Value {
    json!({"type": "string", "description": d})
}

fn spec(name: &'static str, read_only: bool, def: Value) -> ToolSpec {
    ToolSpec {
        name,
        read_only,
        def,
    }
}

/// The candi tool schemas.
pub fn defs() -> Vec<ToolSpec> {
    let ws =
        prop("Workspace id or label (see workspace_list). Optional when only one is in scope.");
    let tab = prop("Tab id or label (see tab_list).");
    let pane = prop("Pane id (see pane_list): bare (`w1:p1`, in the operator's own session, or in the one `session` / `project` names) or qualified with its session (`jg-api/w1:p1`).");
    let session = prop("candi session of the pane (see pane_list's `session`). Default: the operator's own while it runs; when it is stopped, the one running session of a project in scope. Sessions in scope: the own one, those running a project in scope and those the operator config allows.");
    let project = prop("Project name or root path: the pane is in the candi session that runs it. Not with session.");
    let in_session = prop("candi session to act in (see session_list, or pane_list's `session`; in scope: the own one, those running a project in scope and those the operator config allows). Default: the operator's own while it runs; when it is stopped, the one running session of a project in scope.");
    let in_project =
        prop("Project name or root path: act in the candi session that runs it. Not with session.");
    vec![
        spec("workspace_list", true, tool(
            "workspace_list",
            "Workspaces in scope of the operator's candi session (or of the session `session` / `project` names): id, number, label, focused, tab and pane counts, the project each belongs to and the git branch of its repo (branch; absent outside a repo or on a detached HEAD).",
            json!({"session": in_session, "project": in_project}), &[])),
        spec("workspace_focus", false, tool(
            "workspace_focus", "Focus a workspace.",
            json!({"session": in_session, "project": in_project, "workspace": ws}), &["workspace"])),
        spec("workspace_close", false, tool(
            "workspace_close",
            "Close a workspace and every pane in it (a team's agents included; use team_down to stop a team cleanly). Needs the user's confirm in control mode.",
            json!({"session": in_session, "project": in_project, "workspace": ws}), &["workspace"])),
        spec("tab_list", true, tool(
            "tab_list", "Tabs of the workspaces in scope (or of one): id, workspace, label, focused, pane count.",
            json!({"session": in_session, "project": in_project, "workspace": ws}), &[])),
        spec("tab_create", false, tool(
            "tab_create", "Create a tab (with one shell pane) in a workspace.",
            json!({"session": in_session, "project": in_project, "workspace": ws, "label": prop("Tab label. Default: name, when given."), "cwd": prop("Working directory of its shell."),
                   "name": prop(PANE_NAME),
                   "focus": {"type": "boolean", "description": "Focus the new tab. Default false."}}), &[])),
        spec("tab_close", false, tool(
            "tab_close",
            "Close a tab and its panes. Needs the user's confirm in control mode when it holds a shell pane or the board.",
            json!({"session": in_session, "project": in_project, "tab": tab}), &["tab"])),
        spec("tab_focus", false, tool(
            "tab_focus", "Focus a tab.", json!({"session": in_session, "project": in_project, "tab": tab}), &["tab"])),
        spec("tab_rename", false, tool(
            "tab_rename", "Rename a tab (its label).",
            json!({"session": in_session, "project": in_project, "tab": tab, "label": prop("The new label.")}), &["tab", "label"])),
        spec("tab_move", false, tool(
            "tab_move", "Move a tab to another place among its workspace's tabs.",
            json!({"session": in_session, "project": in_project, "tab": tab, "position": {"type": "integer", "description": "Its new place, 1 = first (tab_list order)."}}), &["tab", "position"])),
        spec("layout_get", true, tool(
            "layout_get",
            "A tab's split tree: splits (direction, ratio, children) down to its panes, the pane ids in order, the zoomed and the focused pane, and for a team tab its layout preset.",
            json!({"session": in_session, "project": in_project, "tab": tab}), &["tab"])),
        spec("split_resize", false, tool(
            "split_resize",
            "Resize a pane against its sibling in the split that holds it: set its share of that split (ratio) or grow / shrink it (delta).",
            json!({"pane": pane, "session": session, "project": project,
                   "ratio": {"type": "number", "description": "The pane's new share of its split, 0.1 to 0.9."},
                   "delta": {"type": "number", "description": "Add this to the pane's share (negative shrinks it), e.g. 0.1. Not with ratio."}}), &["pane"])),
        spec("pane_list", true, tool(
            "pane_list",
            "Panes of the workspaces in scope of the operator's own candi session (or of the session `session` / `project` names, or of every session in scope with all_sessions; or of one workspace): id (bare in the own session, else qualified `<session>/<pane>`), session, qualified_id, workspace, tab, title, cwd, kind (agent, board, shell), the agent's name, role and status, its project, program_status (state, kind, msg, progress, app, seen, source: OSC 7501 record, agent status, or the foreground process), unseen (an agent that finished or a done/error record nobody has looked at; mark_seen clears it) and the foreground program other than the shell (process).",
            json!({"workspace": ws, "session": session, "project": project,
                   "all_sessions": {"type": "boolean", "description": "List the panes of every candi session in scope (the own one first). A session that cannot be reached is named in `unreachable`. Not with session or project. Default false."}}), &[])),
        spec("pane_read", true, tool(
            "pane_read",
            "Read a pane: its recent output with scrollback (default) or only the screen, as plain text or with ANSI escapes. Page back through the history with offset.",
            json!({"pane": pane, "session": session, "project": project,
                   "lines": {"type": "integer", "description": "Last N lines (after skipping offset). Default 200, at most 2000."},
                   "offset": {"type": "integer", "description": "Skip this many of the newest lines first, to page back: offset 0 lines 200, then offset 200 lines 200, … offset + lines is at most 2000; fewer lines than asked means the top of the history. Default 0. Not with screen."},
                   "screen": {"type": "boolean", "description": "Only the visible screen. Default false."},
                   "ansi": {"type": "boolean", "description": "Keep ANSI escapes (colours, attributes) instead of plain text. Default false."}}), &["pane"])),
        spec("pane_send", false, tool(
            "pane_send",
            "Type text into a pane, then Enter (unless enter: false). An agent's pane takes it in control mode; a shell pane needs the user's confirm.",
            json!({"pane": pane, "session": session, "project": project, "text": prop("Text to type."),
                   "enter": {"type": "boolean", "description": "Press Enter after the text. Default true."}}), &["pane", "text"])),
        spec("pane_keys", false, tool(
            "pane_keys",
            "Send keys to a pane, e.g. ctrl+c, esc, enter, up, shift+tab, f5. Named keys: enter, esc, tab, backspace, space, up, down, left, right, menu, plus, minus, comma, period, slash, backslash, quote, double_quote, semicolon, colon, percent, ampersand, backtick; also any single character and f1 to f12, after modifiers ctrl, shift, alt, cmd, hyper joined with + (the spec's key_names has aliases and rules). Same confirm rule as pane_send.",
            json!({"pane": pane, "session": session, "project": project, "keys": {"type": "array", "items": {"type": "string"}, "description": "Keys in order, e.g. [\"ctrl+c\"]."}}), &["pane", "keys"])),
        spec("pane_split", false, tool(
            "pane_split", "Split a pane: a new shell beside it.",
            json!({"pane": pane, "session": session, "project": project, "direction": {"type": "string", "enum": ["right", "down"], "description": "Default right."},
                   "cwd": prop("Working directory of the new shell."), "name": prop(PANE_NAME)}), &["pane"])),
        spec("pane_close", false, tool(
            "pane_close",
            "Close a pane. Closing a pane that is not an agent's (a shell, the board) needs the user's confirm in control mode.",
            json!({"pane": pane, "session": session, "project": project}), &["pane"])),
        spec("pane_focus", false, tool(
            "pane_focus", "Focus a pane.", json!({"pane": pane, "session": session, "project": project}), &["pane"])),
        spec("pane_zoom", false, tool(
            "pane_zoom", "Zoom a pane to fill its tab, or unzoom it.",
            json!({"pane": pane, "session": session, "project": project, "mode": {"type": "string", "enum": ["toggle", "on", "off"], "description": "Default toggle."}}), &["pane"])),
        spec("layout_apply", false, tool(
            "layout_apply",
            "Lay out a project's team tab in a preset (like `jonggrang layout <tab> <preset>`), or tab `apply` (agents to their placement tabs) or `reset` (the workspace back to what jonggrang.yaml builds).",
            json!({"project": prop("Project name or root path. Optional when only one project is in scope."),
                   "tab": prop("A team tab, `apply` or `reset`."),
                   "preset": {"type": "string", "enum": ["rows", "columns", "grid", "main-top", "main-left"], "description": "Omit to print the tab's current preset."},
                   "board": {"type": "string", "enum": ["right", "bottom", "none"], "description": "Where the board goes."}}), &["tab"])),
        spec("notify", false, tool(
            "notify", "Show a candi notification (toast) to the user.",
            json!({"title": prop("Title."), "body": prop("Body text."), "session": in_session, "project": in_project}), &["title"])),
        spec("notifications", true, crate::operator_seen::notifications_def()),
        spec("mark_seen", false, crate::operator_seen::mark_seen_def()),
        spec("events_wait", true, crate::operator_events::def()),
        spec("events_history", true, crate::operator_events::history_def()),
        spec("gate_log", true, crate::operator_events::gate_log_def()),
        spec("diff", true, tool(
            "diff",
            "A project's working-tree diff against HEAD, or with task the diff of everything that task touched. Size-limited.",
            json!({"project": prop("Project name or root path. Optional when only one project is in scope."),
                   "task": prop("Task id: its changeset instead of the working tree."),
                   "max_bytes": {"type": "integer", "description": "Cut the diff here. Default 65536, at most 524288."}}), &[])),
        spec("files_read", true, tool(
            "files_read",
            "Read a text file inside a project in scope. Size-limited. Env files, credentials, the bot store and local-mcp.toml are refused.",
            json!({"project": prop("Project name or root path. Optional when only one project is in scope."),
                   "path": prop("File path relative to the project root."),
                   "max_bytes": {"type": "integer", "description": "Read at most this much. Default 65536, at most 524288."}}), &["path"])),
        spec("candi_call", false, tool(
            "candi_call",
            "Raw candi socket API call (escape hatch for methods with no tool of their own). Only with operator.candi_call: true and full mode. Dangerous, secret and identity methods are refused, and ids in params must be in scope.",
            json!({"method": prop("candi API method, e.g. \"pane.scroll\"."),
                   "params": {"type": "object", "description": "Its params object."},
                   "session": in_session, "project": in_project}), &["method"])),
    ]
    .into_iter()
    .chain(crate::operator_tty::defs())
    .collect()
}

/// Run candi tool `name` if this module owns it (already gated).
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "workspace_list" => workspace_list(op, args),
        "workspace_focus" | "workspace_close" => (|| {
            let sp = space_arg(op, args)?;
            let ws = sp.workspace(opt_str(args, "workspace")?.as_deref())?;
            sp.touch(op, &ws);
            let method = if name == "workspace_close" {
                op.confirm(name, candi_confirm(name, Target::Workspace))?;
                "workspace.close"
            } else {
                "workspace.focus"
            };
            done(sp.call(op, method, json!({"workspace_id": ws}))?)
        })(),
        "tab_list" => (|| {
            let sp = space_arg(op, args)?;
            let want = opt_str(args, "workspace")?.filter(|w| !w.trim().is_empty());
            let only = match want {
                Some(w) => Some(sp.workspace(Some(&w))?),
                None => None,
            };
            let tabs: Vec<Value> = sp
                .tabs(op)?
                .iter()
                .filter(|t| only.as_deref().is_none_or(|w| s(t, "workspace_id") == w))
                .map(|t| json!({"id": s(t, "tab_id"), "workspace": s(t, "workspace_id"), "label": s(t, "label"),
                                "focused": t.get("focused"), "panes": t.get("pane_count")}))
                .collect();
            Ok(pretty(&json!({"tabs": tabs})))
        })(),
        "tab_create" => (|| {
            let sp = space_arg(op, args)?;
            let ws = sp.workspace(opt_str(args, "workspace")?.as_deref())?;
            sp.touch(op, &ws);
            let mut p = json!({"workspace_id": ws, "focus": args.get("focus").and_then(Value::as_bool).unwrap_or(false)});
            let name = pane_name_arg(args)?;
            for k in ["label", "cwd"] {
                if let Some(v) = opt_str(args, k)?.filter(|v| !v.trim().is_empty()) {
                    p[k] = json!(v);
                }
            }
            if let (Some(n), None) = (&name, p.get("label")) {
                p["label"] = json!(n);
            }
            let mut r = sp.call(op, "tab.create", p)?;
            if let Some(n) = &name {
                name_new_pane(op, &sp, &mut r, n)?;
            }
            done(r)
        })(),
        "tab_close" | "tab_focus" => (|| {
            let sp = space_arg(op, args)?;
            let t = sp.tab(op, &req_str(args, "tab")?)?;
            let id = s(&t, "tab_id").to_string();
            sp.touch(op, s(&t, "workspace_id"));
            let method = if name == "tab_close" {
                let holds_other = sp
                    .panes(op)?
                    .iter()
                    .filter(|p| s(p, "tab_id") == id)
                    .any(|p| sp.kind(p) != PaneKind::Agent);
                op.confirm(name, candi_confirm(name, Target::Tab { holds_other }))?;
                "tab.close"
            } else {
                "tab.focus"
            };
            done(sp.call(op, method, json!({"tab_id": id}))?)
        })(),
        "tab_rename" | "tab_move" => (|| {
            let sp = space_arg(op, args)?;
            let t = sp.tab(op, &req_str(args, "tab")?)?;
            let id = s(&t, "tab_id").to_string();
            let ws = s(&t, "workspace_id").to_string();
            sp.touch(op, &ws);
            if name == "tab_rename" {
                let label = req_str(args, "label")?;
                return done(sp.call(op, "tab.rename", json!({"tab_id": id, "label": label}))?);
            }
            let order: Vec<String> = sp
                .tabs(op)?
                .iter()
                .filter(|t| s(t, "workspace_id") == ws)
                .map(|t| s(t, "tab_id").to_string())
                .collect();
            let pos = match args.get("position") {
                None | Some(Value::Null) => {
                    return Err("missing required argument `position`".into())
                }
                Some(v) => v
                    .as_u64()
                    .filter(|n| *n >= 1 && (*n as usize) <= order.len())
                    .ok_or_else(|| {
                        format!(
                            "position must be 1 to {} (the workspace's tab count)",
                            order.len()
                        )
                    })?,
            };
            let (from, to) = (
                order.iter().position(|t| *t == id).unwrap_or(0),
                pos as usize - 1,
            );
            if from == to {
                return Ok("(ok)".into());
            }
            // candi takes the insert slot before removing the tab.
            let insert = if from < to { to + 1 } else { to };
            done(sp.call(
                op,
                "tab.move",
                json!({"tab_id": id, "insert_index": insert}),
            )?)
        })(),
        "layout_get" => layout_get(op, args),
        "split_resize" => split_resize(op, args),
        "pane_list" => pane_list(op, args),
        "pane_read" => pane_read(op, args),
        "pane_send" | "pane_keys" | "pane_split" | "pane_close" | "pane_focus" | "pane_zoom" => {
            pane_action(op, name, args)
        }
        "layout_apply" => (|| {
            let root = resolve(op, args, false)?;
            let tab = req_str(args, "tab")?;
            let mut argv = vec![
                "--root".to_string(),
                root.display().to_string(),
                "layout".into(),
                "--json".into(),
            ];
            if let Some(b) = opt_str(args, "board")?.filter(|b| !b.is_empty()) {
                argv.extend(["--board".into(), b]);
            }
            argv.extend(["--".into(), tab]);
            if let Some(p) = opt_str(args, "preset")?.filter(|p| !p.is_empty()) {
                argv.push(p);
            }
            (op.cli)(&argv)
        })(),
        "notify" => (|| {
            let mut p = json!({"title": req_str(args, "title")?});
            if let Some(b) = opt_str(args, "body")?.filter(|b| !b.is_empty()) {
                p["body"] = json!(b);
            }
            let session = session_arg(op, args)?;
            let out = done(op.candi_in(&session, "notification.show", p.clone())?);
            if let Some(log) = crate::operator_events::host_log(op) {
                p["client"] = json!(op.client.borrow().clone());
                p["source"] = json!("notify");
                p["scope"] = json!({"projects": crate::operator_events::op_projects(op)});
                crate::operator_events::host_emit(&log, "notify", p);
            }
            out
        })(),
        "notifications" => crate::operator_seen::notifications(op, args),
        "mark_seen" => crate::operator_seen::mark_seen(op, args),
        "events_wait" => crate::operator_events::wait(op, args),
        "events_history" => crate::operator_events::history(op, args),
        "gate_log" => crate::operator_events::gate_log(op, args),
        "diff" => crate::operator_files::diff(op, args),
        "files_read" => crate::operator_files::read(op, args),
        "candi_call" => candi_call(op, args),
        "pane_open_shell" | "pane_write" | "pane_resize" => {
            return crate::operator_tty::call(op, name, args)
        }
        _ => return None,
    })
}

/// candi's layout tree (`layout.export`'s `root`) as `layout_get` shows
/// it; pushes the pane ids, left to right, onto `panes`.
fn tree_view(node: &Value, panes: &mut Vec<String>) -> Value {
    if s(node, "type") == "split" {
        let first = tree_view(node.get("first").unwrap_or(&Value::Null), panes);
        let second = tree_view(node.get("second").unwrap_or(&Value::Null), panes);
        json!({"type": "split", "direction": s(node, "direction"),
               "ratio": node.get("ratio").and_then(Value::as_f64).map(round3),
               "children": [first, second]})
    } else {
        let id = s(node, "pane_id").to_string();
        panes.push(id.clone());
        json!({"type": "pane", "pane": id})
    }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// A `layout.export` result (`{layout: LayoutDescription}`) as `layout_get`
/// shows it, without the preset.
pub(crate) fn layout_view(r: &Value) -> Value {
    let l = r.get("layout").unwrap_or(r);
    let mut panes = vec![];
    let root = tree_view(l.get("root").unwrap_or(&Value::Null), &mut panes);
    let focused = s(l, "focused_pane_id");
    let zoomed = l.get("zoomed").and_then(Value::as_bool).unwrap_or(false);
    json!({
        "tab": s(l, "tab_id"),
        "workspace": s(l, "workspace_id"),
        "focused_pane": focused,
        "zoomed": if zoomed { json!(focused) } else { Value::Null },
        "panes": panes,
        "root": root,
    })
}

fn layout_get(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let sp = space_arg(op, args)?;
    let t = sp.tab(op, &req_str(args, "tab")?)?;
    let (id, ws, label) = (s(&t, "tab_id"), s(&t, "workspace_id"), s(&t, "label"));
    sp.touch(op, ws);
    let mut v = layout_view(&sp.call(op, "layout.export", json!({"tab_id": id}))?);
    v["label"] = json!(label);
    v["preset"] = Value::Null;
    // A team tab's preset: what `jonggrang layout <tab>` prints.
    if let (Some(root), false) = (sp.project_of.get(ws), label.is_empty()) {
        let argv: Vec<String> = [
            "--root",
            &root.display().to_string(),
            "layout",
            "--json",
            "--",
            label,
        ]
        .iter()
        .map(|x| x.to_string())
        .collect();
        if let Some(p) = (op.cli)(&argv)
            .ok()
            .and_then(|o| serde_json::from_str::<Value>(&o).ok())
            .filter(|p| p.get("layout").is_some_and(Value::is_string))
        {
            v["preset"] = json!({"layout": p["layout"], "board": p.get("board")});
        }
    }
    Ok(pretty(&v))
}

/// The path (false: first child, true: second) from `node` down to pane `id`.
fn path_to(node: &Value, id: &str, path: &mut Vec<bool>) -> bool {
    if s(node, "type") != "split" {
        return s(node, "pane_id") == id;
    }
    for (side, key) in [(false, "first"), (true, "second")] {
        path.push(side);
        if node.get(key).is_some_and(|n| path_to(n, id, path)) {
            return true;
        }
        path.pop();
    }
    false
}

fn split_resize(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let (sp, id, p) = pane_in_scope(op, args)?;
    sp.touch(op, s(&p, "workspace_id"));
    let num = |k: &str| -> Result<Option<f64>, String> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|x| x.is_finite())
                .map(Some)
                .ok_or_else(|| format!("{k} must be a number")),
        }
    };
    let (ratio, delta) = (num("ratio")?, num("delta")?);
    if ratio.is_some() == delta.is_some() {
        return Err("pass ratio or delta (one of them)".into());
    }
    if let Some(r) = ratio.filter(|r| !(0.1..=0.9).contains(r)) {
        return Err(format!("ratio must be 0.1 to 0.9, not {r}"));
    }
    let tab = s(&p, "tab_id").to_string();
    let r = sp.call(op, "layout.export", json!({"tab_id": tab}))?;
    let l = r.get("layout").unwrap_or(&r);
    let mut path = vec![];
    if !l.get("root").is_some_and(|n| path_to(n, &id, &mut path)) {
        return Err(format!("pane {id} is not in its tab's layout"));
    }
    let Some(second) = path.pop() else {
        return Err(format!(
            "pane {id} fills its tab: there is no split to resize"
        ));
    };
    let mut split = l.get("root").unwrap_or(&Value::Null);
    for side in &path {
        split = split
            .get(if *side { "second" } else { "first" })
            .unwrap_or(&Value::Null);
    }
    let first = split.get("ratio").and_then(Value::as_f64).unwrap_or(0.5);
    let share = if second { 1.0 - first } else { first };
    let share = ratio
        .unwrap_or_else(|| share + delta.unwrap_or(0.0))
        .clamp(0.1, 0.9);
    let first = if second { 1.0 - share } else { share };
    let out = sp.call(
        op,
        "layout.set_split_ratio",
        json!({"tab_id": tab, "path": path, "ratio": round3(first)}),
    )?;
    Ok(pretty(&layout_view(&out)))
}

pub(crate) fn done_out(v: Value) -> ToolOut {
    done(v)
}

fn done(v: Value) -> ToolOut {
    Ok(
        if v.is_null() || v == json!({}) || v == json!({"type": "ok"}) {
            "(ok)".into()
        } else {
            pretty(&v)
        },
    )
}

/// The `name` argument's description (tab_create, pane_split,
/// pane_open_shell).
pub(crate) const PANE_NAME: &str = "Title of the new pane (candi's pane label, set with pane.rename): pane_list shows it as name and title instead of the program running in it. At most 64 characters.";

/// The optional `name` of a new pane, trimmed; `None` when absent or blank.
pub(crate) fn pane_name_arg(args: &Map<String, Value>) -> Result<Option<String>, String> {
    let Some(n) = opt_str(args, "name")?.map(|n| n.trim().to_string()) else {
        return Ok(None);
    };
    if n.is_empty() {
        return Ok(None);
    }
    if n.chars().count() > 64 || n.chars().any(char::is_control) {
        return Err("name must be at most 64 characters, without control characters".into());
    }
    Ok(Some(n))
}

/// The id of the pane a `tab.create` / `pane.split` result names.
pub(crate) fn new_pane_id(created: &Value) -> Option<String> {
    ["/root_pane/pane_id", "/pane/pane_id", "/pane_id"]
        .iter()
        .find_map(|k| created.pointer(k).and_then(Value::as_str))
        .map(str::to_string)
}

/// Title the pane `created` (a `tab.create` / `pane.split` result) names
/// `name` with candi's `pane.rename`, and show the label in `created`. An
/// older candi without pane.rename fails with `unsupported: …` (the pane
/// is already open).
pub(crate) fn name_new_pane(
    op: &Operator,
    sp: &Space,
    created: &mut Value,
    name: &str,
) -> Result<(), String> {
    let id = new_pane_id(created)
        .ok_or_else(|| format!("candi did not name the new pane: {created}"))?;
    sp.call(op, "pane.rename", json!({"pane_id": id, "label": name}))?;
    for k in ["root_pane", "pane"] {
        if let Some(p) = created.get_mut(k).and_then(Value::as_object_mut) {
            p.insert("label".into(), json!(name));
        }
    }
    Ok(())
}

fn workspace_list(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let sp = space_arg(op, args)?;
    let ws: Vec<Value> = sp
        .workspaces
        .iter()
        .map(|w| {
            let mut v = json!({"id": s(w, "workspace_id"), "number": w.get("number"), "label": s(w, "label"),
                               "focused": w.get("focused"), "tabs": w.get("tab_count"), "panes": w.get("pane_count")});
            if let Some(root) = sp.project_of.get(s(w, "workspace_id")) {
                v["project"] = json!(root.display().to_string());
            }
            if let Some(b) = w.get("branch").and_then(Value::as_str) {
                v["branch"] = json!(b);
            }
            v
        })
        .collect();
    Ok(pretty(&json!({"session": sp.session, "workspaces": ws})))
}

/// `pane_list`: the panes of one session (the own one, or the one
/// `session` / `project` names) or, with `all_sessions`, of every session
/// in scope.
fn pane_list(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let all_sessions = args
        .get("all_sessions")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let want = opt_str(args, "workspace")?.filter(|w| !w.trim().is_empty());
    if !all_sessions {
        let session = session_arg(op, args)?;
        let sp = Space::load_in(op, &session)?;
        return Ok(pretty(
            &json!({"panes": panes_of(op, &sp, want.as_deref())?}),
        ));
    }
    let named = ["session", "project"].iter().any(|k| {
        args.get(*k)
            .and_then(Value::as_str)
            .is_some_and(|v| !v.trim().is_empty())
    });
    if named {
        return Err(
            "all_sessions lists every session in scope: not with session or project".into(),
        );
    }
    let (mut panes, mut unreachable) = (vec![], vec![]);
    for session in pane_sessions(op) {
        let got = Space::load_in(op, &session).and_then(|sp| {
            // A workspace id names one workspace per session: filter only
            // the sessions that have it.
            let w = want.as_deref().filter(|w| sp.workspace(Some(w)).is_ok());
            if want.is_some() && w.is_none() {
                return Ok(vec![]);
            }
            panes_of(op, &sp, w)
        });
        match got {
            Ok(mut p) => panes.append(&mut p),
            Err(e) => unreachable.push(json!({"session": session, "error": e})),
        }
    }
    let mut out = json!({"panes": panes});
    if !unreachable.is_empty() {
        out["unreachable"] = json!(unreachable);
    }
    Ok(pretty(&out))
}

/// The panes of `sp` (of workspace `want` only, when given) as pane_list
/// shows them.
fn panes_of(op: &Operator, sp: &Space, want: Option<&str>) -> Result<Vec<Value>, String> {
    let only = match want {
        Some(w) => Some(sp.workspace(Some(w))?),
        None => None,
    };
    let all: Vec<Value> = sp
        .panes(op)?
        .into_iter()
        .filter(|p| only.as_deref().is_none_or(|w| s(p, "workspace_id") == w))
        .collect();
    let extras = crate::operator_events::PaneExtras::load_in(op, &sp.session, &all);
    Ok(all
        .iter()
        .map(|p| {
            let mut v = sp.pane_view(p);
            v["program_status"] = extras.program_status(p);
            v["unseen"] = json!(extras.unseen(p));
            if let Some((pid, name, cmd)) = extras.process(s(p, "pane_id")) {
                v["process"] = json!({"pid": pid, "name": name, "cmdline": cmd});
            }
            v
        })
        .collect())
}

fn pane_read(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let (sp, id, p) = pane_in_scope(op, args)?;
    sp.touch(op, s(&p, "workspace_id"));
    let num = |k: &str, zero_ok: bool| -> Result<Option<u64>, String> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_u64()
                .filter(|n| zero_ok || *n > 0)
                .map(Some)
                .ok_or_else(|| {
                    if zero_ok {
                        format!("{k} must be a whole number, 0 or more")
                    } else {
                        format!("{k} must be a positive whole number")
                    }
                }),
        }
    };
    let max = READ_LINES_MAX as u64;
    let offset = num("offset", true)?.unwrap_or(0);
    let screen = args.get("screen").and_then(Value::as_bool).unwrap_or(false);
    if screen && offset > 0 {
        return Err("offset pages the scrollback: not with screen".into());
    }
    if offset >= max {
        return Err(format!("offset must be below {READ_LINES_MAX}"));
    }
    let lines = num("lines", false)?
        .unwrap_or(READ_LINES as u64)
        .min(max - offset) as usize;
    let offset = offset as usize;
    let ansi = args.get("ansi").and_then(Value::as_bool).unwrap_or(false);
    let r = sp.call(
        op,
        "pane.read",
        json!({"pane_id": id, "source": if screen { "visible" } else { "recent" },
               "lines": lines + offset + if screen { 0 } else { READ_SLACK },
               "format": if ansi { "ansi" } else { "text" }, "strip_ansi": !ansi}),
    )?;
    let text = r
        .pointer("/read/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(crate::tail(&page(text, offset), lines, 256 * 1024))
}

/// Extra lines `pane_read` asks candi for, so blank rows below the
/// cursor (trimmed away) do not shorten a page.
const READ_SLACK: usize = 256;

/// `text` without trailing blank lines, then without its last `offset`
/// lines (as `crate::tail` counts them).
fn page(text: &str, offset: usize) -> String {
    let all: Vec<&str> = text.trim_end().lines().collect();
    all[..all.len().saturating_sub(offset)].join("\n")
}

pub(crate) fn pane_action(op: &Operator, name: &str, args: &Map<String, Value>) -> ToolOut {
    let (sp, id, p) = pane_in_scope(op, args)?;
    pane_action_on(op, name, args, (sp, id, p))
}

/// [`pane_action`] on a pane already resolved (space, bare id, pane).
pub(crate) fn pane_action_on(
    op: &Operator,
    name: &str,
    args: &Map<String, Value>,
    (sp, id, p): (Space, String, Value),
) -> ToolOut {
    sp.touch(op, s(&p, "workspace_id"));
    if matches!(name, "pane_send" | "pane_keys" | "pane_close") {
        crate::operator_tty::confirm_input(op, name, &sp, &p)?;
    } else {
        op.confirm(name, candi_confirm(name, Target::Pane(sp.kind(&p))))?;
    }
    let (method, params) = match name {
        "pane_send" => {
            let text = opt_str(args, "text")?.ok_or("missing required argument `text`")?;
            if args.get("enter").and_then(Value::as_bool).unwrap_or(true) {
                (
                    "pane.send_input",
                    json!({"pane_id": id, "text": text, "keys": ["Enter"]}),
                )
            } else {
                ("pane.send_text", json!({"pane_id": id, "text": text}))
            }
        }
        "pane_keys" => {
            let keys = str_list(args, "keys")?;
            if keys.is_empty() {
                return Err("missing required argument `keys`".into());
            }
            ("pane.send_keys", json!({"pane_id": id, "keys": keys}))
        }
        "pane_split" => {
            let dir = opt_str(args, "direction")?.unwrap_or_else(|| "right".into());
            if dir != "right" && dir != "down" {
                return Err("direction must be right or down".into());
            }
            let mut p = json!({"target_pane_id": id, "workspace_id": s(&p, "workspace_id"),
                               "direction": dir, "focus": false});
            if let Some(cwd) = opt_str(args, "cwd")?.filter(|c| !c.trim().is_empty()) {
                p["cwd"] = json!(cwd);
            }
            let name = pane_name_arg(args)?;
            let mut r = sp.call(op, "pane.split", p)?;
            if let Some(n) = &name {
                name_new_pane(op, &sp, &mut r, n)?;
            }
            return done(r);
        }
        "pane_close" => {
            let out = done(sp.call(op, "pane.close", json!({"pane_id": id}))?);
            crate::operator_tty::forget(&sp.session, &id);
            return out;
        }
        "pane_focus" => ("pane.focus", json!({"pane_id": id})),
        _ => {
            let mode = opt_str(args, "mode")?.unwrap_or_else(|| "toggle".into());
            if !["toggle", "on", "off"].contains(&mode.as_str()) {
                return Err("mode must be toggle, on or off".into());
            }
            ("pane.zoom", json!({"pane_id": id, "mode": mode}))
        }
    };
    done(sp.call(op, method, params)?)
}

/// Every string in `params` under a key ending in `pane_id`, `tab_id` or
/// `workspace_id`, with that suffix.
fn ids_in(v: &Value, out: &mut Vec<(&'static str, String)>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                let suffix = ["pane_id", "tab_id", "workspace_id"]
                    .into_iter()
                    .find(|x| k.ends_with(x));
                match (suffix, v) {
                    (Some(x), Value::String(id)) => out.push((x, id.clone())),
                    _ => ids_in(v, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| ids_in(v, out)),
        _ => {}
    }
}

fn candi_call(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let method = req_str(args, "method")?;
    if let Some(why) = candi_call_refusal(&method) {
        return Err(why);
    }
    let params = match args.get("params") {
        None | Some(Value::Null) => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return Err("params must be an object".into()),
    };
    let sp = space_arg(op, args)?;
    let mut ids = vec![];
    ids_in(&params, &mut ids);
    if !ids.is_empty() {
        let ws = sp.ws_ids();
        let (mut tabs, mut panes) = (None, None);
        for (kind, id) in ids {
            let ok = match kind {
                "workspace_id" => ws.contains(&id),
                "tab_id" => {
                    let t = match &tabs {
                        Some(t) => t,
                        None => tabs.insert(sp.tabs(op)?),
                    };
                    t.iter().any(|t: &Value| s(t, "tab_id") == id)
                }
                _ => {
                    let p = match &panes {
                        Some(p) => p,
                        None => panes.insert(sp.panes(op)?),
                    };
                    p.iter().any(|p: &Value| s(p, "pane_id") == id)
                }
            };
            if !ok {
                return Err(format!(
                    "candi_call refused: {kind} {id} is outside this operator's scope"
                ));
            }
        }
    }
    done(sp.call(op, &method, params)?)
}
