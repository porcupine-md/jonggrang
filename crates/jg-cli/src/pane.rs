//! `jonggrang pane …`: candi control for agents and the human, scoped to the
//! team's own space (the candi workspace `up` recorded in runtime.json).
//!
//! The MCP `pane_*` / `tab_*` / `agent_prompt` tools and Pi's `jg_` tools
//! run these commands, so every check happens here, never in the caller:
//!
//! - Every target (pane id, agent name, tab id or label) is resolved against
//!   `pane.list` / `tab.list` of the team's workspace. A pane in another
//!   workspace or session is refused, even by its exact id.
//! - The caller is the agent whose process this is: `JG_AGENT`, or (when an
//!   agent cleared it) the `JG_AGENT` an ancestor process of this project
//!   started with, or the agent whose pane `CANDI_PANE_ID` (own env or an
//!   ancestor's) names. Only with no agent context at all, or in the lead's
//!   pane, is it the human at the terminal, who gets the lead's rights. An
//!   agent whose own pane sits outside the team's workspace is refused
//!   everything.
//! - Lead (and the human): everything, on every pane and tab of the space.
//!   Workers and the reviewer: `list`, `read`, `wait` anywhere in the space;
//!   `send`, `keys` only on their own agent pane. `run` is lead only: its
//!   plain shell runs outside the hooks' bash and lease guards.
//! - `close` / `tab-close` never take the lead's pane or the board without
//!   `--force`.
use crate::agentcmd::{running, Running};
use crate::project::Project;
use anyhow::{bail, Context};
use clap::Subcommand;
use jg_proto::{Ledger, Role, Runtime};
use jg_runtime::Readiness;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Ledger key prefix: `pane.owner.<pane id>` → id of the agent that created
/// the pane with `pane run` / `pane split` (its own to send to).
pub const PANE_OWNER_META_PREFIX: &str = "pane.owner.";

/// Default seconds `prompt` waits for a starting agent.
const PROMPT_WAIT_SECS: u64 = 20;

#[derive(Subcommand)]
pub enum PaneCmd {
    /// Panes and tabs of the team's space: agent, status, title, cwd, hidden.
    List,
    /// Screen text of a pane (agent name or pane id).
    Read {
        target: String,
        /// Last N lines (with --scrollback: of the scrollback; default 200).
        #[arg(long)]
        lines: Option<u32>,
        /// Read recent output including scrollback, not just the screen.
        #[arg(long)]
        scrollback: bool,
    },
    /// Wait until a pane's output contains `match` (or matches `--regex`).
    Wait {
        target: String,
        /// Text to wait for (a regular expression with --regex).
        #[arg(name = "match")]
        pattern: String,
        #[arg(long)]
        regex: bool,
        /// Seconds before giving up (default 30, at most 600).
        #[arg(long, default_value_t = 30)]
        timeout: u64,
    },
    /// Type text into a pane, then Enter (unless --no-enter).
    Send {
        target: String,
        text: String,
        #[arg(long)]
        no_enter: bool,
    },
    /// Send keys to a pane: ctrl+c, esc, enter, up, tab …
    Keys {
        target: String,
        #[arg(required = true)]
        keys: Vec<String>,
    },
    /// Prompt an agent; works while its launch is still pending. Lead only.
    Prompt {
        agent: String,
        text: String,
        /// Seconds to wait for a starting agent (default 20).
        #[arg(long)]
        wait: Option<u64>,
    },
    /// Split a pane (new shell beside it). Lead only.
    Split {
        target: String,
        /// Split downwards instead of to the right.
        #[arg(long)]
        down: bool,
    },
    /// Close a pane. Lead only; the lead's pane and the board need --force.
    Close {
        target: String,
        #[arg(long)]
        force: bool,
    },
    /// Move a pane into another tab of the space. Lead only.
    Move { target: String, tab: String },
    /// Focus a pane. Lead only.
    Focus { target: String },
    /// Run a shell command in a new pane (new tab `run`) of the space. Lead
    /// only: the plain shell is outside the agents' bash and lease guards.
    Run {
        command: String,
        /// Label of the new tab (default `run`).
        #[arg(long)]
        tab: Option<String>,
    },
    /// Create a tab in the space. Lead only.
    TabCreate { label: String },
    /// Close a tab (id or label). Lead only; a tab holding the lead's pane
    /// or the board needs --force.
    TabClose {
        tab: String,
        #[arg(long)]
        force: bool,
    },
    /// Rename a tab (id or label). Lead only.
    TabRename { tab: String, label: String },
}

/// Who is asking: an agent (from `JG_AGENT`) or the human (lead rights).
#[derive(Debug, Clone)]
pub struct Caller {
    pub id: Option<String>,
    pub name: String,
    pub role: Role,
    pub pane: Option<String>,
}

impl Caller {
    fn is_lead(&self) -> bool {
        self.role == Role::Lead
    }

    fn human() -> Caller {
        Caller {
            id: None,
            name: "you".into(),
            role: Role::Lead,
            pane: None,
        }
    }

    fn of(info: jg_proto::AgentInfo) -> Caller {
        Caller {
            id: Some(info.id),
            name: info.name,
            role: info.role,
            pane: info.pane_id,
        }
    }

    /// The caller of this process. An agent cannot shed its identity by
    /// clearing `JG_AGENT`: the `JG_AGENT` an ancestor process of this
    /// project started with wins over the own env, and the candi pane the
    /// process runs in (`CANDI_PANE_ID`, own or an ancestor's) names its
    /// agent too. See [`Caller::resolve`].
    pub fn from_env(p: &Project) -> anyhow::Result<Caller> {
        let nonempty = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
        let anc = ancestor_context(&p.root);
        let agent = anc.agent.or_else(|| nonempty("JG_AGENT"));
        let pane = anc.pane.or_else(|| nonempty("CANDI_PANE_ID"));
        Caller::resolve(p, agent.as_deref(), pane.as_deref())
    }

    /// The caller from an agent id/name/alias and the candi pane the process
    /// runs in. An agent named but running in another live agent's pane is
    /// refused. No agent: the agent whose pane it is (the lead's pane gives
    /// the lead); no agent pane either: the human, with the lead's rights.
    pub fn resolve(p: &Project, agent: Option<&str>, pane: Option<&str>) -> anyhow::Result<Caller> {
        let pane_agent = pane.and_then(|x| {
            p.ledger
                .list_agents()
                .ok()?
                .into_iter()
                .find(|a| a.status != "gone" && a.pane_id.as_deref() == Some(x))
        });
        match agent {
            Some(a) => {
                let info = p
                    .ledger
                    .get_agent(a)
                    .with_context(|| format!("JG_AGENT={a} is not an agent of this team"))?;
                if let Some(pa) = pane_agent.filter(|pa| pa.id != info.id) {
                    bail!(
                        "JG_AGENT={a} names {} but this runs in {}'s pane {}: refused",
                        info.name,
                        pa.name,
                        pane.unwrap_or_default()
                    );
                }
                Ok(Caller::of(info))
            }
            None => Ok(pane_agent.map_or_else(Caller::human, Caller::of)),
        }
    }
}

/// Identity found in this process's ancestors.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct AncestorContext {
    pub(crate) agent: Option<String>,
    pub(crate) pane: Option<String>,
    /// The ancestor's `JG_ROLE`, as it was set at its exec.
    pub(crate) role: Option<String>,
    /// The ancestor's `JG_ROOT`, canonicalised.
    pub(crate) root: Option<std::path::PathBuf>,
}

/// The nearest ancestor process that runs as an agent of the project at
/// `root` (`JG_AGENT` set, `JG_ROOT` naming `root`): its agent and pane.
/// Ancestors' environments are fixed at their exec, so a cleared or
/// overridden `JG_AGENT` in a shell command does not change this. Agents of
/// other projects (e.g. the one running this project's tests) are skipped.
pub(crate) fn ancestor_context(root: &std::path::Path) -> AncestorContext {
    ancestor_context_from(std::os::unix::process::parent_id(), Some(root))
}

/// The nearest ancestor process that runs as an agent of any project
/// (`JG_AGENT` and `JG_ROOT` set): for a process started outside the
/// project's directory with a stripped environment (an MCP server spawned
/// by a harness), whose project is then the ancestor's `JG_ROOT`.
pub(crate) fn ancestor_context_any() -> AncestorContext {
    ancestor_context_from(std::os::unix::process::parent_id(), None)
}

#[cfg(target_os = "linux")]
fn ancestor_context_from(mut pid: u32, root: Option<&std::path::Path>) -> AncestorContext {
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = root.map(canon);
    for _ in 0..64 {
        if pid <= 1 {
            break;
        }
        if let Ok(raw) = std::fs::read(format!("/proc/{pid}/environ")) {
            let mut env: HashMap<&[u8], &[u8]> = HashMap::new();
            for kv in raw.split(|b| *b == 0) {
                if let Some(at) = kv.iter().position(|b| *b == b'=') {
                    env.insert(&kv[..at], &kv[at + 1..]);
                }
            }
            let get = |k: &str| {
                env.get(k.as_bytes())
                    .map(|v| String::from_utf8_lossy(v).into_owned())
                    .filter(|v| !v.is_empty())
            };
            if let (Some(agent), Some(r)) = (get("JG_AGENT"), get("JG_ROOT")) {
                let r = canon(std::path::Path::new(&r));
                if root.as_ref().is_none_or(|root| *root == r) {
                    return AncestorContext {
                        agent: Some(agent),
                        pane: get("CANDI_PANE_ID"),
                        role: get("JG_ROLE"),
                        root: Some(r),
                    };
                }
            }
        }
        // `pid (comm) state ppid …`; comm may hold spaces and `)`.
        let Some(parent) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                s.rsplit_once(')')?
                    .1
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            })
        else {
            break;
        };
        pid = parent;
    }
    AncestorContext::default()
}

#[cfg(not(target_os = "linux"))]
fn ancestor_context_from(_pid: u32, _root: Option<&std::path::Path>) -> AncestorContext {
    AncestorContext::default()
}

/// A pane of the space, as `pane.list` gives it.
#[derive(Debug, Clone)]
struct Pane {
    id: String,
    tab: String,
    row: Value,
}

/// The team's space: its workspace's panes and tabs.
struct Space {
    r: Running,
    panes: Vec<Pane>,
    /// (tab id, label)
    tabs: Vec<(String, String)>,
    board: Option<String>,
}

impl Space {
    fn load(p: &Project) -> anyhow::Result<Space> {
        let r = running(p)?;
        let listed =
            r.h.call("pane.list", json!({ "workspace_id": r.ws }))
                .context("pane.list")?;
        let panes = listed["panes"]
            .as_array()
            .map(|a| {
                a.iter()
                    // Only the team's workspace, whatever the server sent.
                    .filter(|v| v["workspace_id"].as_str().is_none_or(|w| w == r.ws))
                    .filter_map(|v| {
                        Some(Pane {
                            id: v["pane_id"].as_str()?.to_string(),
                            tab: v["tab_id"].as_str().unwrap_or_default().to_string(),
                            row: v.clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tabs =
            r.h.tab_list(Some(&r.ws))
                .context("tab.list")?
                .into_iter()
                .filter(|t| t.workspace_id == r.ws)
                .map(|t| (t.tab_id, t.label))
                .collect();
        Ok(Space {
            board: crate::link::board_pane(&p.root),
            r,
            panes,
            tabs,
        })
    }

    fn has_pane(&self, id: &str) -> bool {
        self.panes.iter().any(|x| x.id == id)
    }

    fn tab_label(&self, id: &str) -> Option<&str> {
        self.tabs
            .iter()
            .find(|(t, _)| t == id)
            .map(|(_, l)| l.as_str())
    }

    /// A tab of the space by id, else by label.
    fn tab(&self, t: &str) -> anyhow::Result<String> {
        self.tabs
            .iter()
            .find(|(id, _)| id == t)
            .or_else(|| self.tabs.iter().find(|(_, l)| l == t))
            .map(|(id, _)| id.clone())
            .with_context(|| {
                format!(
                    "no tab {t:?} in this team's space ({}): tabs of other spaces are never touched",
                    self.r.ws
                )
            })
    }

    /// `target` (an agent name/id/alias of this team, or a pane id) as a
    /// pane of the space. Anything outside it is refused.
    fn pane(&self, p: &Project, target: &str) -> anyhow::Result<String> {
        let pane = match p.ledger.get_agent(target) {
            Ok(a) => a
                .pane_id
                .with_context(|| format!("agent {} has no pane (gone?)", a.name))?,
            Err(_) => target.to_string(),
        };
        if !self.has_pane(&pane) {
            bail!(
                "pane {pane} is not in this team's space ({}): only panes of the own \
                 workspace can be read or controlled",
                self.r.ws
            );
        }
        Ok(pane)
    }

    fn lead_pane(&self, p: &Project) -> Option<String> {
        p.ledger
            .list_agents()
            .ok()?
            .into_iter()
            .find(|a| a.role == Role::Lead && a.status != "gone")
            .and_then(|a| a.pane_id)
    }
}

fn owner(p: &Project, pane: &str) -> Option<String> {
    p.ledger
        .get_meta(&format!("{PANE_OWNER_META_PREFIX}{pane}"))
        .ok()
        .flatten()
}

fn set_owner(p: &Project, c: &Caller, pane: &str) {
    if let Some(id) = &c.id {
        let _ = p
            .ledger
            .set_meta(&format!("{PANE_OWNER_META_PREFIX}{pane}"), id);
    }
}

fn lead_only(c: &Caller, what: &str) -> anyhow::Result<()> {
    if !c.is_lead() {
        bail!(
            "{what} is lead only: workers and the reviewer may list, read and wait on panes of \
             their space, and send / keys only to their own agent pane"
        );
    }
    Ok(())
}

/// send / keys: the lead anywhere in the space; others only their own agent
/// pane. Any other pane may be a plain shell, whose commands no hook (bash
/// guard, lease guard) ever sees.
fn may_input(c: &Caller, pane: &str) -> anyhow::Result<()> {
    if c.is_lead() || c.pane.as_deref() == Some(pane) {
        return Ok(());
    }
    bail!(
        "{} may only send to its own agent pane; {pane} is not it: typing into another pane \
         is lead only (ask the lead, or link_send its agent)",
        c.name
    )
}

pub fn run(p: &Project, cmd: PaneCmd, json_out: bool) -> anyhow::Result<i32> {
    let out = run_as(p, &Caller::from_env(p)?, cmd)?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else if let Some(t) = out["text"].as_str() {
        println!("{t}");
    } else {
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
    Ok(0)
}

/// Run `cmd` for `c`: load the space, refuse an agent whose own pane lives
/// in another space, then check and run.
pub fn run_as(p: &Project, c: &Caller, cmd: PaneCmd) -> anyhow::Result<Value> {
    let s = Space::load(p)?;
    if let Some(own) = &c.pane {
        if c.id.is_some() && !s.has_pane(own) && s.r.h.pane_exists(own).unwrap_or(false) {
            bail!(
                "your pane {own} is not in this team's space ({}): refused",
                s.r.ws
            );
        }
    }
    dispatch(p, c, &s, cmd)
}

fn dispatch(p: &Project, c: &Caller, s: &Space, cmd: PaneCmd) -> anyhow::Result<Value> {
    let h = &s.r.h;
    Ok(match cmd {
        PaneCmd::List => list(p, s),
        PaneCmd::Read {
            target,
            lines,
            scrollback,
        } => {
            let pane = s.pane(p, &target)?;
            let mut params = json!({
                "pane_id": pane,
                "source": if scrollback { "recent" } else { "visible" },
                "strip_ansi": true,
            });
            if let Some(n) = lines.or(scrollback.then_some(200)) {
                params["lines"] = json!(n);
            }
            let r = h.call("pane.read", params).context("pane.read")?;
            json!({"pane_id": pane, "text": r["read"]["text"], "truncated": r["read"]["truncated"]})
        }
        PaneCmd::Wait {
            target,
            pattern,
            regex,
            timeout,
        } => {
            let pane = s.pane(p, &target)?;
            let r = h
                .call(
                    "pane.wait_for_output",
                    json!({
                        "pane_id": pane,
                        "source": "recent",
                        "lines": 500,
                        "match": {"type": if regex { "regex" } else { "substring" }, "value": pattern},
                        "timeout_ms": timeout.clamp(1, 600) * 1000,
                        "strip_ansi": true,
                    }),
                )
                .context("pane.wait_for_output")?;
            json!({"pane_id": pane, "matched": true, "line": r["matched_line"],
                   "text": r["matched_line"].as_str().unwrap_or("(matched)")})
        }
        PaneCmd::Send {
            target,
            text,
            no_enter,
        } => {
            let pane = s.pane(p, &target)?;
            may_input(c, &pane)?;
            if no_enter {
                h.call("pane.send_text", json!({"pane_id": pane, "text": text}))
                    .context("pane.send_text")?;
            } else {
                h.run_in_pane(&pane, &text).context("pane.send_input")?;
            }
            json!({"pane_id": pane, "sent": true})
        }
        PaneCmd::Keys { target, keys } => {
            let pane = s.pane(p, &target)?;
            may_input(c, &pane)?;
            h.call("pane.send_keys", json!({"pane_id": pane, "keys": keys}))
                .context("pane.send_keys")?;
            json!({"pane_id": pane, "keys": keys})
        }
        PaneCmd::Prompt { agent, text, wait } => {
            lead_only(c, "agent_prompt")?;
            let pane = s.pane(p, &agent)?;
            let how = prompt(
                h,
                &pane,
                &text,
                Duration::from_secs(wait.unwrap_or(PROMPT_WAIT_SECS)),
            )?;
            json!({"pane_id": pane, "prompted": true, "via": how})
        }
        PaneCmd::Split { target, down } => {
            lead_only(c, "pane_split")?;
            let pane = s.pane(p, &target)?;
            let r = h
                .call(
                    "pane.split",
                    json!({"workspace_id": s.r.ws, "target_pane_id": pane,
                           "direction": if down { "down" } else { "right" }, "focus": false}),
                )
                .context("pane.split")?;
            let new = r["pane"]["pane_id"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            set_owner(p, c, &new);
            json!({"pane_id": new, "beside": pane})
        }
        PaneCmd::Close { target, force } => {
            lead_only(c, "pane_close")?;
            let pane = s.pane(p, &target)?;
            guard_close(p, s, std::slice::from_ref(&pane), force)?;
            h.close_pane(&pane).context("pane.close")?;
            json!({"pane_id": pane, "closed": true})
        }
        PaneCmd::Move { target, tab } => {
            lead_only(c, "pane_move")?;
            let pane = s.pane(p, &target)?;
            let tid = s.tab(&tab)?;
            h.call(
                "pane.move",
                json!({"pane_id": pane, "focus": false,
                       "destination": {"type": "tab", "tab_id": tid, "split": "right"}}),
            )
            .context("pane.move")?;
            json!({"pane_id": pane, "tab_id": tid})
        }
        PaneCmd::Focus { target } => {
            lead_only(c, "pane_focus")?;
            let pane = s.pane(p, &target)?;
            h.focus_pane(&pane).context("pane.focus")?;
            json!({"pane_id": pane, "focused": true})
        }
        PaneCmd::Run { command, tab } => {
            lead_only(c, "pane_run")?;
            let label = tab.unwrap_or_else(|| "run".into());
            let cwd = p.root.display().to_string();
            let (tid, pane) = h
                .tab_create(Some(&s.r.ws), Some(&label), Some(&cwd))
                .context("tab.create")?;
            set_owner(p, c, &pane);
            h.run_in_pane(&pane, &command).context("pane.send_input")?;
            json!({"pane_id": pane, "tab_id": tid, "command": command})
        }
        PaneCmd::TabCreate { label } => {
            lead_only(c, "tab_create")?;
            let cwd = p.root.display().to_string();
            let (tid, pane) = h
                .tab_create(Some(&s.r.ws), Some(&label), Some(&cwd))
                .context("tab.create")?;
            set_owner(p, c, &pane);
            json!({"tab_id": tid, "pane_id": pane, "label": label})
        }
        PaneCmd::TabClose { tab, force } => {
            lead_only(c, "tab_close")?;
            let tid = s.tab(&tab)?;
            let inside: Vec<String> = s
                .panes
                .iter()
                .filter(|x| x.tab == tid)
                .map(|x| x.id.clone())
                .collect();
            guard_close(p, s, &inside, force)?;
            h.call("tab.close", json!({"tab_id": tid}))
                .context("tab.close")?;
            json!({"tab_id": tid, "closed": true})
        }
        PaneCmd::TabRename { tab, label } => {
            lead_only(c, "tab_rename")?;
            let tid = s.tab(&tab)?;
            h.call("tab.rename", json!({"tab_id": tid, "label": label}))
                .context("tab.rename")?;
            json!({"tab_id": tid, "label": label})
        }
    })
}

/// Refuse closing the lead's pane or the board without `force`.
fn guard_close(p: &Project, s: &Space, panes: &[String], force: bool) -> anyhow::Result<()> {
    if force {
        return Ok(());
    }
    let lead = s.lead_pane(p);
    for x in panes {
        if lead.as_deref() == Some(x.as_str()) {
            bail!("{x} is the lead's pane: pass force: true to close it");
        }
        if s.board.as_deref() == Some(x.as_str()) {
            bail!("{x} is the board: pass force: true to close it");
        }
    }
    Ok(())
}

/// Prompt the agent in `pane`: `agent.prompt` once it is ready; while its
/// launch is still pending but the agent waits idle at its prompt
/// ([`jg_runtime::stuck_launch`]) the text is typed with Enter instead.
/// Never typed into a dialog, a busy agent or a bare shell: those wait up
/// to `wait`, then fail with the status.
pub fn prompt(
    h: &jg_runtime::Candi,
    pane: &str,
    text: &str,
    wait: Duration,
) -> anyhow::Result<&'static str> {
    let until = Instant::now() + wait;
    loop {
        let status = match h.readiness(pane) {
            Ok(Readiness::Ready) => match h.prompt(pane, text) {
                Ok(_) => return Ok("agent.prompt"),
                Err(e) => e.to_string(),
            },
            Ok(Readiness::Starting(st)) => st,
            Err(e) => e.to_string(),
        };
        if h.launch_stuck(pane) {
            h.run_in_pane(pane, text).context("pane.send_input")?;
            return Ok("typed (launch pending)");
        }
        if Instant::now() >= until {
            bail!("agent in {pane} is not ready ({status}); nothing was sent");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn list(p: &Project, s: &Space) -> Value {
    let agents: HashMap<String, jg_proto::AgentInfo> = p
        .ledger
        .list_agents()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|a| a.pane_id.clone().map(|x| (x, a)))
        .collect();
    let panes: Vec<Value> = s
        .panes
        .iter()
        .map(|x| {
            let a = agents.get(&x.id);
            let label = s.tab_label(&x.tab).unwrap_or_default();
            json!({
                "pane_id": x.id,
                "tab_id": x.tab,
                "tab": label,
                "agent": a.map(|a| a.name.clone())
                    .or_else(|| x.row["label"].as_str().map(str::to_string))
                    .or_else(|| x.row["display_agent"].as_str().map(str::to_string)),
                "role": a.map(|a| a.role.as_str()),
                "status": x.row["agent_status"],
                "title": x.row["title"].as_str().or(x.row["terminal_title_stripped"].as_str()),
                "cwd": x.row["foreground_cwd"].as_str().or(x.row["cwd"].as_str()),
                "focused": x.row["focused"].as_bool().unwrap_or(false),
                "hidden": label == crate::agentcmd::HIDDEN_TAB,
                "board": s.board.as_deref() == Some(x.id.as_str()),
                "owner": owner(p, &x.id),
            })
        })
        .collect();
    let tabs: Vec<Value> = s
        .tabs
        .iter()
        .map(|(id, l)| json!({"tab_id": id, "label": l}))
        .collect();
    let text = s
        .panes
        .iter()
        .zip(&panes)
        .map(|(x, v)| {
            format!(
                "{:<8} {:<10} {:<14} {:<9} {}",
                x.id,
                v["tab"].as_str().unwrap_or(""),
                v["agent"].as_str().unwrap_or("-"),
                v["status"].as_str().unwrap_or("-"),
                v["title"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    json!({"workspace_id": s.r.ws, "panes": panes, "tabs": tabs, "text": text})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakecandi::{self as fc, FakeCandi};
    use jg_proto::AgentInfo;
    use std::sync::{Arc, Mutex};

    /// One session, two spaces: team A in w1 (lead w1:p1, worker-1 w1:p2,
    /// worker-2 w1:p3, board w1:p4), team B in w2 (its own worker-1 w2:p2).
    fn session(dir: &std::path::Path, agent: Arc<Mutex<Value>>) -> FakeCandi {
        let panes = [
            ("w1:p1", "w1", "t1"),
            ("w1:p2", "w1", "t1"),
            ("w1:p3", "w1", "t1"),
            ("w1:p4", "w1", "t1"),
            ("w2:p1", "w2", "t9"),
            ("w2:p2", "w2", "t9"),
        ];
        FakeCandi::start(dir, move |method, params| {
            Ok(match method {
                "pane.list" => {
                    let ws = params["workspace_id"].as_str();
                    let rows: Vec<Value> = panes
                        .iter()
                        .filter(|(_, w, _)| ws.is_none_or(|x| x == *w))
                        .map(|(id, w, t)| {
                            json!({"pane_id": id, "workspace_id": w, "tab_id": t,
                                   "agent_status": "idle", "title": "t"})
                        })
                        .collect();
                    json!({ "panes": rows })
                }
                "tab.list" => {
                    let ws = params["workspace_id"].as_str();
                    let rows: Vec<Value> = [["t1", "w1", "team"], ["t9", "w2", "team"]]
                        .iter()
                        .filter(|r| ws.is_none_or(|x| x == r[1]))
                        .map(|r| json!({"tab_id": r[0], "workspace_id": r[1], "label": r[2]}))
                        .collect();
                    json!({ "tabs": rows })
                }
                "pane.get" => json!({"pane": {"pane_id": params["pane_id"]}}),
                "agent.get" => agent.lock().unwrap().clone(),
                "agent.prompt" => {
                    if agent.lock().unwrap()["agent"]["launch_pending"] == true {
                        return Err(("agent_not_ready", "not an active named agent".into()));
                    }
                    json!({"type": "agent_prompted"})
                }
                "pane.read" => json!({"read": {"text": "hello", "truncated": false}}),
                "tab.create" => json!({"tab": {"tab_id": "t5"}, "root_pane": {"pane_id": "w1:p5"}}),
                _ => json!({"type": "ok"}),
            })
        })
    }

    fn team(dir: &std::path::Path, c: &FakeCandi, ws: &str) -> Project {
        let p = crate::project::open_unchecked(dir).unwrap();
        std::fs::write(
            crate::link::runtime_file(dir),
            json!({"socket": c.socket, "workspace": ws, "session": "s",
                   "board_pane": format!("{ws}:p4")})
            .to_string(),
        )
        .unwrap();
        for (id, name, role, pane) in [
            ("a1", "lead", Role::Lead, "p1"),
            ("a2", "worker-1", Role::Worker, "p2"),
            ("a3", "worker-2", Role::Worker, "p3"),
        ] {
            p.ledger
                .register_agent(AgentInfo {
                    id: id.into(),
                    name: name.into(),
                    aliases: vec![],
                    role,
                    kind: "claude".into(),
                    pane_id: Some(format!("{ws}:{pane}")),
                    status: "idle".into(),
                    context_used: None,
                    last_seen: crate::style::now(),
                })
                .unwrap();
        }
        p
    }

    fn who(p: &Project, name: &str) -> Caller {
        let a = p.ledger.get_agent(name).unwrap();
        Caller {
            id: Some(a.id),
            name: a.name,
            role: a.role,
            pane: a.pane_id,
        }
    }

    fn ready() -> Value {
        fc::agent_info("w1:p2", "idle", Some("worker-1"), true)
    }

    fn send(target: &str) -> PaneCmd {
        PaneCmd::Send {
            target: target.into(),
            text: "echo hi".into(),
            no_enter: false,
        }
    }

    fn inputs(c: &FakeCandi) -> Vec<Value> {
        let mut v = c.calls("pane.send_input");
        v.extend(c.calls("pane.send_keys"));
        v.extend(c.calls("pane.send_text"));
        v
    }

    #[test]
    fn lead_controls_a_worker_pane_in_its_space() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let lead = who(&p, "lead");
        run_as(&p, &lead, send("worker-1")).unwrap();
        run_as(
            &p,
            &lead,
            PaneCmd::Keys {
                target: "w1:p2".into(),
                keys: vec!["ctrl+c".into()],
            },
        )
        .unwrap();
        let r = run_as(
            &p,
            &lead,
            PaneCmd::Read {
                target: "worker-1".into(),
                lines: None,
                scrollback: false,
            },
        )
        .unwrap();
        assert_eq!(r["text"], "hello");
        let sent = inputs(&c);
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|r| r["params"]["pane_id"] == "w1:p2"));
        let listed = run_as(&p, &lead, PaneCmd::List).unwrap();
        let panes = listed["panes"].as_array().unwrap();
        assert_eq!(panes.len(), 4, "only w1: {panes:?}");
        assert!(panes
            .iter()
            .any(|x| x["pane_id"] == "w1:p2" && x["agent"] == "worker-1"));
        assert!(panes
            .iter()
            .any(|x| x["pane_id"] == "w1:p4" && x["board"] == true));
    }

    /// Team B's worker-1 in w2 is out of reach, even by its exact pane id,
    /// for every command.
    #[test]
    fn lead_is_refused_in_another_teams_space() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let lead = who(&p, "lead");
        for cmd in [
            send("w2:p2"),
            PaneCmd::Read {
                target: "w2:p2".into(),
                lines: None,
                scrollback: false,
            },
            PaneCmd::Close {
                target: "w2:p2".into(),
                force: true,
            },
            PaneCmd::Prompt {
                agent: "w2:p2".into(),
                text: "hi".into(),
                wait: Some(0),
            },
            PaneCmd::TabClose {
                tab: "t9".into(),
                force: true,
            },
        ] {
            let e = run_as(&p, &lead, cmd).unwrap_err().to_string();
            assert!(
                e.contains("not in this team's space") || e.contains("no tab"),
                "{e}"
            );
        }
        let touched: Vec<_> = c
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["params"].to_string().contains("w2:") || r["params"]["tab_id"] == "t9")
            .cloned()
            .collect();
        assert!(touched.is_empty(), "{touched:?}");
    }

    #[test]
    fn a_worker_may_type_only_into_its_own_panes() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let w1 = who(&p, "worker-1");
        let e = run_as(&p, &w1, send("worker-2")).unwrap_err().to_string();
        assert!(e.contains("only send to its own agent pane"), "{e}");
        for cmd in [
            PaneCmd::Close {
                target: "w1:p3".into(),
                force: false,
            },
            PaneCmd::Prompt {
                agent: "worker-2".into(),
                text: "x".into(),
                wait: Some(0),
            },
            PaneCmd::TabCreate { label: "x".into() },
        ] {
            let e = run_as(&p, &w1, cmd).unwrap_err().to_string();
            assert!(e.contains("lead only"), "{e}");
        }
        assert!(inputs(&c).is_empty());
        // Reading another worker's pane is fine; its own pane and a pane
        // it ran are its own to type into.
        run_as(
            &p,
            &w1,
            PaneCmd::Read {
                target: "worker-2".into(),
                lines: Some(5),
                scrollback: true,
            },
        )
        .unwrap();
        run_as(&p, &w1, send("w1:p2")).unwrap();
        assert_eq!(inputs(&c).len(), 1);
    }

    /// `pane run` opens a plain shell no hook watches: lead only. A worker
    /// cannot type into such a pane either, even one recorded as its own.
    #[test]
    fn pane_run_is_lead_only() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let run = || PaneCmd::Run {
            command: "cargo test".into(),
            tab: None,
        };
        let w1 = who(&p, "worker-1");
        let e = run_as(&p, &w1, run()).unwrap_err().to_string();
        assert!(e.contains("pane_run is lead only"), "{e}");
        assert!(c.calls("tab.create").is_empty() && inputs(&c).is_empty());

        let r = run_as(&p, &who(&p, "lead"), run()).unwrap();
        assert_eq!(r["pane_id"], "w1:p5");
        assert_eq!(owner(&p, "w1:p5").as_deref(), Some("a1"));
        // Even a pane recorded as the worker's (older versions let workers
        // run) is not its agent pane.
        let _ = p
            .ledger
            .set_meta(&format!("{PANE_OWNER_META_PREFIX}w1:p5"), "a2");
        assert!(may_input(&w1, "w1:p5").is_err());
        assert!(may_input(&w1, "w1:p2").is_ok());
        assert!(may_input(&who(&p, "lead"), "w1:p5").is_ok());
    }

    /// The caller comes from the pane a process runs in as well as from
    /// `JG_AGENT`: clearing `JG_AGENT` in a worker's pane keeps worker rights.
    #[test]
    fn caller_follows_the_pane_without_jg_agent() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let w = Caller::resolve(&p, None, Some("w1:p2")).unwrap();
        assert_eq!((w.id.as_deref(), w.role), (Some("a2"), Role::Worker));
        let e = run_as(
            &p,
            &w,
            PaneCmd::Run {
                command: "x".into(),
                tab: None,
            },
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("lead only"), "{e}");
        assert!(run_as(&p, &w, send("worker-2")).is_err());

        let l = Caller::resolve(&p, None, Some("w1:p1")).unwrap();
        assert_eq!((l.id.as_deref(), l.role), (Some("a1"), Role::Lead));
        // A pane no agent runs in (the human's shell) and no pane at all:
        // the human, with the lead's rights.
        for pane in [Some("w1:p9"), None] {
            let h = Caller::resolve(&p, None, pane).unwrap();
            assert_eq!((h.id, h.role), (None, Role::Lead));
        }
        // Posing as the lead from a worker's pane is refused.
        let e = Caller::resolve(&p, Some("lead"), Some("w1:p2"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("worker-1's pane"), "{e}");
        let a = Caller::resolve(&p, Some("worker-1"), Some("w1:p2")).unwrap();
        assert_eq!(a.id.as_deref(), Some("a2"));
    }

    /// An ancestor's environment (fixed at its exec) names the agent even
    /// when the caller's own environment was cleared; other projects'
    /// agents are skipped.
    #[cfg(target_os = "linux")]
    #[test]
    fn ancestor_context_reads_the_agent_of_this_project() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let spawn = |root: &std::path::Path| {
            std::process::Command::new("sleep")
                .arg("30")
                .env("JG_AGENT", "a2")
                .env("JG_ROOT", root)
                .env("CANDI_PANE_ID", "w1:p2")
                .env("JG_ROLE", "reviewer")
                .spawn()
                .unwrap()
        };
        let mut child = spawn(dir.path());
        // `sleep` has exec'd once /proc shows its environment.
        let want = AncestorContext {
            agent: Some("a2".into()),
            pane: Some("w1:p2".into()),
            role: Some("reviewer".into()),
            root: Some(std::fs::canonicalize(dir.path()).unwrap()),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut got = ancestor_context_from(child.id(), Some(dir.path()));
        while got != want && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            got = ancestor_context_from(child.id(), Some(dir.path()));
        }
        assert_eq!(got, want);
        assert_eq!(ancestor_context_from(child.id(), None), want);
        let _ = child.kill();
        let _ = child.wait();

        let mut child = spawn(other.path());
        std::thread::sleep(Duration::from_millis(100));
        let got = ancestor_context_from(child.id(), Some(dir.path()));
        assert_ne!(got.agent.as_deref(), Some("a2"));
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn closing_the_lead_or_the_board_needs_force() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let lead = who(&p, "lead");
        for (pane, what) in [("w1:p1", "lead's pane"), ("w1:p4", "board")] {
            let e = run_as(
                &p,
                &lead,
                PaneCmd::Close {
                    target: pane.into(),
                    force: false,
                },
            )
            .unwrap_err()
            .to_string();
            assert!(e.contains(what), "{e}");
        }
        let e = run_as(
            &p,
            &lead,
            PaneCmd::TabClose {
                tab: "team".into(),
                force: false,
            },
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("force"), "{e}");
        assert!(c.calls("pane.close").is_empty() && c.calls("tab.close").is_empty());
        run_as(
            &p,
            &lead,
            PaneCmd::Close {
                target: "w1:p4".into(),
                force: true,
            },
        )
        .unwrap();
        assert_eq!(c.calls("pane.close").len(), 1);
    }

    /// candi refuses agent.prompt while the launch is pending; an agent
    /// idle at its prompt then gets the text typed. A blocked one never.
    #[test]
    fn agent_prompt_works_on_a_launch_pending_agent() {
        let dir = tempfile::tempdir().unwrap();
        let mut pending = fc::agent_info("w1:p2", "idle", Some("worker-1"), false);
        pending["agent"]["launch_pending"] = json!(true);
        pending["agent"]["agent"] = json!("claude");
        let state = Arc::new(Mutex::new(pending.clone()));
        let c = session(dir.path(), state.clone());
        let p = team(dir.path(), &c, "w1");
        let lead = who(&p, "lead");
        let prompt = |text: &str| PaneCmd::Prompt {
            agent: "worker-1".into(),
            text: text.into(),
            wait: Some(0),
        };
        let r = run_as(&p, &lead, prompt("go")).unwrap();
        assert_eq!(r["via"], "typed (launch pending)");
        let typed = c.calls("pane.send_input");
        assert_eq!(typed.len(), 1);
        assert_eq!(typed[0]["params"]["pane_id"], "w1:p2");
        assert_eq!(typed[0]["params"]["text"], "go");

        pending["agent"]["agent_status"] = json!("blocked");
        *state.lock().unwrap() = pending;
        let e = run_as(&p, &lead, prompt("no")).unwrap_err().to_string();
        assert!(e.contains("nothing was sent"), "{e}");
        assert_eq!(c.calls("pane.send_input").len(), 1);

        *state.lock().unwrap() = ready();
        let r = run_as(&p, &lead, prompt("ready")).unwrap();
        assert_eq!(r["via"], "agent.prompt");
    }

    /// An agent whose own pane lives in another space is refused outright.
    #[test]
    fn an_agent_from_another_space_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let c = session(dir.path(), Arc::new(Mutex::new(ready())));
        let p = team(dir.path(), &c, "w1");
        let mut stranger = who(&p, "lead");
        stranger.pane = Some("w2:p1".into());
        let e = run_as(&p, &stranger, PaneCmd::List)
            .unwrap_err()
            .to_string();
        assert!(e.contains("not in this team's space"), "{e}");
    }
}
