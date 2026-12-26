//! Lead tools that change the running team: `agent_add` (with `save`),
//! `agent_stop`, `agent_restart`, `agent_forget` (`all` = prune),
//! `agent_hide`, `agent_show`, `agent_place` and `agent_rename`. All are lead only. Except
//! rename, they shell out to the `jonggrang agent …` CLI (`JONGGRANG_BIN` in
//! tests), so they behave exactly like the commands a human runs.
use crate::{
    fmt_err, opt_str, rename_and_tell, req_str, run_jonggrang, tool, Renamed, Server, ToolOut,
};
use serde_json::{json, Map, Value};

/// This module's tool schemas (built with `crate::tool`).
pub(crate) fn defs() -> Vec<Value> {
    let agent = |what: &str| json!({"type": "string", "description": format!("Agent id, current name or former name. {what}")});
    vec![
        tool(
            "agent_add",
            "Add an agent to the running team. Lead only. Never exceeds max_agents. First reuses a gone agent of that role (and harness, if given) that holds no task, restarting it with the same id, name, harness and tab (the result has reused: true; the team hears \"<name> rejoined\"); only when none matches, or with fresh: true, or with reuse_gone: false in jonggrang.yaml, is a new one added. A name of a gone agent restarts that one.",
            json!({
                "role": {"type": "string", "enum": ["worker", "reviewer"], "description": "worker or reviewer. Default worker."},
                "harness": {"type": "string", "enum": jg_hook::harness::KINDS, "description": format!("{}. A new agent defaults to claude; given, only a gone agent of this harness is reused.", jg_hook::harness::or_list())},
                "model": {"type": "string", "description": "Model for this agent, in its harness's form (claude: opus; pi: provider/id; codex: gpt-5.5; opencode: provider/model). Omit for the harness default (or the profile's)."},
                "effort": {"type": "string", "enum": jg_hook::harness::Effort::ALL.iter().map(|e| e.as_str()).collect::<Vec<_>>(), "description": "Thinking effort. Refused when the harness cannot express the level."},
                "profile": {"type": "string", "description": "A jonggrang.yaml `profiles:` name: harness, model and effort from it (explicit harness/model/effort override). Tasks with this profile go to agents started with it."},
                "focus": {"type": "string", "description": "Reviewers only: the review lane it works, e.g. \"security\" (default \"code\"). A task in approval is done when every lane it needs (the team's `review:` block) is approved."},
                "name": {"type": "string", "description": "Display name. Omit for the next free worker-N."},
                "placement": {"type": "string", "enum": ["tab", "role", "pane"], "description": "tab: a tab of its own; role: the workers / reviewers tab; pane: share `tab`. Omit for the team's placement (jonggrang.yaml `placement`, default tab)."},
                "tab": {"type": "string", "description": "Share this agents tab (placement pane). Omit for the team's placement."},
                "save": {"type": "boolean", "description": "Also add it to jonggrang.yaml, so the next `up` starts it too. Default false."},
                "fresh": {"type": "boolean", "description": "Always start a new session, never restart a gone one. Without name it takes the lowest free name of a gone agent of that role and harness holding no task (that gone entry is forgotten), else the next new worker-N, so names stay small. Default false."}
            }),
            &[],
        ),
        tool(
            "agent_stop",
            "Stop a running agent (close its pane, requeue its task). Lead only. Cannot stop the lead.",
            json!({"agent": agent("")}),
            &["agent"],
        ),
        tool(
            "agent_restart",
            "Restart a gone agent (stopped, or its pane died) with the same id, name, harness, role and tab, in a new session. A task it still holds stays its own. A worker whose last context use was above restart_fresh_above (jonggrang.yaml, default 70 %) starts fresh: its task gets a handoff note and you are told why. Lead only. Refused while its pane is alive.",
            json!({"agent": agent("")}),
            &["agent"],
        ),
        tool(
            "agent_forget",
            "Remove a gone agent with no current task from the team, freeing its name for agent_add. With all: true, forget every gone agent (ones still holding a task are kept). Lead only.",
            json!({
                "agent": agent("Omit with all."),
                "all": {"type": "boolean", "description": "Forget every gone agent instead of one."}
            }),
            &[],
        ),
        tool(
            "agent_hide",
            "Move an agent's pane to the background `hidden` tab. It keeps running and gets messages. With all: true, hide every visible worker and reviewer (never the lead). Lead only.",
            json!({
                "agent": agent("Omit with all."),
                "all": {"type": "boolean", "description": "Hide every visible worker and reviewer."}
            }),
            &[],
        ),
        tool(
            "agent_show",
            "Bring a hidden agent's pane back to its team tab. With all: true, show every hidden agent. Lead only.",
            json!({
                "agent": agent("Omit with all."),
                "all": {"type": "boolean", "description": "Show every hidden agent."}
            }),
            &[],
        ),
        tool(
            "agent_place",
            "Move running workers/reviewers to another placement now, without restarting them. Lead only. to: tab (a tab each, named after the agent), role (a `workers` and a `reviewers` tab) or pane (share `tab`, laid out by `layout`; a tab the team file lacks is opened). E.g. \"put worker-1 and worker-2 side by side in one tab\" → {agents: [\"worker-1\", \"worker-2\"], to: \"pane\", tab: \"duo\", layout: \"columns\"}. save: true also writes it to jonggrang.yaml.",
            json!({
                "agents": {"type": "array", "items": {"type": "string"}, "description": "Agent ids or names, or [\"all\"] for every worker and reviewer. Not the lead."},
                "to": {"type": "string", "enum": ["tab", "role", "pane"], "description": "The placement."},
                "tab": {"type": "string", "description": "With to: pane, the tab to share (default the main tab)."},
                "layout": {"type": "string", "enum": ["rows", "columns", "grid", "main-top", "main-left"], "description": "With to: pane, that tab's layout."},
                "save": {"type": "boolean", "description": "Also write it to jonggrang.yaml. Default false."}
            }),
            &["agents", "to"],
        ),
        tool(
            "agent_rename",
            "Rename an agent. The old name stays an alias, so messages to it still arrive. Lead only. Tells the team and the renamed agent.",
            json!({
                "agent": agent(""),
                "name": {"type": "string", "description": "New display name."}
            }),
            &["agent", "name"],
        ),
    ]
}

/// Run tool `name` if this module owns it, else `None`.
pub(crate) fn call(srv: &Server, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "agent_add" => agent_add(srv, args),
        "agent_stop" => one(srv, args, "agent_stop", "stop"),
        "agent_restart" => one(srv, args, "agent_restart", "restart"),
        "agent_forget" => one_or_all(srv, args, "agent_forget", &["forget"], &["prune"]),
        "agent_hide" => one_or_all(srv, args, "agent_hide", &["hide"], &["hide", "--all"]),
        "agent_show" => one_or_all(srv, args, "agent_show", &["show"], &["show", "--all"]),
        "agent_rename" => agent_rename(srv, args),
        "agent_place" => agent_place(srv, args),
        _ => return None,
    })
}

/// An optional boolean argument.
fn opt_bool(args: &Map<String, Value>, key: &str) -> std::result::Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

fn agent_add(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    srv.lead_only("agent_add")?;
    let role = opt_str(args, "role")?.unwrap_or_else(|| "worker".into());
    let harness = opt_str(args, "harness")?;
    if role != "worker" && role != "reviewer" {
        return Err("role must be worker or reviewer".into());
    }
    if harness
        .as_deref()
        .is_some_and(|h| !jg_hook::harness::KINDS.contains(&h))
    {
        return Err(format!("harness must be {}", jg_hook::harness::or_list()));
    }
    let save = opt_bool(args, "save")?;
    let fresh = opt_bool(args, "fresh")?;
    let mut argv: Vec<String> = vec!["agent".into(), "add".into(), "--role".into(), role];
    // Left out unless asked: then a gone agent of any harness can be reused.
    if let Some(h) = harness {
        argv.push("--harness".into());
        argv.push(h);
    }
    if let Some(e) = opt_str(args, "effort")? {
        jg_hook::harness::Effort::parse(&e).map_err(fmt_err)?;
        argv.push("--effort".into());
        argv.push(e);
    }
    for key in ["model", "profile", "focus"] {
        if let Some(v) = opt_str(args, key)?.filter(|s| !s.trim().is_empty()) {
            argv.push(format!("--{key}"));
            argv.push(v);
        }
    }
    argv.push("--json".into());
    if let Some(name) = opt_str(args, "name")? {
        argv.push("--name".into());
        argv.push(name);
    }
    if let Some(pl) = opt_str(args, "placement")? {
        if !["tab", "role", "pane"].contains(&pl.as_str()) {
            return Err("placement must be tab, role or pane".into());
        }
        argv.push("--placement".into());
        argv.push(pl);
    }
    if let Some(tab) = opt_str(args, "tab")? {
        argv.push("--tab".into());
        argv.push(tab);
    }
    if save {
        argv.push("--save".into());
    }
    if fresh {
        argv.push("--fresh".into());
    }
    run_jonggrang(&argv)
}

/// `jonggrang agent place <agents…> --to … [--tab] [--layout] [--save] --json`.
fn agent_place(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    srv.lead_only("agent_place")?;
    let agents: Vec<String> = match args.get("agents") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or("agents must be strings")
            })
            .collect::<std::result::Result<_, _>>()?,
        Some(Value::String(s)) => vec![s.clone()],
        _ => return Err("agents: a list of agent names (or [\"all\"])".into()),
    };
    let agents: Vec<String> = agents
        .into_iter()
        .filter(|a| !a.trim().is_empty())
        .collect();
    if agents.is_empty() {
        return Err("agents: name at least one agent".into());
    }
    let to = req_str(args, "to")?;
    if !["tab", "role", "pane"].contains(&to.as_str()) {
        return Err("to must be tab, role or pane".into());
    }
    let mut argv: Vec<String> = vec!["agent".into(), "place".into()];
    argv.push("--to".into());
    argv.push(to);
    for key in ["tab", "layout"] {
        if let Some(v) = opt_str(args, key)?.filter(|s| !s.trim().is_empty()) {
            argv.push(format!("--{key}"));
            argv.push(v);
        }
    }
    if opt_bool(args, "save")? {
        argv.push("--save".into());
    }
    argv.push("--json".into());
    // `--` keeps a name from being read as a flag.
    argv.push("--".into());
    argv.extend(agents);
    run_jonggrang(&argv)
}

/// `jonggrang agent <cmd> <agent> --json`.
fn one(srv: &Server, args: &Map<String, Value>, tool: &str, cmd: &str) -> ToolOut {
    srv.lead_only(tool)?;
    let agent = req_str(args, "agent")?;
    run_jonggrang(&["agent", cmd, agent.as_str(), "--json"])
}

/// `jonggrang agent <one…> <agent> --json`, or `agent <all…> --json` with
/// `all: true`. Exactly one of `agent` and `all` must be given.
fn one_or_all(
    srv: &Server,
    args: &Map<String, Value>,
    tool: &str,
    one: &[&str],
    all: &[&str],
) -> ToolOut {
    srv.lead_only(tool)?;
    let agent = opt_str(args, "agent")?.filter(|s| !s.trim().is_empty());
    let mut argv: Vec<String> = vec!["agent".into()];
    match (agent, opt_bool(args, "all")?) {
        (Some(_), true) => return Err(format!("{tool}: pass agent or all: true, not both")),
        (None, false) => return Err(format!("{tool}: pass agent, or all: true")),
        (Some(a), false) => {
            argv.extend(one.iter().map(|s| s.to_string()));
            argv.push(a);
        }
        (None, true) => argv.extend(all.iter().map(|s| s.to_string())),
    }
    argv.push("--json".into());
    run_jonggrang(&argv)
}

fn agent_rename(srv: &Server, args: &Map<String, Value>) -> ToolOut {
    srv.lead_only("agent_rename")?;
    let who = req_str(args, "agent")?;
    let name = req_str(args, "name")?;
    let from = srv.me()?.to_string();
    let candi = jg_runtime::Candi::connect().ok();
    let Renamed { info, warning } =
        rename_and_tell(srv.ledger, srv.inbox, &from, &who, &name, candi.as_ref())
            .map_err(fmt_err)?;
    let mut out = format!(
        "renamed to {} (id {}); the old name still resolves",
        info.name, info.id
    );
    if let Some(w) = warning {
        out.push_str(&format!(" (warning: {w})"));
    }
    Ok(out)
}
