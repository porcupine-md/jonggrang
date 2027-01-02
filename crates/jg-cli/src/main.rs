//! `jonggrang`: the one binary. Wires jg-core (board, leases), jg-link (bus),
//! jg-hook (policies), jg-runtime (candi) and jg-mcp (agent tools).
//!
//! Every read/act command takes `--json` for machine output. Errors print
//! `error: ...` on stderr and exit 1; with `--json` they print one
//! `{"error": "..."}` object on stdout instead (exit 1, usage errors 2).
//! The coverage matrix is docs/agent-control.md.
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

mod agentcmd;
mod automate;
mod autoscale;
mod autostart; // `jonggrang autostart`: docs/guide.md
mod board;
mod bot; // `jonggrang bot`: docs/bot.md
mod ci;
mod claudetrust; // pre-trust the project for Claude Code: docs/teams.md
mod clean; // `jonggrang clean`: docs/commands.md
mod clone;
mod compact;
mod doctor;
mod e2e;
mod e2elane;
mod engine;
#[cfg(test)]
mod fakecandi;
mod files;
mod forge; // GitHub (gh) or GitLab (glab): docs/forges.md
mod github;
mod globalsetup;
mod harnesscmd;
mod hook;
mod identity;
mod issues; // the `issues` tab and `jonggrang issues`: docs/issues.md
mod lease;
mod link;
mod localmcp; // `jonggrang machine mcp`: docs/local-mcp.md
mod mcp_startup; // `mcp --operator` startup failures: docs/operator-mcp.md
mod mcpspec; // the client API spec: docs/api.md
mod memory;
mod newtab; // `jonggrang tab kinds|new`: candi's New tab chooser
mod notify;
mod onboard;
mod open; // `jonggrang open`: docs/remote.md "Opening links on this machine"
mod orchestrate;
mod pane;
mod peer; // `jonggrang peer`: docs/peers.md
mod placement;
mod project;
mod projects; // `jonggrang projects`: docs/sessions.md "Recent projects"
mod quote;
mod relayout;
mod remote;
mod rename;
mod report;
mod restale;
mod reviewflow;
mod runtime;
mod security;
mod session; // `jonggrang session move`: docs/sessions.md
mod setup;
mod skill;
mod style;
mod task;
mod team;
mod tui;
mod tunnel; // `jonggrang tunnel`: docs/tunnel.md
mod update;
mod watchdog;
mod wizard;

#[derive(Parser)]
#[command(
    name = "jonggrang",
    version,
    about = "Many coding agents, one checkout: tasks, file leases, a link bus and guardrail hooks."
)]
struct Cli {
    /// Project root (default: $JG_ROOT, else the nearest ancestor with
    /// `.jonggrang/`, else the git toplevel, else the current directory).
    #[arg(long, global = true, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

/// `--agent <name>`: who is acting (default $JG_AGENT).
#[derive(Args, Clone, Default)]
pub struct AgentArg {
    /// Agent name (default: $JG_AGENT).
    #[arg(long = "agent", value_name = "NAME")]
    pub agent: Option<String>,
}

/// `jonggrang mcp --operator` flags (docs/operator-mcp.md); they override
/// the `operator:` block of the global team file.
#[derive(Args, Clone, Default)]
pub struct OperatorArgs {
    /// Serve the operator tools (projects, sessions, team boards) for an
    /// outside agent acting as the user, instead of a team member's tools.
    #[arg(long)]
    pub operator: bool,
    /// Authority: read-only (only read tools), control (risky actions need
    /// the user's confirm; the default) or full (no confirm).
    #[arg(long, value_name = "MODE", requires = "operator")]
    pub mode: Option<String>,
    /// The candi session in scope (default: $CANDI_SESSION, else the
    /// shared `default` session).
    #[arg(long, value_name = "SESSION", requires = "operator")]
    pub session: Option<String>,
    /// Allow only this project root (repeatable); others are invisible.
    /// Default: `operator.projects` in the global team file, else all.
    #[arg(long = "project", value_name = "PATH", requires = "operator")]
    pub projects: Vec<String>,
    /// Limit the operator to this candi session (repeatable): session_list
    /// and session_move see only these, and only projects whose space lives
    /// in one are in scope. A --session outside them is an error; without
    /// one, the first allowed is used unless the default is allowed.
    /// Default: `operator.sessions` in the global team file, else no limit.
    #[arg(long = "allow-session", value_name = "NAME", requires = "operator")]
    pub allow_sessions: Vec<String>,
    /// Print the client API spec (`json`, docs/api/jonggrang-api.json) or
    /// its reference (`md`, docs/api.md) and exit.
    #[arg(long, value_name = "FORMAT", requires = "operator", hide = true)]
    pub dump_spec: Option<String>,
    /// Serve one tunnel pane stream for this pane id on stdout (frames,
    /// docs/protocol.md "Pane streams") instead of MCP; run by the tunnel
    /// daemon.
    #[arg(long, value_name = "PANE", requires = "operator", hide = true)]
    pub pane_stream: Option<String>,
    /// With --pane-stream: history rows in the snapshot.
    #[arg(long, value_name = "N", requires = "pane_stream", hide = true)]
    pub pane_scrollback: Option<u32>,
}

/// Serve `jonggrang mcp --operator` on stdin/stdout.
/// The `operator:` block of the global team file, as JSON.
fn operator_block() -> Option<serde_json::Value> {
    team::global_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_yaml::from_str::<serde_yaml::Value>(&s).ok())
        .and_then(|v| v.get("operator").cloned())
        .and_then(|v| serde_json::to_value(v).ok())
}

/// An agent's MCP server sends task.blocked/done/failed to
/// `operator.webhook` (docs/notifications.md#webhook). A bad block is a
/// warning here: it must not stop the agent's tools.
fn install_webhook() {
    let hook = operator_block().and_then(|b| b.get("webhook").cloned());
    match jg_mcp::webhook::WebhookConfig::from_value(hook.as_ref()) {
        Ok(cfg) => jg_mcp::webhook::install(cfg),
        Err(e) => eprintln!("jonggrang: webhook off: {e}"),
    }
}

/// Serves `jonggrang mcp --operator`. A failure before serving prints
/// its reason as one JSON line on stderr and exits with the reason's own
/// status (docs/operator-mcp.md "Startup failures").
fn operator_mcp(a: OperatorArgs) -> anyhow::Result<i32> {
    if let Some(what) = &a.dump_spec {
        return mcpspec::dump(what);
    }
    Ok(match operator_serve(a) {
        Ok(()) => 0,
        Err(e) => e.report(),
    })
}

fn operator_serve(a: OperatorArgs) -> Result<(), jg_mcp::operator_startup::StartupError> {
    let block = mcp_startup::operator_block()?;
    let session = std::env::var("CANDI_SESSION")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| runtime::SHARED_SESSION.to_string());
    let flags = jg_mcp::operator::OperatorFlags {
        mode: a.mode,
        session: a.session,
        projects: a.projects,
        sessions: a.allow_sessions,
    };
    let cfg = mcp_startup::resolve(block.as_ref(), &flags, &session)?;
    if let Some(pane) = &a.pane_stream {
        return jg_mcp::operator_pane_stream::serve_stdio(cfg, pane, a.pane_scrollback)
            .map_err(mcp_startup::internal);
    }
    jg_mcp::operator::serve_stdio(cfg).map_err(mcp_startup::internal)
}

#[derive(Subcommand)]
enum Cmd {
    /// Guided setup, re-runnable (alias: setup). On a terminal a full-screen
    /// wizard: 1 Checks 2 Harnesses 3 Team 4 Integrations 5 Preferences
    /// 6 Summary, each pre-filled from the global team file
    /// (~/.config/jonggrang/jonggrang.yaml) and candi's config.toml; change
    /// or skip (keep) any step, review the diff, w writes. Without a
    /// terminal, or with --yes/--print: the flags edit the global team file
    /// (written with --yes). Agents are KIND[:MODEL][@EFFORT].
    ///
    /// Examples:
    ///   jonggrang onboard
    ///   jonggrang onboard --check
    ///   jonggrang setup --lead claude:opus@max --worker pi:openai/gpt-5.5@high --workers 2 --yes
    ///   jonggrang setup --reviewer codex@high --profile deep=pi@high --print
    #[command(verbatim_doc_comment, alias = "setup")]
    Onboard(onboard::OnboardArgs),
    /// The team config: `team show [--global]`, or change it without
    /// questions with the flags of `setup` (comments are kept).
    #[command(subcommand)]
    Team(wizard::TeamCmd),
    /// The task board.
    #[command(subcommand)]
    Task(TaskCmd),
    /// File leases.
    #[command(subcommand)]
    Lease(LeaseCmd),
    /// Diff of everything a task touched (base -> current file).
    Diff { task: String },
    /// Review tasks awaiting approval: next, approve, reject, list. Reviewers
    /// (--agent / $JG_AGENT with role reviewer) work their lane; the lead and
    /// the human at the terminal approve or reject the whole task.
    #[command(subcommand)]
    Review(reviewflow::cli::ReviewCmd),
    /// The security review lane (the security-audit skill, run with node):
    /// install the pinned skill, build a task's review packet, gate the
    /// reviewer's reply, advise a full audit.
    #[command(subcommand)]
    Security(security::SecurityCmd),
    /// Open URLs or files on the machine you are sitting at. Inside a candi
    /// pane an http(s) URL opens on the attached client (your laptop, also
    /// with attach --remote); panes get BROWSER pointing here. Outside
    /// candi, with no client attached, or for a file: this machine's opener.
    Open {
        /// http(s) URLs or file paths.
        #[arg(required = true, value_name = "URL|FILE")]
        targets: Vec<String>,
    },
    /// Notifications for board events (candi toast with a sound, OS
    /// notification): `notify test` sends a sample through every channel,
    /// `notify show` prints the settings in effect.
    #[command(subcommand)]
    Notify(notify::NotifyCmd),
    /// Project memory: what agents learned, committed with the code.
    #[command(subcommand)]
    Memory(memory::MemoryCmd),
    /// The link bus: messages between agents.
    #[command(subcommand)]
    Link(LinkCmd),
    /// Event log as NDJSON.
    Events {
        /// Only events with seq > N.
        #[arg(long, default_value_t = 0)]
        since: i64,
        /// Keep streaming new events.
        #[arg(long, short)]
        follow: bool,
    },
    /// The board: tasks, agents, leases, recent events.
    Status {
        /// Redraw every second until Ctrl-C.
        #[arg(long, short)]
        watch: bool,
        /// Also show each paired peer's board (tasks, approvals; agents
        /// only if shared) within the scope it gives us, proxy tasks
        /// delegated to it, and offline peers with when they were last
        /// seen and what is queued for them.
        #[arg(long)]
        peers: bool,
    },
    /// Hook entry point for agents: native JSON on stdin, decision on stdout.
    Hook {
        /// pre_tool | post_tool | prompt_submit | stop | session_start
        event: String,
        /// Agent kind (a harness name).
        #[arg(long = "agent", value_name = "KIND", help = kinds_help("Agent kind"))]
        kind: String,
    },
    /// MCP server on stdin/stdout (task_*, lease_*, link_* tools).
    /// `--operator`: the operator server instead, for an outside agent that
    /// drives jonggrang and candi as the user (docs/operator-mcp.md).
    Mcp {
        #[command(flatten)]
        who: AgentArg,
        #[command(flatten)]
        op: OperatorArgs,
    },
    /// Start the team in a candi workspace (tabs and agents from
    /// jonggrang.yaml, else the default team).
    Up(orchestrate::UpArgs),
    /// Stop this project's team: close its space in the candi session `up`
    /// recorded (agents, board and viewers go with it) and mark its agents
    /// gone. Other teams' spaces in the same session are never touched;
    /// the shared `default` session keeps running, a per-project session
    /// left empty is stopped. Asks first when a task is in progress or an
    /// agent works (`--yes` skips; off a terminal `--yes` is needed then).
    Down(orchestrate::DownArgs),
    /// This project's team and candi sessions: `session move <target>
    /// [--yes] [--dry-run]` moves the team to another session (its space
    /// closes here and `up` starts it there; tasks and leases are kept, busy
    /// agents get a `▶ resume` prompt). See docs/sessions.md
    #[command(subcommand)]
    Session(session::SessionCmd),
    /// An isolated team on its own branch, in a worktree beside the
    /// repository: `branch feat/login` keeps the branch name verbatim, folder
    /// `<repo>.clones/feat-login`, own ledger and candi workspace.
    /// `branch list`, `branch close [branch-or-slug]`. (`clone` is the old name.)
    #[command(name = "branch", alias = "clone")]
    Clone(clone::CloneArgs),
    /// Show a tab's layout preset, or re-arrange its panes into one.
    /// `jonggrang layout apply`: move running agents to the tabs their
    /// placement gives them (after `placement` changed), lay out and order
    /// the tabs. `jonggrang layout reset`: put the whole workspace back to
    /// what jonggrang.yaml and `up` build (compact off, board/files/git
    /// reopened, hidden agents shown, agents in their tabs, presets from
    /// the file, your own shells out of team tabs into `extra`); it never
    /// stops an agent or closes a pane.
    Layout {
        /// A team tab, or `apply`, or `reset`.
        tab: String,
        /// rows | columns | grid | main-top | main-left. Omit to print the current preset.
        preset: Option<String>,
        /// right | bottom | none. Default: the tab's board in jonggrang.yaml.
        #[arg(long, value_name = "PLACE")]
        board: Option<String>,
        /// Also write it to jonggrang.yaml.
        #[arg(long)]
        save: bool,
        /// With `reset`: print what would change (`--json`: structured)
        /// and change nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Compact mode for small screens: `on` hides every worker and reviewer
    /// and moves the board to its own `board` tab; `off` undoes exactly
    /// that; `status` shows it.
    Compact {
        /// on | off | status.
        #[arg(default_value = "status")]
        action: String,
    },
    /// Control candi inside the team's own space: list and read panes, send
    /// input and keys, prompt agents, split / close / move / focus panes,
    /// create / close / rename tabs, run a command in a new pane. Agents
    /// (`JG_AGENT`) are checked: workers may read anywhere in the space but
    /// only type into their own panes; the lead may do everything.
    #[command(subcommand)]
    Pane(pane::PaneCmd),
    /// Orchestrator loop, plain text: board + reclaim dead workers + nudge
    /// idle workers + deliver messages; exits when every task is done.
    Watch {
        /// Seconds between rounds.
        #[arg(long, default_value_t = 2)]
        interval: u64,
    },
    /// Interactive board (TUI): tasks, agents, links, diffs; runs the
    /// orchestrator loop like `watch` but stays open when all is done.
    ///
    /// `board hide|show|toggle|status` takes the board pane out of the
    /// layout (it keeps running) and puts it back at the same place.
    Board {
        /// hide | show | toggle | status; omit to run the board.
        action: Option<String>,
        /// Seconds between orchestrator rounds.
        #[arg(long, default_value_t = 2)]
        interval: u64,
    },
    /// New tabs of the team's candi space: `tab kinds` (what candi's New
    /// tab chooser offers here), `tab new KIND` (files, git, board, changes,
    /// issues: a new tab running what `up` runs for that pane).
    #[command(subcommand)]
    Tab(newtab::TabCmd),
    /// Read-only file viewer (tree, code, markdown preview, diffs): in a
    /// `files` tab of the jonggrang candi session when run inside it, else
    /// in this terminal.
    Files(files::FilesArgs),
    /// Git view (lazygit-style: stage files/hunks/lines, commit, branches,
    /// stash, push/pull): a `git` tab in the jonggrang candi session when
    /// run inside it, else in this terminal.
    Git(files::GitArgs),
    /// Check versions, candi, agent CLIs and hooks, the database, stuck
    /// leases, gone or stale agents and disk space; say what fixes each.
    /// Exit 1 when a check fails. `--report`: a block to paste into a bug
    /// report.
    Doctor(doctor::DoctorArgs),
    /// Free disk space: remove stale gate dirs under .git/jg-gate/ and
    /// prune cargo build units in the target dir that no build used for
    /// --older-than (default 3d). Refuses while cargo or rustc runs in this
    /// project unless --force; --dry-run shows what and how much.
    Clean(clean::CleanArgs),
    /// CI reactions: watch the CI runs of pushed commits (gh) and turn a
    /// failed run into a fix task. `ci status`, `ci watch [--sha SHA]`.
    /// See docs/ci.md.
    #[command(subcommand)]
    Ci(ci::CiCmd),
    /// The repository's open issues (gh or glab): `issues list`, `show N`,
    /// `pickup N` (a branch team whose lead plans the issue), `pr N` (push
    /// and open a pull request when its tasks are done; never merges). The
    /// viewer's `issues` tab runs on it. See docs/issues.md.
    #[command(subcommand)]
    Issues(issues::IssuesCmd),
    /// The repository bot, running as its own forge account: `bot run
    /// [--once]`, `bot status`, `bot login`. See docs/bot.md.
    #[command(subcommand)]
    Bot(bot::BotCmd),
    /// Session report: tasks, times, gate failures, commits.
    Report(report::ReportArgs),
    /// Replace this binary with the latest GitHub release (checksum
    /// verified): `--check` only reports (exit 10 when one exists),
    /// `--version vX.Y.Z` pins one (downgrade allowed), `--yes` skips the
    /// question. JONGGRANG_DOWNLOAD_BASE overrides the releases URL.
    ///
    /// Examples:
    ///   jonggrang update --check
    ///   jonggrang update --yes
    ///   jonggrang update --version v0.30.0
    #[command(verbatim_doc_comment)]
    Update(update::UpdateArgs),
    /// The agents' playbook (read it first): how to work in a jonggrang
    /// team. `skill <topic>` for details, `--list` for topics.
    Skill {
        /// tools | hooks | cli | lead | memory (default: the playbook).
        topic: Option<String>,
        /// List the topics.
        #[arg(long)]
        list: bool,
    },
    /// Recent projects: every `up` (and `branch`) records its project in
    /// ~/.config/jonggrang/projects.json ($XDG_CONFIG_HOME). Lists them
    /// newest first with `running <session>` or `stopped` (`list`, the
    /// default), after adding the projects that exist already (candi
    /// sessions' spaces, `<repo>.clones/*`, the current directory); `add
    /// <path>` records one by hand, `forget <path>` drops one; `ls <dir>`
    /// and `new [parent] <name>` browse and create folders here (the candi
    /// picker's Browse folder… / New project…); `clone <url> [--dir D]`
    /// clones a git repository into the projects folder here (`dir`
    /// prints it: ~/workspaces unless set). Projects
    /// whose directory is gone are skipped. `--json`: the shape in
    /// docs/sessions.md.
    Projects {
        #[command(subcommand)]
        action: Option<projects::ProjectsCmd>,
    },
    /// Bring running teams back by themselves at login/boot: a user service
    /// (systemd user unit on Linux, launchd agent on macOS) runs `up
    /// --no-interactive` in every recorded project whose team was running,
    /// agents resumed with their own conversations (docs/guide.md).
    /// `enable` / `disable` install or remove it; `--project P` opts one
    /// project out or back in; `status` lists what it would start.
    #[command(subcommand)]
    Autostart(autostart::AutostartCmd),
    /// Attach this terminal to the team's candi session (`--session`, else
    /// the one `up` recorded for this project, else the shared `default`
    /// session, or the per-project one with `[session] per_project = true`).
    /// `--remote <ssh-target>`: a team running on another machine, over SSH.
    Attach {
        /// candi session name (with --remote: default this project's
        /// directory name, the session `up` picks there).
        #[arg(short = 's', long)]
        session: Option<String>,
        /// SSH target (user@host or an ssh config host) whose team to
        /// attach to. The remote runs this same jonggrang binary
        /// (`jonggrang runtime`), installed to ~/.local/bin when missing.
        #[arg(long, value_name = "SSH_TARGET")]
        remote: Option<String>,
        /// With --remote: how to reach the host. Default: iroh for a
        /// machine saved by `jonggrang tunnel join`, else ssh.
        #[arg(long, requires = "remote", value_parser = ["ssh", "iroh"])]
        transport: Option<String>,
        /// With --remote: forward your ssh-agent to the host. Off by
        /// default, so programs on the host cannot use your SSH keys.
        #[arg(long, requires = "remote")]
        forward_agent: bool,
        /// What happens when a program in a pane sets your clipboard
        /// (OSC 52): allow, ask (a y/n prompt) or off. Default: ask with
        /// --remote, allow without.
        #[arg(long, value_name = "POLICY", value_parser = ["allow", "ask", "off"])]
        clipboard: Option<String>,
        /// What happens when a program in a pane opens a link (`jonggrang
        /// open`, $BROWSER): allow, ask (a y/n prompt) or off. Default: ask
        /// with --remote, allow without.
        #[arg(long, value_name = "POLICY", value_parser = ["allow", "ask", "off"])]
        open: Option<String>,
        /// Follow the pane sizes another attached client sets: this
        /// client's keys, focus and window size never resize a tab that a
        /// client without this flag is viewing (it shows the panes at that
        /// size, cropped or padded). Alone on a tab it sizes it as usual.
        /// For a second view of a team, such as the desktop app's terminal.
        #[arg(long)]
        follow_size: bool,
    },
    /// Saved SSH machines for remote teams: add <ssh-target>, list, rm <id>
    /// (also status, reconnect, rename, enable, disable). `machine install
    /// <ssh-target>`: install or update jonggrang on that host (docs/remote.md).
    /// `machine mcp …`:
    /// MCP servers kept on this machine for your remote teams
    /// (docs/local-mcp.md).
    Machine(remote::MachineArgs),
    /// Remote access to this host's teams over iroh (QUIC p2p), no sshd:
    /// `up`, `down`, `status`, `pair`, `join`, `devices`, `revoke`, `mode`,
    /// `machines`, `log`. See docs/tunnel.md.
    #[command(subcommand)]
    Tunnel(tunnel::TunnelCmd),
    /// Pair this server with another jonggrang server (needs the tunnel
    /// daemon): `invite`, `add`, `list`, `remove`, `mode`, `scope`, `log`.
    /// See docs/peers.md.
    #[command(subcommand)]
    Peer(peer::PeerCmd),
    /// A tiny stdio MCP server, for tests and e2e only.
    #[command(name = "__fake-mcp", hide = true)]
    FakeMcp {
        /// Tool names to offer (default: echo,env).
        #[arg(long, value_delimiter = ',')]
        tools: Vec<String>,
    },
    /// Local MCP forwarding, server side (internal: run over SSH by
    /// `attach --remote`; docs/local-mcp.md).
    #[command(name = "mcp-forward", subcommand, hide = true)]
    McpForward(localmcp::forward::ForwardCmd),
    /// The `local-<name>` MCP server an agent runs: reaches the attached
    /// user's local MCP server (internal; docs/local-mcp.md).
    #[command(name = "mcp-proxy", hide = true)]
    McpProxy {
        name: String,
        #[arg(long)]
        session: String,
    },
    /// The embedded candi runtime (terminal workspaces, sessions, socket
    /// API): `jonggrang runtime <candi args…>`, e.g. `runtime session list`.
    #[command(alias = "candi")]
    Runtime {
        /// Arguments for candi, e.g. `--session S server`, `session list`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Agent registry (for scripts and tests).
    #[command(subcommand, hide = true)]
    Agent(AgentCmd),
    /// End-to-end scenarios (e2e/*.yaml), each in a throwaway sandbox with
    /// its own candi session: `e2e run [SCENARIO...] [--real claude|pi]
    /// [--keep]`, `e2e list`.
    #[command(subcommand)]
    E2e(e2e::E2eCmd),
    /// Agent harnesses: `harness list` shows each one, whether it is
    /// supported, installed (path, version) and where its integration lives.
    #[command(subcommand)]
    Harness(HarnessCmd),
}

#[derive(Subcommand)]
pub enum HarnessCmd {
    /// Every harness: kind, available, installed on PATH (path), version,
    /// integration.
    List,
}

#[derive(Subcommand)]
pub enum TaskCmd {
    /// Import tasks from a plan YAML file, or from GitHub issues with
    /// --github.
    Import(github::ImportArgs),
    /// Add one task.
    Add(task::AddArgs),
    /// List tasks.
    List {
        /// queued | claimed | running | waiting | approval | review | blocked | done | cancelled
        #[arg(long)]
        status: Option<String>,
    },
    /// Show one task.
    Get { id: String },
    /// Claim the next ready task for the agent (acquires its leases).
    Next {
        #[command(flatten)]
        who: AgentArg,
    },
    /// The agent's current (claimed/running) task.
    Current {
        #[command(flatten)]
        who: AgentArg,
    },
    /// Finish a task: run its gate; pass -> done + commit, fail -> review.
    Done {
        /// Task id (default: the agent's current task).
        id: Option<String>,
        /// Learnings for project memory: a JSON list of {kind, title, body,
        /// about?, links?, supersedes?}, or @FILE. Committed with the task.
        #[arg(long, value_name = "JSON")]
        learnings: Option<String>,
        /// Finish even though files changed since the claim lie outside
        /// every lease (refused otherwise: the commit would leave them out).
        /// The reason is recorded in the event log.
        #[arg(long, value_name = "REASON", allow_hyphen_values = true)]
        allow_stray: Option<String>,
        #[command(flatten)]
        commit: task::CommitArgs,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Block the agent's current task with a reason (releases its leases).
    Block {
        #[arg(allow_hyphen_values = true)]
        reason: String,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Give the agent's current task up without finishing it (the CLI twin
    /// of task_handoff): it goes back in the queue with the note, its leases
    /// are released at once (uncommitted files it touched stay parked for
    /// it), and the agent may claim nothing until it is restarted fresh.
    Handoff {
        /// What is done, what is left (shown to the next assignee). Default:
        /// the task's latest checkpoint note (task_note).
        #[arg(long, allow_hyphen_values = true)]
        note: Option<String>,
        /// Offer the task to this agent first.
        #[arg(long, value_name = "AGENT")]
        to: Option<String>,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Wait for another task (`--on tN`) and/or a path leased by another
    /// task (`--path P`): the current task becomes `waiting`, keeps its
    /// leases, and the board wakes the agent when the wait ends.
    Wait {
        /// Task id to wait for.
        #[arg(long, value_name = "TASK")]
        on: Option<String>,
        /// Path or glob another task leases.
        #[arg(long, value_name = "PATH")]
        path: Option<String>,
        /// What you need from it.
        #[arg(long, default_value = "", allow_hyphen_values = true)]
        reason: String,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Put a review/blocked task back in the queue. On a queued task that
    /// still holds leases (left by an older jonggrang's handoff), release
    /// them so it can be claimed.
    Retry { id: String },
    /// Drop a task that is no longer needed (lead or human only): its
    /// leases are released, its agent goes idle and is told, and queued
    /// tasks that depend on it become blocked. Not for done/approval tasks.
    /// Its uncommitted memory nodes are kept: the replacement task commits
    /// them, else the next task about their paths (`memory drop` removes one).
    Cancel {
        id: String,
        /// Why (shown to the lead, the assignee and on the board). A task id
        /// in it (e.g. "replaced by bot-e2e-2") names the replacement.
        #[arg(long, allow_hyphen_values = true)]
        reason: String,
        /// The task that replaces it: it commits the cancelled task's memory
        /// nodes. May be added after the cancel.
        #[arg(long, value_name = "ID")]
        replaced_by: Option<String>,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Revert a done task's commit.
    Revert(task::revert::RevertArgs),
}

#[derive(Subcommand)]
pub enum LeaseCmd {
    /// Who holds which glob.
    List,
    /// Free leases no agent will give up, such as those of a done,
    /// cancelled or missing task (lead or human only). Refuses a claimed,
    /// running or waiting task's lease without --force.
    Release(lease::ReleaseArgs),
}

#[derive(Subcommand)]
pub enum LinkCmd {
    /// Send a message (from --agent / $JG_AGENT, else "human"). `--agent`
    /// may come anywhere; put `--` before a message that starts with `-`.
    Send {
        /// Recipient: agent name, id or former name; `*` = every other agent.
        to: String,
        #[arg(required = true, num_args = 1..)]
        message: Vec<String>,
        #[command(flatten)]
        who: AgentArg,
    },
    /// Read (and acknowledge) the next batch of unread messages.
    Inbox {
        #[command(flatten)]
        who: AgentArg,
    },
    /// Agents with status, current task and context use.
    List,
    /// Send text selected in a pane to the lead, with its source: the agent,
    /// its role and task, the tab and the time (candi's "Send to lead…").
    /// The text comes from --text or stdin. Agents may quote only their own
    /// pane.
    Quote(quote::QuoteArgs),
}

#[derive(Subcommand)]
pub enum AgentCmd {
    /// Register (or update) an agent in the ledger.
    Register {
        #[arg(long)]
        name: String,
        #[arg(long, default_value = "worker")]
        role: String,
        #[arg(long, default_value = "claude")]
        kind: String,
        #[arg(long)]
        pane: Option<String>,
    },
    /// Add an agent to the running team (spawned with the same kickoff as
    /// `up`); the tab's layout is re-applied.
    Add(agentcmd::AddArgs),
    /// Stop a running agent: close its pane, put its task back in the queue.
    Stop(agentcmd::StopArgs),
    /// Re-spawn a gone agent with the same id, name, harness, role and home
    /// tab; a task it still holds stays its own. `--idle` / `--all` restart
    /// running agents with a fresh context (`--dry-run` lists who).
    Restart(agentcmd::RestartArgs),
    /// Remove a gone agent with no current task from the ledger, freeing its
    /// name and aliases.
    Forget(agentcmd::ForgetArgs),
    /// Forget every gone agent (ones still holding a task are kept).
    Prune,
    /// Move an agent's pane to the background `hidden` tab. The agent keeps running.
    Hide(agentcmd::HideCmd),
    /// Bring a hidden agent's pane back to its team tab.
    Show(agentcmd::ShowArgs),
    /// Registered agents, with a marker for hidden panes.
    List,
    /// Lead: move running agents to a placement now: `--to tab` (a tab
    /// each), `role` (workers / reviewers tabs) or `pane` (share `--tab`,
    /// laid out by `--layout`). `--save` writes it to jonggrang.yaml.
    Place(placement::PlaceArgs),
    /// Rename an agent; the old name stays as an alias.
    Rename {
        agent: String,
        new_name: String,
        /// Also update the name in jonggrang.yaml.
        #[arg(long)]
        save: bool,
    },
}

/// `jonggrang hook <event> --agent <kind>` with no other flags. Skips clap:
/// the hook runs on every agent tool call, and parsing the full CLI is pure
/// overhead there. `--help`, `--root`, `--json` and a missing argument fall
/// through to clap.
///
/// With `-Wl,-z,pack-relative-relocs` (see `.cargo/config.toml`) this cut the
/// avg of 200 `hook pre_tool --agent claude </dev/null` runs from 3.46 ms to
/// 2.72 ms (RELR alone was 3.36 ms).
fn hook_fast() -> Option<i32> {
    let mut args = std::env::args();
    let _argv0 = args.next();
    if args.next().as_deref() != Some("hook") {
        return None;
    }
    let mut event = None;
    let mut kind = None;
    while let Some(a) = args.next() {
        if a == "--agent" {
            kind = args.next();
        } else if let Some(k) = a.strip_prefix("--agent=") {
            kind = Some(k.to_string());
        } else if a.starts_with('-') {
            return None;
        } else if event.is_none() {
            event = Some(a);
        } else {
            return None;
        }
    }
    Some(hook::run(&event?, &kind?))
}

/// `--help` text naming the available harnesses from the registry:
/// "Agent kind: claude | pi | codex | opencode".
fn kinds_help(what: &str) -> String {
    format!("{what}: {}", jg_hook::harness::KINDS.join(" | "))
}

fn main() {
    // The common hook invocation never touches clap or the candi router.
    if let Some(code) = hook_fast() {
        std::process::exit(code);
    }
    // `runtime …` (candi) and --version are routed before clap; the hook
    // path pays nothing for the embedded runtime.
    match runtime::route(&std::env::args_os().collect::<Vec<_>>()) {
        runtime::Route::Candi(args) => std::process::exit(runtime::run_candi(args)),
        runtime::Route::Version => {
            println!("{}", runtime::version_line());
            return;
        }
        runtime::Route::Jonggrang => {}
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
            if let Some(err) = mcp_startup::clap_error(&e, &args) {
                std::process::exit(err.report());
            }
            match json_usage_error(&e, &args) {
                Some(line) => {
                    println!("{line}");
                    std::process::exit(2);
                }
                None => e.exit(),
            }
        }
    };
    // `hook` handles its own errors: it must never fail closed by accident.
    if let Cmd::Hook { event, kind } = &cli.cmd {
        std::process::exit(hook::run(event, kind));
    }
    style::init(cli.json);
    // Board and viewer keys come from the candi config, read on first use.
    jg_view::keys::set_config_path(candi::config_path());
    let json = cli.json;
    let code = match dispatch(cli) {
        Ok(c) => c,
        Err(e) if json => {
            println!("{}", json_error(&format!("{e:#}")));
            1
        }
        Err(e) => {
            eprintln!("{} {e:#}", style::red(&style::bold("error:")));
            1
        }
    };
    std::process::exit(code);
}

/// The one error shape of `--json` mode: `{"error": "..."}` on stdout.
fn json_error(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// `--json` among the arguments (before a `--`, after which they belong to
/// another program).
fn wants_json(args: &[std::ffi::OsString]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|a| *a != "--")
        .any(|a| a == "--json")
}

/// A clap parse error as the `--json` error line, or `None` when it stays
/// clap's own output: no `--json`, or `--help` / `--version` (not errors).
fn json_usage_error(e: &clap::Error, args: &[std::ffi::OsString]) -> Option<String> {
    use clap::error::ErrorKind;
    if !wants_json(args) || matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        return None;
    }
    let msg = if e.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        "a subcommand is required (see --help)".to_string()
    } else {
        let text = e.render().to_string();
        let first = text.lines().next().unwrap_or_default();
        first
            .strip_prefix("error: ")
            .unwrap_or(first)
            .trim()
            .to_string()
    };
    Some(json_error(&msg))
}

/// The commands that start or shape a team from the global config: before
/// it exists, they hint at `onboard` ([`first_run_hint`]).
/// The agent and team commands only the lead (or a human) may run
/// ([`identity::require_lead`]); the task ones are checked in `task::run`.
fn lead_only_command(c: &Cmd) -> Option<&'static str> {
    Some(match c {
        Cmd::Agent(AgentCmd::Add(_)) => "agent add",
        Cmd::Agent(AgentCmd::Stop(_)) => "agent stop",
        Cmd::Agent(AgentCmd::Restart(_)) => "agent restart",
        Cmd::Agent(AgentCmd::Forget(_)) => "agent forget",
        Cmd::Agent(AgentCmd::Prune) => "agent prune",
        Cmd::Agent(AgentCmd::Hide(_)) => "agent hide",
        Cmd::Agent(AgentCmd::Show(_)) => "agent show",
        Cmd::Agent(AgentCmd::Rename { .. }) => "agent rename",
        Cmd::Team(wizard::TeamCmd::Apply(_)) => "team apply",
        Cmd::Down(_) => "down",
        Cmd::Session(_) => "session move",
        Cmd::Tab(newtab::TabCmd::New { .. }) => "tab new",
        _ => return None,
    })
}

fn wants_global_config(c: &Cmd) -> bool {
    matches!(c, Cmd::Up(_) | Cmd::Attach { .. } | Cmd::Clone(_))
}

const FIRST_RUN: &str =
    "First time? Run `jonggrang onboard` to check dependencies and set up your team.";

/// The first-run line, only for a person at a terminal (`interactive`) on
/// a machine without the global team file. Printed by [`dispatch`], which
/// runs once per process.
fn first_run_hint(interactive: bool, global_exists: bool) -> Option<&'static str> {
    (interactive && !global_exists).then_some(FIRST_RUN)
}

/// Exit code on success paths; `Err` prints and exits 1.
fn dispatch(cli: Cli) -> anyhow::Result<i32> {
    let json = cli.json;
    // Needs no project: works anywhere, for anyone.
    if let Cmd::Skill { topic, list } = &cli.cmd {
        return skill::run(topic.as_deref(), *list, json);
    }
    if let Cmd::FakeMcp { tools } = cli.cmd {
        return localmcp::fake::run(tools);
    }
    if let Cmd::Mcp { op, .. } = &cli.cmd {
        if op.operator {
            return operator_mcp(op.clone());
        }
    }
    if let Cmd::McpProxy { name, session } = &cli.cmd {
        return localmcp::proxy::run(name, session);
    }
    let cli = match cli.cmd {
        Cmd::McpForward(c) => return localmcp::forward::run(c),
        cmd => Cli { cmd, ..cli },
    };
    let cli = match cli.cmd {
        Cmd::Update(a) => return update::run(a, json),
        Cmd::Tunnel(c) => return tunnel::run(c, json),
        Cmd::Peer(c) => return peer::run(c, json),
        Cmd::Projects { action } => return projects::run(action, json),
        Cmd::Autostart(c) => return autostart::run(c, json),
        cmd => Cli { cmd, ..cli },
    };
    let cli = match cli.cmd {
        Cmd::E2e(c) => return e2e::run(c, cli.root.as_deref(), json),
        cmd => Cli { cmd, ..cli },
    };
    if let Cmd::Harness(HarnessCmd::List) = &cli.cmd {
        let root = project::resolve_root(cli.root.as_deref());
        return harnesscmd::list(&root, json);
    }
    if wants_global_config(&cli.cmd) {
        use std::io::IsTerminal;
        let tty = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        let agent = std::env::var_os("JG_AGENT").is_some_and(|v| !v.is_empty());
        let exists = team::global_path().is_some_and(|p| p.exists());
        if let Some(line) = first_run_hint(tty && !json && !agent, exists) {
            eprintln!("{}", style::dim(line));
        }
    }
    let cmd = match cli.cmd {
        Cmd::Onboard(a) => return onboard::run(a, json),
        c => c,
    };
    let root = project::resolve_root(cli.root.as_deref());
    // Team management is lead-only: refuse a worker or reviewer agent that
    // runs these from Bash (MCP refuses them already). A human keeps access.
    // Without a ledger there are no agents, so nobody to refuse.
    if let Some(what) = lead_only_command(&cmd) {
        if project::is_initialised(&root) {
            identity::require_lead(&project::open(&root)?, None, what)?;
        }
    }
    match cmd {
        Cmd::Onboard(_) => unreachable!("handled above"),
        Cmd::Tunnel(_) | Cmd::Peer(_) => unreachable!("handled above"),
        Cmd::Team(c) => wizard::team_cmd(&root, c, json),
        Cmd::Doctor(a) => doctor::run(&root, &a, json),
        Cmd::Clean(a) => clean::run(&root, &a, json),
        Cmd::Ci(c) => ci::run(&root, c, json),
        Cmd::Bot(c) => bot::run(&root, c, json),
        Cmd::Issues(c) => issues::run(&root, c, json),
        Cmd::Report(a) => report::run(&project::open(&root)?, &a, json).map(|()| 0),
        Cmd::Task(c) => {
            // Creating work is how a project starts: set it up first, as `up` does.
            if matches!(c, TaskCmd::Import { .. } | TaskCmd::Add { .. }) {
                setup::auto_init(&root)?;
            }
            task::run(&project::open(&root)?, c, json)
        }
        Cmd::Lease(LeaseCmd::List) => task::lease_list(&project::open(&root)?, json),
        Cmd::Lease(LeaseCmd::Release(a)) => lease::release(&project::open(&root)?, &a, json),
        Cmd::Diff { task: id } => task::diff(&project::open(&root)?, &id, json),
        Cmd::Review(c) => reviewflow::cli::run(&project::open(&root)?, c, json),
        Cmd::Security(c) => security::run(&root, c, json),
        Cmd::Notify(c) => notify::run(&root, c, json),
        Cmd::Open { targets } => open::run(&targets).map(|()| 0),
        Cmd::Memory(c) => memory::run(&project::open(&root)?, c, json),
        Cmd::Link(c) => link::run(&project::open(&root)?, c, json),
        Cmd::Events { since, follow } => board::events(&project::open(&root)?, since, follow),
        Cmd::Status { watch, peers } => board::status(&project::open(&root)?, watch, peers, json),
        Cmd::Mcp { who, .. } => {
            install_webhook();
            link::mcp(&root, who.agent)
        }
        Cmd::Up(a) => {
            if cli.root.is_none() {
                project::check_env_root_matches_cwd()?;
            }
            let dry_run = a.dry_run;
            let code = onboard::up::up(&root, a, json)?;
            if code == 0 && !dry_run && runtime::recorded_workspace(&root).is_some() {
                projects::record(&root);
            }
            Ok(code)
        }
        Cmd::Down(a) => orchestrate::down(&project::open(&root)?, a, json),
        Cmd::Session(c) => session::run(&root, c, json),
        // A clone is its own project: `up` there needs no JG_ROOT check.
        Cmd::Clone(a) => clone::run(&root, a, json),
        Cmd::Tab(c) => newtab::run(&project::open(&root)?, c, json),
        Cmd::Files(a) => files::run(&root, a, json),
        Cmd::Git(a) => files::run_git(&root, a, json),
        Cmd::Board {
            action: Some(action),
            ..
        } => placement::board::run(&project::open(&root)?, &action, json),
        Cmd::Board { interval, .. } => tui::run(&project::open(&root)?, interval),
        Cmd::Watch { interval } => orchestrate::watch(&project::open(&root)?, interval, json),
        Cmd::Agent(AgentCmd::Register {
            name,
            role,
            kind,
            pane,
        }) => task::register(&project::open(&root)?, name, &role, kind, pane, json),
        Cmd::Agent(AgentCmd::Add(a)) => agentcmd::add(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Stop(a)) => agentcmd::stop(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Hide(a)) => agentcmd::hide_cmd(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Restart(a)) => agentcmd::restart(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Forget(a)) => agentcmd::forget(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Prune) => agentcmd::prune(&project::open(&root)?, json),
        Cmd::Agent(AgentCmd::Show(a)) => agentcmd::show(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::List) => agentcmd::list(&project::open(&root)?, json),
        Cmd::Agent(AgentCmd::Place(a)) => placement::place(&project::open(&root)?, a, json),
        Cmd::Agent(AgentCmd::Rename {
            agent,
            new_name,
            save,
        }) => rename::run_with(&project::open(&root)?, &agent, &new_name, save, json),
        Cmd::Pane(cmd) => pane::run(&project::open(&root)?, cmd, json),
        Cmd::Compact { action } => compact::run(&project::open(&root)?, &action, json),
        Cmd::Layout {
            tab,
            preset: None,
            board: None,
            save: false,
            dry_run: false,
        } if tab == "apply" => placement::apply_cmd(&project::open(&root)?, json),
        Cmd::Layout {
            tab,
            preset: None,
            board: None,
            save: false,
            dry_run,
        } if tab == "reset" => placement::reset::run(&project::open(&root)?, dry_run, json),
        Cmd::Layout { dry_run: true, .. } => {
            anyhow::bail!("--dry-run goes with `jonggrang layout reset`")
        }
        Cmd::Layout {
            tab,
            preset,
            board,
            save,
            ..
        } => relayout::run_with(
            &project::open(&root)?,
            &tab,
            preset.as_deref().unwrap_or(""),
            board.as_deref(),
            save,
            json,
        ),
        Cmd::Attach {
            session,
            remote: Some(target),
            transport,
            forward_agent,
            clipboard,
            open,
            follow_size,
        } => {
            candi::set_follow_size(follow_size);
            remote::set_attach_vars(forward_agent, clipboard.as_deref());
            open::set_attach_policy(open.as_deref());
            remote::attach(&root, &target, session.as_deref(), transport.as_deref())
        }
        Cmd::Attach {
            session,
            remote: None,
            clipboard,
            open,
            follow_size,
            ..
        } => {
            candi::set_follow_size(follow_size);
            remote::set_attach_vars(false, clipboard.as_deref());
            open::set_attach_policy(open.as_deref());
            runtime::attach(&root, session)
        }
        Cmd::Machine(a) => remote::machine(a, json),
        Cmd::Hook { .. } => unreachable!("handled in main"),
        Cmd::Skill { .. } => unreachable!("handled above"),
        Cmd::FakeMcp { .. } | Cmd::McpForward(_) | Cmd::McpProxy { .. } => {
            unreachable!("handled above")
        }
        Cmd::Harness(_) => unreachable!("handled above"),
        Cmd::E2e(_) => unreachable!("handled above"),
        Cmd::Update(_) => unreachable!("handled above"),
        Cmd::Projects { .. } => unreachable!("handled above"),
        Cmd::Autostart(_) => unreachable!("handled above"),
        // Normally routed before clap; reached with global flags in front
        // (`jonggrang --json runtime …`).
        Cmd::Runtime { args } => Ok(runtime::run_candi(
            std::iter::once(std::env::args_os().next().unwrap_or_default())
                .chain(args.into_iter().map(Into::into))
                .collect(),
        )),
    }
}

#[cfg(test)]
mod first_run_tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<std::ffi::OsString> {
        args.iter().map(Into::into).collect()
    }

    #[test]
    fn json_errors_are_one_object() {
        let v: serde_json::Value = serde_json::from_str(&json_error("not found: task t9")).unwrap();
        assert_eq!(v, serde_json::json!({"error": "not found: task t9"}));
    }

    #[test]
    fn json_usage_errors() {
        let parse = |args: &[&str]| {
            let e = Cli::try_parse_from(os(args)).err().expect("a parse error");
            json_usage_error(&e, &os(args))
        };
        let line = parse(&["jonggrang", "--json", "task", "show"]).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(
            v["error"]
                .as_str()
                .unwrap()
                .contains("unrecognized subcommand"),
            "{v}"
        );
        let line = parse(&["jonggrang", "session", "--json"]).unwrap();
        assert!(line.contains("subcommand"), "{line}");
        // Without --json, and for --help, clap keeps its own output.
        assert_eq!(parse(&["jonggrang", "task", "show"]), None);
        assert_eq!(parse(&["jonggrang", "--json", "task", "--help"]), None);
        // A --json after `--` belongs to another program.
        assert!(!wants_json(&os(&["jonggrang", "x", "--", "--json"])));
    }

    #[test]
    fn first_run_hint_only_interactive_without_global_config() {
        assert_eq!(first_run_hint(true, false), Some(FIRST_RUN));
        assert_eq!(first_run_hint(true, true), None);
        assert_eq!(first_run_hint(false, false), None);
        assert!(FIRST_RUN.contains("jonggrang onboard"));
    }

    #[test]
    fn first_run_hint_commands() {
        let cmd = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("jonggrang").chain(args.iter().copied()))
                .unwrap()
                .cmd
        };
        for yes in [&["up"][..], &["attach"], &["branch", "list"]] {
            assert!(wants_global_config(&cmd(yes)), "{yes:?}");
        }
        for no in [
            &["onboard"][..],
            &["update", "--check"],
            &["doctor"],
            &["skill"],
            &["task", "list"],
            &["mcp"],
        ] {
            assert!(!wants_global_config(&cmd(no)), "{no:?}");
        }
    }

    #[test]
    fn short_s_is_session() {
        let cmd = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("jonggrang").chain(args.iter().copied()))
                .unwrap()
                .cmd
        };
        let session = |c: Cmd| match c {
            Cmd::Up(a) => a.session,
            Cmd::Clone(a) => a.up.session,
            Cmd::Attach { session, .. } => session,
            _ => unreachable!(),
        };
        for c in ["up", "attach", "branch"] {
            assert_eq!(
                session(cmd(&[c, "-s", "work"])),
                session(cmd(&[c, "--session", "work"])),
                "{c}"
            );
            assert_eq!(session(cmd(&[c, "-s", "work"])).as_deref(), Some("work"));
        }
    }
}
