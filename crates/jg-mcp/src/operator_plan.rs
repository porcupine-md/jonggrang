//! The operator's planning tools (docs/operator-mcp.md): the lead's
//! planning commands (`task retry|revert|import`, `memory search|show`,
//! `team show|set`, `layout`, `board hide|show`, `compact`, `branch`,
//! `report`). Each runs the matching CLI command as the user with `--json`
//! and returns its document unchanged, so the tool and the command stay one
//! contract.
use crate::operator::{Operator, ToolSpec};
use crate::operator_tools::resolve;
use crate::{opt_str, req_str, str_list, tool, ToolOut};
use serde_json::{json, Map, Value};
use std::path::Path;

fn spec(name: &'static str, read_only: bool, def: Value) -> ToolSpec {
    ToolSpec {
        name,
        read_only,
        def,
    }
}

/// `props` with `project` added.
fn with_project(props: Value) -> Value {
    let mut p = props;
    if let Value::Object(o) = &mut p {
        o.insert(
            "project".into(),
            json!({"type": "string", "description": "Project name (as projects_list shows it) or root path. Optional when only one project is in scope."}),
        );
    }
    p
}

/// `branch` actions that only read.
pub const BRANCH_READ: &[&str] = &["list", "show"];

/// The planning tools.
pub fn defs() -> Vec<ToolSpec> {
    let s = |p: &str| json!({"type": "string", "description": p});
    let b = |p: &str| json!({"type": "boolean", "description": p});
    let list = |p: &str| json!({"type": "array", "items": {"type": "string"}, "description": p});
    vec![
        spec("task_retry", false, tool(
            "task_retry",
            "Put a task in review or blocked back in the queue; on a queued task that still holds leases, release them so it can be claimed (`jonggrang task retry --json`).",
            with_project(json!({"task": s("Task id.")})), &["task"])),
        spec("task_revert", false, tool(
            "task_revert",
            "Revert a done task's commit (`jonggrang task revert --yes --json`). Needs the user's confirm in control mode, unless dry_run.",
            with_project(json!({"task": s("Id of the done task."),
                                "dry_run": b("Show the commits and files only, change nothing.")})), &["task"])),
        spec("task_import", false, tool(
            "task_import",
            "Import tasks from a plan YAML file inside the project (`jonggrang task import --json <plan>`).",
            with_project(json!({"plan": s("Plan file, relative to the project root or an absolute path inside it."),
                                "dry_run": b("Show what would be imported, add nothing.")})), &["plan"])),
        spec("memory_search", true, tool(
            "memory_search",
            "Search a project's memory by text and/or path (`jonggrang memory search --json`).",
            with_project(json!({"query": s("Words to search for."),
                                "path": s("Only nodes about this path or glob."),
                                "limit": {"type": "integer", "description": "Most nodes. Default 10."}})), &[])),
        spec("memory_get", true, tool(
            "memory_get",
            "One memory node with its links and older versions (`jonggrang memory show --json`).",
            with_project(json!({"id": s("Node id.")})), &["id"])),
        spec("team_get", true, tool(
            "team_get",
            "The team config (lead, workers, reviewer, profiles, max_agents, tabs) as `jonggrang team show --json` prints it.",
            with_project(json!({"global": b("The global config instead of the project's.")})), &[])),
        spec("team_set", false, tool(
            "team_set",
            "Change the team config (`jonggrang team set --json`); only the keys given change. Needs the user's confirm in control mode. `jonggrang team apply` (not a tool) makes a running team match.",
            with_project(json!({
                "global": b("The global config instead of the project's."),
                "lead": s("KIND[:MODEL][@EFFORT], e.g. claude:opus@max."),
                "worker": list("Starter workers, KIND[:MODEL][@EFFORT] each; replaces the file's workers."),
                "workers": {"type": "integer", "description": "How many starter workers."},
                "reviewer": s("KIND[:MODEL][@EFFORT] or none."),
                "profile": list("NAME=KIND[:MODEL][@EFFORT] each (NAME=none removes it)."),
                "max_agents": {"type": "integer", "description": "The most agents a team may have, the lead included."},
                "layout": {"type": "string", "enum": ["rows", "columns", "grid", "main-top", "main-left"], "description": "Team tab layout."}
            })), &[])),
        spec("layout", false, tool(
            "layout",
            "Apply a named layout preset to a team tab (`jonggrang layout --json <tab> <preset>`); save: also write it to jonggrang.yaml.",
            with_project(json!({
                "tab": s("A team tab."),
                "preset": {"type": "string", "enum": ["rows", "columns", "grid", "main-top", "main-left"], "description": "The layout."},
                "board": {"type": "string", "enum": ["right", "bottom", "none"], "description": "Where the board goes."},
                "save": b("Also write it to jonggrang.yaml.")
            })), &["tab", "preset"])),
        spec("board_hide", false, tool(
            "board_hide",
            "Take the board pane out of the layout; it keeps running (`jonggrang board hide --json`).",
            with_project(json!({})), &[])),
        spec("board_show", false, tool(
            "board_show",
            "Put the hidden board pane back where it was (`jonggrang board show --json`).",
            with_project(json!({})), &[])),
        spec("compact", false, tool(
            "compact",
            "Compact mode (`jonggrang compact --json`): on hides every worker and reviewer and moves the board to its own tab; off undoes it; status shows it.",
            with_project(json!({"action": {"type": "string", "enum": ["on", "off", "status"], "description": "Default status."}})), &[])),
        spec("branch", true, tool(
            "branch",
            "Branch teams of a project (`jonggrang branch … --json`): list, show one (name), create (an isolated team on branch `name` in a worktree, started in the operator's session; a new branch starts from `base`), close (push or drop it, remove its worktree; needs `push` and the user's confirm in control mode). Read-only mode: list and show only.",
            with_project(json!({
                "action": {"type": "string", "enum": ["list", "show", "create", "close"], "description": "Default list."},
                "name": s("The branch or its slug (show, close), or the new branch (create)."),
                "base": s("create: the branch a new branch starts from, and the target of its pull request. Default: `branch: {base: …}` in jonggrang.yaml, else the remote's default branch."),
                "push": b("close: push the branch to origin first (true) or drop its changes (false).")
            })), &[])),
        spec("report", true, tool(
            "report",
            "The latest session report: tasks, times, gate failures, commits (`jonggrang report --json`).",
            with_project(json!({"since": s("Start: an event seq, an RFC 3339 time or a duration back (90m, 2h, 1d). Default: the last `jonggrang up`."),
                                "all": b("The whole event log.")})), &[])),
    ]
}

/// Why a planning call needs the user's confirm in control mode.
pub fn confirm_reason(tool: &str, args: &Map<String, Value>) -> Option<&'static str> {
    let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
    match tool {
        "task_revert" if !flag("dry_run") => Some("reverts a done task's commit"),
        "team_set" => Some("changes the team config"),
        "branch" if branch_action(args).as_deref() == Ok("close") => {
            Some("closes a branch team and deletes its worktree")
        }
        _ => None,
    }
}

/// The refusal of a read-only call that would change something.
pub fn read_only_refusal(tool: &str, args: &Map<String, Value>) -> Option<String> {
    match tool {
        "branch" => match branch_action(args) {
            Ok(a) if BRANCH_READ.contains(&a.as_str()) => None,
            Ok(a) => Some(format!(
                "branch {a} refused: this operator server runs in read-only mode (list and show only)"
            )),
            Err(e) => Some(e),
        },
        _ => None,
    }
}

fn branch_action(args: &Map<String, Value>) -> Result<String, String> {
    let a = opt_str(args, "action")?
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "list".into());
    match a.as_str() {
        "list" | "show" | "create" | "close" => Ok(a),
        _ => Err("action must be list, show, create or close".into()),
    }
}

/// `jonggrang --root <root> args…`.
fn cli_at(op: &Operator, root: &Path, args: Vec<String>) -> ToolOut {
    let mut argv = vec!["--root".to_string(), root.display().to_string()];
    argv.extend(args);
    (op.cli)(&argv)
}

fn v(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn flag(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

fn int(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(x) => x
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a whole number")),
    }
}

/// A plan file inside `root`, as an absolute path.
pub fn plan_inside(root: &Path, plan: &str) -> Result<String, String> {
    let p = Path::new(plan);
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    let p = std::fs::canonicalize(&p).map_err(|_| format!("no plan file {plan}"))?;
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if !p.starts_with(&root) {
        return Err(format!(
            "refused: the plan file must be inside the project ({})",
            root.display()
        ));
    }
    if !p.is_file() {
        return Err(format!("{plan} is not a file"));
    }
    Ok(p.display().to_string())
}

/// Run planning tool `name` (already gated); `None`: not a planning tool.
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    if !defs().iter().any(|t| t.name == name) {
        return None;
    }
    Some(run(op, name, args))
}

fn run(op: &Operator, name: &str, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let argv = match name {
        "task_retry" => {
            let id = req_str(args, "task")?;
            v(&["task", "retry", "--json", "--", &id])
        }
        "task_revert" => {
            let id = req_str(args, "task")?;
            let dry = flag(args, "dry_run")?;
            op.confirm(name, confirm_reason(name, args))?;
            let mut a = v(&["task", "revert", "--yes", "--json"]);
            if dry {
                a.push("--dry-run".into());
            }
            a.extend(v(&["--", &id]));
            a
        }
        "task_import" => {
            let plan = plan_inside(&root, &req_str(args, "plan")?)?;
            let mut a = v(&["task", "import", "--json"]);
            if flag(args, "dry_run")? {
                a.push("--dry-run".into());
            }
            a.extend(v(&["--", &plan]));
            a
        }
        "memory_search" => {
            let mut a = v(&["memory", "search", "--json"]);
            if let Some(p) = opt_str(args, "path")?.filter(|p| !p.trim().is_empty()) {
                a.extend(["--path".into(), p]);
            }
            if let Some(n) = int(args, "limit")? {
                a.extend(["--limit".into(), n.to_string()]);
            }
            let q = opt_str(args, "query")?.unwrap_or_default();
            if q.trim().is_empty() && a.len() == 3 {
                return Err("pass query and/or path".into());
            }
            a.push("--".into());
            a.extend(q.split_whitespace().map(str::to_string));
            a
        }
        "memory_get" => {
            let id = req_str(args, "id")?;
            v(&["memory", "show", "--json", "--", &id])
        }
        "team_get" => {
            let mut a = v(&["team", "show", "--json"]);
            if flag(args, "global")? {
                a.push("--global".into());
            }
            return cli_at(op, &root, a).map(|out| with_team_ask(&out));
        }
        "team_set" => team_set(op, args)?,
        "layout" => {
            let tab = req_str(args, "tab")?;
            let preset = req_str(args, "preset")?;
            if tab == "apply" || tab == "reset" {
                return Err("tab must be a team tab (layout_apply does apply and reset)".into());
            }
            let mut a = v(&["layout", "--json"]);
            if let Some(b) = opt_str(args, "board")?.filter(|b| !b.is_empty()) {
                a.extend(["--board".into(), b]);
            }
            if flag(args, "save")? {
                a.push("--save".into());
            }
            a.extend(v(&["--", &tab, &preset]));
            a
        }
        "board_hide" => v(&["board", "--json", "hide"]),
        "board_show" => v(&["board", "--json", "show"]),
        "compact" => {
            let action = opt_str(args, "action")?
                .filter(|a| !a.trim().is_empty())
                .unwrap_or_else(|| "status".into());
            if !["on", "off", "status"].contains(&action.as_str()) {
                return Err("action must be on, off or status".into());
            }
            v(&["compact", "--json", &action])
        }
        "branch" => return branch(op, &root, args),
        "report" => {
            let mut a = v(&["report", "--json"]);
            if flag(args, "all")? {
                a.push("--all".into());
            } else if let Some(s) = opt_str(args, "since")?.filter(|s| !s.trim().is_empty()) {
                a.extend(["--since".into(), s]);
            }
            a
        }
        _ => return Err(format!("unknown tool: {name}")),
    };
    cli_at(op, &root, argv)
}

/// `team.ask` as the team applies it: `jonggrang team show` leaves the
/// `ask:` block out while it is the default, so fill in the default
/// (`allow_jonggrang_tools: true`, as jg-cli's `AskConfig`) for clients.
/// Output that is not a JSON object with a `team` object is returned as is.
fn with_team_ask(out: &str) -> String {
    let Ok(mut doc) = serde_json::from_str::<Value>(out) else {
        return out.to_string();
    };
    let Some(team) = doc.get_mut("team").and_then(Value::as_object_mut) else {
        return out.to_string();
    };
    let ask = team
        .entry("ask")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(ask) = ask.as_object_mut() {
        ask.entry("allow_jonggrang_tools")
            .or_insert(Value::Bool(true));
    }
    doc.to_string()
}

fn team_set(op: &Operator, args: &Map<String, Value>) -> Result<Vec<String>, String> {
    let mut a = v(&["team", "set", "--json"]);
    if flag(args, "global")? {
        a.push("--global".into());
    }
    let start = a.len();
    for key in ["lead", "reviewer", "layout"] {
        if let Some(x) = opt_str(args, key)?.filter(|x| !x.trim().is_empty()) {
            a.extend([format!("--{key}"), x]);
        }
    }
    for w in str_list(args, "worker")? {
        a.extend(["--worker".into(), w]);
    }
    for p in str_list(args, "profile")? {
        a.extend(["--profile".into(), p]);
    }
    for (key, f) in [("workers", "--workers"), ("max_agents", "--max-agents")] {
        if let Some(n) = int(args, key)? {
            a.extend([f.into(), n.to_string()]);
        }
    }
    if a.len() == start {
        return Err("nothing to change: pass lead, worker, workers, reviewer, profile, max_agents or layout".into());
    }
    if a.iter()
        .skip(start)
        .any(|x| x.starts_with('-') && !x.starts_with("--"))
    {
        return Err("values must not start with -".into());
    }
    op.confirm("team_set", confirm_reason("team_set", args))?;
    Ok(a)
}

fn branch(op: &Operator, root: &Path, args: &Map<String, Value>) -> ToolOut {
    let action = branch_action(args)?;
    let base = opt_str(args, "base")?.filter(|b| !b.trim().is_empty());
    if base.is_some() && action != "create" {
        return Err(format!("base is only for create, not for {action}"));
    }
    let name = opt_str(args, "name")?.filter(|n| !n.trim().is_empty());
    let need = |what: &str| {
        name.clone()
            .ok_or_else(|| format!("branch {what} needs name"))
    };
    match action.as_str() {
        "list" => cli_at(op, root, v(&["branch", "list", "--json"])),
        "show" => {
            let want = need("show")?;
            let out = cli_at(op, root, v(&["branch", "list", "--json"]))?;
            let doc: Value = serde_json::from_str(&out)
                .map_err(|e| format!("unexpected output from jonggrang: {e}"))?;
            let rows = doc
                .as_array()
                .or_else(|| doc.get("branches").and_then(Value::as_array))
                .cloned()
                .unwrap_or_default();
            rows.into_iter()
                .find(|b| {
                    ["branch", "name"]
                        .iter()
                        .any(|k| b.get(*k).and_then(Value::as_str) == Some(want.as_str()))
                })
                .map(|b| crate::pretty(&b))
                .ok_or_else(|| format!("no branch team {want} (see branch list)"))
        }
        "create" => {
            let n = need("create")?;
            if n.starts_with('-') {
                return Err("name must not start with -".into());
            }
            let session = op.cfg.session.clone();
            let mut a = v(&[
                "branch",
                "--json",
                "--no-interactive",
                "--session",
                &session,
            ]);
            if let Some(b) = base {
                if b.starts_with('-') {
                    return Err("base must not start with -".into());
                }
                a.extend(v(&["--base", &b]));
            }
            a.extend(v(&["--", &n]));
            cli_at(op, root, a)
        }
        "close" => {
            let n = need("close")?;
            let push =
                match args.get("push") {
                    Some(Value::Bool(b)) => *b,
                    _ => return Err(
                        "branch close needs push: true (push it first) or false (drop its changes)"
                            .into(),
                    ),
                };
            op.confirm("branch", confirm_reason("branch", args))?;
            let p = if push { "--push" } else { "--no-push" };
            cli_at(
                op,
                root,
                v(&["branch", "close", "--yes", p, "--json", "--", &n]),
            )
        }
        _ => unreachable!("branch_action validated it"),
    }
}
