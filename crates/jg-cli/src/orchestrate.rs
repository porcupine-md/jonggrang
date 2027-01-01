//! `up` (start the team in candi) and `watch` (the orchestrator loop).
use crate::board;
use crate::engine::Engine;
use crate::engine::Kickoff;
use crate::engine::JONGGRANG;
use crate::project::Project;
use crate::style::*;
use crate::task::print_json;
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use jg_runtime::{Candi, Readiness};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::time::{Duration, Instant};

#[derive(Args, Debug, Default)]
pub struct UpArgs {
    /// Lead: KIND[:MODEL][@EFFORT] (e.g. `claude:opus@max`) or none. With
    /// --workers, replaces the agents of jonggrang.yaml (default team: lead
    /// claude).
    #[arg(long, value_name = "SPEC|none")]
    pub lead: Option<String>,
    /// Workers, comma separated KIND[:MODEL][@EFFORT] (worker-1, worker-2,
    /// ...; e.g. `pi:openai/gpt-5.5@high,codex`). Replaces the agents of
    /// jonggrang.yaml (default team: no workers; the lead adds them).
    #[arg(long, value_delimiter = ',', value_name = "SPECS")]
    pub workers: Option<Vec<String>>,
    /// candi session to run the team in: joined when it exists (a stopped
    /// one is started), created when it does not. Default: $CANDI_SESSION,
    /// else the session this project's team ran in, else on a terminal the
    /// session you pick (asked), else the shared `default` session, where
    /// every team is a space of its own.
    #[arg(short = 's', long)]
    pub session: Option<String>,
    /// Ask instead of automating: Claude runs in its default permission
    /// mode and asks before every Bash command (its own read-only ones such
    /// as `ls` excepted), other MCP servers' tools and edits outside the
    /// project; edits inside the project and jonggrang's own MCP tools are
    /// pre-allowed (the latter unless `ask.allow_jonggrang_tools: false`);
    /// the "trust this folder" dialog is left to you. Default is full automation: no permission prompts, trust accepted
    /// (the project folder is pre-trusted in Claude's ~/.claude.json);
    /// jonggrang's hooks (leases, secrets) stay the guardrail.
    #[arg(long)]
    pub ask: bool,
    /// Drop the --ask mode kept from this team's last `up` (--ask is kept
    /// until `jonggrang down`, so `up` restarting a dead or restored team
    /// keeps asking) and run fully automated.
    #[arg(long, conflicts_with = "ask")]
    pub yolo: bool,
    /// Do not send the kickoff prompts.
    #[arg(long)]
    pub no_kickoff: bool,
    /// Do not open the `files`, `changes` and `issues` tabs (the file
    /// viewer at the project root, its task-commit view and the open
    /// issues). With `--no-start`: written to jonggrang.yaml instead.
    #[arg(long)]
    pub no_files: bool,
    /// Do not open the `git` tab. With `--no-start`: written to
    /// jonggrang.yaml instead.
    #[arg(long)]
    pub no_git: bool,
    /// Team config: project | global | <path>. Default: the project's
    /// jonggrang.yaml or the global one (asked when both exist and there is
    /// a terminal; otherwise the project file); with neither, the lead alone.
    #[arg(long, value_name = "WHICH")]
    pub config: Option<String>,
    /// Print the team `up` would start (jonggrang.yaml plus flags) and exit.
    #[arg(long)]
    pub dry_run: bool,
    /// Seconds to wait for each agent to become idle.
    #[arg(long, default_value_t = 90, hide = true)]
    pub settle_secs: u64,
    /// Open the setup wizard even though jonggrang.yaml exists (pre-filled
    /// from it; edited in place, comments kept).
    #[arg(long, conflicts_with_all = ["default", "no_interactive"])]
    pub setup: bool,
    /// No wizard: take the defaults (the global team when there is one,
    /// else the lead alone).
    #[arg(long, conflicts_with = "no_interactive")]
    pub default: bool,
    /// No screens at all, as without a terminal: the flags on top of the
    /// existing config (CI, scripts).
    #[arg(long)]
    pub no_interactive: bool,
    /// Set the project up (.jonggrang/, .gitignore, harness wiring, and
    /// jonggrang.yaml when the flags or the wizard ask for it) and exit
    /// without starting the team. --lead/--workers are then written to
    /// jonggrang.yaml.
    #[arg(long)]
    pub no_start: bool,
    /// Harnesses to wire into the project, comma separated (only those
    /// that take no launch flags get project files).
    #[arg(long, value_delimiter = ',', value_name = "KINDS")]
    pub agents: Option<Vec<String>>,
    /// The reviewer, KIND[:MODEL][@EFFORT] or none: written to
    /// jonggrang.yaml.
    #[arg(long, value_name = "SPEC|none")]
    pub reviewer: Option<String>,
    /// The most agents the team may have, the lead included: written to
    /// jonggrang.yaml.
    #[arg(long, value_name = "N")]
    pub max_agents: Option<usize>,
    /// Where workers and reviewers go: tab | role | pane: written to
    /// jonggrang.yaml.
    #[arg(long, value_name = "tab|role|pane")]
    pub placement: Option<String>,
    /// Start every agent with a fresh conversation, even one whose own
    /// recorded session could be resumed (after a crash, a reboot or a
    /// stopped session `up` resumes them by default; `resume_agents:
    /// false` in jonggrang.yaml opts out for good).
    #[arg(long)]
    pub fresh: bool,
}

pub struct Member {
    /// Stable agent id (`JG_AGENT`), set by [`assign_ids`] before the panes
    /// are made; empty until then.
    pub id: String,
    /// Display name (lead, worker-1, …).
    pub name: String,
    pub role: Role,
    /// Harness: claude | pi.
    pub kind: String,
    /// The agents tab it runs in (jonggrang.yaml `tab`).
    pub tab: String,
    /// Model, effort and profile it runs with (recorded in the ledger, so
    /// a restart keeps them).
    pub model: jg_core::AgentModel,
}

impl Member {
    pub fn from_spec(a: &crate::team::AgentSpec) -> Member {
        Member {
            id: String::new(),
            name: a.name.clone(),
            role: a.role(),
            kind: a.harness.clone(),
            tab: a.tab.clone(),
            model: a.model(),
        }
    }
}

/// lead (unless none), then worker-1.. in order.
pub fn plan_team(lead: &str, workers: &[String]) -> anyhow::Result<Vec<Member>> {
    let mut team = Vec::new();
    // KIND[:MODEL][@EFFORT], as the team wizard reads it.
    let member = |flag: &str, spec: &str, name: String, role: Role| -> anyhow::Result<Member> {
        let s = crate::wizard::Sel::parse_for(flag, spec)?;
        Ok(Member {
            id: String::new(),
            name,
            role,
            kind: s.harness,
            tab: crate::team::DEFAULT_TAB.into(),
            model: jg_core::AgentModel {
                model: s.model,
                effort: s.effort,
                profile: None,
                focus: None,
            },
        })
    };
    if !lead.trim().eq_ignore_ascii_case("none") {
        team.push(member("--lead", lead, "lead".into(), Role::Lead)?);
    }
    for (i, k) in workers.iter().filter(|k| !k.trim().is_empty()).enumerate() {
        team.push(member(
            "--workers",
            k,
            format!("worker-{}", i + 1),
            Role::Worker,
        )?);
    }
    if team.is_empty() {
        bail!("nobody to start: give --lead and/or --workers");
    }
    Ok(team)
}

/// CLI args for each agent kind: permissions, project trust for `root`
/// when `yolo` (the human allowed it: `up` without `--ask`, `agent add`),
/// plus the appended system prompt pointing at the skill (see
/// [`skill_system_prompt`]).
///
/// Without the hooks and tools: a spawn uses [`agent_launch`], which adds them.
#[cfg(test)]
pub fn agent_args(kind: &str, yolo: bool, root: &std::path::Path) -> Vec<String> {
    agent_args_with(kind, yolo, true, root, &[])
}

/// [`agent_args`] with `launch` (the harness's hook/tool args) after the
/// permission and trust args, before the system prompt. Without `yolo`
/// the ask-mode allow rules follow ([`jg_hook::harness::ask_allow_args`]):
/// Claude edits inside `root` without a prompt, and with `allow_jonggrang`
/// (`ask.allow_jonggrang_tools`) runs jonggrang's own MCP tools without one.
fn agent_args_with(
    kind: &str,
    yolo: bool,
    allow_jonggrang: bool,
    root: &std::path::Path,
    launch: &[String],
) -> Vec<String> {
    let Some(spec) = jg_hook::harness::get(kind).filter(|s| s.available) else {
        return vec![];
    };
    let mut args: Vec<String> = (spec.launch_args)(yolo)
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if !yolo {
        args.extend(jg_hook::harness::ask_allow_args(
            kind,
            root,
            allow_jonggrang,
        ));
    }
    if let Some(trust) = spec.trust_args.filter(|_| yolo) {
        args.extend(trust(root));
    }
    args.extend(launch.iter().cloned());
    // How the skill system prompt is passed (Claude and Pi: `--append-system-prompt`).
    // candi shell-quotes each argument; the text must stay one line (no control chars).
    if let Some(flag) = spec.skill_prompt_flag {
        args.push(flag.to_string());
        args.push(skill_system_prompt(&jg_hook::skill_command()));
    }
    args
}

/// How to start one agent: its CLI args, the extra env of its pane and the
/// inherited variables candi removes ([`scrub_env`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentLaunch {
    pub args: Vec<String>,
    /// Pane variables, including the reserved removal entries of `scrub`
    /// ([`jg_runtime::EnvScrub::pane_env`]).
    pub env: Vec<(String, String)>,
    /// Passed again to `agent.start`, which unsets the matches in the pane's
    /// shell right before exec (catching what shell rc files export).
    pub scrub: jg_runtime::EnvScrub,
}

/// Everything a spawn of `kind` needs: [`agent_args`] plus jonggrang's hooks
/// and tools handed over at launch ([`jg_hook::harness::launch`]: flags or
/// variables pointing at files under `.jonggrang/launch/`), and the
/// secret-looking variables removed ([`scrub_env`]; `passthrough` is the
/// team's `env_passthrough`). Every spawn (`up`, `agent add`, `agent
/// restart`) goes through here.
pub fn agent_launch(
    kind: &str,
    model: &jg_core::AgentModel,
    yolo: bool,
    allow_jonggrang: bool,
    root: &std::path::Path,
    passthrough: &[String],
) -> anyhow::Result<AgentLaunch> {
    let session = crate::runtime::recorded_session(root).flatten();
    agent_launch_in(
        kind,
        model,
        yolo,
        allow_jonggrang,
        root,
        passthrough,
        session.as_deref(),
    )
}

/// Is a (re)launch of agent `id` (`None`: a new agent) fully automated?
/// No when the team runs with `--ask` (recorded by `up`) or the agent was
/// last launched with it ([`jg_core::SqliteLedger::launch_ask`]). Every
/// relaunch path goes through here: `agent restart` (fresh_after_task,
/// restart_fresh_above, auto_restart_stale, the watchdog, the lead's and
/// the operator's `agent_restart`), `agent add` (new or reusing a gone
/// agent) and `up` restarting a dead team. A ledger error is an error,
/// never a silent fall back to automation.
pub fn relaunch_yolo(p: &crate::project::Project, id: Option<&str>) -> anyhow::Result<bool> {
    Ok(!p
        .ledger
        .launch_ask(id)
        .context("read the team's permission mode (--ask)")?)
}

/// The permission mode the harness `kind` starts in with these launch args,
/// when they fix it (Claude: `bypassPermissions` with
/// `--dangerously-skip-permissions`, `default` with `--ask`); `None`:
/// unknown until its first hook reports it.
pub fn launch_permission_mode(kind: &str, yolo: bool) -> Option<&'static str> {
    match kind {
        "claude" if yolo => Some("bypassPermissions"),
        "claude" => Some("default"),
        _ => None,
    }
}

/// Record that agent `id` of harness `kind` was just (re)launched with
/// `yolo`: its ask mode, for the next relaunch, and its live
/// `permission_mode` reset to this launch's (team_status must not show
/// the previous session's).
pub fn record_launch_mode(
    p: &crate::project::Project,
    id: &str,
    kind: &str,
    yolo: bool,
) -> anyhow::Result<()> {
    p.ledger.set_agent_ask(id, !yolo)?;
    p.ledger
        .reset_agent_permission_mode(id, launch_permission_mode(kind, yolo))?;
    Ok(())
}

/// [`agent_launch`] for an agent of candi session `session` (`None`: the
/// default session): it also gets that session's `local-<name>` MCP servers
/// ([`add_local_mcp`]). `allow_jonggrang`: see [`agent_args_with`].
pub fn agent_launch_in(
    kind: &str,
    model: &jg_core::AgentModel,
    yolo: bool,
    allow_jonggrang: bool,
    root: &std::path::Path,
    passthrough: &[String],
    session: Option<&str>,
) -> anyhow::Result<AgentLaunch> {
    // Claude's "Trust this folder?" dialog would stop a fully automated
    // agent: trust the project root in its config first (not in unit tests,
    // which must never touch the real ~/.claude.json).
    if cfg!(not(test)) {
        crate::claudetrust::before_launch(kind, yolo, root);
    }
    let bin = jg_hook::hook_bin()?;
    let home = jg_hook::harness::config_dir(root);
    let mut l = agent_launch_with(kind, model, yolo, allow_jonggrang, root, &bin, &home)?;
    let session = session.unwrap_or("default");
    let st = crate::localmcp::wire::runtime_dir()
        .and_then(|base| crate::localmcp::forward::load(&base, session));
    if let Some(st) = &st {
        add_local_mcp(kind, &mut l.args, &mut l.env, &st.names, session, &bin);
    }
    // A harness that reads MCP servers only from its workspace files
    // (antigravity): the project's `local-<name>` entries become this set,
    // stale ones removed.
    let m = st.as_ref().map(|st| jg_hook::harness::LocalMcp {
        names: &st.names,
        session,
        bin: &bin,
    });
    jg_hook::harness::sync_project_local_mcp(kind, root, m.as_ref())
        .map_err(|e| anyhow::anyhow!("{e}"))
        .with_context(|| format!("write {kind} local MCP servers"))?;
    // The harness's own launch variables are never removed.
    let own: Vec<String> = l.env.iter().map(|(k, _)| k.clone()).collect();
    l.scrub = scrub_env(kind, passthrough, &own);
    l.env.extend(l.scrub.pane_env());
    Ok(l)
}

/// Name globs of secret-looking variables. candi removes every inherited
/// match from agent panes (server environment and shell rc exports alike).
/// Case-sensitive, so the word patterns come in both cases.
pub const SECRET_PATTERNS: &[&str] = &[
    "*TOKEN*",
    "*SECRET*",
    "*PASSWORD*",
    "*PASSWD*",
    "*CREDENTIAL*",
    "*API_KEY*",
    "*APIKEY*",
    "*PRIVATE_KEY*",
    "*ACCESS_KEY*",
    "*_KEY",
    "*_PAT",
    "*_DSN",
    "AWS_*",
    "GH_*",
    "GLAB_CONFIG_DIR",
    "DATABASE_URL",
    "*token*",
    "*secret*",
    "*password*",
    "*passwd*",
    "*credential*",
    "*api_key*",
    "*apikey*",
];

/// `name` matches `pattern` (exact, `*` matches any run). Case-sensitive,
/// as variable names are; candi matches the same way.
#[cfg(test)]
pub(crate) fn env_glob(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

/// Does variable `name` look like it holds a secret ([`SECRET_PATTERNS`])?
#[cfg(test)]
fn is_secret_env_name(name: &str) -> bool {
    SECRET_PATTERNS.iter().any(|p| env_glob(p, name))
}

/// What candi removes for an agent of harness `kind`: every
/// [`SECRET_PATTERNS`] match except the harness's own keys
/// ([`jg_hook::harness::env_allow`]), `passthrough` (the team's
/// `env_passthrough`: names or `*` globs) and `own` (variables the launch
/// itself sets). The variables are removed, not blanked.
pub fn scrub_env(kind: &str, passthrough: &[String], own: &[String]) -> jg_runtime::EnvScrub {
    let valid = |p: &String| {
        !p.is_empty()
            && p.chars().any(|c| c != '*')
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*')
    };
    let mut keep: Vec<String> = jg_hook::harness::env_allow(kind)
        .iter()
        .map(|s| s.to_string())
        .chain(passthrough.iter().cloned())
        .chain(own.iter().cloned())
        .filter(valid)
        .collect();
    keep.sort();
    keep.dedup();
    jg_runtime::EnvScrub {
        remove: SECRET_PATTERNS.iter().map(|s| s.to_string()).collect(),
        keep,
    }
}

/// Give an agent one `local-<name>` MCP server per local MCP server an
/// attached user forwards to `session` (docs/local-mcp.md): the command is
/// `<bin> mcp-proxy <name> --session <session>`; nothing else of the entry
/// is known here. How each harness takes them (launch args or pane env) is
/// [`jg_hook::harness::add_local_mcp`]; a kind it does not know gets none.
pub fn add_local_mcp(
    kind: &str,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
    names: &[String],
    session: &str,
    bin: &std::path::Path,
) {
    let m = jg_hook::harness::LocalMcp {
        names,
        session,
        bin,
    };
    jg_hook::harness::add_local_mcp(kind, args, env, &m);
}

/// [`agent_launch`] for hook binary `bin` and jonggrang config dir `home`
/// (shared harness files go under `<home>/harness/`). The model and effort
/// args ([`jg_hook::harness::model_launch`]) follow the hook/tool args.
pub fn agent_launch_with(
    kind: &str,
    model: &jg_core::AgentModel,
    yolo: bool,
    allow_jonggrang: bool,
    root: &std::path::Path,
    bin: &std::path::Path,
    home: &std::path::Path,
) -> anyhow::Result<AgentLaunch> {
    let mut l = jg_hook::harness::launch_in(kind, root, bin, home)
        .with_context(|| format!("prepare {kind} hooks and tools for launch"))?;
    let effort = crate::team::parse_effort(model.effort.as_deref())?;
    let m = jg_hook::harness::model_launch(kind, root, model.model.as_deref(), effort)
        .map_err(|e| anyhow::anyhow!("{e}"))
        .with_context(|| format!("set {kind} model and effort"))?;
    l.args.extend(m.args);
    l.env.extend(m.env);
    Ok(AgentLaunch {
        args: agent_args_with(kind, yolo, allow_jonggrang, root, &l.args),
        env: l.env,
        scrub: jg_runtime::EnvScrub::default(),
    })
}

/// `args` for display: the appended system prompt as `…`.
fn shown_args(args: &[String]) -> String {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        out.push(a.as_str());
        if a == "--append-system-prompt" {
            it.next();
            out.push("…");
        }
    }
    out.join(" ")
}

/// The short instruction appended to every managed agent's system prompt:
/// read the playbook before anything else. One line, no quotes.
pub fn skill_system_prompt(cmd: &str) -> String {
    format!(
        "You are an agent in a jonggrang team: several coding agents share this one checkout, \
         coordinated by tasks, file leases, a gate and messages. Before anything else, run `{cmd}` \
         in the shell and follow it; `{cmd} <topic>` gives details (`{cmd} --list` lists topics)."
    )
}

/// How long `up` keeps retrying a refused kickoff (`agent_not_ready` /
/// `agent_not_found`) after the agent looked ready.
const KICKOFF_WAIT: Duration = Duration::from_secs(90);

const TOOLS: &[&str] = &[
    "task_next",
    "task_current",
    "task_done",
    "task_block",
    "task_wait",
    "link_send",
    "link_inbox",
    "link_list",
    "mem_search",
    "mem_get",
    "mem_add",
];

/// A reviewer's tools, listed first in its kickoff.
const REVIEW_TOOLS: &[&str] = &["review_next", "review_approve", "review_reject"];

/// [`kickoff_text_for`] with the default `max_agents`.
pub fn kickoff_text(m: &Member) -> String {
    kickoff_text_for(m, crate::team::DEFAULT_MAX_AGENTS)
}

/// The first prompt an agent gets. The lead's says it starts alone and
/// sizes the team (at most `max_agents`, itself included).
pub fn kickoff_text_for(m: &Member, max_agents: usize) -> String {
    let pointer = jg_hook::skill_pointer();
    let base = if m.role == Role::Lead {
        format!(
            "You are the lead. You start alone. Wait for the user's goal before planning; never \
             invent work. If the board already has queued tasks, work from them. Plan with \
             task_add; never edit code; watch with `jonggrang status`. After planning, add workers sized to the work that can run in \
             parallel (agent_add, or `jonggrang agent add --harness claude|pi`), up to \
             max_agents = {max_agents} agents including you; when the queue is empty, stop idle \
             workers (agent_stop, or `jonggrang agent stop <name>`). You get \
             `[jonggrang] board update` messages when tasks finish, block, fail their gate, \
             wait on each other, resume, are reclaimed or deadlock."
        )
    } else if m.role == Role::Reviewer && m.model.focus() == jg_hook::review_guard::SECURITY_LANE {
        let t = jg_hook::harness::tools_of(&m.kind);
        format!(
            "You are {}, a {} security reviewer in a jonggrang team: you review the security \
             lane of finished work with the security-audit skill's diff review. When the board \
             prompts you with a task, call {} to claim it, then run `jonggrang security packet \
             tN`, read the packet it writes as your whole instructions with read-only tools (the \
             hooks block edits and other commands while you hold the review), write your JSON \
             reply to the file it names, and run `jonggrang security gate tN`: the gate approves \
             or rejects the lane for you, never {} / {} yourself. Between reviews end your turn.",
            m.name,
            m.kind,
            t.hint_name("review_next"),
            t.hint_name("review_approve"),
            t.hint_name("review_reject"),
        )
    } else if m.role == Role::Reviewer && m.model.focus() == jg_core::review::E2E_LANE {
        let t = jg_hook::harness::tools_of(&m.kind);
        format!(
            "You are {}, a {} e2e reviewer in a jonggrang team: you review the e2e lane of \
             finished work by running the end-to-end scenarios that cover its change. When the \
             board prompts you with a task, call {} to claim it, then run `jonggrang e2e review \
             tN` with a long timeout (up to 10 minutes: it builds the task's commit and runs the \
             scenarios). It approves the lane when every scenario passes (skips and known \
             failures do not block) and rejects it with the failing output otherwise; never call \
             {} yourself. Only when the command errors without a verdict (the commit does not \
             build, the runner crashed) rerun it once, then call {} {{task, reason}} quoting the \
             error. Between reviews end your turn.",
            m.name,
            m.kind,
            t.hint_name("review_next"),
            t.hint_name("review_approve"),
            t.hint_name("review_reject"),
        )
    } else if m.role == Role::Reviewer {
        let t = jg_hook::harness::tools_of(&m.kind);
        format!(
            "You are {}, a {} reviewer in a jonggrang team. You review finished work: when the \
             board prompts you with a task awaiting approval, call {} to claim it, see its change \
             with `jonggrang diff tN`, check it against the task's goal, then call {} {{task}} or \
             {} {{task, reason}}. Between reviews end your turn; you are prompted again when the \
             next task needs review.",
            m.name,
            m.kind,
            t.hint_name("review_next"),
            t.hint_name("review_approve"),
            t.hint_name("review_reject"),
        )
    } else {
        format!(
            "You are {}, a {} worker in a jonggrang team. Loop: call task_next; work only inside \
             your leased paths; coordinate with link_send / link_inbox; run the task's gate \
             command yourself until it passes, then call task_done (a failed gate there moves the \
             task to review and releases its leases). After a task_done that passed, end your \
             turn: the board prompts you when the next task is ready, often in a fresh session \
             (project memory and the task notes carry what matters); when task_next returns \
             nothing, stop. \
             If you need another task's work first (its files are leased), call task_wait \
             {{on: \"tN\"}} (or {{path: ...}}) with a reason and end your turn: you keep your task \
             and are woken with a `▶ resume` prompt when it is done. \
             task_next shows the project memory for your paths (mem_search / mem_get for more). \
             When you finish, pass learnings to task_done: decisions, gotchas, conventions others \
             must know — not a diary.",
            m.name, m.kind
        )
    };
    let base = format!("{base} {pointer}");
    // Prefix and MCP-vs-extension come from the harness spec. An unknown kind
    // keeps the historical Pi-style list (no task_add).
    let spec = jg_hook::harness::get(&m.kind).filter(|s| s.available);
    let prefix = spec.map(|s| s.tools.prefix()).unwrap_or("jg_");
    let via_mcp = spec.is_some_and(|s| s.tools.via_mcp());
    if via_mcp {
        let mut names: Vec<String> = TOOLS.iter().map(|t| format!("{prefix}{t}")).collect();
        if m.role == Role::Lead {
            names.insert(0, format!("{prefix}task_add"));
        }
        if m.role == Role::Reviewer {
            for (i, t) in REVIEW_TOOLS.iter().enumerate() {
                names.insert(i, format!("{prefix}{t}"));
            }
        }
        format!(
            "{base} (These are the jonggrang MCP tools: {}.)",
            names.join(", ")
        )
    } else {
        let review = REVIEW_TOOLS.iter().filter(|_| m.role == Role::Reviewer);
        let names: Vec<String> = review
            .chain(TOOLS)
            .map(|t| format!("{prefix}{t}"))
            .collect();
        format!("{base} (Your jonggrang tools: {}.)", names.join(", "))
    }
}

/// A first-run dialog visible in an agent's pane, and the keys that accept it.
///
/// The keys depend on which option is highlighted (`❯`): Claude preselects
/// "No, exit" on some dialogs (e.g. trust when the folder declares hooks), so
/// pressing Enter blindly would quit the agent.
pub fn detect_dialog(text: &str) -> Option<(&'static str, Vec<&'static str>)> {
    let t = text.to_lowercase();
    let name = if t.contains("trust this folder") || t.contains("do you trust the files") {
        "trust"
    } else if t.contains("bypass permissions mode") && t.contains("yes, i accept") {
        "bypass"
    } else if t.contains("new mcp server") && t.contains(".mcp.json") {
        "mcp"
    } else {
        return None;
    };
    // No highlighted option yet (still drawing): press nothing this round.
    // A blind Enter picks whatever is preselected, which may be "No, exit".
    let Some(highlighted) = highlighted_option(&t) else {
        return Some((name, vec![]));
    };
    let declines = ["no,", "no ", "exit", "without", "don't", "do not"]
        .iter()
        .any(|w| highlighted.contains(w));
    let keys = if declines {
        vec!["Down", "Enter"]
    } else {
        vec!["Enter"]
    };
    Some((name, keys))
}

/// The dialog's highlighted option: the text after the *last* `❯` on screen.
/// The dialog is drawn at the bottom, below the shell line that launched
/// the agent, and many shell prompts (pure, starship, powerlevel10k, …) use
/// `❯` too: the first `❯` on screen is then the prompt, whose text does not
/// read as "decline", so a bare Enter picked the preselected "No, exit".
fn highlighted_option(t: &str) -> Option<&str> {
    t.lines()
        .rev()
        .find_map(|l| l.rsplit_once('❯').map(|(_, after)| after.trim()))
        .filter(|s| !s.is_empty())
}

/// How many "the agent quit back to the shell" messages (e.g. after a
/// declined dialog) `text` shows.
pub(crate) fn agent_exits(text: &str) -> usize {
    let t = text.to_lowercase();
    t.matches("didn't start because").count() + t.matches("claude code exited").count()
}

/// Exit messages of a launch: [`agent_exits`], plus, when the launch was a
/// resume, the harness saying it cannot find the session (claude prints
/// "No conversation found with session ID: …" and exits 1, which none of
/// the plain exit messages cover).
pub(crate) fn launch_exits(text: &str, resuming: bool) -> usize {
    let resume = if resuming {
        crate::agentcmd::resume::resume_failures(text)
    } else {
        0
    };
    agent_exits(text) + resume
}

/// The agent quit back to the shell.
#[cfg(test)]
fn agent_exited(text: &str) -> bool {
    agent_exits(text) > 0
}

/// candi only starts an agent in a pane whose shell is the sole foreground
/// process. A freshly created pane is still running the shell's startup
/// files, so `agent_pane_busy` is expected for a few seconds: retry for 30s.
pub fn start_when_shell_ready(
    h: &Candi,
    pane: &str,
    name: &str,
    kind: &str,
    args: &[String],
    scrub: &jg_runtime::EnvScrub,
) -> jg_proto::Result<()> {
    start_within(h, pane, name, kind, args, scrub, Duration::from_secs(30))
}

/// [`start_when_shell_ready`], retrying a busy pane for `wait`.
fn start_within(
    h: &Candi,
    pane: &str,
    name: &str,
    kind: &str,
    args: &[String],
    scrub: &jg_runtime::EnvScrub,
    wait: Duration,
) -> jg_proto::Result<()> {
    let deadline = Instant::now() + wait;
    loop {
        match h.start_agent_scrubbed(pane, name, kind, args, scrub) {
            Err(e) if e.to_string().contains("agent_pane_busy") && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(500));
            }
            other => return other,
        }
    }
}

/// Start the agent again in `pane`, the pane it just quit in. candi keeps
/// the quit agent's name on that pane (its launch still "pending", so it
/// cannot be renamed either) and `agent.start` refuses a name in use
/// (`agent_name_taken`), even by the target pane itself: start under `alt`
/// then (the project-prefixed name, as `agent restart` does); `up` renames it
/// back to `name` once it is ready. candi also keeps the quit launch
/// "pending" (the pane busy) until that launch's 60s `agent.start` deadline,
/// so a busy pane is retried for 70s.
#[allow(clippy::too_many_arguments)]
pub(crate) fn restart_in_pane(
    h: &Candi,
    pane: &str,
    name: &str,
    alt: &str,
    kind: &str,
    args: &[String],
    scrub: &jg_runtime::EnvScrub,
) -> jg_proto::Result<()> {
    let wait = Duration::from_secs(70);
    match start_within(h, pane, name, kind, args, scrub, wait) {
        Err(e) if e.to_string().contains("agent_name_taken") && alt != name => {
            start_within(h, pane, alt, kind, args, scrub, wait)
        }
        other => other,
    }
}

/// Wait until the agent is ready for prompts, answering first-run dialogs
/// in its pane. Readiness is asked by *pane id* (`agent.get <pane>`), which
/// is stable: candi may drop the agent's name (e.g. after Claude's trust
/// dialog). Ready = status idle or done (Pi) and interactive (see
/// `jg_runtime::readiness_of`); right after `agent.start` the shell can look
/// idle, but the managed launch is still pending then. Returns "idle" when
/// ready, else the last status seen.
///
/// `seen_exits`: exit messages already on screen before this launch (a
/// restart runs in the pane the agent quit in, its old message still shown),
/// counted with [`launch_exits`] and the same `resuming`. `resuming`: the
/// launch resumes a recorded session, so "session not found" is an exit too.
pub(crate) fn settle(
    h: &Candi,
    pane: &str,
    name: &str,
    timeout: Duration,
    trust: bool,
    seen_exits: usize,
    resuming: bool,
) -> String {
    let start = Instant::now();
    let mut answered: HashMap<&'static str, Instant> = HashMap::new();
    let mut status = "unknown".to_string();
    while start.elapsed() < timeout {
        status = match h.readiness(pane) {
            Ok(Readiness::Ready) => "idle".into(),
            Ok(Readiness::Starting(st)) => st,
            Err(_) => h.agent_status(pane).unwrap_or_else(|_| "unknown".into()),
        };
        // Only the bottom of the screen: an answered dialog may linger above.
        let text = h.read(pane, 30).unwrap_or_default();
        if launch_exits(&text, resuming) > seen_exits {
            eprintln!("  {} {name}: the agent exited (see its pane)", yellow("!"));
            return "exited".into();
        }
        let dialog = detect_dialog(&text);
        // A dialog can look idle to the detector: idle counts once no
        // unanswered dialog is on screen.
        if status == "idle"
            && dialog
                .as_ref()
                .is_none_or(|(d, _)| answered.contains_key(d))
        {
            return status;
        }
        if let Some((dialog, keys)) = dialog {
            // Trusting a folder lets its hooks and MCP servers run: that is
            // the human's call unless they passed --trust.
            if dialog == "trust" && !trust {
                eprintln!(
                    "  {} {name}: Claude asks whether to trust this folder. Attach and answer it, \
                     or rerun `up` without --ask to accept it for you.",
                    yellow("!")
                );
                return "needs-trust".into();
            }
            let due = answered
                .get(dialog)
                .is_none_or(|at| at.elapsed() > Duration::from_secs(5));
            if due && !keys.is_empty() {
                eprintln!(
                    "  {} {name}: accepting {dialog} dialog ({})",
                    dim("…"),
                    keys.join(" ")
                );
                if let Err(e) = h.call("pane.send_keys", json!({"pane_id": pane, "keys": keys})) {
                    eprintln!("  {} {name}: send_keys: {e}", yellow("!"));
                }
                answered.insert(dialog, Instant::now());
            }
        }
        std::thread::sleep(Duration::from_millis(800));
    }
    status
}

/// Give each member its stable id: an agent already known by that name (a
/// re-run of `up`) keeps its id; a new one is registered (status
/// "starting", no pane yet) and gets a fresh `a<N>`. Runs before the panes
/// exist because their env carries `JG_AGENT` = the id.
pub fn assign_ids(p: &Project, team: &mut [Member]) -> anyhow::Result<()> {
    for m in team.iter_mut() {
        if p.ledger.resolve_agent(&m.name)?.is_none() {
            p.ledger.register_agent(AgentInfo {
                id: String::new(),
                name: m.name.clone(),
                aliases: vec![],
                role: m.role,
                kind: m.kind.clone(),
                pane_id: None,
                status: "starting".into(),
                context_used: None,
                last_seen: now(),
            })?;
        }
        m.id = p
            .ledger
            .resolve_agent(&m.name)?
            .with_context(|| format!("agent {} was not registered", m.name))?;
        if !m.tab.is_empty() {
            p.ledger.set_home_tab(&m.id, &m.tab)?;
        }
    }
    Ok(())
}

pub fn pane_spec(
    p: &Project,
    m: &Member,
    session: Option<&str>,
    socket: Option<&std::path::Path>,
    launch_env: &[(String, String)],
) -> PaneSpec {
    let mut env: BTreeMap<String, String> = launch_env.iter().cloned().collect();
    env.insert("JG_ROOT".into(), p.root.display().to_string());
    env.insert("JG_AGENT".into(), m.id.clone());
    env.insert("JG_ROLE".into(), m.role.as_str().into());
    env.insert("JG_KIND".into(), m.kind.clone());
    if let Some(s) = session {
        env.insert("CANDI_SESSION".into(), s.into());
    }
    if let Some(sock) = socket {
        env.insert("CANDI_SOCKET_PATH".into(), sock.display().to_string());
    }
    PaneSpec {
        cwd: p.root.clone(),
        env,
    }
}

/// The candi agent name for `name` in team workspace `ws`. candi names are
/// unique per workspace (each workspace holds its own team), so every team
/// keeps a plain `worker-1`. Prefixed with the project only when the name
/// is taken in our own workspace, or by an older candi that still keeps
/// names unique per session (it does not resolve `<ws>/<name>`).
pub fn candi_name(h: &Candi, ws: &str, project: &str, name: &str) -> String {
    let get = |t: &str| h.call("agent.get", json!({ "target": t }));
    if get(&format!("{ws}/{name}")).is_err() {
        match get(name) {
            // Free everywhere, or ambiguous (only a per-workspace candi
            // lets two workspaces share a name).
            Err(_) => return name.to_string(),
            Ok(r) => {
                let other = r["agent"]["workspace_id"].as_str().unwrap_or_default();
                if !other.is_empty() && other != ws && get(&format!("{other}/{name}")).is_ok() {
                    return name.to_string();
                }
            }
        }
    }
    let slug: String = project
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    let mut n = format!("{slug}-{name}");
    if !n.starts_with(|c: char| c.is_ascii_lowercase()) {
        n = format!("jg-{n}");
    }
    n.chars().take(32).collect()
}

/// A tab `up` built: its member panes (team order) and the board pane
/// when the tab holds the board.
pub struct BuiltTab {
    pub members: Vec<(usize, String)>,
    pub board: Option<String>,
}

/// Create the panes of one agents tab: `members` (indices into `team`, in
/// order) split per the tab's preset from `root` (the tab's first pane,
/// already running member 0's spec, or the board's when it has no members),
/// plus the board when `tab.board` asks for it.
fn build_tab_panes(
    h: &Candi,
    tab: &crate::team::TabSpec,
    root: String,
    members: &[usize],
    specs: &[PaneSpec],
    board_spec: &PaneSpec,
) -> anyhow::Result<BuiltTab> {
    use jg_runtime::layout::Slot;
    let mut pane_of: HashMap<Slot, String> = HashMap::new();
    if members.is_empty() {
        // Board-only tab: the root pane is the board.
        return Ok(BuiltTab {
            members: vec![],
            board: Some(root),
        });
    }
    pane_of.insert(Slot::Member(0), root);
    for st in jg_runtime::layout::plan(tab.layout, members.len(), tab.board) {
        let target = pane_of[&st.target].clone();
        let spec = match st.new {
            Slot::Member(i) => &specs[members[i]],
            Slot::Board => board_spec,
        };
        let id = h
            .split_ratio(&target, st.dir, spec, st.ratio)
            .with_context(|| format!("split {target} {} in tab {}", st.dir, tab.name))?;
        pane_of.insert(st.new, id);
    }
    Ok(BuiltTab {
        members: members
            .iter()
            .enumerate()
            .map(|(i, m)| (*m, pane_of[&Slot::Member(i)].clone()))
            .collect(),
        board: pane_of.get(&Slot::Board).cloned(),
    })
}

/// `tab.create` with the first pane's env (`JG_AGENT` etc.). Returns
/// `(tab_id, root_pane_id)`.
pub(crate) fn tab_with_env(
    h: &Candi,
    ws: &str,
    label: &str,
    spec: &PaneSpec,
) -> anyhow::Result<(String, String)> {
    let env: serde_json::Map<String, serde_json::Value> = spec
        .env
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    let r = h.call(
        "tab.create",
        json!({"workspace_id": ws, "label": label, "cwd": spec.cwd.to_string_lossy(),
               "env": env, "focus": false}),
    )?;
    let tab = r["tab"]["tab_id"]
        .as_str()
        .context("tab.create: no tab id")?
        .to_string();
    let pane = r["root_pane"]["pane_id"]
        .as_str()
        .context("tab.create: no root pane")?
        .to_string();
    Ok((tab, pane))
}

/// Add `m`'s pane to an existing tab: split `beside` (a pane of that tab)
/// to the right with the member's env. Returns the new pane. The caller
/// registers and starts the agent (see `up`), and may re-run
/// [`apply_tab_layout`] to restore the tab's preset.
pub fn spawn_member(
    p: &Project,
    h: &Candi,
    m: &Member,
    beside: &str,
    session: Option<&str>,
    launch_env: &[(String, String)],
) -> anyhow::Result<String> {
    let spec = pane_spec(p, m, session, Some(h.socket_path()), launch_env);
    h.split_ratio(beside, "right", &spec, 0.5)
        .with_context(|| format!("add a pane for {} beside {beside}", m.name))
}

/// Label of the tab [`apply_tab_layout`] parks panes in while it works.
/// candi closes a tab when its last pane leaves, so it disappears on its own.
pub const RELAYOUT_TAB: &str = "jonggrang-relayout";

/// pane id → tab id for every pane of workspace `ws` (`pane.list`).
pub fn pane_tab_map(h: &Candi, ws: &str) -> anyhow::Result<HashMap<String, String>> {
    let l = h
        .call("pane.list", json!({ "workspace_id": ws }))
        .context("pane.list")?;
    Ok(l["panes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["pane_id"].as_str()?.to_string(),
                p["tab_id"].as_str()?.to_string(),
            ))
        })
        .collect())
}

/// Re-arrange panes into `tab`'s preset in candi tab `tab_id`: `members`
/// (team order) and the `board` pane, wherever they are now (a failed
/// earlier run may have left them in other tabs). The first member is
/// brought into the tab if it is elsewhere and stays put; every other pane
/// is parked in one temporary tab ([`RELAYOUT_TAB`]), then moved back next to
/// its planned target, so each split sees the space the plan expects. When
/// the last parked pane leaves, candi closes the temporary tab. On an error
/// the panes still parked are moved back into `tab_id` (beside the first
/// member) before the error is returned, so nothing stays scattered.
pub fn apply_tab_layout(
    h: &Candi,
    ws: &str,
    tab_id: &str,
    tab: &crate::team::TabSpec,
    members: &[String],
    board: Option<&str>,
) -> anyhow::Result<()> {
    use jg_runtime::layout::{Board, Slot};
    let Some(anchor) = members.first() else {
        return Ok(());
    };
    let board_at = if board.is_some() {
        tab.board
    } else {
        Board::None
    };
    let pane = |s: Slot| -> Option<&str> {
        match s {
            Slot::Member(i) => members.get(i).map(String::as_str),
            Slot::Board => board,
        }
    };
    let rest: Vec<&str> = members
        .iter()
        .skip(1)
        .map(String::as_str)
        .chain(board)
        .collect();
    let where_now = pane_tab_map(h, ws)?;
    if where_now.get(anchor).map(String::as_str) != Some(tab_id) {
        let target = where_now
            .iter()
            .find(|(id, t)| t.as_str() == tab_id && id.as_str() != anchor.as_str())
            .map(|(id, _)| id.clone())
            .with_context(|| format!("tab {tab_id} has no pane to bring {anchor} beside"))?;
        h.move_pane(anchor, tab_id, "right", &target, 0.5)
            .with_context(|| format!("bring {anchor} back to tab {tab_id}"))?;
    }
    let mut parked: Vec<String> = Vec::new();
    let result = park_and_place(
        h,
        ws,
        tab_id,
        tab,
        members.len(),
        board_at,
        &rest,
        &pane,
        &mut parked,
    );
    if result.is_err() {
        for p in &parked {
            let _ = h.move_pane(p, tab_id, "right", anchor, 0.5);
        }
    }
    result
}

/// The two phases of [`apply_tab_layout`]. `parked` always holds the panes
/// currently in the temporary tab, for the caller's clean-up.
#[allow(clippy::too_many_arguments)] // private helper: the caller's state, passed through
fn park_and_place<'a>(
    h: &Candi,
    ws: &str,
    tab_id: &str,
    tab: &crate::team::TabSpec,
    n: usize,
    board_at: jg_runtime::layout::Board,
    rest: &[&str],
    pane: &dyn Fn(jg_runtime::layout::Slot) -> Option<&'a str>,
    parked: &mut Vec<String>,
) -> anyhow::Result<()> {
    let mut temp: Option<String> = None;
    for p in rest {
        match &temp {
            None => temp = Some(h.new_tab(p, Some(ws), Some(RELAYOUT_TAB))?),
            Some(t) => h.move_pane(p, t, "down", &parked[0], 0.5)?,
        }
        parked.push(p.to_string());
    }
    for st in jg_runtime::layout::plan(tab.layout, n, board_at) {
        let (Some(new), Some(target)) = (pane(st.new), pane(st.target)) else {
            continue;
        };
        h.move_pane(new, tab_id, st.dir, target, st.ratio)?;
        parked.retain(|x| x != new);
    }
    Ok(())
}

/// Open `tab_name`: the first call creates the workspace (its root pane
/// runs `spec`), later calls add a background tab. Returns the root pane.
fn open_tab_root(
    h: &Candi,
    ws: &mut Option<String>,
    label: &str,
    tab_name: &str,
    spec: &PaneSpec,
) -> anyhow::Result<String> {
    match ws {
        None => {
            let (w, root) = h.create_workspace(label, spec)?;
            if let Some(t) = h.tab_list(Some(&w)).ok().and_then(|t| t.into_iter().next()) {
                let _ = h.call("tab.rename", json!({"tab_id": t.tab_id, "label": tab_name}));
            }
            *ws = Some(w);
            Ok(root)
        }
        Some(w) => Ok(tab_with_env(h, w, tab_name, spec)?.1),
    }
}

/// Create the workspace and every agents tab of `spec` (in file order),
/// plus a `kind: board` tab when the file has one: the first tab with
/// members (or the board) opens the workspace, later ones are new tabs
/// labelled with their name. A board tab is a single pane (the board TUI,
/// full-size; `up` starts it). With `existing` (a clone's live workspace)
/// no workspace is created: every tab is a new tab in it. Returns the
/// workspace, each member's pane (team order) and the board pane.
pub fn build_agent_tabs(
    h: &Candi,
    spec: &crate::team::Team,
    team: &[Member],
    specs: &[PaneSpec],
    board_spec: &PaneSpec,
    label: &str,
    existing: Option<String>,
) -> anyhow::Result<(String, Vec<String>, String)> {
    use crate::team::TabKind;
    let mut ws: Option<String> = existing;
    let mut panes: Vec<Option<String>> = vec![None; team.len()];
    let mut board = None;
    for tab in &spec.tabs {
        match tab.kind {
            TabKind::Files | TabKind::Git | TabKind::Changes | TabKind::Issues => continue,
            TabKind::Board => {
                // One pane, no splits: the board TUI fills the tab.
                let root = open_tab_root(h, &mut ws, label, &tab.name, board_spec)?;
                board = Some(root);
            }
            TabKind::Agents => {
                let members: Vec<usize> = (0..team.len())
                    .filter(|&i| team[i].tab == tab.name)
                    .collect();
                let has_board = tab.board != jg_runtime::layout::Board::None;
                if members.is_empty() && !has_board {
                    continue;
                }
                let first = members.first().map_or(board_spec, |&i| &specs[i]);
                let root = open_tab_root(h, &mut ws, label, &tab.name, first)?;
                let built = build_tab_panes(h, tab, root, &members, specs, board_spec)?;
                for (i, pane) in built.members {
                    panes[i] = Some(pane);
                }
                if built.board.is_some() {
                    board = built.board;
                }
            }
        }
    }
    let ws = ws.context("the team has no agents tab to start")?;
    let panes = panes
        .into_iter()
        .zip(team)
        .map(|(p, m)| p.with_context(|| format!("no pane was made for {}", m.name)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok((ws, panes, board.context("the team has no board pane")?))
}

/// Shell-quote one word for `sh`.
pub(crate) fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Ask on the terminal whether `up --session <flag>` attaches to the team
/// running in `running` (true) or starts a second team in `flag`.
fn ask_second_team(running: &str, flag: &str) -> anyhow::Result<bool> {
    eprint!(
        "This project's team already runs in session {running}.\n  1) attach to it\n  2) start a second team in session {flag}\nWhich? [1/2, default 1] "
    );
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim() != "2")
}

/// `up` while this project's team already exists: join it instead of
/// starting agents again. `None`: no team (or the user chose a second one),
/// so `up` goes on. A running team is attached to on a terminal (inside a
/// candi pane its workspace is only focused; without a terminal or with
/// `--json` `up` says so and exits); a stopped session is started first,
/// which restores the team's workspace.
pub fn join_running(
    root: &std::path::Path,
    flag: Option<&str>,
    tty: bool,
    json: bool,
) -> anyhow::Result<Option<i32>> {
    use crate::runtime::{self, UpAction};
    let ws_live = |s: &str, w: &str| {
        Candi::for_session(s)
            .and_then(|h| h.call("workspace.get", json!({ "workspace_id": w })))
            .is_ok()
    };
    let state = runtime::team_state(
        runtime::recorded_session(root),
        runtime::recorded_workspace(root),
        |s| Candi::for_session(s).and_then(|h| h.ping()).is_ok(),
        ws_live,
        runtime::session_exists,
    );
    let UpAction::Attach {
        session,
        workspace,
        restore,
    } = runtime::up_action(&state, flag, tty && !json, ask_second_team)?
    else {
        return Ok(None);
    };
    if restore {
        if !json {
            eprintln!(
                "{} team session {} is stopped: starting it",
                dim("·"),
                bold(&session)
            );
        }
        runtime::ensure_server(&session, root)
            .with_context(|| format!("candi session `{session}`"))?;
    }
    // A session that was stopped comes back (here, or from `attach` /
    // `attach --remote`) with its tabs but fresh shells where the agents,
    // the board and the viewers ran. Such a team is started again.
    if let Ok(h) = Candi::for_session(&session) {
        if team_is_dead(&h, root, &workspace) {
            if !json {
                eprintln!(
                    "{} team session {} came back without its agents: starting the team again",
                    dim("·"),
                    bold(&session)
                );
            }
            retire_dead_team(&h, root, &workspace)?;
            return Ok(None);
        }
    }
    if let Ok(h) = Candi::for_session(&session) {
        let _ = h.call("workspace.focus", json!({ "workspace_id": workspace }));
    }
    if json {
        print_json(&json!({"already_running": true, "session": session,
            "workspace": workspace, "restored": restore, "attach": "jonggrang attach"}));
        return Ok(Some(0));
    }
    let inside = std::env::var("CANDI_SESSION").is_ok_and(|s| !s.is_empty());
    if inside {
        println!(
            "team already running in session {} (its workspace is focused)",
            bold(&session)
        );
        return Ok(Some(0));
    }
    if !tty {
        println!(
            "team already running in session {}; attach with {}",
            bold(&session),
            cyan("jonggrang attach")
        );
        return Ok(Some(0));
    }
    println!(
        "team already running in session {}, attaching",
        bold(&session)
    );
    runtime::attach(root, Some(session)).map(Some)
}

/// Shell names: a restored pane runs one of these, nothing else.
const SHELLS: &[&str] = &[
    "bash", "zsh", "sh", "dash", "fish", "ksh", "mksh", "tcsh", "csh", "nu", "elvish", "xonsh",
];

/// `name` (a process name or argv0, maybe `-bash` or a path) is a shell.
pub(crate) fn is_shell(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    SHELLS.contains(&base.trim_start_matches('-'))
}

/// One team pane as found in the session: gone, or the names of its
/// foreground processes (`None` names: the process list was unavailable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TeamPane {
    Gone,
    Running(Option<Vec<String>>),
}

/// The team is dead: it has panes on record and none of them runs anything
/// but a shell (or is still there). An unknown process list counts as alive,
/// so a live team is never restarted.
pub(crate) fn all_dead(panes: &[TeamPane]) -> bool {
    !panes.is_empty()
        && panes.iter().all(|p| match p {
            TeamPane::Gone => true,
            TeamPane::Running(Some(names)) => names.iter().all(|n| is_shell(n)),
            TeamPane::Running(None) => false,
        })
}

/// The board pane and the panes of this project's agents (not gone) in
/// `workspace`: whether each is gone or what runs in its foreground.
fn team_panes(h: &Candi, root: &std::path::Path, workspace: &str) -> Vec<TeamPane> {
    let Ok(list) = h.call("pane.list", json!({})) else {
        return Vec::new();
    };
    let live: HashMap<String, String> = list["panes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["pane_id"].as_str()?.to_string(),
                p["workspace_id"].as_str().unwrap_or_default().to_string(),
            ))
        })
        .collect();
    let mut ids: Vec<String> = crate::link::board_pane(root).into_iter().collect();
    if let Ok(p) = crate::project::open(root) {
        for a in p.ledger.list_agents().unwrap_or_default() {
            if a.status == "gone" {
                continue;
            }
            let ws = p.ledger.agent_workspace(&a.id).ok().flatten();
            if ws.as_deref().is_some_and(|w| w != workspace) {
                continue;
            }
            if let Some(pane) = a.pane_id {
                ids.push(pane);
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .map(|id| {
            if live.get(&id).is_none_or(|w| w != workspace) {
                return TeamPane::Gone;
            }
            let names = h
                .call("pane.process_info", json!({ "pane_id": id }))
                .ok()
                .map(|r| {
                    r["process_info"]["foreground_processes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|x| x["name"].as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .filter(|n| !n.is_empty());
            TeamPane::Running(names)
        })
        .collect()
}

/// The recorded team in `workspace` has no live agent, board or viewer
/// (its session was stopped and came back as shells).
fn team_is_dead(h: &Candi, root: &std::path::Path, workspace: &str) -> bool {
    all_dead(&team_panes(h, root, workspace))
}

/// Make way for a fresh team: the agents of a dead team are gone (their ids,
/// names and tasks stay, so `up` starts them under the same ids) and its
/// workspace of shells is closed.
fn retire_dead_team(h: &Candi, root: &std::path::Path, workspace: &str) -> anyhow::Result<()> {
    let p = crate::project::open(root)?;
    for a in p.ledger.list_agents()? {
        if a.status == "gone" {
            continue;
        }
        p.ledger.register_agent(AgentInfo {
            pane_id: None,
            status: "gone".into(),
            ..a
        })?;
    }
    let _ = p.ledger.emit(
        "team.revived",
        None,
        None,
        json!({ "workspace": workspace, "reason": "the session came back without its agents" }),
    );
    let _ = h.call(
        "workspace.close",
        json!({ "workspace_id": workspace, "close_group": false }),
    );
    Ok(())
}

pub fn up(p: &Project, a: UpArgs, json: bool) -> anyhow::Result<i32> {
    use std::io::IsTerminal;
    let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    // --ask is kept: a team whose `up --ask` was never taken down (`up`
    // restarting a dead or restored team) keeps asking; only `down` or an
    // explicit `--yolo` drops it.
    let kept = !a.ask && !a.yolo && p.ledger.team_ask()?;
    let ask = a.ask || kept;
    if kept && !json && !a.dry_run {
        eprintln!(
            "{} keeping --ask from this team's last `up` (run `jonggrang down` first, or pass --yolo, to drop it)",
            dim("·")
        );
    }
    let source = crate::team::choose(
        &p.root,
        a.config.as_deref(),
        tty,
        crate::team::ask_on_terminal,
    )?;
    let mut spec = crate::team::Team::load_source(&source)?
        .with_agents_from_flags(a.lead.as_deref(), a.workers.as_deref())?;
    if a.no_files {
        spec = spec.without_files();
    }
    if a.no_git {
        spec = spec.without_git();
    }
    if !json {
        eprintln!("{} team config: {}", dim("·"), source.describe());
    }
    if a.dry_run {
        if json {
            print_json(&spec);
        } else {
            print!("{}", serde_yaml::to_string(&spec)?);
        }
        return Ok(0);
    }
    // The review flow reads the `review:` block from the ledger.
    p.ledger.set_review_config(&spec.review)?;
    // Every later relaunch (agent restart / add, the board) reads it.
    p.ledger.set_team_ask(ask)?;
    // Harness files an older jonggrang wrote into the project would load beside
    // the launch flags and run every hook twice: take ours out first.
    crate::setup::migrate_project_files(&p.root, json)?;
    let mut team: Vec<Member> = spec.agents.iter().map(Member::from_spec).collect();
    // Placement: workers and reviewers in a tab each, or the role tabs
    // (added after the main tab).
    let spec = crate::placement::place_members(&spec, &mut team);
    let project = p.name();
    // A clone is a workspace in its parent's session (runtime::up_place).
    let clone = crate::clone::clone_of(&p.root);
    let place = crate::runtime::up_place(
        &p.root,
        &project,
        clone.as_ref().map(|(r, n)| (r.as_path(), n.as_str())),
        a.session.clone(),
        std::env::var("CANDI_SESSION").ok(),
        // A recorded session counts while it runs or is stopped with its
        // state saved: a project keeps the session it already has.
        |s| Candi::for_session(s).is_ok() || crate::runtime::session_exists(s),
        |s, w| {
            Candi::for_session(s)
                .and_then(|h| h.call("workspace.get", json!({ "workspace_id": w })))
                .is_ok()
        },
        |r| crate::runtime::up_default(r, true),
    );
    let name = place.session.clone();
    // A session always wins over an inherited CANDI_SOCKET_PATH: when
    // jonggrang itself runs inside a candi pane, that variable points at the
    // user's own session, and the team must not land there.
    let (h, started) = crate::runtime::ensure_server(&name, &p.root)
        .with_context(|| format!("candi session `{name}`"))?;
    if started && !json {
        eprintln!(
            "{} started candi server for session {}",
            dim("·"),
            bold(&name)
        );
    }
    let session = Some(name);
    let label = place.label.clone();
    if let (Some(w), false) = (&place.reuse, json) {
        eprintln!("{} reusing workspace {}", dim("·"), bold(w));
    }

    assign_ids(p, &mut team)?;
    // A fresh team runs the team file's presets, not a past `layout`.
    for k in p.ledger.meta_keys("layout.live.").unwrap_or_default() {
        let _ = p.ledger.take_meta(&k);
    }
    // …and the team file's placement, not a past `agent place`.
    crate::placement::clear_overrides(p);
    // Hooks and tools go in at launch (flags / pane env), never into the
    // project's or the user's harness config.
    let launches: Vec<AgentLaunch> = team
        .iter()
        .map(|m| {
            agent_launch_in(
                &m.kind,
                &m.model,
                !ask,
                spec.ask.allow_jonggrang_tools,
                &p.root,
                &spec.env_passthrough,
                session.as_deref(),
            )
        })
        .collect::<anyhow::Result<_>>()?;
    // Automatic resume: each agent with its own recorded session comes back
    // with that conversation instead of a fresh one (agentcmd::resume).
    let resumes = plan_resumes(p, &team, &launches, &spec, a.fresh, json);
    let specs: Vec<PaneSpec> = team
        .iter()
        .zip(&launches)
        .map(|(m, l)| pane_spec(p, m, session.as_deref(), Some(h.socket_path()), &l.env))
        .collect();
    let board_spec = board_spec(p, session.as_deref(), h.socket_path());
    let (ws, panes, board) = build_agent_tabs(
        &h,
        &spec,
        &team,
        &specs,
        &board_spec,
        &label,
        place.reuse.clone(),
    )?;
    std::fs::write(
        crate::link::runtime_file(&p.root),
        serde_json::to_string_pretty(&json!({
            "socket": h.socket_path(),
            "session": session,
            "workspace": ws,
            // `branch close` closes only this workspace.
            "clone": clone.as_ref().map(|(_, n)| n),
            "board_pane": board,
            // `agent add`, `layout --save` read and write this config.
            "team_config": source.path(),
        }))?,
    )?;
    let _ = h.set_title(&board, crate::engine::BOARD_TITLE);

    // Register (status "starting": the board neither nudges nor delivers to
    // them until the kickoff is done), title, start.
    let hnames: Vec<String> = team
        .iter()
        .map(|m| candi_name(&h, &ws, &project, &m.name))
        .collect();
    let mut started = Vec::new();
    for ((m, pane), hname) in team.iter().zip(&panes).zip(&hnames) {
        let info = AgentInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            aliases: vec![],
            role: m.role,
            kind: m.kind.clone(),
            pane_id: Some(pane.clone()),
            status: "starting".into(),
            context_used: None,
            last_seen: now(),
        };
        let _ = h.set_title(pane, &crate::engine::pane_title(&info, None));
        p.ledger.register_agent(info)?;
        p.ledger.set_agent_workspace(&m.id, &ws)?;
        p.ledger.set_agent_model(&m.id, &m.model)?;
        record_launch_mode(p, &m.id, &m.kind, !ask)?;
        if a.no_kickoff {
            p.ledger.take_meta(&crate::engine::kickoff_key(&m.id))?;
        } else if resumes.contains_key(&m.id) {
            let task = p.ledger.current_task(&m.id)?.map(|t| t.id);
            let note = crate::agentcmd::resumed_note(&m.name, task.as_deref());
            crate::engine::set_kickoff(p, &m.id, &note, hname)?;
        } else {
            crate::engine::set_kickoff(p, &m.id, &kickoff_text_for(m, spec.max_agents), hname)?;
        }
    }
    // The board runs while the team starts. A `kind: board` tab is that
    // pane alone, so the TUI is full-size; otherwise it is the split pane
    // `build_agent_tabs` placed beside the agents.
    let exe = std::env::current_exe()
        .map(|e| e.display().to_string())
        .unwrap_or_else(|_| "jonggrang".into());
    if let Err(e) = h.run_in_pane(&board, &format!("exec {} board", sh_quote(&exe))) {
        eprintln!("  {} board pane: {e}", yellow("!"));
    }
    // Viewer tabs (files, git) from the team, left in the background.
    let mut files_pane = None;
    for t in &spec.tabs {
        let view = match t.kind {
            crate::team::TabKind::Files => crate::files::View::Files,
            crate::team::TabKind::Git => crate::files::View::Git,
            crate::team::TabKind::Changes => crate::files::View::Changes,
            crate::team::TabKind::Issues => crate::files::View::Issues,
            crate::team::TabKind::Agents | crate::team::TabKind::Board => continue,
        };
        let pane = files_tab(&h, &ws, p, json, view);
        if view == crate::files::View::Files {
            files_pane = files_pane.or(pane);
        }
    }
    for (((m, pane), hname), l) in team.iter().zip(&panes).zip(&hnames).zip(&launches) {
        let args = resumes.get(&m.id).unwrap_or(&l.args);
        if !json {
            println!(
                "{} {} {} in pane {}  {}",
                cyan("▶"),
                bold(&pad(&m.name, 9)),
                pad(&m.kind, 6),
                pane,
                dim(&format!("{} {}", m.kind, shown_args(args)))
            );
        }
        start_when_shell_ready(&h, pane, hname, &m.kind, args, &l.scrub)
            .with_context(|| format!("start {} in {pane}", m.name))?;
        let _ = p.ledger.emit(
            "agent.started",
            None,
            Some(&m.id),
            json!({"kind": m.kind, "pane": pane, "workspace": ws, "candi_name": hname,
                   "resumed": resumes.contains_key(&m.id)}),
        );
        started.push(hname.clone());
    }

    // Wait for each to be ready (answering dialogs), then kick off. The
    // kickoff was recorded as pending at registration; whoever delivers it
    // takes it, so if this fails the board delivers it later, once.
    let mut ready = Vec::new();
    for (((m, pane), hname), l) in team.iter().zip(&panes).zip(&started).zip(&launches) {
        let wait = Duration::from_secs(a.settle_secs);
        let resuming = resumes.contains_key(&m.id);
        let mut st = settle(&h, pane, &m.name, wait, !ask, 0, resuming);
        // A resume the harness could not do (session not found, quit at
        // once): fall back to a fresh start with the kickoff, and log it.
        if resuming && st == "exited" {
            let text = h.read(pane, 30).unwrap_or_default();
            let not_found = crate::agentcmd::resume::resume_failed(&text);
            eprintln!(
                "  {} {}: its conversation could not be resumed; starting it fresh",
                yellow("!"),
                m.name
            );
            let _ = p.ledger.forget_agent_session(&m.id);
            let _ = p.ledger.emit(
                "agent.resume_failed",
                None,
                Some(&m.id),
                json!({"name": m.name, "harness": m.kind, "not_found": not_found}),
            );
            crate::engine::set_kickoff(p, &m.id, &kickoff_text_for(m, spec.max_agents), hname)?;
            let seen = agent_exits(&text);
            let alt = candi_name(&h, &ws, &p.name(), &m.name);
            match restart_in_pane(&h, pane, hname, &alt, &m.kind, &l.args, &l.scrub) {
                Ok(()) => st = settle(&h, pane, &m.name, wait, !ask, seen, false),
                Err(e) => eprintln!("  {} {}: fresh start failed: {e}", yellow("!"), m.name),
            }
        }
        // Quit at a dialog (e.g. a declined trust question) in full
        // automation: start it once more rather than leave a bare shell.
        // With --ask the human answered it: leave it.
        if st == "exited" && !ask {
            eprintln!(
                "  {} {}: the agent quit at a startup dialog; starting it once more",
                yellow("!"),
                m.name
            );
            crate::claudetrust::before_launch(&m.kind, true, &p.root);
            let seen = agent_exits(&h.read(pane, 30).unwrap_or_default());
            let alt = candi_name(&h, &ws, &p.name(), &m.name);
            match restart_in_pane(&h, pane, hname, &alt, &m.kind, &l.args, &l.scrub) {
                Ok(()) => st = settle(&h, pane, &m.name, wait, true, seen, false),
                Err(e) => eprintln!("  {} {}: restart failed: {e}", yellow("!"), m.name),
            }
            if st == "exited" {
                eprintln!(
                    "  {} {} quit again at startup: attach (`jonggrang attach`), look at its \
                     pane and run `jonggrang agent restart {}` once it is sorted out",
                    yellow("!"),
                    m.name,
                    m.name
                );
            }
        }
        let mut kicked = false;
        let mut pending = false;
        if st == "idle" {
            // candi may have dropped the name on the way: put it back.
            let _ = h.rename_agent(pane, hname);
        }
        if !a.no_kickoff {
            let info = p.ledger.get_agent(&m.id)?;
            if st == "idle" {
                match crate::engine::deliver_kickoff(p, &h, &info, KICKOFF_WAIT) {
                    Kickoff::Sent => kicked = true,
                    Kickoff::NotPending => {}
                    Kickoff::Failed(e) => {
                        pending = true;
                        eprintln!(
                            "  {} {}: kickoff not sent yet ({e}); the board will deliver it \
                             when the agent is ready",
                            yellow("!"),
                            m.name
                        );
                    }
                }
            } else {
                pending = true;
            }
        }
        if st != "idle" {
            eprintln!(
                "  {} {} is {st} after {}s: check its pane{}",
                yellow("!"),
                m.name,
                a.settle_secs,
                if pending {
                    "; the board will send the kickoff when it is ready"
                } else {
                    ""
                }
            );
        }
        // Leaves "starting": from here on the board may deliver/nudge (and
        // sends a pending kickoff first).
        let _ = p
            .ledger
            .heartbeat(&m.id, Some(if kicked { "working" } else { &st }), None);
        if !json {
            println!(
                "{} {}  {}{}",
                if kicked { green("✔") } else { yellow("!") },
                bold(&pad(&m.name, 9)),
                agent_status(&st),
                if kicked {
                    dim("  kickoff sent")
                } else if pending {
                    dim("  kickoff pending (board delivers it)")
                } else {
                    String::new()
                }
            );
        }
        ready.push(
            json!({"name": m.name, "kind": m.kind, "role": m.role.as_str(),
            "pane_id": pane, "candi_name": hname, "status": st, "kickoff": kicked,
            "kickoff_pending": pending, "resumed": resumes.contains_key(&m.id)}),
        );
    }

    // runtime.json records the session, so a bare `attach` from the
    // project finds it.
    let attach = "jonggrang attach".to_string();
    if json {
        print_json(&json!({"workspace": ws, "label": label, "session": session,
            "attach": attach, "board_pane": board, "files_pane": files_pane,
            "agents": ready}));
    } else {
        println!("\n{} workspace {} ({})", green("✔"), bold(&ws), dim(&label));
        println!("  attach:  {}", cyan(&attach));
        println!(
            "  board:   pane {} ({})",
            bold(&board),
            dim("jonggrang board")
        );
        if let Some(fp) = &files_pane {
            println!(
                "  files:   tab {} pane {} ({})",
                bold(crate::files::FILES_TAB),
                bold(fp),
                dim("jonggrang files")
            );
        }
    }
    Ok(0)
}

/// Which agents of `team` `up` resumes, by id, with their resume args
/// (agentcmd::resume::decide). The others start fresh: their recorded
/// session is forgotten; one that had a session but starts fresh while it
/// holds a task gets a `▶ resume` prompt (a too-full one also a handoff
/// note, see `restart_fresh_if_full`). `fresh`: `up --fresh`.
fn plan_resumes(
    p: &Project,
    team: &[Member],
    launches: &[AgentLaunch],
    spec: &crate::team::Team,
    fresh: bool,
    json: bool,
) -> HashMap<String, Vec<String>> {
    use crate::agentcmd::resume::{decide, running_as_root, session_in_use, Ask, Plan};
    let mut out = HashMap::new();
    let mut taken = std::collections::HashSet::new();
    let as_root = running_as_root();
    for (m, l) in team.iter().zip(launches) {
        let info = p.ledger.get_agent(&m.id).ok();
        let session = p.ledger.agent_session(&m.id).ok().flatten();
        let too_full = info
            .as_ref()
            .and_then(|i| crate::agentcmd::too_full(i, spec.restart_fresh_above));
        let plan = decide(&Ask {
            kind: &m.kind,
            base: &l.args,
            session: session.as_ref(),
            root: &p.root,
            fresh: fresh || !spec.resume_agents,
            as_root,
            too_full,
            taken: &taken,
            in_use: &session_in_use,
        });
        match plan {
            Plan::Resume { args, key } => {
                taken.insert(key);
                if !json {
                    eprintln!("{} {} resumes its own conversation", dim("·"), m.name);
                }
                out.insert(m.id.clone(), args);
            }
            Plan::Fresh(why) => {
                let _ = p.ledger.forget_agent_session(&m.id);
                let Some(why) = why else { continue };
                if !json {
                    eprintln!("{} {} starts fresh: {why}", dim("·"), m.name);
                }
                let _ = p.ledger.emit(
                    "agent.resume_skipped",
                    None,
                    Some(&m.id),
                    json!({"name": m.name, "harness": m.kind, "why": why}),
                );
                if too_full.is_some() {
                    if let Some(i) = &info {
                        crate::agentcmd::restart_fresh_if_full(p, i);
                    }
                }
                if let Ok(Some(t)) = p.ledger.current_task(&m.id) {
                    let _ = p.inbox.send(
                        JONGGRANG,
                        &m.id,
                        &format!(
                            "▶ resume {}: you were restarted with a fresh context. Task {} and \
                             its leases are still yours: call task_current, then continue it.",
                            m.name, t.id
                        ),
                    );
                }
            }
        }
    }
    out
}

/// Open the `files` tab (the file viewer at the project root) without
/// focusing it. A failure is a warning: the team still starts.
fn files_tab(
    h: &Candi,
    ws: &str,
    p: &Project,
    json: bool,
    view: crate::files::View,
) -> Option<String> {
    let exe = crate::files::self_exe();
    let what = match view {
        crate::files::View::Git => "git",
        crate::files::View::Changes => "changes",
        _ => "files",
    };
    match crate::files::open_view_tab(h, ws, &p.root, &exe, None, view, &p.root, false) {
        Ok(crate::files::Opened::Created { pane, .. }) => {
            if !json {
                println!(
                    "{} {} viewer in tab {what}  {}",
                    cyan("▶"),
                    bold(&pad(what, 9)),
                    dim(&format!("jonggrang {what}"))
                );
            }
            Some(pane)
        }
        Ok(crate::files::Opened::Focused(_)) => None,
        Err(e) => {
            eprintln!("  {} {what} tab: {e:#}", yellow("!"));
            None
        }
    }
}

/// The board pane: same project and candi socket, no agent identity.
pub(crate) fn board_spec(p: &Project, session: Option<&str>, socket: &std::path::Path) -> PaneSpec {
    let mut env = BTreeMap::new();
    env.insert("JG_ROOT".into(), p.root.display().to_string());
    env.insert("CANDI_SOCKET_PATH".into(), socket.display().to_string());
    if let Some(s) = session {
        env.insert("CANDI_SESSION".into(), s.into());
    }
    PaneSpec {
        cwd: p.root.clone(),
        env,
    }
}

pub fn watch(p: &Project, interval: u64, json: bool) -> anyhow::Result<i32> {
    let interval = Duration::from_secs(interval.max(1));
    let mut engine = Engine::new(json);
    crate::restale::note_reexec(p, &mut engine);
    let mut me = crate::restale::SelfWatch::new();
    loop {
        // Between rounds, nothing in flight: re-exec on a new build (same
        // argv, cwd, env) unless `auto_restart_stale: false`.
        if me.check(crate::restale::self_enabled(&p.root)) == crate::restale::SelfStep::Reexec {
            let _ = p
                .ledger
                .emit("board.reexec_start", None, None, json!({"exe": me.path()}));
            let e = crate::restale::reexec(me.path());
            me.exec_failed(&e);
            engine.note(format!(
                "watch restart on the new jonggrang build failed: {e}"
            ));
        }
        // A failed round must not stop the orchestrator (see tui::survive).
        let (round, snap) = match engine.tick(p).and_then(|r| Ok((r, board::snapshot(p, 8)?))) {
            Ok(v) => v,
            Err(e) => {
                engine.note(format!("watch round failed (retrying): {e:#}"));
                std::thread::sleep(interval);
                continue;
            }
        };
        if !json {
            let mut frame = board::render(p, &snap, Some(&round.live));
            if !engine.log.is_empty() {
                frame.push_str(&format!(" {}\n", bold("WATCH")));
                for (at, l) in engine.log.iter().rev().take(6).rev() {
                    frame.push_str(&format!("   {} {l}\n", dim(&clock(*at))));
                }
            }
            let mut candi_note = if round.candi {
                String::new()
            } else {
                format!("  {}", yellow("candi not reachable: board only"))
            };
            if let Some(n) = &me.notice {
                // No keys in watch: restart it by hand instead of `R`.
                let n = n.replace("press R to restart the board", "restart `jonggrang watch`");
                candi_note.push_str(&format!("\n  {}", yellow(&n)));
            }
            let mut o = std::io::stdout();
            let _ = writeln!(
                o,
                "\x1b[H\x1b[2J{frame}{}{candi_note}",
                dim("  watching · Ctrl-C to stop")
            );
            let _ = o.flush();
        }
        if board::all_done(&snap.tasks) {
            // The board writes it too; whichever comes first wins.
            let agents = p.ledger.list_agents().unwrap_or_default();
            let file = crate::automate::summary_if_enabled(p, &agents, crate::style::now())
                .unwrap_or_else(|e| {
                    eprintln!("session summary: {e:#}");
                    None
                });
            summary(p, &snap, json);
            if let (Some(f), false) = (file, json) {
                println!("   {}", dim(&format!("summary: {}", f.display())));
            }
            return Ok(0);
        }
        std::thread::sleep(interval);
    }
}

fn summary(p: &Project, s: &board::Snapshot, json: bool) {
    if json {
        let tasks: Vec<_> = s
            .tasks
            .iter()
            .map(
                |t| json!({"id": t.id, "title": t.title, "assignee": t.assignee, "commit": t.note}),
            )
            .collect();
        println!(
            "{}",
            json!({"done": true, "project": p.name(), "tasks": tasks})
        );
        return;
    }
    println!(
        "\n {} all {} task(s) done in {}",
        green("✔"),
        s.tasks.len(),
        bold(&p.name())
    );
    for t in &s.tasks {
        println!(
            "   {} {}  {}  {}  {}",
            green("✔"),
            bold(&t.id),
            pad(&trunc(&t.title, 36), 36),
            magenta(t.assignee.as_deref().unwrap_or("—")),
            dim(&t
                .note
                .as_deref()
                .map(|c| format!("commit {c}"))
                .unwrap_or_default())
        );
    }
}

/// HH:MM:SS in local time (UTC if the local zone can't be read).
pub fn clock(at: i64) -> String {
    let t: libc::time_t = at as libc::time_t;
    // SAFETY: localtime_r only writes into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // Tests (board snapshots) stay zone-independent.
    if cfg!(test) || unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        let s = at.rem_euclid(86_400);
        return format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    }
    format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// `jonggrang down`: stop this project's team and nothing else.
#[derive(Args, Debug, Default)]
pub struct DownArgs {
    /// Do not ask, even when a task is claimed or an agent is working.
    /// Needed off a terminal in that case.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

/// What `down` does in a session that has `workspaces` (before closing):
/// the workspaces to close (only the team's own, when it is there) and
/// whether to stop the server after. The server stops only for a session
/// other than the shared `default` that the team's space leaves empty.
#[derive(Debug, PartialEq, Eq)]
pub struct DownPlan {
    pub close: Vec<String>,
    pub stop_server: bool,
}

pub fn down_plan(session: &str, workspace: &str, workspaces: &[String]) -> DownPlan {
    let present = workspaces.iter().any(|w| w == workspace);
    DownPlan {
        close: if present {
            vec![workspace.to_string()]
        } else {
            vec![]
        },
        stop_server: present
            && session != crate::runtime::SHARED_SESSION
            && workspaces.iter().all(|w| w == workspace),
    }
}

/// What keeps the team busy: claimed or running tasks and working agents,
/// as one line (`None`: idle).
fn busy(p: &Project) -> Option<String> {
    let tasks = p
        .ledger
        .list_tasks(None)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| {
            matches!(
                t.status,
                TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting
            )
        })
        .count();
    let agents = p
        .ledger
        .list_agents()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.status == "working")
        .count();
    (tasks + agents > 0).then(|| format!("{tasks} task(s) in progress, {agents} agent(s) working"))
}

/// `jonggrang down`: close this project's team space (its agents, board
/// and viewers go with it) in the session `up` recorded, mark its agents
/// gone and forget the space in runtime.json (the session name stays, so
/// the next `up` comes back to it). Other spaces of the session are never
/// touched; the server is stopped only when the session is not the shared
/// `default` and nothing else is left in it.
pub fn down(p: &Project, a: DownArgs, json: bool) -> anyhow::Result<i32> {
    use std::io::IsTerminal;
    let root = &p.root;
    let session = crate::runtime::recorded_session(root)
        .flatten()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::runtime::SHARED_SESSION.to_string());
    let Some(workspace) = crate::runtime::recorded_workspace(root) else {
        if json {
            print_json(&json!({"down": false, "reason": "no team recorded"}));
        } else {
            println!("no team recorded for this project: nothing to stop");
        }
        return Ok(0);
    };
    if let (Some(why), false) = (busy(p), a.yes) {
        let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        if !tty || json {
            bail!("the team is busy ({why}); pass --yes to stop it anyway");
        }
        eprint!("The team is busy ({why}). Stop it? [y/N] ");
        std::io::stderr().flush()?;
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        if !matches!(line.trim(), "y" | "Y" | "yes") {
            println!("down: nothing stopped");
            return Ok(0);
        }
    }
    let h = Candi::for_session(&session).ok();
    let workspaces: Vec<String> = h
        .as_ref()
        .and_then(|h| h.call("workspace.list", json!({})).ok())
        .and_then(|v| {
            v.get("workspaces")
                .or_else(|| v.pointer("/result/workspaces"))
                .and_then(|w| w.as_array())
                .cloned()
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|w| w.get("workspace_id").and_then(|i| i.as_str()))
        .map(str::to_string)
        .collect();
    let plan = down_plan(&session, &workspace, &workspaces);
    // The ledger and runtime.json first: closing the space may end this
    // process when it runs in one of its panes.
    let mut gone = 0;
    for ag in p.ledger.list_agents()? {
        if ag.status == "gone" {
            continue;
        }
        gone += 1;
        p.ledger.register_agent(AgentInfo {
            pane_id: None,
            status: "gone".into(),
            ..ag
        })?;
    }
    // The next `up` decides the permission mode again.
    p.ledger.clear_team_ask()?;
    let _ = p.ledger.emit(
        "team.down",
        None,
        None,
        json!({ "session": session, "workspace": workspace }),
    );
    forget_workspace(root)?;
    if json {
        print_json(
            &json!({"down": true, "session": session, "workspace": workspace,
            "closed": !plan.close.is_empty(), "server_stopped": plan.stop_server,
            "agents_gone": gone}),
        );
    } else {
        let what = if plan.close.is_empty() {
            "was not running in"
        } else {
            "closed in"
        };
        println!(
            "{} team stopped: space {} {what} session {}{}",
            green("✔"),
            bold(&workspace),
            bold(&session),
            if plan.stop_server {
                " (nothing else ran there: session stopped)"
            } else {
                ""
            }
        );
    }
    std::io::stdout().flush()?;
    if let Some(h) = &h {
        for w in &plan.close {
            let _ = h.call(
                "workspace.close",
                json!({ "workspace_id": w, "close_group": false }),
            );
        }
        if plan.stop_server {
            let _ = h.call("server.stop", json!({}));
        }
    }
    Ok(0)
}

/// Drop `workspace` (and the board pane) from runtime.json, keeping the
/// session: the next `up` starts a fresh team in the same session.
fn forget_workspace(root: &std::path::Path) -> anyhow::Result<()> {
    let f = crate::link::runtime_file(root);
    let Ok(text) = std::fs::read_to_string(&f) else {
        return Ok(());
    };
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap_or(json!({}));
    if let Some(o) = v.as_object_mut() {
        o.remove("workspace");
        o.remove("board_pane");
    }
    std::fs::write(&f, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

#[cfg(test)]
#[path = "orchestrate/ask_tests.rs"]
mod ask_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// `down` in the shared session closes only its own space and never
    /// stops the server; a per-project session left empty is stopped.
    #[test]
    fn down_closes_only_its_space_in_a_shared_session() {
        let ws = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let p = down_plan("default", "w1", &ws(&["w1", "w2", "w3"]));
        assert_eq!(p.close, ["w1"]);
        assert!(!p.stop_server);
        // Alone in `default`: still not stopped (the user's own session).
        let p = down_plan("default", "w1", &ws(&["w1"]));
        assert_eq!((p.close.len(), p.stop_server), (1, false));
        // A per-project session: stopped once it is empty, not before.
        assert!(down_plan("app", "w1", &ws(&["w1"])).stop_server);
        assert!(!down_plan("app", "w1", &ws(&["w1", "w2"])).stop_server);
        // The space is gone already: nothing to close, nothing stopped.
        let p = down_plan("app", "w9", &ws(&["w1"]));
        assert!(p.close.is_empty() && !p.stop_server);
        assert!(!down_plan("app", "w1", &[]).stop_server);
    }

    #[test]
    fn down_forgets_the_workspace_but_keeps_the_session() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".jonggrang")).unwrap();
        let f = crate::link::runtime_file(d.path());
        std::fs::write(
            &f,
            r#"{"session":"default","workspace":"w1","board_pane":"w1:p2","socket":"/s"}"#,
        )
        .unwrap();
        forget_workspace(d.path()).unwrap();
        assert_eq!(
            crate::runtime::recorded_session(d.path()),
            Some(Some("default".into()))
        );
        assert_eq!(crate::runtime::recorded_workspace(d.path()), None);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        assert!(v.get("board_pane").is_none() && v["socket"] == "/s");
    }

    #[test]
    fn a_team_of_shells_is_dead_and_any_live_pane_keeps_it() {
        let shell = |n: &str| TeamPane::Running(Some(vec![n.to_string()]));
        // A stopped session restored: the board and agent panes are shells.
        assert!(all_dead(&[shell("bash"), shell("-zsh"), shell("/bin/sh")]));
        // A pane closed since counts as dead too.
        assert!(all_dead(&[TeamPane::Gone, shell("fish")]));
        // One agent or the board still running: alive.
        assert!(!all_dead(&[shell("bash"), shell("claude")]));
        assert!(!all_dead(&[shell("jonggrang"), shell("bash")]));
        assert!(!all_dead(&[TeamPane::Running(Some(vec![
            "bash".into(),
            "node".into()
        ]))]));
        // Unknown process lists and no panes on record never count as dead.
        assert!(!all_dead(&[TeamPane::Running(None), shell("bash")]));
        assert!(!all_dead(&[]));
    }

    /// A fake candi whose `agent.get` answers `known` targets (target →
    /// workspace) and refuses everything else.
    fn names_candi(
        dir: &std::path::Path,
        known: &'static [(&'static str, &'static str)],
    ) -> crate::fakecandi::FakeCandi {
        crate::fakecandi::FakeCandi::start(dir, move |method, params| match method {
            "agent.get" => match known.iter().find(|(t, _)| params["target"] == *t) {
                Some((_, ws)) => Ok(json!({"type": "agent_info", "agent": {"workspace_id": ws}})),
                None => Err(("agent_not_found", "no".into())),
            },
            _ => Ok(json!({"type": "ok"})),
        })
    }

    /// Two teams in one session each keep a plain `worker-1`; the project
    /// prefix is only for a name taken in our own workspace, or an older
    /// candi that keeps names unique per session.
    #[test]
    fn candi_names_are_per_workspace() {
        let name = |known: &'static [(&'static str, &'static str)]| {
            let dir = tempfile::tempdir().unwrap();
            let c = names_candi(dir.path(), known);
            let h = Candi::with_socket(&c.socket);
            candi_name(&h, "w1", "jonggrang2", "worker-1")
        };
        assert_eq!(name(&[]), "worker-1");
        // Team B's worker-1 in w2, on a candi that scopes names per workspace.
        assert_eq!(
            name(&[("worker-1", "w2"), ("w2/worker-1", "w2")]),
            "worker-1"
        );
        // The same on an older candi (no `<ws>/<name>` targets).
        assert_eq!(name(&[("worker-1", "w2")]), "jonggrang2-worker-1");
        // Taken in our own workspace (a stale pane): prefixed.
        assert_eq!(
            name(&[("worker-1", "w1"), ("w1/worker-1", "w1")]),
            "jonggrang2-worker-1"
        );
    }

    #[test]
    fn team_names_and_args() {
        let t = plan_team("claude", &["claude".into(), "pi".into()]).unwrap();
        let names: Vec<_> = t.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["lead", "worker-1", "worker-2"]);
        assert_eq!(t[0].role, Role::Lead);
        assert!(plan_team("none", &[]).is_err());
        assert!(plan_team("nosuch", &[]).is_err());
        let t = plan_team("claude:opus@max", &["pi:openai/gpt-5.5@high".into()]).unwrap();
        assert_eq!(
            (t[0].kind.as_str(), t[0].model.label()),
            ("claude", "opus@max".to_string())
        );
        assert_eq!(t[1].model.label(), "openai/gpt-5.5@high");
        let e = plan_team("claude", &["pi@nope".into()])
            .err()
            .expect("a bad SPEC is refused")
            .to_string();
        assert!(e.starts_with("--workers \"pi@nope\""), "{e}");
        let sp = skill_system_prompt(&jg_hook::skill_command());
        let root = std::path::Path::new("/nonexistent/jg-proj");
        assert_eq!(
            agent_args("claude", false, root),
            [
                "--permission-mode",
                "default",
                "--allowedTools",
                "mcp__jonggrang",
                "Edit(//nonexistent/jg-proj/**)",
                "--append-system-prompt",
                sp.as_str()
            ]
        );
        assert_eq!(
            agent_args("claude", true, root),
            [
                "--dangerously-skip-permissions",
                "--append-system-prompt",
                &sp
            ]
        );
        assert_eq!(
            agent_args("pi", false, root),
            ["--approve", "--append-system-prompt", &sp]
        );
        // Codex: the per-run trust override for the root only when trust
        // is granted; --ask leaves the dialog to the human.
        let trusted = format!(
            "projects={{\"{}\"={{trust_level=\"trusted\"}}}}",
            root.display()
        );
        let yolo = agent_args("codex", true, root);
        assert!(
            yolo.windows(2).any(|w| w == ["-c", trusted.as_str()]),
            "{yolo:?}"
        );
        let ask = agent_args("codex", false, root);
        assert!(
            !ask.iter().any(|a| a == "-c" || a.starts_with("projects=")),
            "{ask:?}"
        );
        // Claude and Pi pass no trust args.
        assert!(!agent_args("claude", true, root).contains(&"-c".to_string()));
        assert!(!agent_args("pi", true, root).contains(&"-c".to_string()));
        // One line, nothing candi refuses, no quote characters.
        assert!(!sp.chars().any(char::is_control) && !sp.contains(['\'', '"']));
        assert!(skill_system_prompt("jonggrang skill").contains("run `jonggrang skill`"));
    }

    /// Every spawn's args: permissions, trust, the harness's launch args
    /// (hooks + tools), then the skill prompt; env for the pane.
    #[test]
    fn secret_env_names_and_scrub() {
        for n in [
            "GITHUB_TOKEN",
            "GH_HOST",
            "AWS_REGION",
            "MY_SECRET",
            "db_password",
            "npm_token",
            "SSH_PRIVATE_KEY",
            "STRIPE_API_KEY",
            "SIGNING_KEY",
            "SENTRY_DSN",
            "GITLAB_PAT",
            "DATABASE_URL",
            "GOOGLE_APPLICATION_CREDENTIALS",
        ] {
            assert!(is_secret_env_name(n), "{n}");
        }
        for n in [
            "HOME",
            "PATH",
            "EDITOR",
            "KEYMAP",
            "SSH_AUTH_SOCK",
            "JG_ROOT",
            "LANG",
        ] {
            assert!(!is_secret_env_name(n), "{n}");
        }
        assert!(env_glob("AWS_*", "AWS_REGION"));
        assert!(env_glob("*_URL", "DATABASE_URL"));
        assert!(env_glob("A*B*C", "AxxBxC"));
        assert!(!env_glob("A*B*C", "AxxC"));
        assert!(!env_glob("AWS_*", "MY_AWS_KEY"));
        assert!(env_glob("X", "X") && !env_glob("X", "XY"));

        let s = |a: &[&str]| -> Vec<String> { a.iter().map(|x| x.to_string()).collect() };
        // Every secret pattern is removed; the harness keys, passthrough and
        // the launch's own variables are kept (sorted, deduplicated).
        let c = scrub_env("claude", &[], &s(&["OPENCODE_CONFIG_DIR"]));
        assert_eq!(c.remove, s(SECRET_PATTERNS));
        assert_eq!(
            c.keep,
            s(&[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
                "OPENCODE_CONFIG_DIR",
            ])
        );
        let x = scrub_env("codex", &s(&["AWS_*", "OPENAI_API_KEY", "bad name"]), &[]);
        assert!(x.keep.contains(&"AWS_*".to_string()));
        assert!(!x.keep.contains(&"ANTHROPIC_API_KEY".to_string()));
        assert!(!x.keep.iter().any(|k| k.contains(' ')), "{:?}", x.keep);
        assert_eq!(x.keep.iter().filter(|k| *k == "OPENAI_API_KEY").count(), 1);
        // Pi and opencode keep the provider keys.
        for k in ["pi", "opencode"] {
            let b = scrub_env(k, &[], &[]);
            assert!(b.keep.contains(&"OPENAI_API_KEY".to_string()), "{k}");
            assert!(b.keep.contains(&"ANTHROPIC_API_KEY".to_string()), "{k}");
        }
        // candi accepts every pattern (its charset, never a bare `*`).
        for p in SECRET_PATTERNS {
            assert!(p.chars().any(|c| c != '*'));
            assert!(p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*'));
        }
    }

    /// Model and effort args follow the hook args and come before the
    /// skill prompt; an effort the harness cannot express fails the launch.
    #[test]
    fn agent_launch_adds_model_and_effort() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let h = tempfile::tempdir().unwrap();
        let home = h.path().to_path_buf();
        let bin = std::path::Path::new("/opt/jg/jonggrang");
        let m = jg_core::AgentModel {
            model: Some("opus".into()),
            effort: Some("high".into()),
            profile: Some("deep".into()),
            focus: None,
        };
        let c = agent_launch_with("claude", &m, true, true, root, bin, &home).unwrap();
        let at = c.args.iter().position(|a| a == "--model").expect("model");
        assert_eq!(c.args[at..at + 4], ["--model", "opus", "--effort", "high"]);
        let sp = c
            .args
            .iter()
            .position(|a| a == "--append-system-prompt")
            .unwrap();
        assert!(at < sp);
        let pi = jg_core::AgentModel {
            model: Some("openai/gpt-5.5".into()),
            effort: Some("off".into()),
            profile: None,
            focus: None,
        };
        let p = agent_launch_with("pi", &pi, true, true, root, bin, &home).unwrap();
        assert!(
            p.args.windows(2).any(|w| w == ["--thinking", "off"]),
            "{:?}",
            p.args
        );
        let e = agent_launch_with("claude", &pi, true, true, root, bin, &home).unwrap_err();
        assert!(
            format!("{e:#}").contains("claude cannot set effort off"),
            "{e:#}"
        );
        let o = agent_launch_with(
            "opencode",
            &jg_core::AgentModel {
                model: Some("openai/gpt-5.5".into()),
                effort: Some("high".into()),
                profile: None,
                focus: None,
            },
            true,
            true,
            root,
            bin,
            &home,
        )
        .unwrap();
        assert!(
            o.env.iter().any(|(k, _)| k == "OPENCODE_CONFIG"),
            "{:?}",
            o.env
        );
        assert!(
            o.env.iter().any(|(k, _)| k == "OPENCODE_CONFIG_DIR"),
            "{:?}",
            o.env
        );
    }

    /// A reviewer of any harness is told the review tools by its own names.
    #[test]
    fn reviewer_kickoff_names_review_tools_per_harness() {
        for k in jg_hook::harness::KINDS {
            let m = Member {
                id: "a3".into(),
                name: "checker".into(),
                role: Role::Reviewer,
                kind: k.to_string(),
                tab: "team".into(),
                model: Default::default(),
            };
            let t = kickoff_text(&m);
            assert!(t.contains(&format!("a {k} reviewer")), "{t}");
            assert!(!t.contains("Loop: call task_next"), "{t}");
            let tools = jg_hook::harness::tools_of(k);
            assert!(t.contains(&tools.hint_name("review_next")), "{k}: {t}");
            let prefix = tools.prefix();
            assert!(t.contains(&format!("{prefix}review_approve")), "{k}: {t}");
        }
    }

    #[test]
    fn local_mcp_entries_only_for_the_registered_session() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let token = "1f".repeat(32);
        crate::localmcp::forward::register(
            &base,
            "proj",
            &["gh".into(), "docs".into()],
            Default::default(),
            &token,
        )
        .unwrap();
        let bin = std::path::Path::new("/opt/jg/jonggrang");
        let launch_with_vars = |kind: &str, session: &str| {
            let mut args = vec![
                "--mcp-config".to_string(),
                "/h/mcp.json".into(),
                "--append-system-prompt".into(),
                "x".into(),
            ];
            let mut vars = Vec::new();
            if let Some(st) = crate::localmcp::forward::load(&base, session) {
                add_local_mcp(kind, &mut args, &mut vars, &st.names, session, bin);
            }
            (args, vars)
        };
        let launch = |kind: &str, session: &str| launch_with_vars(kind, session).0;
        // opencode: the pane's OPENCODE_CONFIG_CONTENT, args untouched.
        let (o, vars) = launch_with_vars("opencode", "proj");
        assert_eq!(o.len(), 4);
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].0, "OPENCODE_CONFIG_CONTENT");
        let cfg: serde_json::Value = serde_json::from_str(&vars[0].1).unwrap();
        assert_eq!(
            cfg["mcp"]["servers"]["local-docs"]["command"],
            json!([
                "/opt/jg/jonggrang",
                "mcp-proxy",
                "docs",
                "--session",
                "proj"
            ])
        );
        assert!(cfg["mcp"]["servers"]["local-gh"].is_object());
        assert!(launch_with_vars("opencode", "other").1.is_empty());
        // pi: the pane's JG_PI_LOCAL_MCP (its extension registers them).
        let (p, vars) = launch_with_vars("pi", "proj");
        assert_eq!(p.len(), 4, "args untouched");
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].0, "JG_PI_LOCAL_MCP");
        let cfg: serde_json::Value = serde_json::from_str(&vars[0].1).unwrap();
        assert_eq!(
            cfg["local-gh"],
            json!({"command": "/opt/jg/jonggrang",
                   "args": ["mcp-proxy", "gh", "--session", "proj"]})
        );
        assert!(cfg["local-docs"].is_object());
        assert!(!vars[0].1.contains(&token), "never the token");
        assert!(launch_with_vars("pi", "other").1.is_empty());
        let c = launch("claude", "proj");
        assert_eq!(c[0..2], ["--mcp-config", "/h/mcp.json"]);
        let cfg: serde_json::Value = serde_json::from_str(&c[2]).unwrap();
        assert_eq!(
            cfg["mcpServers"]["local-gh"],
            json!({"type": "stdio", "command": "/opt/jg/jonggrang",
                   "args": ["mcp-proxy", "gh", "--session", "proj"]})
        );
        assert!(cfg["mcpServers"]["local-docs"].is_object());
        assert_eq!(c[3], "--append-system-prompt");
        assert!(!c.join(" ").contains(&token), "never the token");
        // Another session gets nothing.
        assert_eq!(launch("claude", "other").len(), 4);
        let x = launch("codex", "proj");
        assert_eq!(x[0], "-c");
        assert_eq!(
            x[1],
            r#"mcp_servers.local-docs={command="/opt/jg/jonggrang",args=["mcp-proxy","docs","--session","proj"]}"#
        );
        // antigravity: nothing at launch; its project file gets them.
        let (a, vars) = launch_with_vars("antigravity", "proj");
        assert_eq!(a.len(), 4);
        assert!(vars.is_empty());
        let root = d.path().join("p");
        let st = crate::localmcp::forward::load(&base, "proj").unwrap();
        let m = jg_hook::harness::LocalMcp {
            names: &st.names,
            session: "proj",
            bin,
        };
        jg_hook::harness::sync_project_local_mcp("antigravity", &root, Some(&m)).unwrap();
        let cfg: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root.join(".agents/mcp_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            cfg["mcpServers"]["local-gh"],
            json!({"command": "/opt/jg/jonggrang",
                   "args": ["mcp-proxy", "gh", "--session", "proj"]})
        );
        assert!(cfg["mcpServers"]["local-docs"].is_object());
    }

    /// `up --ask`: Claude runs in `default` permission mode (never
    /// `acceptEdits`, which auto-approves `mkdir`/`rm -rf`), then one
    /// `--allowedTools` flag with jonggrang's own MCP server (unless
    /// `ask.allow_jonggrang_tools: false`) and an Edit rule for the project
    /// root only, followed by a flag so the variadic option takes only
    /// those; never a Bash rule. Full automation never needs it; harnesses
    /// without a switch get nothing.
    #[test]
    fn ask_mode_harness_preallows_jonggrang_tools() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let real = std::fs::canonicalize(root).unwrap();
        let edit = format!("Edit(/{}/**)", real.display());
        let h = tempfile::tempdir().unwrap();
        let home = h.path().to_path_buf();
        let bin = std::path::Path::new("/opt/jg/jonggrang");
        let m = jg_core::AgentModel::default();

        let ask = agent_launch_with("claude", &m, false, true, root, bin, &home).unwrap();
        assert_eq!(
            ask.args[..6],
            [
                "--permission-mode",
                "default",
                "--allowedTools",
                "mcp__jonggrang",
                edit.as_str(),
                "--settings"
            ],
            "{:?}",
            ask.args
        );
        // Never a wildcard over other servers or built-in tools, never Bash,
        // never acceptEdits / bypass.
        assert_eq!(ask.args.iter().filter(|a| a.contains("mcp__")).count(), 1);
        for bad in [
            "acceptEdits",
            "bypassPermissions",
            "--dangerously-skip-permissions",
        ] {
            assert!(!ask.args.iter().any(|a| a == bad), "{bad}: {:?}", ask.args);
        }
        assert!(
            !ask.args.iter().any(|a| a.starts_with("Bash")),
            "{:?}",
            ask.args
        );

        let off = agent_launch_with("claude", &m, false, false, root, bin, &home).unwrap();
        assert_eq!(
            off.args[..5],
            [
                "--permission-mode",
                "default",
                "--allowedTools",
                edit.as_str(),
                "--settings"
            ],
            "{:?}",
            off.args
        );
        assert!(
            !off.args.iter().any(|a| a.contains("mcp__")),
            "{:?}",
            off.args
        );

        for allow_jg in [true, false] {
            let yolo = agent_launch_with("claude", &m, true, allow_jg, root, bin, &home).unwrap();
            assert!(
                !yolo.args.iter().any(|a| a == "--allowedTools"),
                "{:?}",
                yolo.args
            );
        }
        for k in ["pi", "codex", "opencode"] {
            for allow_jg in [true, false] {
                let with = agent_launch_with(k, &m, false, allow_jg, root, bin, &home).unwrap();
                let without = agent_launch_with(k, &m, false, false, root, bin, &home).unwrap();
                assert_eq!(with, without, "{k}");
            }
        }
        assert!(jg_hook::harness::ask_allow_args("nosuch", root, true).is_empty());
    }

    #[test]
    fn agent_launch_adds_hooks_and_tools() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let h = tempfile::tempdir().unwrap();
        let home = h.path().to_path_buf();
        let bin = std::path::Path::new("/opt/jg/jonggrang");
        // Shared files: jonggrang's config dir, per harness and binary.
        let dir = |k: &str| jg_hook::harness::global_dir(&home, k, bin);
        let sp = skill_system_prompt(&jg_hook::skill_command());

        let c =
            agent_launch_with("claude", &Default::default(), true, true, root, bin, &home).unwrap();
        assert_eq!(
            c.args,
            [
                "--dangerously-skip-permissions".to_string(),
                "--settings".into(),
                dir("claude").join("settings.json").display().to_string(),
                "--mcp-config".into(),
                dir("claude").join("mcp.json").display().to_string(),
                "--append-system-prompt".into(),
                sp.clone(),
            ]
        );
        assert!(c.env.is_empty());

        let p =
            agent_launch_with("pi", &Default::default(), false, true, root, bin, &home).unwrap();
        assert_eq!(
            p.args,
            [
                "--approve".to_string(),
                "--extension".into(),
                dir("pi").join("jonggrang.ts").display().to_string(),
                "--append-system-prompt".into(),
                sp,
            ]
        );

        let x =
            agent_launch_with("codex", &Default::default(), true, true, root, bin, &home).unwrap();
        let at = |pfx: &str| x.args.iter().position(|a| a.starts_with(pfx)).unwrap();
        assert!(
            at("projects=") < at("mcp_servers.jonggrang="),
            "{:?}",
            x.args
        );
        assert!(
            x.args.iter().any(|a| a.starts_with("hooks={")),
            "{:?}",
            x.args
        );

        let o = agent_launch_with(
            "opencode",
            &Default::default(),
            true,
            true,
            root,
            bin,
            &home,
        )
        .unwrap();
        assert!(o.args.is_empty(), "{:?}", o.args);
        assert_eq!(
            o.env,
            [(
                "OPENCODE_CONFIG_DIR".to_string(),
                dir("opencode").display().to_string()
            )]
        );
        assert!(
            agent_launch_with("nosuch", &Default::default(), true, true, root, bin, &home).is_err()
        );
    }

    /// What `up` prepares before any pane exists (init for a fresh project,
    /// then every member's launch): nothing lands outside `.jonggrang/` but
    /// init's own `.gitignore` and team file, and antigravity's `.agents/`
    /// entries (the only place it loads hooks and MCP from).
    #[test]
    fn up_prepares_nothing_outside_jonggrang_dir() {
        fn walk(base: &std::path::Path, d: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push(p.strip_prefix(base).unwrap().display().to_string());
                }
            }
        }
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let h = tempfile::tempdir().unwrap();
        let home = h.path().to_path_buf();
        crate::setup::auto_init(root).unwrap();
        let bin = std::path::Path::new("/opt/jg/jonggrang");
        for k in jg_hook::harness::KINDS {
            for yolo in [true, false] {
                agent_launch_with(k, &Default::default(), yolo, true, root, bin, &home).unwrap();
            }
        }
        let mut all = Vec::new();
        walk(root, root, &mut all);
        all.sort();
        let outside: Vec<&String> = all
            .iter()
            .filter(|f| !f.starts_with(".jonggrang/"))
            .collect();
        // antigravity loads hooks and MCP only from the workspace: its
        // launch writes our entries into `.agents/`.
        assert_eq!(
            outside,
            [
                ".agents/hooks.json",
                ".agents/mcp_config.json",
                ".gitignore",
                crate::team::TEAM_FILE
            ],
            "only init's own files and antigravity's .agents/ outside .jonggrang/: {all:?}"
        );
        // Shared harness files went to the config dir (codex takes inline
        // flags, antigravity project files).
        for k in jg_hook::harness::KINDS {
            let g = jg_hook::harness::global_dir(&home, k, bin);
            assert!(
                g.is_dir() || *k == "codex" || *k == "antigravity",
                "{k}: {}",
                g.display()
            );
        }
    }

    #[test]
    fn default_layout_is_todays() {
        use jg_runtime::layout::{plan, Board, Preset, Slot::*};
        // The default team's tab (main-top, board right) keeps today's
        // splits: board first, lead on top, workers stacked below.
        let steps: Vec<_> = plan(Preset::MainTop, 3, Board::Right)
            .into_iter()
            .map(|s| (s.target, s.dir, s.new))
            .collect();
        assert_eq!(
            steps,
            [
                (Member(0), "right", Board),
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(2)),
            ]
        );
        assert_eq!(sh_quote("/usr/bin/jonggrang"), "/usr/bin/jonggrang");
        assert_eq!(sh_quote("/a b/it's"), r"'/a b/it'\''s'");
    }

    /// A fake candi that hands out pane ids p2, p3, … and tab ids t2, …,
    /// in candi's real reply shapes (`crate::fakecandi`).
    fn fake_layout_candi(dir: &std::path::Path) -> crate::fakecandi::FakeCandi {
        fake_layout_candi_with(dir, "t1", None)
    }

    /// [`fake_layout_candi`] whose `pane.list` puts p1 in `p1_tab` (p2, p3,
    /// p9 in t1), and whose `fail_into_t1`-th move into t1 (0-based) fails.
    fn fake_layout_candi_with(
        dir: &std::path::Path,
        p1_tab: &'static str,
        fail_into_t1: Option<usize>,
    ) -> crate::fakecandi::FakeCandi {
        use crate::fakecandi as fc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(1);
        let into_t1 = AtomicUsize::new(0);
        fc::FakeCandi::start(dir, move |method, params| {
            let n = next.fetch_add(1, Ordering::SeqCst);
            Ok(match method {
                "workspace.create" => json!({"workspace": {"workspace_id": "w1"},
                                             "root_pane": {"pane_id": "p1"}}),
                "pane.split" => fc::pane_split(&format!("p{}", n + 1), "t1"),
                "tab.list" => {
                    json!({"tabs": [{"tab_id": "t1", "workspace_id": "w1", "label": "1"}]})
                }
                "pane.list" => json!({"panes": [
                    {"pane_id": "p1", "tab_id": p1_tab}, {"pane_id": "p2", "tab_id": "t1"},
                    {"pane_id": "p3", "tab_id": "t1"}, {"pane_id": "p9", "tab_id": "t1"},
                    {"pane_id": "p0", "tab_id": "t1"}]}),
                "tab.create" => fc::tab_create(&format!("t{}", n + 1), &format!("p{}", n + 1)),
                "pane.move" => {
                    let pane = params["pane_id"].as_str().unwrap_or("");
                    let d = &params["destination"];
                    if d["type"] == "new_tab" {
                        let t = format!("t{}", n + 1);
                        fc::pane_move(pane, &t, Some(&t))
                    } else {
                        let t = d["tab_id"].as_str().unwrap_or("");
                        if t == "t1" && Some(into_t1.fetch_add(1, Ordering::SeqCst)) == fail_into_t1
                        {
                            return Err(("pane_move_failed", "split refused".into()));
                        }
                        fc::pane_move(pane, t, None)
                    }
                }
                _ => json!({"type": "ok"}),
            })
        })
    }

    /// `(pane, tab)` of every `pane.move` into an existing tab.
    fn moved_into(c: &crate::fakecandi::FakeCandi) -> Vec<(String, String)> {
        c.calls("pane.move")
            .iter()
            .filter(|m| m["params"]["destination"]["type"] == "tab")
            .map(|m| {
                (
                    m["params"]["pane_id"].as_str().unwrap().to_string(),
                    m["params"]["destination"]["tab_id"]
                        .as_str()
                        .unwrap()
                        .to_string(),
                )
            })
            .collect()
    }

    fn spec_for(m: &Member) -> PaneSpec {
        PaneSpec {
            cwd: "/proj".into(),
            env: BTreeMap::from([("JG_AGENT".to_string(), m.id.clone())]),
        }
    }

    fn one_lead_team() -> (crate::team::Team, Vec<Member>, Vec<PaneSpec>, PaneSpec) {
        let spec = crate::team::Team::parse(
            "tabs:
  - name: core
    layout: columns
    board: right
agents:
  - {name: lead, role: lead, harness: claude, tab: core}
",
        )
        .unwrap();
        let mut team: Vec<Member> = spec.agents.iter().map(Member::from_spec).collect();
        team[0].id = "a1".into();
        let specs: Vec<PaneSpec> = team.iter().map(spec_for).collect();
        let board_spec = PaneSpec {
            cwd: "/proj".into(),
            env: BTreeMap::new(),
        };
        (spec, team, specs, board_spec)
    }

    /// A clone team in its own live workspace: no workspace is created,
    /// every tab (the first included) is a new tab in that workspace.
    #[test]
    fn a_reused_clone_workspace_gets_tabs_not_a_new_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let (spec, team, specs, board_spec) = one_lead_team();
        let (ws, panes, _) = build_agent_tabs(
            &h,
            &spec,
            &team,
            &specs,
            &board_spec,
            "feat",
            Some("w3".into()),
        )
        .unwrap();
        assert_eq!(ws, "w3");
        assert_eq!(panes.len(), 1);
        assert!(c.calls("workspace.create").is_empty());
        let tabs = c.calls("tab.create");
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0]["params"]["workspace_id"], "w3");
        assert_eq!(tabs[0]["params"]["env"]["JG_AGENT"], "a1");
    }

    /// Two clones started in one session: each `up` opens its own workspace,
    /// labelled with its slug, in that one server.
    #[test]
    fn two_clones_get_two_workspaces_in_one_session() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let (spec, team, specs, board_spec) = one_lead_team();
        for label in ["one", "two"] {
            build_agent_tabs(&h, &spec, &team, &specs, &board_spec, label, None).unwrap();
        }
        let labels: Vec<String> = c
            .calls("workspace.create")
            .iter()
            .map(|r| r["params"]["label"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(labels, ["one", "two"]);
        assert!(c.calls("server.stop").is_empty());
    }

    /// `up` builds every agents tab from jonggrang.yaml: the first opens the
    /// workspace (renamed to its tab name), later ones are new tabs whose
    /// first pane already carries its agent's JG_AGENT; panes follow the
    /// tab's preset and the board lands where the file says.
    #[test]
    fn up_builds_tabs_and_panes_from_the_team_file() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let spec = crate::team::Team::parse(
            "tabs:
  - name: core
    layout: main-top
    board: right
  - name: side
    layout: columns
  - name: files
    kind: files
agents:
  - {name: lead, role: lead, harness: claude, tab: core}
  - {name: w2, harness: pi, tab: side}
  - {name: w1, harness: claude, tab: core}
  - {name: w3, harness: claude, tab: side}
",
        )
        .unwrap();
        let mut team: Vec<Member> = spec.agents.iter().map(Member::from_spec).collect();
        for (i, m) in team.iter_mut().enumerate() {
            m.id = format!("a{}", i + 1);
        }
        let specs: Vec<PaneSpec> = team.iter().map(spec_for).collect();
        let board_spec = PaneSpec {
            cwd: "/proj".into(),
            env: BTreeMap::new(),
        };
        let (ws, panes, board) =
            build_agent_tabs(&h, &spec, &team, &specs, &board_spec, "jonggrang:x", None).unwrap();
        assert_eq!(ws, "w1");
        // lead in the workspace root, w2 in the side tab's root.
        let created = c.calls("workspace.create");
        assert_eq!(created[0]["params"]["env"]["JG_AGENT"], "a1");
        let tabs = c.calls("tab.create");
        assert_eq!(tabs.len(), 1, "files is not an agents tab");
        assert_eq!(tabs[0]["params"]["label"], "side");
        assert_eq!(tabs[0]["params"]["env"]["JG_AGENT"], "a2");
        assert_eq!(c.calls("tab.rename")[0]["params"]["label"], "core");
        // core: board right of the lead, then w1 below; side: w3 right of w2.
        let splits: Vec<(String, String, String)> = c
            .calls("pane.split")
            .iter()
            .map(|r| {
                let p = &r["params"];
                (
                    p["target_pane_id"].as_str().unwrap().to_string(),
                    p["direction"].as_str().unwrap().to_string(),
                    p["env"]["JG_AGENT"].as_str().unwrap_or("board").to_string(),
                )
            })
            .collect();
        let tab2_root = panes[1].clone();
        assert_eq!(
            splits,
            [
                ("p1".into(), "right".into(), "board".into()),
                ("p1".into(), "down".into(), "a3".into()),
                (tab2_root.clone(), "right".into(), "a4".into()),
            ]
        );
        assert_eq!(panes[0], "p1");
        // Four member panes and the board, all distinct.
        let mut all: Vec<&String> = panes.iter().chain([&board]).collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 5, "{panes:?} {board}");
    }

    /// A `kind: board` tab is one pane (no split), so `up`'s `jonggrang board`
    /// fills it. Agents still open the workspace when their tab comes first;
    /// the board tab does when it is first.
    #[test]
    fn a_board_tab_is_one_full_size_pane() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let spec = crate::team::Team::parse(
            "tabs:
  - name: core
    layout: columns
  - name: board
    kind: board
agents:
  - {name: lead, role: lead, harness: claude, tab: core}
  - {name: w1, harness: pi, tab: core}
",
        )
        .unwrap();
        let mut team: Vec<Member> = spec.agents.iter().map(Member::from_spec).collect();
        for (i, m) in team.iter_mut().enumerate() {
            m.id = format!("a{}", i + 1);
        }
        let specs: Vec<PaneSpec> = team.iter().map(spec_for).collect();
        let board_spec = PaneSpec {
            cwd: "/proj".into(),
            env: BTreeMap::from([("JG_ROOT".into(), "/proj".into())]),
        };
        let (_ws, panes, board) =
            build_agent_tabs(&h, &spec, &team, &specs, &board_spec, "jonggrang:x", None).unwrap();
        assert_eq!(c.calls("tab.rename")[0]["params"]["label"], "core");
        let tabs = c.calls("tab.create");
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0]["params"]["label"], "board");
        assert_eq!(tabs[0]["params"]["env"]["JG_ROOT"], "/proj");
        assert!(tabs[0]["params"]["env"].get("JG_AGENT").is_none());
        assert_ne!(board, "p1", "the board is the new tab's root, not the lead");
        assert!(!panes.contains(&board));
        // The only split is the second agent beside the lead, never the board.
        let splits = c.calls("pane.split");
        assert_eq!(splits.len(), 1, "a board tab is not split");
        assert_ne!(splits[0]["params"]["target_pane_id"], board);

        // Board tab first: it opens the workspace, still one pane.
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let spec = crate::team::Team::parse(
            "tabs:
  - name: board
    kind: board
  - name: core
    layout: columns
agents:
  - {name: lead, role: lead, harness: claude, tab: core}
",
        )
        .unwrap();
        let mut team: Vec<Member> = spec.agents.iter().map(Member::from_spec).collect();
        team[0].id = "a1".into();
        let specs = vec![spec_for(&team[0])];
        let (ws, panes, board) =
            build_agent_tabs(&h, &spec, &team, &specs, &board_spec, "jonggrang:x", None).unwrap();
        assert_eq!(ws, "w1");
        assert_eq!(board, "p1");
        assert_eq!(c.calls("tab.rename")[0]["params"]["label"], "board");
        assert!(c.calls("workspace.create")[0]["params"]["env"]
            .get("JG_AGENT")
            .is_none());
        assert_eq!(c.calls("tab.create")[0]["params"]["label"], "core");
        assert_eq!(c.calls("tab.create")[0]["params"]["env"]["JG_AGENT"], "a1");
        assert!(
            c.calls("pane.split").is_empty(),
            "the board tab stays one pane"
        );
        assert_eq!(panes.len(), 1);
        assert_ne!(panes[0], board);
    }

    /// `apply_tab_layout` parks every pane but the first, then moves each
    /// back beside its planned target (one move per split of the preset).
    #[test]
    fn apply_tab_layout_moves_panes_into_the_preset() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi(dir.path());
        let h = Candi::with_socket(&c.socket);
        let tab = crate::team::TabSpec {
            name: "team".into(),
            layout: jg_runtime::layout::Preset::Rows,
            board: jg_runtime::layout::Board::Bottom,
            kind: crate::team::TabKind::Agents,
            synthetic: false,
        };
        let members = ["p1".to_string(), "p2".into(), "p3".into()];
        apply_tab_layout(&h, "w1", "t1", &tab, &members, Some("p9")).unwrap();
        let moves = c.calls("pane.move");
        let parked: Vec<&str> = moves
            .iter()
            .filter(|m| m["params"]["destination"]["type"] == "new_tab")
            .map(|m| m["params"]["pane_id"].as_str().unwrap())
            .collect();
        // One temporary tab: the first parked pane opens it, the rest join it.
        assert_eq!(parked, ["p2"]);
        assert_eq!(moves[0]["params"]["destination"]["label"], RELAYOUT_TAB);
        let temp = moves
            .iter()
            .filter(|m| m["params"]["destination"]["type"] == "tab");
        let joined: Vec<&str> = temp
            .clone()
            .filter(|m| m["params"]["destination"]["tab_id"] != "t1")
            .map(|m| m["params"]["pane_id"].as_str().unwrap())
            .collect();
        assert_eq!(joined, ["p3", "p9"]);
        let placed: Vec<(&str, &str, &str)> = moves
            .iter()
            .filter(|m| m["params"]["destination"]["tab_id"] == "t1")
            .map(|m| {
                let d = &m["params"]["destination"];
                (
                    m["params"]["pane_id"].as_str().unwrap(),
                    d["split"].as_str().unwrap(),
                    d["target_pane_id"].as_str().unwrap(),
                )
            })
            .collect();
        let want: Vec<(&str, &str, &str)> = jg_runtime::layout::plan(tab.layout, 3, tab.board)
            .iter()
            .map(|s| {
                let id = |x: jg_runtime::layout::Slot| match x {
                    jg_runtime::layout::Slot::Member(i) => members[i].as_str(),
                    jg_runtime::layout::Slot::Board => "p9",
                };
                (id(s.new), s.dir, id(s.target))
            })
            .collect();
        assert_eq!(placed, want);
    }

    fn rows_tab() -> crate::team::TabSpec {
        crate::team::TabSpec {
            name: "team".into(),
            layout: jg_runtime::layout::Preset::Rows,
            board: jg_runtime::layout::Board::Bottom,
            kind: crate::team::TabKind::Agents,
            synthetic: false,
        }
    }

    /// A move that fails halfway puts every still-parked pane back into the
    /// team tab (beside the first member) and returns the error.
    #[test]
    fn apply_tab_layout_puts_parked_panes_back_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi_with(dir.path(), "t1", Some(1));
        let h = Candi::with_socket(&c.socket);
        let members = ["p1".to_string(), "p2".into(), "p3".into()];
        let e = apply_tab_layout(&h, "w1", "t1", &rows_tab(), &members, Some("p9")).unwrap_err();
        assert!(format!("{e:#}").contains("split refused"), "{e:#}");
        let into_t1: Vec<String> = moved_into(&c)
            .into_iter()
            .filter(|(_, t)| t == "t1")
            .map(|(p, _)| p)
            .collect();
        // First placement ok, second refused, then the two still parked go back.
        let plan = jg_runtime::layout::plan(rows_tab().layout, 3, rows_tab().board);
        assert_eq!(into_t1.len(), 4, "{into_t1:?} for plan {plan:?}");
        let back = &into_t1[2..];
        assert_eq!(back.len(), 2);
        assert!(!back.contains(&into_t1[0]), "{into_t1:?}");
        let last = c.calls("pane.move").last().cloned().unwrap();
        assert_eq!(last["params"]["destination"]["target_pane_id"], "p1");
    }

    /// A first member left in another tab is brought back first.
    #[test]
    fn apply_tab_layout_brings_the_first_member_home() {
        let dir = tempfile::tempdir().unwrap();
        let c = fake_layout_candi_with(dir.path(), "t5", None);
        let h = Candi::with_socket(&c.socket);
        let members = ["p1".to_string(), "p2".into()];
        apply_tab_layout(&h, "w1", "t1", &rows_tab(), &members, None).unwrap();
        let first = &c.calls("pane.move")[0]["params"];
        assert_eq!(first["pane_id"], "p1");
        assert_eq!(first["destination"]["tab_id"], "t1");
    }

    #[test]
    fn dialogs() {
        assert_eq!(
            detect_dialog("Do you trust the files in this folder?\n❯ 1. Yes, proceed").map(|d| d.0),
            Some("trust")
        );
        assert_eq!(
            detect_dialog("Quick safety check\n ❯ 1. Yes, I trust this folder\n   2. No, exit")
                .map(|d| d.0),
            Some("trust")
        );
        assert_eq!(
            detect_dialog("WARNING: Claude Code running in Bypass Permissions mode\n❯ 1. No, exit\n  2. Yes, I accept")
                .map(|d| d.1),
            Some(vec!["Down", "Enter"])
        );
        // Trust dialog as shown when the folder declares hooks: "No, exit"
        // is preselected, so Enter alone would quit Claude.
        let hooks_trust = " Quick safety check: Is this a project you created or one you trust?\n \
                           ⚠ This folder configures hooks\n ❯ No, exit\n   Yes, I trust this folder\n";
        assert_eq!(
            detect_dialog(hooks_trust),
            Some(("trust", vec!["Down", "Enter"]))
        );
        assert_eq!(
            detect_dialog(" ❯ 1. Yes, I trust this folder\n   2. No, exit").map(|d| d.1),
            Some(vec!["Enter"])
        );
        assert!(agent_exited(
            "Claude Code didn't start because this folder isn't trusted."
        ));
    }

    /// The trust dialog of Claude Code as a user saw it on macOS (0.41.0),
    /// "No, exit" preselected.
    const NEW_TRUST: &str =
        "  Trust this folder?\n  /Users/el/Office/foobar\n  Files here can run \
        code without asking. Learn more: https://code.claude.com/docs/en/permissions\n  \
        ❯ No, exit\n    Yes, I trust this folder\n  enter to confirm · esc to cancel\n";

    #[test]
    fn trust_dialog_new_text_moves_off_no_exit() {
        assert_eq!(
            detect_dialog(NEW_TRUST),
            Some(("trust", vec!["Down", "Enter"]))
        );
    }

    #[test]
    fn trust_dialog_below_a_chevron_shell_prompt() {
        // pure / starship / powerlevel10k prompts use ❯ as well: the line
        // that launched the agent is above the dialog and must not count
        // as the highlighted option (it made us press Enter on "No, exit").
        let screen = format!(
            "~/Office/foobar ❯ sh /var/folders/xy/T/candi-launch-501/launch-3f2a.sh\n{NEW_TRUST}"
        );
        assert_eq!(
            detect_dialog(&screen),
            Some(("trust", vec!["Down", "Enter"]))
        );
        let yes_first = "foobar ❯ sh launch.sh\n Quick safety check\n ❯ 1. Yes, I trust this folder\n   2. No, exit\n";
        assert_eq!(detect_dialog(yes_first).map(|d| d.1), Some(vec!["Enter"]));
    }

    #[test]
    fn trust_dialog_without_highlight_presses_nothing() {
        // Drawn half-way (no ❯ yet): a blind Enter could pick "No, exit".
        assert_eq!(
            detect_dialog("  Trust this folder?\n  /Users/el/Office/foobar\n"),
            Some(("trust", vec![]))
        );
    }

    #[test]
    fn exit_messages_are_counted() {
        let quit = "Claude Code didn't start because this folder isn't trusted.";
        assert_eq!(agent_exits("$ sh launch.sh\n"), 0);
        assert_eq!(agent_exits(&format!("{quit}\n$ sh launch.sh\n{quit}")), 2);
        assert_eq!(
            detect_dialog("> try \"write a test\"\n? for shortcuts"),
            None
        );
    }

    #[test]
    fn agent_failed_resume_counts_as_an_exit() {
        let gone = "No conversation found with session ID: gone-1";
        // A fresh launch does not read it as an exit (it is not a resume).
        assert_eq!(launch_exits(gone, false), 0);
        assert_eq!(launch_exits(gone, true), 1);
        // The old message in a reused pane is counted before the relaunch.
        let seen = launch_exits(gone, true);
        assert_eq!(
            launch_exits(&format!("{gone}\n$ claude\n{gone}"), true),
            seen + 1
        );
        let quit = "Claude Code didn't start because this folder isn't trusted.";
        assert_eq!(launch_exits(&format!("{quit}\n{gone}"), true), 2);
    }

    #[test]
    fn lead_kickoff_waits_for_the_goal() {
        let lead = Member {
            id: "a1".into(),
            name: "lead".into(),
            role: Role::Lead,
            kind: "claude".into(),
            tab: "team".into(),
            model: Default::default(),
        };
        let k = kickoff_text_for(&lead, 4);
        assert!(k.starts_with("You are the lead. You start alone."), "{k}");
        assert!(
            k.contains(
                "Wait for the user's goal before planning; never invent work. \
                 If the board already has queued tasks, work from them."
            ),
            "{k}"
        );
        // The rest of the text is kept.
        assert!(k.contains("Plan with task_add; never edit code"), "{k}");
        assert!(k.contains("max_agents = 4"), "{k}");
    }

    #[test]
    fn kickoff_mentions_mcp_names_for_claude() {
        let w = Member {
            id: "a2".into(),
            name: "worker-1".into(),
            role: Role::Worker,
            kind: "claude".into(),
            tab: "team".into(),
            model: Default::default(),
        };
        let k = kickoff_text(&w);
        assert!(k.starts_with("You are worker-1, a claude worker in a jonggrang team."));
        assert!(k.contains("mcp__jonggrang__task_next"));
        let p = Member {
            id: "a3".into(),
            name: "worker-2".into(),
            role: Role::Worker,
            kind: "pi".into(),
            tab: "team".into(),
            model: Default::default(),
        };
        assert!(!kickoff_text(&p).contains("mcp__"));
        assert!(k.contains("mcp__jonggrang__mem_search") && k.contains("learnings to task_done"));
        assert!(kickoff_text(&p).contains("jg_mem_add"));
        assert!(k.contains("mcp__jonggrang__task_wait") && k.contains("task_wait {on: \"tN\"}"));
        assert!(kickoff_text(&p).contains("jg_task_wait"));
        // fresh_after_task: the worker stops after task_done, so the board
        // can restart it before it takes the next task.
        assert!(
            k.contains("After a task_done that passed, end your turn"),
            "{k}"
        );
    }

    #[test]
    fn an_e2e_reviewer_is_told_to_run_e2e_review() {
        let r = Member {
            id: "a4".into(),
            name: "reviewer-2".into(),
            role: Role::Reviewer,
            kind: "pi".into(),
            tab: "team".into(),
            model: jg_core::AgentModel {
                focus: Some("e2e".into()),
                ..Default::default()
            },
        };
        let k = kickoff_text(&r);
        assert!(
            k.starts_with("You are reviewer-2, a pi e2e reviewer"),
            "{k}"
        );
        assert!(
            k.contains("`jonggrang e2e review tN`") && k.contains("jg_review_next"),
            "{k}"
        );
        assert!(k.contains("never call jg_review_approve yourself"), "{k}");
    }
}
