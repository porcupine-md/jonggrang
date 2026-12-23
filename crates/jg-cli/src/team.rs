//! The team file `jonggrang.yaml` at the project root (committed, shared):
//! which tabs `up` opens and which agents run where.
//!
//! ```yaml
//! tabs:
//!   - name: team
//!     layout: main-top   # rows | columns | grid | main-top | main-left
//!     board: right       # right | bottom | none
//!   - name: files
//!     kind: files        # agents (default) | files | git | board
//!                        # the board is one agents tab's `board:`, or
//!                        # exactly one `kind: board` tab, never both
//! agents:
//!   - name: lead
//!     role: lead         # lead | worker | reviewer (at most one lead)
//!     harness: claude    # claude | pi | codex | opencode
//!     tab: team
//! autoscale:            # optional: the board sizes the team (off by default)
//!   enabled: true
//!   min_workers: 1
//!   harnesses: [claude, pi]
//!   idle_secs: 300
//! reuse_gone: true      # agent add restarts a gone agent first (default)
//! env_passthrough: [DATABASE_URL, AWS_*]   # secrets agents may still see
//! ```
//!
//! Without the file `up` uses [`Team::default_team`]. Agent names become
//! display names; ids are assigned when the team starts.
use anyhow::{bail, Context};
use jg_proto::{valid_agent_name, Role};
use jg_runtime::layout::{Board, Preset};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const TEAM_FILE: &str = "jonggrang.yaml";
/// The agents tab of the default team.
pub const DEFAULT_TAB: &str = "team";

/// What a tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabKind {
    /// Agent panes laid out by `layout` (and the board, if `board` says so).
    #[default]
    Agents,
    /// The file viewer at the project root.
    Files,
    /// The git view.
    Git,
    /// The board TUI, full-size: this tab is the board, so `board:` stays none.
    Board,
}

fn default_layout() -> Preset {
    Preset::MainTop
}
fn default_board() -> Board {
    Board::None
}
fn is_agents(k: &TabKind) -> bool {
    *k == TabKind::Agents
}
fn is_no_board(b: &Board) -> bool {
    *b == Board::None
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TabSpec {
    pub name: String,
    #[serde(default = "default_layout")]
    pub layout: Preset,
    #[serde(default = "default_board", skip_serializing_if = "is_no_board")]
    pub board: Board,
    #[serde(default, skip_serializing_if = "is_agents")]
    pub kind: TabKind,
}

fn default_role() -> String {
    "worker".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSpec {
    pub name: String,
    #[serde(default = "default_role")]
    pub role: String,
    pub harness: String,
    pub tab: String,
}

impl AgentSpec {
    pub fn role(&self) -> Role {
        Role::parse(&self.role).unwrap_or(Role::Worker)
    }
}

/// Default `max_agents` (the lead counts).
pub const DEFAULT_MAX_AGENTS: usize = 6;

fn default_max_agents() -> usize {
    DEFAULT_MAX_AGENTS
}

fn default_min_workers() -> usize {
    1
}

fn default_harnesses() -> Vec<String> {
    ["claude", "pi"].iter().map(|s| s.to_string()).collect()
}

fn default_idle_secs() -> i64 {
    300
}

/// The `autoscale:` block: the board adds and stops workers by itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Autoscale {
    /// Off: the lead sizes the team (agent_add / agent_stop).
    #[serde(default)]
    pub enabled: bool,
    /// Workers kept even when nothing is ready (the lead is not counted).
    #[serde(default = "default_min_workers")]
    pub min_workers: usize,
    /// Harnesses of added workers, in turn and balanced over the live ones;
    /// a ready task's `agent` picks its own.
    #[serde(default = "default_harnesses")]
    pub harnesses: Vec<String>,
    /// An idle worker is stopped after this long without a ready task.
    #[serde(default = "default_idle_secs")]
    pub idle_secs: i64,
}

impl Default for Autoscale {
    fn default() -> Self {
        Autoscale {
            enabled: false,
            min_workers: default_min_workers(),
            harnesses: default_harnesses(),
            idle_secs: default_idle_secs(),
        }
    }
}

impl Autoscale {
    fn is_default(&self) -> bool {
        *self == Autoscale::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    /// The most agents the team may have, the lead included (`agent add`
    /// and the lead's agent tools stop there).
    #[serde(default = "default_max_agents")]
    pub max_agents: usize,
    #[serde(default)]
    pub tabs: Vec<TabSpec>,
    #[serde(default)]
    pub agents: Vec<AgentSpec>,
    /// Off unless the file says otherwise (then left out of the file and
    /// of `up --json`, so teams without the block are unchanged).
    #[serde(default, skip_serializing_if = "Autoscale::is_default")]
    pub autoscale: Autoscale,
    /// The `automations:` block (see `crate::automate`); left out of the
    /// file and of `up --json` while it is the default.
    #[serde(default, skip_serializing_if = "crate::automate::Config::is_default")]
    pub automations: crate::automate::Config,
    /// `agent add` (CLI, the lead's agent_add, the board, autoscale) first
    /// restarts a gone agent of the same role and harness that holds no
    /// task instead of adding a new one. On by default (then left out of
    /// the file); `--fresh` / `fresh: true` skips it for one call.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub reuse_gone: bool,
    /// Secret-looking environment variables agents still get (names, `*`
    /// wildcards allowed). Every other one is removed from agent panes,
    /// except what the agent's harness needs to authenticate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
}

fn yes() -> bool {
    true
}

fn is_yes(b: &bool) -> bool {
    *b
}

/// Commented example `jonggrang init` writes when there is no team file:
/// the lead alone (it adds workers as the plan needs them).
pub const EXAMPLE: &str = "\
# jonggrang team: what `jonggrang up` starts. Commit this file.
# A personal default for every project can live in
# ~/.config/jonggrang/jonggrang.yaml ($XDG_CONFIG_HOME), same format; with
# both, `up` asks which to use (or pass --config project|global|<path>).
#
# max_agents: the most agents the team may have, the lead included. The lead
#   starts alone and adds workers sized to the parallel work (agent_add, or
#   `jonggrang agent add`), up to this many.
# tabs: one per candi tab, in order.
#   name:   unique; lowercase letters, digits and '-'
#   kind:   agents (default) | files (file viewer) | git (git view) | board
#           (the board TUI, full-size, one such tab at most)
#   layout: rows | columns | grid | main-top | main-left (agents tabs)
#   board:  right | bottom | none. Exactly one tab holds the board: an
#           agents tab with `board: right|bottom`, or one `kind: board` tab,
#           never both. A `kind: board` tab does not set `board:`.
# agents: the agents `up` starts, one pane each.
#   name:    display name, unique (lowercase letters, digits, '-')
#   role:    lead | worker | reviewer; at most one lead
#   harness: claude | pi | codex | opencode
#   tab:     an agents tab above
#
# autoscale: let the board size the team (off by default). A round with ready
#   worker tasks whose paths are disjoint adds workers up to max_agents (the
#   harnesses in turn, balanced; a task's `agent` picks its own), and workers
#   idle longer than idle_secs are stopped once no ready task remains, never
#   below min_workers and never one holding a task.
# autoscale:
#   enabled: true
#   min_workers: 1
#   harnesses: [claude, pi]
#   idle_secs: 300
#
# automations: rules the board runs every round (none by default). Each
#   fires once per trigger (a task's Nth gate failure, a blocked task, an
#   interval, every task done) and is logged as an automation.fired event.
#   on: gate_failed (count: Nth failure, default 1) | task_blocked |
#       every (interval: 45s, 30m, 2h, 1d) | all_done
#   do: add_task (a `<task>-fix` task; title/goal override, gate_failed and
#       task_blocked only) | message (to: agent, role or *; text) |
#       run (command: sh -c from the project root, in the background)
#   Templates in title/goal/text: {rule} {task} {title} {goal} {note}
#   {output} {count}.
# automations:
#   - name: fix-failing
#     on: gate_failed
#     count: 2
#     do: add_task
#   - name: tell-lead
#     on: task_blocked
#     do: message
#     to: lead
#     text: \"{task} is blocked: {note}\"
#   - name: nightly
#     on: every
#     interval: 30m
#     do: run
#     command: cargo test
#
# reuse_gone: true (default) makes `agent add` (and the lead's agent_add,
#   the board and autoscale) restart a gone agent of the same role and
#   harness that holds no task (same id, name, tab) before adding a new
#   worker-N. `false` always adds new ones; `agent add --fresh` does once.
#
# Agents start with secret-looking variables (*TOKEN*, *SECRET*,
#   *PASSWORD*, *_KEY, AWS_*, GH_*, ...) removed, except the API keys their
#   harness signs in with. env_passthrough lists the ones they still need
#   (names, `*` wildcards allowed):
# env_passthrough: [DATABASE_URL, AWS_*]
#
# `jonggrang up --lead K --workers K1,K2` overrides the agents.
max_agents: 6
tabs:
  - name: team
    layout: main-top
    board: right
  - name: files
    kind: files
  - name: git
    kind: git
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
";

/// The personal team file: `$XDG_CONFIG_HOME/jonggrang/jonggrang.yaml`,
/// else `~/.config/jonggrang/jonggrang.yaml`.
pub fn global_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang").join(TEAM_FILE))
}

/// Where `up`'s team came from.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Project(PathBuf),
    Global(PathBuf),
    /// `--config <path>`.
    File(PathBuf),
    /// No config: the lead alone.
    Default,
}

impl Source {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Source::Project(p) | Source::Global(p) | Source::File(p) => Some(p),
            Source::Default => None,
        }
    }
    pub fn describe(&self) -> String {
        match self {
            Source::Project(p) => format!("project {}", p.display()),
            Source::Global(p) => format!("global {}", p.display()),
            Source::File(p) => p.display().to_string(),
            Source::Default => "built-in (lead only)".into(),
        }
    }
}

/// Which config `up` uses. `flag` is `--config project|global|<path>` (it
/// always wins, and a missing file is an error). Otherwise: both the
/// project and the global file → `ask` (only when `tty`; without a
/// terminal the project file wins); one of them → it; none → the lead alone.
pub fn choose(
    root: &Path,
    flag: Option<&str>,
    tty: bool,
    ask: impl FnOnce(&Path, &Path) -> anyhow::Result<bool>,
) -> anyhow::Result<Source> {
    choose_in(root, global_path(), flag, tty, ask)
}

/// [`choose`] with the global file's path given.
fn choose_in(
    root: &Path,
    global: Option<PathBuf>,
    flag: Option<&str>,
    tty: bool,
    ask: impl FnOnce(&Path, &Path) -> anyhow::Result<bool>,
) -> anyhow::Result<Source> {
    let project = path(root);
    match flag.map(str::trim).filter(|f| !f.is_empty()) {
        Some("project") => {
            if !project.is_file() {
                bail!("--config project: no {}", project.display());
            }
            return Ok(Source::Project(project));
        }
        Some("global") => {
            let g = global.context("--config global: neither $XDG_CONFIG_HOME nor $HOME is set")?;
            if !g.is_file() {
                bail!("--config global: no {}", g.display());
            }
            return Ok(Source::Global(g));
        }
        Some(p) => {
            let f = root.join(p);
            if !f.is_file() {
                bail!("--config {p}: no such file");
            }
            return Ok(Source::File(f));
        }
        None => {}
    }
    let global = global.filter(|g| g.is_file());
    Ok(match (project.is_file(), global) {
        (true, Some(g)) => {
            if tty && !ask(&project, &g)? {
                Source::Global(g)
            } else {
                Source::Project(project)
            }
        }
        (true, None) => Source::Project(project),
        (false, Some(g)) => Source::Global(g),
        (false, None) => Source::Default,
    })
}

/// Ask on the terminal: project (default) or global. `true` = project.
pub fn ask_on_terminal(project: &Path, global: &Path) -> anyhow::Result<bool> {
    use std::io::Write;
    eprint!(
        "Two team configs:\n  1) project  {}\n  2) global   {}\nUse which? [1/2, default 1] ",
        project.display(),
        global.display()
    );
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let a = line.trim().to_lowercase();
    Ok(!(a == "2" || a == "g" || a == "global"))
}

pub fn path(root: &Path) -> PathBuf {
    root.join(TEAM_FILE)
}

impl Team {
    /// The team without any config: the lead (claude) alone in tab `team`
    /// (main-top, board right), then the `files` and `git` tabs.
    pub fn default_team() -> Team {
        Team::parse(EXAMPLE).expect("built-in team parses")
    }

    /// The team at `source` (validated).
    pub fn load_source(source: &Source) -> anyhow::Result<Team> {
        match source.path() {
            None => Ok(Team::default_team()),
            Some(p) => {
                let src =
                    std::fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?;
                Team::parse(&src).with_context(|| format!("in {}", p.display()))
            }
        }
    }

    /// The config file the running team uses: what `up` recorded in
    /// runtime.json, else the project file, else the global one.
    pub fn active_path(root: &Path) -> Option<PathBuf> {
        let recorded = std::fs::read_to_string(crate::link::runtime_file(root))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["team_config"].as_str().map(PathBuf::from))
            .filter(|p| p.is_file());
        recorded
            .or_else(|| Some(path(root)).filter(|p| p.is_file()))
            .or_else(|| global_path().filter(|p| p.is_file()))
    }

    /// `jonggrang.yaml` under `root`, validated; `None` when absent.
    #[allow(dead_code)] // project file only; `up` uses choose + load_source
    pub fn load(root: &Path) -> anyhow::Result<Option<Team>> {
        let p = path(root);
        match std::fs::read_to_string(&p) {
            Ok(src) => Team::parse(&src).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
        }
    }

    /// The running team's config ([`Team::active_path`]), else the default
    /// team (the lead alone). Never prompts.
    pub fn load_or_default(root: &Path) -> anyhow::Result<Team> {
        match Team::active_path(root) {
            Some(p) => Team::load_source(&Source::File(p)),
            None => Ok(Team::default_team()),
        }
    }

    /// Validate and write the team to the file it came from
    /// ([`Team::active_path`]), else the project's `jonggrang.yaml`.
    /// Comments are not kept.
    pub fn save(&self, root: &Path) -> anyhow::Result<()> {
        let src = serde_yaml::to_string(self)?;
        Team::parse(&src)?;
        let p = Team::active_path(root).unwrap_or_else(|| path(root));
        std::fs::write(&p, src).with_context(|| format!("write {}", p.display()))
    }

    /// Parse and validate. Errors name the field and its line.
    pub fn parse(src: &str) -> anyhow::Result<Team> {
        let team: Team = serde_yaml::from_str(src).map_err(|e| match e.location() {
            Some(l) => anyhow::anyhow!("{TEAM_FILE} line {}: {e}", l.line()),
            None => anyhow::anyhow!("{TEAM_FILE}: {e}"),
        })?;
        team.validate(src)?;
        Ok(team)
    }

    fn validate(&self, src: &str) -> anyhow::Result<()> {
        let err = |section: &str, i: usize, field: &str, msg: String| -> anyhow::Error {
            match line_of(src, section, i, field) {
                Some(n) => anyhow::anyhow!("{TEAM_FILE} line {n}: {section}[{i}].{field}: {msg}"),
                None => anyhow::anyhow!("{TEAM_FILE}: {section}[{i}].{field}: {msg}"),
            }
        };
        if self.tabs.is_empty() {
            bail!("{TEAM_FILE}: tabs: at least one tab is needed");
        }
        if self.agents.is_empty() {
            bail!("{TEAM_FILE}: agents: at least one agent is needed");
        }
        if self.max_agents < self.agents.len().max(1) {
            let at = src
                .lines()
                .position(|l| l.starts_with("max_agents:"))
                .map(|n| format!(" line {}", n + 1))
                .unwrap_or_default();
            bail!(
                "{TEAM_FILE}{at}: max_agents: {} is less than the {} agent(s) listed",
                self.max_agents,
                self.agents.len()
            );
        }
        for (i, t) in self.tabs.iter().enumerate() {
            if !valid_name(&t.name) {
                return Err(err("tabs", i, "name", format!("{:?}: {NAME_RULE}", t.name)));
            }
            if self.tabs[..i].iter().any(|o| o.name == t.name) {
                return Err(err(
                    "tabs",
                    i,
                    "name",
                    format!("duplicate tab {:?}", t.name),
                ));
            }
            if t.kind != TabKind::Agents && t.board != Board::None {
                return Err(err(
                    "tabs",
                    i,
                    "board",
                    "only an agents tab can hold the board".into(),
                ));
            }
        }
        // One tab holds the board in total: placed beside agents, or its own tab.
        let placed = self
            .tabs
            .iter()
            .filter(|t| t.kind == TabKind::Agents && t.board != Board::None)
            .count();
        let own = self
            .tabs
            .iter()
            .filter(|t| t.kind == TabKind::Board)
            .count();
        if placed + own != 1 {
            bail!(
                "{TEAM_FILE}: tabs: exactly one tab holds the board \
                 (`board: right|bottom` on one agents tab, or one `kind: board` tab, never both), \
                 found {placed} placed and {own} board tab(s)"
            );
        }
        for (i, a) in self.agents.iter().enumerate() {
            if !valid_agent_name(&a.name) {
                return Err(err(
                    "agents",
                    i,
                    "name",
                    format!("{:?}: {NAME_RULE}", a.name),
                ));
            }
            if self.agents[..i].iter().any(|o| o.name == a.name) {
                return Err(err(
                    "agents",
                    i,
                    "name",
                    format!("duplicate agent {:?}", a.name),
                ));
            }
            if Role::parse(&a.role).is_none() {
                return Err(err(
                    "agents",
                    i,
                    "role",
                    format!("{:?}: use lead, worker or reviewer", a.role),
                ));
            }
            if a.role() == Role::Lead && self.agents[..i].iter().any(|o| o.role() == Role::Lead) {
                return Err(err("agents", i, "role", "at most one lead".into()));
            }
            if !crate::setup::KINDS.contains(&a.harness.as_str()) {
                return Err(err(
                    "agents",
                    i,
                    "harness",
                    format!(
                        "unknown harness {:?}: use {}",
                        a.harness,
                        jg_hook::harness::or_list()
                    ),
                ));
            }
            match self.tabs.iter().find(|t| t.name == a.tab) {
                None => {
                    return Err(err("agents", i, "tab", format!("no tab named {:?}", a.tab)));
                }
                Some(t) if t.kind != TabKind::Agents => {
                    return Err(err(
                        "agents",
                        i,
                        "tab",
                        format!("tab {:?} is a {:?} tab, not an agents tab", a.tab, t.kind),
                    ));
                }
                Some(_) => {}
            }
        }
        self.validate_autoscale(src)?;
        self.validate_env_passthrough(src)?;
        crate::automate::validate(&self.automations, src)?;
        Ok(())
    }

    /// The `autoscale:` block, when the file sets one (a block equal to the
    /// default was never written, so it is not held against `max_agents`).
    fn validate_env_passthrough(&self, src: &str) -> anyhow::Result<()> {
        for (i, n) in self.env_passthrough.iter().enumerate() {
            let ok = !n.is_empty()
                && n.chars().any(|c| c != '*')
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*');
            if !ok {
                let at = src
                    .lines()
                    .position(|l| l.starts_with("env_passthrough:"))
                    .map(|l| format!(" line {}", l + 1))
                    .unwrap_or_default();
                bail!(
                    "{TEAM_FILE}{at}: env_passthrough[{i}]: {n:?} is not a variable name \
                     (letters, digits, `_`, `*` wildcards)"
                );
            }
        }
        Ok(())
    }

    fn validate_autoscale(&self, src: &str) -> anyhow::Result<()> {
        if self.autoscale.is_default() {
            return Ok(());
        }
        let a = &self.autoscale;
        let err = |field: &str, msg: String| -> anyhow::Error {
            match key_line(src, "autoscale", field) {
                Some(n) => anyhow::anyhow!("{TEAM_FILE} line {n}: autoscale.{field}: {msg}"),
                None => anyhow::anyhow!("{TEAM_FILE}: autoscale.{field}: {msg}"),
            }
        };
        if a.harnesses.is_empty() {
            bail!(err("harnesses", "at least one harness is needed".into()));
        }
        if let Some(bad) = a
            .harnesses
            .iter()
            .find(|h| !crate::setup::KINDS.contains(&h.as_str()))
        {
            return Err(err(
                "harnesses",
                format!("unknown harness {bad:?}: use {}", jg_hook::harness::or_list()),
            ));
        }
        if a.idle_secs < 1 {
            bail!(err("idle_secs", "must be at least 1".into()));
        }
        // Workers fit beside the lead(s): min_workers must leave the team possible.
        let leads = self
            .agents
            .iter()
            .filter(|s| s.role() == Role::Lead)
            .count();
        let room = self.max_agents.saturating_sub(leads);
        if a.min_workers > room {
            bail!(err(
                "min_workers",
                format!(
                    "{} is more than the {room} worker slot(s) under max_agents {}",
                    a.min_workers, self.max_agents
                )
            ));
        }
        Ok(())
    }

    /// Where new agents go: agent add's default tab, autoscale (it adds
    /// through agent add), and `--lead` / `--workers`. The agents tab that
    /// holds the board, else the first agents tab. A `kind: board` tab is
    /// the board by itself, so it is never this tab.
    pub fn agents_tab(&self) -> Option<&TabSpec> {
        self.tabs
            .iter()
            .find(|t| t.kind == TabKind::Agents && t.board != Board::None)
            .or_else(|| self.tabs.iter().find(|t| t.kind == TabKind::Agents))
    }

    /// `--lead K` / `--workers K1,K2` replace the agents: lead (unless
    /// `none`) and worker-1.. in [`Team::agents_tab`].
    pub fn with_agents_from_flags(
        mut self,
        lead: Option<&str>,
        workers: Option<&[String]>,
    ) -> anyhow::Result<Team> {
        if lead.is_none() && workers.is_none() {
            return Ok(self);
        }
        let default = ["claude".to_string(), "pi".to_string()];
        let members =
            crate::orchestrate::plan_team(lead.unwrap_or("claude"), workers.unwrap_or(&default))?;
        let tab = self
            .agents_tab()
            .map(|t| t.name.clone())
            .context("the team has no agents tab for --lead/--workers")?;
        self.agents = members
            .into_iter()
            .map(|m| AgentSpec {
                name: m.name,
                role: m.role.as_str().into(),
                harness: m.kind,
                tab: tab.clone(),
            })
            .collect();
        // Flags asking for more agents than max_agents raise it.
        self.max_agents = self.max_agents.max(self.agents.len());
        Ok(self)
    }

    /// Drop the `files` tabs (`up --no-files`).
    pub fn without_files(mut self) -> Team {
        self.tabs.retain(|t| t.kind != TabKind::Files);
        self
    }

    /// The agents of `tab`, in file order.
    #[allow(dead_code)] // for later tasks (agent add, layout)
    pub fn agents_in<'a>(&'a self, tab: &'a str) -> impl Iterator<Item = &'a AgentSpec> + 'a {
        self.agents.iter().filter(move |a| a.tab == tab)
    }
}

const NAME_RULE: &str = "use lowercase letters, digits and '-' (at most 32, not a<digits>)";

fn valid_name(s: &str) -> bool {
    valid_agent_name(s)
}

/// 1-based line of `field` in the `i`-th item of the top-level list
/// `section` (best effort: plain block-style YAML as in [`EXAMPLE`]).
fn line_of(src: &str, section: &str, i: usize, field: &str) -> Option<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim_end() == format!("{section}:"))?;
    let mut item: Option<usize> = None;
    let mut item_line = None;
    for (n, l) in lines.iter().enumerate().skip(start + 1) {
        let t = l.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !l.starts_with(' ') && !l.starts_with('-') {
            break; // next top-level key
        }
        let body = if let Some(rest) = t.strip_prefix("- ") {
            item = Some(item.map_or(0, |k| k + 1));
            if item == Some(i) {
                item_line = Some(n + 1);
            }
            rest
        } else {
            t
        };
        if item == Some(i) && body.starts_with(&format!("{field}:")) {
            return Some(n + 1);
        }
        if item.is_some_and(|k| k > i) {
            break;
        }
    }
    item_line
}

/// 1-based line of `field:` under the top-level mapping `section` (best
/// effort, as [`line_of`]).
pub(crate) fn key_line(src: &str, section: &str, field: &str) -> Option<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.trim_end() == format!("{section}:"))?;
    for (n, l) in lines.iter().enumerate().skip(start + 1) {
        let t = l.trim_start();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !l.starts_with(' ') {
            break; // next top-level key
        }
        if t.starts_with(&format!("{field}:")) {
            return Some(n + 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXAMPLE is a const (written by init, parsed as the default team), so
    /// its harness list is text: it must name every available harness, and
    /// errors name them through the registry.
    #[test]
    fn example_and_errors_name_every_harness() {
        let line = EXAMPLE
            .lines()
            .find(|l| l.trim_start_matches('#').trim_start().starts_with("harness:"))
            .expect("harness line");
        let listed: Vec<&str> = line.split(':').nth(1).unwrap().split('|').map(str::trim).collect();
        assert_eq!(listed, jg_hook::harness::KINDS, "{line}");
        let bad = "tabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: nosuch\n    tab: team\n";
        let err = Team::parse(bad).unwrap_err().to_string();
        assert!(err.contains(&jg_hook::harness::or_list()), "{err}");
    }

    /// The commented `automations:` example in EXAMPLE, uncommented, is a
    /// valid block (one rule per trigger kind it shows).
    #[test]
    fn env_passthrough_parses_and_validates() {
        let t = Team::parse(&format!(
            "{EXAMPLE}env_passthrough: [DATABASE_URL, AWS_*]\n"
        ))
        .unwrap();
        assert_eq!(t.env_passthrough, ["DATABASE_URL", "AWS_*"]);
        assert!(Team::default_team().env_passthrough.is_empty());
        for bad in ["\"A B\"", "\"*\"", "\"\"", "FOO=1"] {
            let e = Team::parse(&format!("{EXAMPLE}env_passthrough: [{bad}]\n"))
                .unwrap_err()
                .to_string();
            assert!(e.contains("env_passthrough[0]"), "{bad}: {e}");
        }
        // Commented in EXAMPLE, and valid when uncommented.
        let line = EXAMPLE
            .lines()
            .find(|l| l.starts_with("# env_passthrough:"))
            .expect("documented");
        Team::parse(&format!("{EXAMPLE}{}\n", &line[2..])).unwrap();
    }

    #[test]
    fn example_automations_block_is_valid() {
        let lines: Vec<&str> = EXAMPLE.lines().collect();
        let start = lines.iter().position(|l| *l == "# automations:").expect("block");
        let block: Vec<&str> = lines[start..]
            .iter()
            .take_while(|l| l.len() > 1)
            .map(|l| l.strip_prefix("# ").unwrap_or(l))
            .collect();
        let src = format!("{EXAMPLE}{}\n", block.join("\n"));
        let t = Team::parse(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let names: Vec<&str> = t.automations.rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["fix-failing", "tell-lead", "nightly"]);
    }

    /// Both files and a terminal: the answer picks; no terminal: the
    /// project file, without asking.
    #[test]
    fn both_configs_ask_only_on_a_terminal() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("global.yaml");
        std::fs::write(path(d.path()), EXAMPLE).unwrap();
        std::fs::write(&g, EXAMPLE).unwrap();
        let pick = |tty, answer: bool| {
            let mut asked = false;
            let s = choose_in(d.path(), Some(g.clone()), None, tty, |p, gl| {
                assert_eq!((p, gl), (path(d.path()).as_path(), g.as_path()));
                asked = true;
                Ok(answer)
            })
            .unwrap();
            (s, asked)
        };
        assert_eq!(pick(true, true), (Source::Project(path(d.path())), true));
        assert_eq!(pick(true, false), (Source::Global(g.clone()), true));
        assert_eq!(pick(false, false), (Source::Project(path(d.path())), false));
        // A flag never asks.
        let s = choose_in(d.path(), Some(g.clone()), Some("global"), true, |_, _| {
            panic!("asked despite --config")
        });
        assert_eq!(s.unwrap(), Source::Global(g));
    }

    #[test]
    fn default_team_is_the_lead_alone() {
        let t = Team::default_team();
        assert_eq!(t.max_agents, DEFAULT_MAX_AGENTS);
        assert_eq!(t.agents.len(), 1);
        assert_eq!(t.agents[0].role(), Role::Lead);
        assert!(t.autoscale == Autoscale::default() && !t.autoscale.enabled);
        assert!(!serde_yaml::to_string(&t).unwrap().contains("autoscale"));
    }

    #[test]
    fn autoscale_block_parses_and_its_errors_name_the_line() {
        let src = "max_agents: 3
tabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\nautoscale:\n  enabled: true\n  min_workers: 2\n  harnesses: [pi]\n  idle_secs: 60\n";
        let t = Team::parse(src).unwrap();
        assert_eq!(
            t.autoscale,
            Autoscale {
                enabled: true,
                min_workers: 2,
                harnesses: vec!["pi".into()],
                idle_secs: 60,
            }
        );
        assert!(serde_yaml::to_string(&t).unwrap().contains("autoscale:"));
        // min_workers must fit beside the lead (3 - 1 = 2 slots): line 12.
        let e = Team::parse(&src.replace("min_workers: 2", "min_workers: 3"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("line 12") && e.contains("autoscale.min_workers") && e.contains("2 worker"),
            "{e}"
        );
        assert_eq!(key_line(src, "autoscale", "idle_secs"), Some(14));
        assert_eq!(key_line(src, "autoscale", "nowhere"), None);
    }

    #[test]
    fn a_board_tab_holds_the_board_and_agents_stay_on_an_agents_tab() {
        let src = "\
tabs:
  - name: team
    layout: columns
  - name: board
    kind: board
  - name: files
    kind: files
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
";
        let t = Team::parse(src).unwrap();
        assert_eq!(t.tabs[1].kind, TabKind::Board);
        assert_eq!(t.tabs[1].board, Board::None);
        assert_eq!(t.agents_tab().map(|x| x.name.as_str()), Some("team"));
        let flagged = t
            .clone()
            .with_agents_from_flags(Some("pi"), Some(&["claude".into()]))
            .unwrap();
        assert!(flagged.agents.iter().all(|a| a.tab == "team"));
        assert_eq!(flagged.agents[0].harness, "pi");
        let again = Team::parse(&serde_yaml::to_string(&t).unwrap()).unwrap();
        assert_eq!(again, t);

        let both = "tabs:\n  - name: team\n    board: right\n  - name: board\n    kind: board\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";
        let e = Team::parse(both).unwrap_err().to_string();
        assert!(
            e.contains("exactly one tab") && e.contains("never both"),
            "{e}"
        );

        let two = "tabs:\n  - name: b1\n    kind: board\n  - name: b2\n    kind: board\n  - name: team\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";
        let e = Team::parse(two).unwrap_err().to_string();
        assert!(e.contains("2 board tab"), "{e}");

        let none = "tabs:\n  - name: team\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";
        let e = Team::parse(none).unwrap_err().to_string();
        assert!(e.contains("exactly one tab"), "{e}");

        let field = "tabs:\n  - name: team\n  - name: board\n    kind: board\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n";
        let e = Team::parse(field).unwrap_err().to_string();
        assert!(
            e.contains("tabs[1].board") && e.contains("only an agents tab"),
            "{e}"
        );

        let e = Team::parse(&src.replace("tab: team", "tab: board"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("not an agents tab"), "{e}");
    }
}
