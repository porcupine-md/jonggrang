//! The operator's host tools (docs/api.md "host"): read-only views of the
//! host-level features (peers, the tunnel, autostart, disk use and what
//! `jonggrang clean` would free, settings). Each runs the matching CLI
//! command as the user with `--json` and trims it to the operator's scope.
//! Changing these (pairing, revoke, mode, forward, autostart enable, clean)
//! stays local on purpose: docs/api.md "Feature → API" says why.
use crate::operator::{Operator, ToolSpec};
use crate::operator_tools::{projects_in_scope, resolve};
use crate::{pretty, tool, ToolOut};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn spec(name: &'static str, read_only: bool, def: Value) -> ToolSpec {
    ToolSpec {
        name,
        read_only,
        def,
    }
}

fn with_project(desc: &str) -> Value {
    json!({"project": {"type": "string", "description": desc}})
}

const PROJECT: &str =
    "Project name (as projects_list shows it) or root path. Optional when only one project is in scope.";

/// The host tools.
pub fn defs() -> Vec<ToolSpec> {
    vec![
        spec("peer_list", true, tool(
            "peer_list",
            "The servers paired with this one as peers (`jonggrang peer list --json`): name, id, the mode granted and received, the project names shared each way (only those in this operator's scope; a peer sharing none of them is left out), whether agents are shared each way, transport, online, queued, state (active, expired, revoked by peer, or removing (revoke pending)). With `project`: also that project's message counts per peer (queued, delivered, refused, expired) and the agents the peer shares with us. Pairing, mode, scope, rename and remove stay local.",
            json!({"project": {"type": "string", "description": "Also add this project's message counts and the peer's shared agents (project name or root path)."}}), &[])),
        spec("peer_log", true, tool(
            "peer_log",
            "Recent peer events (`jonggrang peer log --json`), newest last: pair, connect, messages, refusals, revokes, mode changes. A scoped operator sees only the events of the peers peer_list shows it.",
            json!({
                "limit": {"type": "integer", "description": "Most events to return (default 50, at most 500)."},
                "offset": {"type": "integer", "description": "Skip this many of the newest events first (default 0), to page back."}
            }), &[])),
        spec("link_list", true, tool(
            "link_list",
            "A project's link bus roster (`jonggrang link list --json`): its agents (name, kind, role, status, task, context use), then one row per paired peer (peer, status, address `<agent>@peer`, this project's queued, delivered, refused and expired message counts, and agents: the `<agent>@peer` rows it shares, or \"not shared\"). A scoped operator sees only the peers peer_list shows it.",
            with_project(PROJECT), &[])),
        spec("link_send", false, tool(
            "link_send",
            "Send a message from the user to an agent on a paired server: `to` is `name@peer` or `name@peer/project` (`jonggrang link send`). It is queued in the project's outbox and the tunnel daemon delivers it when the peer is reachable (undelivered ones expire, see peers.md). Local agents: use agent_prompt. The peer must be one peer_list shows this operator.",
            json!({
                "project": {"type": "string", "description": PROJECT},
                "to": {"type": "string", "description": "name@peer or name@peer/project."},
                "message": {"type": "string", "description": "The message."}
            }), &["to", "message"])),
        spec("peer_status", true, tool(
            "peer_status",
            "Each paired peer's board as seen from a project (`jonggrang status --peers --json`): its tasks and approvals within the scope it gives us, the proxy tasks this project delegated to it, and offline peers with when they were last seen and what is queued for them.",
            with_project(PROJECT), &[])),
        spec("tunnel_status", true, tool(
            "tunnel_status",
            "The tunnel daemon (`jonggrang tunnel status --json`): running, node id, relay, mDNS, lite addresses, connections (in read-only mode without the device ids and names), pairing offers, ssh and its scope (projects outside this operator's scope left out). The ticket is never returned.",
            json!({}), &[])),
        spec("tunnel_devices", false, tool(
            "tunnel_devices",
            "The devices paired with this host (`jonggrang tunnel devices --json`): id, name, mode, connected, added, expires, expired. Control and full mode only, like host_info's device names. Pairing, revoke and mode stay local.",
            json!({}), &[])),
        spec("autostart_status", true, tool(
            "autostart_status",
            "The autostart user service (`jonggrang autostart status --json`): installed, the service file, and the projects in scope it would start at login (with why one is skipped). enable and disable stay local.",
            json!({}), &[])),
        spec("disk_status", true, tool(
            "disk_status",
            "Disk use of a project (`jonggrang clean --dry-run --json`): the stale gate dirs and unused cargo build units `jonggrang clean` would remove and the bytes it would free, plus the free and total space of the disk holding the project. Removes nothing; clean itself stays local.",
            json!({
                "project": {"type": "string", "description": PROJECT},
                "older_than": {"type": "string", "description": "Build units unused this long count: a number with s, m, h, d or w (default 3d)."},
                "gates_only": {"type": "boolean", "description": "Only the gate dirs; skip the target dir walk (fast)."}
            }), &[])),
        spec("settings_get", true, tool(
            "settings_get",
            "Settings of features that have no tool of their own: `resume_agents` (jonggrang.yaml: does `up` resume agents' own conversations), and `jonggrang open`'s link policy (candi's config.toml `[open]` local/remote, the schemes and limits).",
            with_project(PROJECT), &[])),
    ]
}

/// Run host tool `name` (already gated); `None`: not a host tool.
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    if !defs().iter().any(|t| t.name == name) {
        return None;
    }
    Some(run(op, name, args))
}

fn cli(op: &Operator, argv: &[&str]) -> Result<Value, String> {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let out = (op.cli)(&argv)?;
    serde_json::from_str(&out).map_err(|e| format!("unexpected output from jonggrang: {e}"))
}

fn run(op: &Operator, name: &str, args: &Map<String, Value>) -> ToolOut {
    match name {
        "peer_list" => {
            let mut rows = visible_peers(op)?;
            if crate::opt_str(args, "project")?.is_some_and(|p| !p.trim().is_empty()) {
                let root = resolve(op, args, false)?;
                let r = root.display().to_string();
                let links = cli(op, &["--root", &r, "link", "list", "--json"])?;
                with_messages(&mut rows, &links);
            }
            Ok(pretty(&rows))
        }
        "peer_log" => {
            let n = |k: &str, default: u64| -> Result<u64, String> {
                match args.get(k) {
                    None | Some(Value::Null) => Ok(default),
                    Some(v) => v.as_u64().ok_or(format!("{k} must be a whole number")),
                }
            };
            let limit = n("limit", 50)?.clamp(1, 500);
            let offset = n("offset", 0)?.min(100_000);
            let want = (limit + offset).to_string();
            let doc = cli(op, &["peer", "log", "-n", &want, "--json"])?;
            let scope = if scoped(op) {
                Some(visible_peers(op)?)
            } else {
                None
            };
            Ok(pretty(&peer_log(doc, scope.as_ref(), limit, offset)))
        }
        "link_list" => {
            let root = resolve(op, args, false)?;
            let r = root.display().to_string();
            let doc = cli(op, &["--root", &r, "link", "list", "--json"])?;
            let scope = if scoped(op) {
                Some(visible_peers(op)?)
            } else {
                None
            };
            Ok(pretty(&json!({
                "project": r,
                "rows": link_rows(doc, scope.as_ref()),
            })))
        }
        "link_send" => {
            let root = resolve(op, args, false)?;
            let to = crate::req_str(args, "to")?;
            let message = crate::req_str(args, "message")?;
            if message.trim().is_empty() {
                return Err("message is empty".into());
            }
            let peer = peer_of(&to)?;
            let rows = visible_peers(op)?;
            if !rows
                .as_array()
                .is_some_and(|a| a.iter().any(|r| r["name"] == peer))
            {
                return Err(format!(
                    "no peer {peer} in this operator's scope (peer_list shows the peers it may reach)"
                ));
            }
            let r = root.display().to_string();
            let doc = cli(
                op,
                &["--root", &r, "link", "send", "--json", "--", &to, &message],
            )?;
            Ok(pretty(&doc))
        }
        "peer_status" => {
            let root = resolve(op, args, false)?;
            let r = root.display().to_string();
            let doc = cli(op, &["--root", &r, "status", "--peers", "--json"])?;
            Ok(pretty(&json!({
                "project": r,
                "peers": doc.get("peers").cloned().unwrap_or_else(|| json!([])),
            })))
        }
        "tunnel_status" => {
            let doc = cli(op, &["tunnel", "status", "--json"])?;
            Ok(pretty(&tunnel_status(op, doc)))
        }
        "tunnel_devices" => Ok(pretty(&cli(op, &["tunnel", "devices", "--json"])?)),
        "autostart_status" => {
            let mut doc = cli(op, &["autostart", "status", "--json"])?;
            let scope = scope_paths(op)?;
            if let Some(ps) = doc.get_mut("projects").and_then(Value::as_array_mut) {
                ps.retain(|p| {
                    p.get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|x| scope.iter().any(|s| s == Path::new(x)))
                });
            }
            Ok(pretty(&doc))
        }
        "disk_status" => {
            let root = resolve(op, args, false)?;
            let r = root.display().to_string();
            let mut argv = vec!["--root", &r, "clean", "--dry-run", "--json"];
            let older = crate::opt_str(args, "older_than")?.filter(|s| !s.trim().is_empty());
            if let Some(o) = &older {
                if o.starts_with('-') {
                    return Err("older_than must not start with -".into());
                }
                argv.extend(["--older-than", o]);
            }
            match args.get("gates_only") {
                None | Some(Value::Null) | Some(Value::Bool(false)) => {}
                Some(Value::Bool(true)) => argv.push("--gates-only"),
                Some(_) => return Err("gates_only must be true or false".into()),
            }
            let mut doc = cli(op, &argv)?;
            doc["disk"] = disk_space(&root);
            Ok(pretty(&doc))
        }
        "settings_get" => {
            let root = resolve(op, args, false)?;
            Ok(pretty(&settings(&root, &candi_config_path())))
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

/// Whether the operator is limited to some projects or sessions.
fn scoped(op: &Operator) -> bool {
    !(op.cfg.projects.is_empty() && op.cfg.sessions.is_empty())
}

/// `peer list --json` cut to the operator's scope ([`peer_list`]).
fn visible_peers(op: &Operator) -> Result<Value, String> {
    let doc = cli(op, &["peer", "list", "--json"])?;
    let names = if scoped(op) {
        Some(scope_names(op)?)
    } else {
        None
    };
    Ok(peer_list(doc, names.as_deref()))
}

/// The peer part of a `name@peer[/project]` address; anything else is
/// refused (local agents are reached with agent_prompt).
pub(crate) fn peer_of(to: &str) -> Result<String, String> {
    let bad = || {
        format!(
            "to must be name@peer or name@peer/project (local agents: agent_prompt), not {to:?}"
        )
    };
    let (name, rest) = to.split_once('@').ok_or_else(bad)?;
    let peer = rest.split('/').next().unwrap_or("");
    let ok = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_whitespace);
    if !ok(name) || !ok(peer) {
        return Err(bad());
    }
    Ok(peer.to_string())
}

/// Whether link-list peer row `l` is peer-list row `p` (link list shows
/// the id's first 10 characters).
fn same_peer(p: &Value, l: &Value) -> bool {
    let (Some(id), Some(short)) = (p["id"].as_str(), l["id"].as_str()) else {
        return false;
    };
    !short.is_empty() && id.starts_with(short) && p["name"] == l["peer"]
}

/// Adds to each `peer_list` row the project's message counts with it
/// (`messages`) and the agents it shares (`shared_agents`: the
/// `<agent>@peer` rows, or why there are none), from `link list --json`.
pub(crate) fn with_messages(rows: &mut Value, links: &Value) {
    let Some(rows) = rows.as_array_mut() else {
        return;
    };
    let links: Vec<&Value> = links
        .as_array()
        .map(|a| a.iter().filter(|r| r.get("peer").is_some()).collect())
        .unwrap_or_default();
    for r in rows.iter_mut() {
        let l = links.iter().find(|l| same_peer(r, l));
        let n = |k: &str| l.and_then(|l| l[k].as_u64()).unwrap_or(0);
        r["messages"] = json!({
            "queued": n("queued"),
            "delivered": n("delivered"),
            "refused": n("refused"),
            "expired": n("expired"),
        });
        r["shared_agents"] = l
            .and_then(|l| l.get("agents").cloned())
            .unwrap_or_else(|| json!("not shared"));
    }
}

/// `peer log --json` for an operator: without `scope` (the peer_list rows
/// it may see) every event, else only events naming one of those peers
/// (by id or name); then the `limit` events before the newest `offset`.
pub(crate) fn peer_log(doc: Value, scope: Option<&Value>, limit: u64, offset: u64) -> Value {
    let Value::Array(mut ev) = doc else {
        return json!([]);
    };
    if let Some(scope) = scope {
        let rows = scope.as_array().cloned().unwrap_or_default();
        ev.retain(|e| {
            rows.iter().any(|r| {
                let id = r["id"].as_str().filter(|s| !s.is_empty());
                let by_id = id.is_some() && e["device"].as_str() == id;
                by_id || (e["name"].is_string() && e["name"] == r["name"])
            })
        });
    }
    let end = ev.len().saturating_sub(offset as usize);
    let start = end.saturating_sub(limit as usize);
    Value::Array(ev[start..end].to_vec())
}

/// `link list --json` for an operator: agent rows as they are; peer rows
/// (those with `peer`) only for peers in `scope` when given, plus
/// `removed` rows (this project's own counts with a peer since removed).
pub(crate) fn link_rows(doc: Value, scope: Option<&Value>) -> Value {
    let (Some(scope), Value::Array(rows)) = (scope, &doc) else {
        return doc;
    };
    let seen = scope.as_array().cloned().unwrap_or_default();
    Value::Array(
        rows.iter()
            .filter(|r| {
                r.get("peer").is_none()
                    || r["status"] == "removed"
                    || seen.iter().any(|p| same_peer(p, r))
            })
            .cloned()
            .collect(),
    )
}

/// The paths of the projects in scope.
fn scope_paths(op: &Operator) -> Result<Vec<PathBuf>, String> {
    Ok(projects_in_scope(op)?
        .iter()
        .filter_map(|p| p.get("path").and_then(Value::as_str).map(PathBuf::from))
        .collect())
}

/// The names of the projects in scope (a peer's scope lists names), and
/// each path's last part, which is what a project is named by default.
fn scope_names(op: &Operator) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for p in projects_in_scope(op)? {
        let name = p.get("name").and_then(Value::as_str).map(str::to_string);
        let base = p
            .get("path")
            .and_then(Value::as_str)
            .and_then(|x| Path::new(x).file_name())
            .map(|n| n.to_string_lossy().into_owned());
        out.extend(name.into_iter().chain(base));
    }
    Ok(out)
}

/// `peer list --json` for an operator. `scope`: the names of the projects
/// in its scope, `None` when it has no project or session limit. With a
/// limit, each peer's `projects` (shared with it) and `received_projects`
/// (shared with us) keep only those names, and a peer left with neither is
/// dropped: a scoped device never learns other projects or who has them.
pub(crate) fn peer_list(doc: Value, scope: Option<&[String]>) -> Value {
    let (Some(scope), Value::Array(rows)) = (scope, &doc) else {
        return doc;
    };
    let keep = |v: &mut Value| -> bool {
        match v.as_array_mut() {
            Some(a) => {
                a.retain(|p| p.as_str().is_some_and(|x| scope.iter().any(|s| s == x)));
                !a.is_empty()
            }
            None => false,
        }
    };
    let rows = rows
        .iter()
        .cloned()
        .filter_map(|mut r| {
            let ours = r.get_mut("projects").map(keep).unwrap_or(false);
            let theirs = r.get_mut("received_projects").map(keep).unwrap_or(false);
            (ours || theirs).then_some(r)
        })
        .collect();
    Value::Array(rows)
}

/// `tunnel status --json` for an operator: no ticket (it lets anyone with a
/// code pair), the daemon's project scope cut to the operator's own, and in
/// read-only mode connections without who is connected (`device`, `name`),
/// as host_info and tunnel_devices keep device identities from read-only.
pub(crate) fn tunnel_status(op: &Operator, mut doc: Value) -> Value {
    if let Some(o) = doc.as_object_mut() {
        o.remove("ticket");
    }
    if op.cfg.mode == crate::operator::Mode::ReadOnly {
        if let Some(cs) = doc.get_mut("connections").and_then(Value::as_array_mut) {
            for c in cs.iter_mut().filter_map(Value::as_object_mut) {
                c.remove("device");
                c.remove("name");
            }
        }
    }
    if let Some(ps) = doc
        .get_mut("scope")
        .and_then(|s| s.get_mut("projects"))
        .and_then(Value::as_array_mut)
    {
        ps.retain(|p| p.as_str().is_some_and(|x| op.cfg.allows(Path::new(x))));
    }
    doc
}

/// Free and total bytes of the disk holding `path` (`df -Pk`); nulls when
/// it cannot tell.
fn disk_space(path: &Path) -> Value {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output();
    let parsed = out.ok().filter(|o| o.status.success()).and_then(|o| {
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        let line = text.lines().nth(1)?.to_string();
        let f: Vec<&str> = line.split_whitespace().collect();
        let total: u64 = f.get(1)?.parse().ok()?;
        let free: u64 = f.get(3)?.parse().ok()?;
        Some((total * 1024, free * 1024))
    });
    match parsed {
        Some((total, free)) => json!({"total_bytes": total, "free_bytes": free}),
        None => json!({"total_bytes": null, "free_bytes": null}),
    }
}

/// candi's config.toml, as candi finds it.
fn candi_config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CANDI_CONFIG_PATH") {
        return PathBuf::from(p);
    }
    let dir = if cfg!(debug_assertions) {
        "candi-dev"
    } else {
        "candi"
    };
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join(dir).join("config.toml");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".config").join(dir).join("config.toml")
}

/// A top-level `key: value` of a YAML file (no nesting needed here).
fn yaml_top(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let rest = l.strip_prefix(key)?.strip_prefix(':')?;
        let v = rest.split('#').next()?.trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// `key = "value"` in section `[section]` of a TOML file.
fn toml_key(text: &str, section: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') {
            inside = t == format!("[{section}]");
            continue;
        }
        if !inside {
            continue;
        }
        let Some((k, v)) = t.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let v = v.split('#').next().unwrap_or("").trim();
            return Some(v.trim_matches('"').to_string());
        }
    }
    None
}

/// The `settings_get` result.
pub(crate) fn settings(root: &Path, candi_config: &Path) -> Value {
    let yaml = std::fs::read_to_string(root.join("jonggrang.yaml")).unwrap_or_default();
    let resume = yaml_top(&yaml, "resume_agents");
    let toml = std::fs::read_to_string(candi_config).unwrap_or_default();
    let open =
        |k: &str, default: &str| toml_key(&toml, "open", k).unwrap_or_else(|| default.to_string());
    json!({
        "project": root.display().to_string(),
        "resume_agents": resume.as_deref() != Some("false"),
        "resume_agents_set": resume.is_some(),
        "open": {
            "local": open("local", "allow"),
            "remote": open("remote", "ask"),
            "schemes": ["http", "https"],
            "max_url_bytes": 2048,
            "links_per_minute_per_pane": 5,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_resume_and_open_policy() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("config.toml");
        let s = settings(d.path(), &cfg);
        assert_eq!(s["resume_agents"], true);
        assert_eq!(s["resume_agents_set"], false);
        assert_eq!(s["open"]["local"], "allow");
        assert_eq!(s["open"]["remote"], "ask");
        std::fs::write(
            d.path().join("jonggrang.yaml"),
            "team: {}\nresume_agents: false # no resume\n",
        )
        .unwrap();
        std::fs::write(
            &cfg,
            "[ui]\nremote = \"x\"\n[open]\nremote = \"deny\" # never\n[other]\nlocal = \"y\"\n",
        )
        .unwrap();
        let s = settings(d.path(), &cfg);
        assert_eq!(s["resume_agents"], false);
        assert_eq!(s["resume_agents_set"], true);
        assert_eq!(s["open"]["remote"], "deny");
        assert_eq!(s["open"]["local"], "allow");
    }

    #[test]
    fn disk_space_reports_numbers_or_nulls() {
        let d = tempfile::tempdir().unwrap();
        let v = disk_space(d.path());
        assert!(v["free_bytes"].is_u64() || v["free_bytes"].is_null());
    }
}
