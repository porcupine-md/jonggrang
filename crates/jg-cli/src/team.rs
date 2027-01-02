//! The team file `jonggrang.yaml` at the project root (committed, shared):
//! which tabs `up` opens and which agents run where.
//!
//! ```yaml
//! placement: tab         # tab (a tab per worker/reviewer, default) | role | pane
//! tabs:
//!   - name: team
//!     layout: main-top   # rows | columns | grid | main-top | main-left
//!     board: right       # right | bottom | none
//!   - name: files
//!     kind: files        # agents (default) | files | changes | git | board
//!                        # the board is one agents tab's `board:`, or
//!                        # exactly one `kind: board` tab, never both
//! agents:
//!   - name: lead
//!     role: lead         # lead | worker | reviewer (at most one lead)
//!     harness: claude    # claude | pi | codex | opencode (or a profile's)
//!     tab: team
//!     model: opus        # optional, the harness's model form
//!     effort: high       # optional: off|minimal|low|medium|high|xhigh|max
//!     profile: deep      # optional: harness/model/effort from `profiles:`
//! profiles:              # optional: named harness + model + effort
//!   deep: {harness: pi, model: openai/gpt-5.5, effort: high}
//! autoscale:            # optional: the board sizes the team (off by default)
//!   enabled: true
//!   min_workers: 1
//!   harnesses: [claude, pi]
//!   idle_secs: 300
//! reuse_gone: true      # agent add restarts a gone agent first (default)
//! auto_restart_stale: true   # restart idle agents left on a replaced binary
//! fresh_after_task: true     # restart a worker fresh after each accepted task
//! resume_agents: true        # `up` resumes agents' own conversations after a crash/reboot
//! fresh_after_task_min: 20   # ... only when its context is at 20 % or more
//! fresh_after_reviews: 0     # restart a reviewer after N reviews (0 = off)
//! restart_fresh_above: 70    # a gone worker above 70 % context restarts fresh
//! prune_gone_after: 30       # forget gone workers with no task after 30 min (0 = never)
//! session_summary: true      # write a summary when every task is done
//! env_passthrough: [DATABASE_URL, AWS_*]   # secrets agents may still see
//! ```
//!
//! Without the file `up` uses [`Team::default_team`]. Agent names become
//! display names; ids are assigned when the team starts.
use anyhow::{bail, Context};
use jg_hook::harness::Effort;
use jg_proto::{valid_agent_name, Role};
use jg_runtime::layout::{Board, Preset};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub mod apply;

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
    /// The Changes view: recent task commits and the uncommitted diff.
    Changes,
    /// The board TUI, full-size: this tab is the board, so `board:` stays none.
    Board,
    /// The Issues view: the repository's open issues, pickup, pull requests.
    Issues,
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
    /// Made by the agents' placement or `agent place` at run time (see
    /// `crate::placement`): never written to the file.
    #[serde(skip)]
    pub synthetic: bool,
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
    /// Empty in the file when `profile` gives it ([`Team::parse`] fills it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub harness: String,
    pub tab: String,
    /// Model, in the harness's own form (`opus`, `openai/gpt-5.5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Thinking effort: off | minimal | low | medium | high | xhigh | max.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// A `profiles:` name: harness, model and effort come from it unless
    /// set here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Reviewers only: the review lane it works (`code` by default, e.g.
    /// `security`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// Workers and reviewers: overrides the team's `placement` (`pane`
    /// places it in `tab`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::placement::Placement>,
}

impl AgentSpec {
    pub fn role(&self) -> Role {
        Role::parse(&self.role).unwrap_or(Role::Worker)
    }

    /// Model, effort and profile, as the ledger records them.
    pub fn model(&self) -> jg_core::AgentModel {
        jg_core::AgentModel {
            model: self.model.clone(),
            effort: self.effort.clone(),
            profile: self.profile.clone(),
            focus: self.focus.clone(),
        }
    }
}

/// One `profiles:` entry: a harness with a model and effort.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What an agent runs: harness plus model, effort and profile (resolved
/// from a profile and/or explicit values, checked against the harness).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub harness: String,
    pub model: jg_core::AgentModel,
}

/// `pi gpt-5.5@high`, or the bare harness without a model or effort.
pub fn kind_label(kind: &str, m: &jg_core::AgentModel) -> String {
    match m.label() {
        l if l.is_empty() => kind.to_string(),
        l => format!("{kind} {l}"),
    }
}

/// An agent's name as the board shows it: a reviewer with a focus other
/// than `code` gets it in brackets (`reviewer-2 [security]`).
pub fn shown_name(name: &str, m: Option<&jg_core::AgentModel>) -> String {
    match m.and_then(|m| m.focus.as_deref()) {
        Some(f) if f != jg_proto::DEFAULT_LANE => format!("{name} [{f}]"),
        _ => name.to_string(),
    }
}

/// Parse an effort level, if given.
pub fn parse_effort(e: Option<&str>) -> anyhow::Result<Option<Effort>> {
    e.map(|e| Effort::parse(e).map_err(|x| anyhow::anyhow!("{x}")))
        .transpose()
}

/// Check that `harness` is available and can run `model` at `effort`.
pub fn check_selection(
    harness: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> anyhow::Result<()> {
    if !crate::setup::KINDS.contains(&harness) {
        bail!(
            "unknown harness {harness:?}: use {}",
            jg_hook::harness::or_list()
        );
    }
    let e = parse_effort(effort)?;
    jg_hook::harness::check_model(harness, model, e).map_err(|x| anyhow::anyhow!("{x}"))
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
    /// Where workers' and reviewers' panes go: `tab` (default: a tab each,
    /// named after the agent), `role` (a `workers` and a `reviewers` tab)
    /// or `pane` (the agents tab their entry names, shared). The lead
    /// stays in its tab with the board. See `crate::placement`.
    #[serde(
        default,
        skip_serializing_if = "crate::placement::Placement::is_default"
    )]
    pub placement: crate::placement::Placement,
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
    /// The `ci:` block (see `crate::ci`, docs/ci.md); left out of the file
    /// and of `up --json` while it is the default (react off).
    #[serde(default, skip_serializing_if = "crate::ci::Config::is_default")]
    pub ci: crate::ci::Config,
    /// `agent add` (CLI, the lead's agent_add, the board, autoscale) first
    /// restarts a gone agent of the same role and harness that holds no
    /// task instead of adding a new one. On by default (then left out of
    /// the file); `--fresh` / `fresh: true` skips it for one call.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub reuse_gone: bool,
    /// After a reinstall the board restarts idle agents still running the
    /// old binary (see `crate::restale`). On by default (then left out).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub auto_restart_stale: bool,
    /// After a worker's task is accepted (done, or waiting in approval) the
    /// board restarts it with a fresh session before it takes another task
    /// (see `crate::watchdog::fresh`). On by default (then left out).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub fresh_after_task: bool,
    /// `up` starting a team whose agents' panes are gone (server died,
    /// reboot, stopped session) resumes each agent's own recorded
    /// conversation where its harness can (docs/teams.md "Automatic
    /// resume"). On by default (then left out); `up --fresh` opts out once.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub resume_agents: bool,
    /// Context use (percent) below which `fresh_after_task` skips the
    /// restart, so a tiny task does not pay for one. Default 20 (left out).
    #[serde(
        default = "default_fresh_min",
        skip_serializing_if = "is_default_fresh_min"
    )]
    pub fresh_after_task_min: u8,
    /// Restart a reviewer with a fresh session after this many reviews
    /// (approved or rejected lanes). 0, the default, is off (left out).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fresh_after_reviews: u32,
    /// Restarting a gone worker whose last context use (percent) was above
    /// this starts it fresh: its task gets a handoff note and the lead is
    /// told why. Default 70 (left out); 100 = never.
    #[serde(
        default = "default_restart_fresh_above",
        skip_serializing_if = "is_default_restart_fresh_above"
    )]
    pub restart_fresh_above: u8,
    /// Tokens of prompt that count as 100 % context use for every context
    /// rule and the board's bar, for every agent. Left out (the default),
    /// each agent's budget is its model's real window
    /// ([`jg_hook::resolve_budget`]: reported by the harness, else told by
    /// the model id, else stepped up past the prompt, else 200000).
    /// `JG_CONTEXT_WINDOW` overrides it.
    #[serde(
        default = "default_context_budget",
        skip_serializing_if = "is_default_context_budget"
    )]
    pub context_budget: u32,
    /// Minutes after which the board forgets a gone worker that holds no
    /// task (its name is free again). Default 30 (left out); 0 = never.
    #[serde(
        default = "default_prune_gone_after",
        skip_serializing_if = "is_default_prune_gone_after"
    )]
    pub prune_gone_after: u32,
    /// When every task is done the board writes a session summary to
    /// `.jonggrang/reports/`, sends it to the lead and shows it on the board
    /// (see `crate::automate::summary_tick`). On by default (then left out).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub session_summary: bool,
    /// Secret-looking environment variables agents still get (names, `*`
    /// wildcards allowed). Every other one is removed from agent panes,
    /// except what the agent's harness needs to authenticate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_passthrough: Vec<String>,
    /// Named harness + model + effort (`profile:` on an agent, a task's
    /// `profile`, an autoscale `harnesses` entry).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, Profile>,
    /// The `review:` block: which review lanes a task needs (default
    /// `required: [code]`; then left out of the file).
    #[serde(default, skip_serializing_if = "jg_proto::ReviewConfig::is_default")]
    pub review: jg_proto::ReviewConfig,
    /// The `defaults:` block: `accept`, the gate for tasks that bring none
    /// (GitHub issues without an `accept:` line). Left out while empty.
    #[serde(default, skip_serializing_if = "crate::github::Defaults::is_default")]
    pub defaults: crate::github::Defaults,
    /// The `github:` block (`close_issues`), see `crate::github`. Left out
    /// while it is the default.
    #[serde(default, skip_serializing_if = "crate::github::Config::is_default")]
    pub github: crate::github::Config,
    /// `forge: github|gitlab`: which forge CLI (gh, glab) CI reactions and
    /// issue import use. Unset: detected from the origin remote (see
    /// `crate::forge` and docs/forges.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<crate::forge::Kind>,
    /// The `gate:` block (`isolate_on_fail`, `isolate_env`, `isolate_copy`), see `jg_core::gate::isolate`. Left out while it is the default.
    #[serde(default, skip_serializing_if = "jg_core::gate::GateConfig::is_default")]
    pub gate: jg_core::gate::GateConfig,
    /// The `watchdog:` block (see `crate::watchdog`). Left out of the file
    /// while it is the default.
    #[serde(default, skip_serializing_if = "crate::watchdog::Config::is_default")]
    pub watchdog: crate::watchdog::Config,
    /// The `notify:` block, see `crate::notify`. Left out while empty.
    #[serde(default, skip_serializing_if = "crate::notify::Config::is_default")]
    pub notify: crate::notify::Config,
    /// The `bot:` block (see `crate::bot`, docs/bot.md). Absent: no bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<crate::bot::Config>,
    /// `large_read_lines: N`: a whole-file read of more lines gets a hint
    /// to search or read a part (default 800, 0 = off). Read by the hook
    /// (`jg_hook` large-read-hint, docs/guards.md); left out while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_read_lines: Option<usize>,
    /// The `projects:` block (`clone_dir`, where `jonggrang projects clone`
    /// puts repositories; see `crate::projects::clone`). Read from the
    /// global file; left out while it is the default.
    #[serde(default, skip_serializing_if = "ProjectsConfig::is_default")]
    pub projects: ProjectsConfig,
    /// The `branch:` block (`base`, where `jonggrang branch` and issue
    /// pickup start a new branch; see `crate::clone`). Left out while it is
    /// the default.
    #[serde(default, skip_serializing_if = "BranchConfig::is_default")]
    pub branch: BranchConfig,
    /// The `ask:` block: what `up --ask` still prompts for. Left out while
    /// it is the default.
    #[serde(default, skip_serializing_if = "AskConfig::is_default")]
    pub ask: AskConfig,
}

/// The `ask:` block of a team file (docs/config.md#ask-mode).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskConfig {
    /// With `up --ask`, agents run jonggrang's own MCP tools without a
    /// permission prompt (`jg_hook::harness::ask_allow_args`). `false`:
    /// they ask for those too. Default `true`.
    #[serde(default = "yes")]
    pub allow_jonggrang_tools: bool,
}

impl Default for AskConfig {
    fn default() -> Self {
        AskConfig {
            allow_jonggrang_tools: true,
        }
    }
}

impl AskConfig {
    pub fn is_default(&self) -> bool {
        *self == AskConfig::default()
    }
}

/// The `projects:` block of a team file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectsConfig {
    /// Folder `projects clone` clones into (`~` is $HOME). Unset:
    /// `~/workspaces`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_dir: Option<String>,
}

/// The `branch:` block of a team file (docs/branches.md#the-base-branch).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchConfig {
    /// Branch a new branch starts from and its pull request goes into.
    /// Unset: the remote's default branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

impl BranchConfig {
    pub fn is_default(&self) -> bool {
        *self == BranchConfig::default()
    }
}

impl ProjectsConfig {
    pub fn is_default(&self) -> bool {
        *self == ProjectsConfig::default()
    }
}

fn yes() -> bool {
    true
}

/// Default `fresh_after_task_min`.
pub const DEFAULT_FRESH_MIN: u8 = 20;

fn default_fresh_min() -> u8 {
    DEFAULT_FRESH_MIN
}

fn is_default_fresh_min(n: &u8) -> bool {
    *n == DEFAULT_FRESH_MIN
}

/// Default `restart_fresh_above`.
pub const DEFAULT_RESTART_FRESH_ABOVE: u8 = 70;

fn default_restart_fresh_above() -> u8 {
    DEFAULT_RESTART_FRESH_ABOVE
}

fn is_default_restart_fresh_above(n: &u8) -> bool {
    *n == DEFAULT_RESTART_FRESH_ABOVE
}

/// `context_budget` when the file leaves it out (tokens): the value is then
/// not explicit, and each agent's budget comes from its model
/// ([`jg_hook::resolve_budget`]); this is only the last fallback.
pub const DEFAULT_CONTEXT_BUDGET: u32 = 200_000;

fn default_context_budget() -> u32 {
    DEFAULT_CONTEXT_BUDGET
}

fn is_default_context_budget(n: &u32) -> bool {
    *n == DEFAULT_CONTEXT_BUDGET
}

/// Default `prune_gone_after` (minutes).
pub const DEFAULT_PRUNE_GONE_AFTER: u32 = 30;

fn default_prune_gone_after() -> u32 {
    DEFAULT_PRUNE_GONE_AFTER
}

fn is_default_prune_gone_after(n: &u32) -> bool {
    *n == DEFAULT_PRUNE_GONE_AFTER
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_yes(b: &bool) -> bool {
    *b
}

/// Commented example `jonggrang up` writes when there is no team file:
/// the lead alone (it adds workers as the plan needs them). Its harness
/// list comes from the registry ([`jg_hook::harness::KINDS`]), so it names
/// every available harness as adapters are turned on. Use it as a `&str`
/// (`&EXAMPLE`, `EXAMPLE.text()`) or in `format!` (`{EXAMPLE}`).
pub const EXAMPLE: Example = Example;

/// See [`EXAMPLE`].
pub struct Example;

impl Example {
    pub fn text(&self) -> &'static str {
        static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        TEXT.get_or_init(|| {
            EXAMPLE_TEMPLATE.replace("@HARNESSES@", &jg_hook::harness::KINDS.join(" | "))
        })
    }
}

impl std::ops::Deref for Example {
    type Target = str;
    fn deref(&self) -> &str {
        self.text()
    }
}

impl std::fmt::Display for Example {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

const EXAMPLE_TEMPLATE: &str = "\
# jonggrang team: what `jonggrang up` starts. Commit this file.
# A personal default for every project can live in
# ~/.config/jonggrang/jonggrang.yaml ($XDG_CONFIG_HOME), same format; with
# both, `up` asks which to use (or pass --config project|global|<path>).
#
# max_agents: the most agents the team may have, the lead included. The lead
#   starts alone and adds workers sized to the parallel work (agent_add, or
#   `jonggrang agent add`), up to this many.
# placement: where workers' and reviewers' panes go (the lead stays in its
#   tab with the board):
#   tab  (default) a tab each, named after the agent
#   role a `workers` tab and a `reviewers` tab (laid out by a tab of that
#        name below, else grid)
#   pane the agents tab their entry names, shared, laid out by its layout
#   An agent's own `placement:` overrides it; `jonggrang agent place` (the
#   lead's agent_place) moves running agents. Tab order: the main tab,
#   workers by number, reviewers, files, changes, git, issues, hidden.
# tabs: one per candi tab, in order.
#   name:   unique; lowercase letters, digits and '-'
#   kind:   agents (default) | files (file viewer) | changes (task commits
#           and the uncommitted diff) | git (git view) | issues (open
#           issues: pickup, pull requests) | board (the board TUI,
#           full-size, one such tab at most)
#   layout: rows | columns | grid | main-top | main-left (agents tabs)
#   board:  right | bottom | none. Exactly one tab holds the board: an
#           agents tab with `board: right|bottom`, or one `kind: board` tab,
#           never both. A `kind: board` tab does not set `board:`.
# agents: the agents `up` starts, one pane each.
#   name:    display name, unique (lowercase letters, digits, '-')
#   role:    lead | worker | reviewer; at most one lead
#   harness: @HARNESSES@
#   tab:     an agents tab above (where it runs with `placement: pane`)
#   placement: optional, tab | role | pane for this agent
#   model:   optional, in the harness's form (claude: opus; pi: provider/id;
#            codex: gpt-5.5; opencode: provider/model)
#   effort:  optional thinking effort: off | minimal | low | medium | high |
#            xhigh | max (a harness refuses levels it cannot express:
#            claude low..max, codex and opencode off..xhigh, pi all)
#   profile: optional, a name under profiles: (harness, model and effort
#            come from it; the agent's own fields override)
# Any harness can be lead, worker or reviewer.
#
# profiles: named harness + model + effort. `agent add --profile P`, a
#   task's `profile` (only agents of that profile take it) and autoscale
#   `harnesses` entries use them.
# profiles:
#   deep: {harness: pi, model: openai/gpt-5.5, effort: high}
#   quick: {harness: claude, model: sonnet, effort: low}
#
# autoscale: let the board size the team (off by default). A round with ready
#   worker tasks whose paths are disjoint adds workers up to max_agents (the
#   harnesses in turn, balanced; a task's `agent` or `profile` picks its
#   own; `harnesses` may list profile names too), and workers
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
# watchdog: the board watches agents that hold a task (on by default). An
#   agent is stuck when its context reaches context_handoff %, when it works
#   for stuck_minutes with rising tokens but no edit, task call or message,
#   or when the same tool call fails 3 times. The board nudges it, then
#   requeues and restarts it (no edits) or asks it to hand off (edits).
# watchdog:
#   enabled: true
#   stuck_minutes: 15
#   context_handoff: 90
#
# reuse_gone: true (default) makes `agent add` (and the lead's agent_add,
#   the board and autoscale) restart a gone agent of the same role and
#   harness that holds no task (same id, name, tab) before adding a new
#   worker-N. `false` always adds new ones; `agent add --fresh` does once.
#
# auto_restart_stale: true (default): after jonggrang is reinstalled the
#   board restarts each idle worker/reviewer still on the old binary (same
#   id, name, harness, tab), a busy one once its task is out of its hands,
#   and tells the lead; the lead is only told how to reconnect its own.
#
# fresh_after_task: true (default): once a worker's task is accepted (done,
#   or waiting in approval) and the worker is idle, the board restarts it
#   with a fresh session (same id, name, harness, model, tab) before it takes
#   another task. Skipped while its context is under fresh_after_task_min
#   (default 20 %). fresh_after_reviews: N restarts a reviewer after N
#   reviews (default 0, off). The lead is never restarted.
#
# resume_agents: true (default): when `up` starts a team whose agents'
#   panes are gone (the server died, a reboot, a stopped session), each
#   agent with a recorded session comes back with its own conversation
#   (claude, codex, opencode, pi). false, or `up --fresh`: always fresh.
#
# restart_fresh_above: 70 (default): restarting a gone worker whose last
#   context use was above 70 % starts it fresh: its task, if any, stays its
#   own with a handoff note, and the lead is told why. 100 = never.
#
# context_budget: (default: each model's own window) the prompt tokens
#   that count as 100 % context use for the watchdog, checkpoint,
#   fresh-restart rules and the board's bar. Unset, jonggrang uses the
#   window the harness reports, else the model id's (opus[1m] = 1M), else
#   200000, stepping up to 1M once a prompt outgrows 200k. Set it to cap
#   every agent lower (e.g. 200000 on 1M models). JG_CONTEXT_WINDOW
#   overrides it.
#
# prune_gone_after: 30 (default): the board forgets a gone worker that holds
#   no task after 30 minutes, so its name is free again. 0 = never.
#
# session_summary: true (default): when every task is done the board writes
#   .jonggrang/reports/<time>.md (tasks, commits, time, tokens, open
#   follow-ups), sends it to the lead and shows it on the board until you
#   press s there. `false` turns it off.
#
# gate: a gate that fails in the shared tree runs again in a temporary
#   git worktree at HEAD with only the task's files (on by default). It
#   passes there: the failure came from other work, and the task is done.
# gate:
#   isolate_on_fail: true
#   isolate_env: [\"CARGO_TARGET_DIR={root}/target\"]
#   isolate_copy: [\".jonggrang/*.py\", \".jonggrang/*.sh\"]
#
# defaults: accept is the gate for tasks that bring none, such as GitHub
#   issues without an `accept:` line (`task import --github`).
# defaults:
#   accept: cargo test
#
# branch: base is the branch `jonggrang branch` and `issues pickup` start a
#   new branch from, and the target of its pull request. Default: the
#   remote's default branch. `--base` overrides it.
# branch:
#   base: develop
#
# github: close_issues: true closes an imported issue when its task is
#   done. Off by default: the issue only gets a comment.
# github:
#   close_issues: true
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
  - name: changes
    kind: changes
  - name: git
    kind: git
  - name: issues
    kind: issues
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
    /// (main-top, board right), then the `files`, `changes` and `git` tabs.
    pub fn default_team() -> Team {
        Team::parse(&EXAMPLE).expect("built-in team parses")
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
        let src = serde_yaml::to_string(&self.compacted())?;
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
        let mut team = team;
        team.resolve_profiles();
        team.validate(src)?;
        Ok(team)
    }

    /// Fill each agent's harness, model and effort from its profile where
    /// the agent leaves them out. An unknown profile is left for
    /// [`Team::validate`] to report.
    fn resolve_profiles(&mut self) {
        for a in &mut self.agents {
            let Some(p) = a.profile.as_ref().and_then(|n| self.profiles.get(n)) else {
                continue;
            };
            if a.harness.is_empty() {
                a.harness = p.harness.clone();
            }
            if a.model.is_none() {
                a.model = p.model.clone();
            }
            if a.effort.is_none() {
                a.effort = p.effort.clone();
            }
        }
    }

    /// The team as written to the file: fields an agent inherits from its
    /// profile are left out again, so editing the profile changes it.
    pub(crate) fn compacted(&self) -> Team {
        let mut t = self.clone();
        t.tabs.retain(|x| !x.synthetic);
        for a in &mut t.agents {
            let Some(p) = a.profile.as_ref().and_then(|n| self.profiles.get(n)) else {
                continue;
            };
            if a.harness == p.harness {
                a.harness.clear();
            }
            if a.model == p.model {
                a.model = None;
            }
            if a.effort == p.effort {
                a.effort = None;
            }
        }
        t
    }

    /// Harness, model, effort and profile for a new agent: `profile`'s
    /// values (it must exist), overridden by the explicit ones; harness
    /// defaults to claude. Checked against the harness.
    pub fn select(
        &self,
        harness: Option<&str>,
        model: Option<&str>,
        effort: Option<&str>,
        profile: Option<&str>,
    ) -> anyhow::Result<Selection> {
        let blank = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        let prof = match blank(profile) {
            Some(n) => {
                let p = self.profiles.get(&n).with_context(|| {
                    let names: Vec<&str> = self.profiles.keys().map(String::as_str).collect();
                    if names.is_empty() {
                        format!("unknown profile {n:?}: {TEAM_FILE} has no profiles:")
                    } else {
                        format!("unknown profile {n:?}: use {}", names.join(", "))
                    }
                })?;
                Some((n, p.clone()))
            }
            None => None,
        };
        let harness = blank(harness)
            .or_else(|| prof.as_ref().map(|(_, p)| p.harness.clone()))
            .unwrap_or_else(|| "claude".into());
        let model = blank(model).or_else(|| prof.as_ref().and_then(|(_, p)| p.model.clone()));
        let effort = match blank(effort) {
            Some(e) => Some(
                Effort::parse(&e)
                    .map_err(|x| anyhow::anyhow!("{x}"))?
                    .to_string(),
            ),
            None => prof.as_ref().and_then(|(_, p)| p.effort.clone()),
        };
        check_selection(&harness, model.as_deref(), effort.as_deref())?;
        Ok(Selection {
            harness,
            model: jg_core::AgentModel {
                model,
                effort,
                profile: prof.map(|(n, _)| n),
                focus: None,
            },
        })
    }

    /// An autoscale `harnesses` entry as what to add: a profile name, else
    /// a harness.
    pub fn is_profile(&self, name: &str) -> bool {
        self.profiles.contains_key(name)
    }

    /// The `review:` block: lane names and path globs.
    fn validate_review(&self) -> anyhow::Result<()> {
        self.review
            .validate()
            .map_err(|e| anyhow::anyhow!("{TEAM_FILE}: review: {e}"))?;
        for (lane, l) in &self.review.lanes {
            for g in &l.paths {
                jg_core::glob::validate(&jg_core::normalize_path(g))
                    .map_err(|e| anyhow::anyhow!("{TEAM_FILE}: review.lanes.{lane}.paths: {e}"))?;
            }
        }
        Ok(())
    }

    fn validate(&self, src: &str) -> anyhow::Result<()> {
        let err = |section: &str, i: usize, field: &str, msg: String| -> anyhow::Error {
            match line_of(src, section, i, field) {
                Some(n) => anyhow::anyhow!("{TEAM_FILE} line {n}: {section}[{i}].{field}: {msg}"),
                None => anyhow::anyhow!("{TEAM_FILE}: {section}[{i}].{field}: {msg}"),
            }
        };
        self.watchdog.validate(src)?;
        if self.fresh_after_task_min > 100 {
            let at = src
                .lines()
                .position(|l| l.starts_with("fresh_after_task_min:"))
                .map(|n| format!(" line {}", n + 1))
                .unwrap_or_default();
            bail!("{TEAM_FILE}{at}: fresh_after_task_min: must be a percent from 0 to 100");
        }
        if self.restart_fresh_above > 100 {
            let at = src
                .lines()
                .position(|l| l.starts_with("restart_fresh_above:"))
                .map(|n| format!(" line {}", n + 1))
                .unwrap_or_default();
            bail!("{TEAM_FILE}{at}: restart_fresh_above: must be a percent from 0 to 100");
        }
        if self.context_budget == 0 {
            bail!("{TEAM_FILE}: context_budget: must be a token count above 0");
        }
        if let Some(b) = &self.branch.base {
            if b.trim().is_empty() || b.starts_with('-') {
                bail!("{TEAM_FILE}: branch.base: {b:?} is not a branch name (e.g. develop)");
            }
        }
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
        self.validate_profiles(src)?;
        self.validate_review()?;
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
            if let Some(f) = &a.focus {
                if a.role() != Role::Reviewer {
                    return Err(err(
                        "agents",
                        i,
                        "focus",
                        "only a reviewer has a focus".into(),
                    ));
                }
                if !jg_proto::valid_lane(f) {
                    return Err(err(
                        "agents",
                        i,
                        "focus",
                        format!("{f:?}: use lowercase letters, digits, '-' or '_'"),
                    ));
                }
            }
            if let Some(n) = &a.profile {
                if !self.profiles.contains_key(n) {
                    return Err(err(
                        "agents",
                        i,
                        "profile",
                        format!("no profile named {n:?} under profiles:"),
                    ));
                }
            }
            if a.harness.is_empty() {
                return Err(err(
                    "agents",
                    i,
                    "harness",
                    "missing: give a harness or a profile".into(),
                ));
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
        for (i, a) in self.agents.iter().enumerate() {
            if let Err(e) = check_selection(&a.harness, a.model.as_deref(), None) {
                return Err(err("agents", i, "model", e.to_string()));
            }
            if let Err(e) = check_selection(&a.harness, a.model.as_deref(), a.effort.as_deref()) {
                return Err(err("agents", i, "effort", e.to_string()));
            }
        }
        self.validate_autoscale(src)?;
        self.validate_env_passthrough(src)?;
        crate::automate::validate(&self.automations, src)?;
        Ok(())
    }

    /// Each profile: a name that is not a harness, an available harness, and
    /// a model and effort that harness can take.
    fn validate_profiles(&self, src: &str) -> anyhow::Result<()> {
        for (name, p) in &self.profiles {
            let at = key_line(src, "profiles", name)
                .map(|n| format!(" line {n}"))
                .unwrap_or_default();
            if !jg_core::valid_profile_name(name) {
                bail!("{TEAM_FILE}{at}: profiles.{name}: not a profile name (letters, digits, `-`, `_`)");
            }
            if jg_hook::harness::get(name).is_some() {
                bail!("{TEAM_FILE}{at}: profiles.{name}: a profile cannot be named like a harness");
            }
            check_selection(&p.harness, p.model.as_deref(), p.effort.as_deref())
                .map_err(|e| anyhow::anyhow!("{TEAM_FILE}{at}: profiles.{name}: {e}"))?;
        }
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
            .find(|h| !crate::setup::KINDS.contains(&h.as_str()) && !self.is_profile(h))
        {
            return Err(err(
                "harnesses",
                format!(
                    "unknown harness or profile {bad:?}: use {} or a name under profiles:",
                    jg_hook::harness::or_list()
                ),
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
                model: m.model.model,
                effort: m.model.effort,
                focus: m.model.focus,
                profile: m.model.profile,
                placement: None,
            })
            .collect();
        // Flags asking for more agents than max_agents raise it.
        self.max_agents = self.max_agents.max(self.agents.len());
        Ok(self)
    }

    /// Drop the file viewer tabs, `files`, `changes` and `issues`
    /// (`up --no-files`).
    pub fn without_files(mut self) -> Team {
        self.tabs
            .retain(|t| !matches!(t.kind, TabKind::Files | TabKind::Changes | TabKind::Issues));
        self
    }

    /// Drop the `git` tabs (`up --no-git`).
    pub fn without_git(mut self) -> Team {
        self.tabs.retain(|t| t.kind != TabKind::Git);
        self
    }

    /// The agents of `tab`, in file order.
    #[allow(dead_code)] // for later tasks (agent add, layout)
    pub fn agents_in<'a>(&'a self, tab: &'a str) -> impl Iterator<Item = &'a AgentSpec> + 'a {
        self.agents.iter().filter(move |a| a.tab == tab)
    }
}

const NAME_RULE: &str = "use lowercase letters, digits and '-' (at most 32, not a<digits>)";

pub(crate) fn valid_name(s: &str) -> bool {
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
            .find(|l| {
                l.trim_start_matches('#')
                    .trim_start()
                    .starts_with("harness:")
            })
            .expect("harness line");
        let listed: Vec<&str> = line
            .split(':')
            .nth(1)
            .unwrap()
            .split('|')
            .map(str::trim)
            .collect();
        assert_eq!(listed, jg_hook::harness::KINDS, "{line}");
        let bad = "tabs:\n  - name: team\n    board: right\nagents:\n  - name: lead\n    role: lead\n    harness: nosuch\n    tab: team\n";
        let err = Team::parse(bad).unwrap_err().to_string();
        assert!(err.contains(&jg_hook::harness::or_list()), "{err}");
    }

    const HEAD: &str = "tabs:\n  - name: team\n    board: right\nagents:\n";

    /// An agent inherits harness, model and effort from its profile; its
    /// own fields override; saving leaves the inherited ones out again.
    #[test]
    fn profiles_resolve_override_and_compact() {
        let src = format!(
            "{HEAD}  - name: lead\n    role: lead\n    profile: deep\n    tab: team\n  \
             - name: worker-1\n    profile: deep\n    effort: low\n    tab: team\n  \
             - name: worker-2\n    harness: claude\n    model: opus\n    effort: max\n    tab: team\n\
             profiles:\n  deep: {{harness: pi, model: openai/gpt-5.5, effort: high}}\n"
        );
        let t = Team::parse(&src).unwrap();
        let lead = &t.agents[0];
        assert_eq!(lead.harness, "pi");
        assert_eq!(lead.model.as_deref(), Some("openai/gpt-5.5"));
        assert_eq!(lead.effort.as_deref(), Some("high"));
        assert_eq!(t.agents[1].effort.as_deref(), Some("low"));
        assert_eq!(
            kind_label(&t.agents[1].harness, &t.agents[1].model()),
            "pi openai/gpt-5.5@low"
        );
        assert_eq!(t.agents[2].model().label(), "opus@max");
        let saved = serde_yaml::to_string(&t.compacted()).unwrap();
        assert_eq!(saved.matches("openai/gpt-5.5").count(), 1, "{saved}");
        assert!(saved.contains("effort: low"), "{saved}");
        assert_eq!(Team::parse(&saved).unwrap(), t);
    }

    /// A reviewer's `focus` and the `review:` block parse, round-trip and
    /// are checked; without them the file is unchanged.
    #[test]
    fn review_lanes_and_focus() {
        let base =
            format!("{HEAD}  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n");
        let src = format!(
            "{base}  - name: sec\n    role: reviewer\n    harness: claude\n    tab: team\n    focus: security\n\
             review:\n  required: [code, security]\n  lanes:\n    security:\n      paths: [crates/jg-hook/**]\n"
        );
        let t = Team::parse(&src).unwrap();
        assert_eq!(t.agents[1].model().focus(), "security");
        assert_eq!(
            shown_name("sec", Some(&t.agents[1].model())),
            "sec [security]"
        );
        assert_eq!(t.review.required, ["code", "security"]);
        assert_eq!(t.review.lanes["security"].paths, ["crates/jg-hook/**"]);
        let saved = serde_yaml::to_string(&t.compacted()).unwrap();
        assert_eq!(Team::parse(&saved).unwrap(), t);
        let plain = Team::parse(&base).unwrap();
        assert!(plain.review.is_default());
        assert!(!serde_yaml::to_string(&plain).unwrap().contains("review"));

        let e = Team::parse(&format!(
            "{base}  - name: w\n    harness: claude\n    tab: team\n    focus: security\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(e.contains("only a reviewer has a focus"), "{e}");
        let e = Team::parse(&format!("{base}review:\n  required: [Sec!]\n"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("review lane"), "{e}");
        let e = Team::parse(&format!(
            "{base}review:\n  required: [code]\n  lanes:\n    code: {{paths: ['a/[']}}\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(e.contains("review.lanes.code.paths"), "{e}");
        // The security lane's gate policy.
        let t = Team::parse(&format!(
            "{base}review:\n  required: [security]\n  lanes:\n    security: {{fail_on: high, min_confidence: low}}\n"
        ))
        .unwrap();
        assert_eq!(t.review.lanes["security"].fail_on.as_deref(), Some("high"));
        assert_eq!(
            t.review.lanes["security"].min_confidence.as_deref(),
            Some("low")
        );
        for bad in ["fail_on: always", "min_confidence: sure"] {
            let e = Team::parse(&format!(
                "{base}review:\n  required: [security]\n  lanes:\n    security: {{{bad}}}\n"
            ))
            .unwrap_err()
            .to_string();
            assert!(e.contains(bad.split(':').next().unwrap()), "{e}");
        }
    }

    #[test]
    fn profile_and_effort_errors_name_the_field() {
        let agent = |extra: &str| {
            format!(
                "{HEAD}  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n{extra}"
            )
        };
        let e = Team::parse(&agent("    effort: turbo\n"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("agents[0].effort") && e.contains("unknown effort"),
            "{e}"
        );
        // claude cannot turn thinking off.
        let e = Team::parse(&agent("    effort: off\n"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("agents[0].effort") && e.contains("claude cannot set effort off"),
            "{e}"
        );
        let e = Team::parse(&agent("    profile: nope\n"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("agents[0].profile") && e.contains("no profile named"),
            "{e}"
        );
        let no_harness = format!("{HEAD}  - name: lead\n    role: lead\n    tab: team\n");
        let e = Team::parse(&no_harness).unwrap_err().to_string();
        assert!(
            e.contains("agents[0].harness") && e.contains("profile"),
            "{e}"
        );
        let bad_prof = |p: &str| format!("{}profiles:\n  {p}\n", agent(""));
        let e = Team::parse(&bad_prof("x: {harness: codex, effort: max}"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("profiles.x") && e.contains("codex cannot set effort max"),
            "{e}"
        );
        let e = Team::parse(&bad_prof("pi: {harness: pi}"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("named like a harness"), "{e}");
        let e = Team::parse(&bad_prof("x: {harness: nosuch}"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("unknown harness"), "{e}");
        // autoscale may name a profile, not an unknown name.
        let auto = |h: &str| {
            format!(
                "{}profiles:\n  deep: {{harness: pi}}\nautoscale:\n  enabled: true\n  harnesses: [{h}]\n",
                agent("")
            )
        };
        Team::parse(&auto("deep, claude")).unwrap();
        let e = Team::parse(&auto("nosuch")).unwrap_err().to_string();
        assert!(e.contains("unknown harness or profile"), "{e}");
    }

    #[test]
    fn select_merges_profile_and_flags() {
        let t = Team::parse(&format!(
            "{HEAD}  - name: lead\n    role: lead\n    harness: claude\n    tab: team\n\
             profiles:\n  deep: {{harness: pi, model: openai/gpt-5.5, effort: high}}\n"
        ))
        .unwrap();
        let s = t.select(None, None, None, None).unwrap();
        assert_eq!((s.harness.as_str(), s.model.is_empty()), ("claude", true));
        let s = t.select(None, None, Some("XHIGH"), Some("deep")).unwrap();
        assert_eq!(s.harness, "pi");
        assert_eq!(s.model.label(), "openai/gpt-5.5@xhigh");
        assert_eq!(s.model.profile.as_deref(), Some("deep"));
        let e = t
            .select(None, None, None, Some("nope"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("unknown profile") && e.contains("deep"), "{e}");
        let e = t
            .select(Some("claude"), None, Some("minimal"), None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("claude cannot set effort minimal"), "{e}");
    }

    /// Any available harness can be lead, worker or reviewer.
    #[test]
    fn every_harness_takes_every_role() {
        for k in jg_hook::harness::KINDS {
            let src = format!(
                "{HEAD}  - name: lead\n    role: lead\n    harness: {k}\n    tab: team\n  \
                 - name: w\n    role: worker\n    harness: {k}\n    tab: team\n  \
                 - name: r\n    role: reviewer\n    harness: {k}\n    tab: team\n"
            );
            let t = Team::parse(&src).unwrap_or_else(|e| panic!("{k}: {e}"));
            assert_eq!(t.agents[2].role(), Role::Reviewer, "{k}");
        }
    }

    /// The commented `profiles:` example in EXAMPLE, uncommented, is valid.
    #[test]
    fn example_profiles_block_is_valid() {
        let lines: Vec<&str> = EXAMPLE.lines().collect();
        let start = lines
            .iter()
            .position(|l| *l == "# profiles:")
            .expect("block");
        let block: Vec<&str> = lines[start..]
            .iter()
            .take_while(|l| l.len() > 1)
            .map(|l| l.strip_prefix("# ").unwrap_or(l))
            .collect();
        let t = Team::parse(&format!("{EXAMPLE}{}\n", block.join("\n"))).unwrap();
        assert_eq!(t.profiles.len(), 2);
    }

    #[test]
    fn fresh_after_task_defaults_and_parses() {
        let t = Team::default_team();
        assert!(t.fresh_after_task);
        assert_eq!(t.fresh_after_task_min, DEFAULT_FRESH_MIN);
        assert_eq!(t.fresh_after_reviews, 0);
        let t = Team::parse(&format!(
            "{EXAMPLE}fresh_after_task: false\nfresh_after_task_min: 35\nfresh_after_reviews: 3\n"
        ))
        .unwrap();
        assert!(!t.fresh_after_task);
        assert_eq!((t.fresh_after_task_min, t.fresh_after_reviews), (35, 3));
        let e = Team::parse(&format!("{EXAMPLE}fresh_after_task_min: 120\n")).unwrap_err();
        assert!(format!("{e:#}").contains("fresh_after_task_min"), "{e:#}");
    }

    #[test]
    fn restart_fresh_and_prune_defaults_and_parse() {
        let t = Team::default_team();
        assert_eq!(t.restart_fresh_above, DEFAULT_RESTART_FRESH_ABOVE);
        assert_eq!(t.prune_gone_after, DEFAULT_PRUNE_GONE_AFTER);
        let t = Team::parse(&format!(
            "{EXAMPLE}restart_fresh_above: 85\nprune_gone_after: 0\n"
        ))
        .unwrap();
        assert_eq!((t.restart_fresh_above, t.prune_gone_after), (85, 0));
        assert_eq!(t.context_budget, DEFAULT_CONTEXT_BUDGET);
        let t = Team::parse(&format!("{EXAMPLE}context_budget: 300000\n")).unwrap();
        assert_eq!(t.context_budget, 300_000);
        assert!(Team::parse(&format!("{EXAMPLE}context_budget: 0\n")).is_err());
        // The hook reads the same key: set, it is explicit; left out (the
        // example and the commented template), each model's window is used.
        assert_eq!(
            jg_hook::explicit_from(None, Some(&format!("{EXAMPLE}context_budget: 300000\n"))),
            Some(300_000)
        );
        assert_eq!(
            jg_hook::explicit_from(None, Some(&EXAMPLE.to_string())),
            None
        );
        let e = Team::parse(&format!("{EXAMPLE}restart_fresh_above: 101\n")).unwrap_err();
        assert!(format!("{e:#}").contains("restart_fresh_above"), "{e:#}");
    }

    #[test]
    fn projects_clone_dir_parses() {
        let t = Team::parse(&format!("{EXAMPLE}projects:\n  clone_dir: ~/code\n")).unwrap();
        assert_eq!(t.projects.clone_dir.as_deref(), Some("~/code"));
        assert!(Team::default_team().projects.is_default());
        assert!(Team::parse(&format!("{EXAMPLE}projects:\n  nope: 1\n")).is_err());
    }

    #[test]
    fn large_read_lines_parses() {
        let t = Team::parse(&format!("{EXAMPLE}large_read_lines: 1200\n")).unwrap();
        assert_eq!(t.large_read_lines, Some(1200));
        assert_eq!(Team::default_team().large_read_lines, None);
    }

    /// The commented `automations:` example in EXAMPLE, uncommented, is a
    /// valid block (one rule per trigger kind it shows).
    #[test]
    fn ask_block_harness_allow_jonggrang_tools() {
        let t = Team::default_team();
        assert!(t.ask.allow_jonggrang_tools);
        assert!(!serde_yaml::to_string(&t).unwrap().contains("ask:"));
        let off = Team::parse(&format!("{EXAMPLE}ask:\n  allow_jonggrang_tools: false\n")).unwrap();
        assert!(!off.ask.allow_jonggrang_tools);
        assert!(serde_yaml::to_string(&off)
            .unwrap()
            .contains("allow_jonggrang_tools: false"));
        assert!(Team::parse(&format!("{EXAMPLE}ask:\n  nope: 1\n")).is_err());
    }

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
        let start = lines
            .iter()
            .position(|l| *l == "# automations:")
            .expect("block");
        let block: Vec<&str> = lines[start..]
            .iter()
            .take_while(|l| l.len() > 1)
            .map(|l| l.strip_prefix("# ").unwrap_or(l))
            .collect();
        let src = format!("{EXAMPLE}{}\n", block.join("\n"));
        let t = Team::parse(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let names: Vec<&str> = t
            .automations
            .rules
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names, ["fix-failing", "tell-lead", "nightly"]);
    }

    /// Both files and a terminal: the answer picks; no terminal: the
    /// project file, without asking.
    #[test]
    fn both_configs_ask_only_on_a_terminal() {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("global.yaml");
        std::fs::write(path(d.path()), EXAMPLE.text()).unwrap();
        std::fs::write(&g, EXAMPLE.text()).unwrap();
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
    fn default_tabs_are_team_files_changes_git() {
        let t = Team::default_team();
        let tabs: Vec<(&str, TabKind)> = t.tabs.iter().map(|x| (x.name.as_str(), x.kind)).collect();
        assert_eq!(
            tabs,
            [
                ("team", TabKind::Agents),
                ("files", TabKind::Files),
                ("changes", TabKind::Changes),
                ("git", TabKind::Git),
                ("issues", TabKind::Issues),
            ]
        );
        // --no-files drops the file viewer tabs; --no-git only git.
        let names = |t: &Team| t.tabs.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&t.clone().without_files()), ["team", "git"]);
        assert_eq!(
            names(&t.without_git()),
            ["team", "files", "changes", "issues"]
        );
    }

    #[test]
    fn changes_kind_parses_and_round_trips() {
        let src = "tabs:\n  - name: team\n    board: right\n  - name: log\n    kind: changes\nagents:\n  - {name: lead, role: lead, harness: claude, tab: team}\n";
        let t = Team::parse(src).unwrap();
        assert_eq!(t.tabs[1].kind, TabKind::Changes);
        let saved = serde_yaml::to_string(&t.compacted()).unwrap();
        assert!(saved.contains("kind: changes"), "{saved}");
        assert_eq!(Team::parse(&saved).unwrap().tabs, t.tabs);
        // A changes tab holds no agents.
        let bad = src.replace("tab: team}", "tab: log}");
        assert!(Team::parse(&bad).is_err());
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
