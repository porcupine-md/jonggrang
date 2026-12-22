//! The team file `jonggrang.yaml` at the project root (committed, shared):
//! which tabs `up` opens and which agents run where.
//!
//! ```yaml
//! tabs:
//!   - name: team
//!     layout: main-top   # rows | columns | grid | main-top | main-left
//!     board: right       # right | bottom | none (exactly one board overall)
//!   - name: files
//!     kind: files        # agents (default) | files | git
//! agents:
//!   - name: lead
//!     role: lead         # lead | worker | reviewer (at most one lead)
//!     harness: claude    # claude | pi
//!     tab: team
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    #[serde(default)]
    pub tabs: Vec<TabSpec>,
    #[serde(default)]
    pub agents: Vec<AgentSpec>,
}

/// Commented example `jonggrang init` writes when there is no team file.
pub const EXAMPLE: &str = "\
# jonggrang team: what `jonggrang up` starts. Commit this file.
#
# tabs: one per candi tab, in order.
#   name:   unique; lowercase letters, digits and '-'
#   kind:   agents (default) | files (file viewer) | git (git view)
#   layout: rows | columns | grid | main-top | main-left (agents tabs)
#   board:  right | bottom | none; exactly one tab has the board
# agents: one per agent pane.
#   name:    display name, unique (lowercase letters, digits, '-')
#   role:    lead | worker | reviewer; at most one lead
#   harness: claude | pi
#   tab:     an agents tab above
#
# `jonggrang up --lead K --workers K1,K2` overrides the agents.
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
  - name: worker-1
    role: worker
    harness: claude
    tab: team
  - name: worker-2
    role: worker
    harness: pi
    tab: team
";

pub fn path(root: &Path) -> PathBuf {
    root.join(TEAM_FILE)
}

impl Team {
    /// Today's team: lead claude and workers claude, pi in tab `team`
    /// (main-top, board right), then the `files` and `git` tabs.
    pub fn default_team() -> Team {
        Team::parse(EXAMPLE).expect("built-in team parses")
    }

    /// `jonggrang.yaml` under `root`, validated; `None` when absent.
    pub fn load(root: &Path) -> anyhow::Result<Option<Team>> {
        let p = path(root);
        match std::fs::read_to_string(&p) {
            Ok(src) => Team::parse(&src).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
        }
    }

    /// The file under `root`, else the default team.
    pub fn load_or_default(root: &Path) -> anyhow::Result<Team> {
        Ok(Team::load(root)?.unwrap_or_else(Team::default_team))
    }

    /// Validate and write `jonggrang.yaml` (comments are not kept).
    #[allow(dead_code)] // used by `agent add --save` / `layout --save` (later tasks)
    pub fn save(&self, root: &Path) -> anyhow::Result<()> {
        let src = serde_yaml::to_string(self)?;
        Team::parse(&src)?;
        let p = path(root);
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
        let boards = self.tabs.iter().filter(|t| t.board != Board::None).count();
        if boards != 1 {
            bail!("{TEAM_FILE}: tabs: exactly one tab needs `board: right|bottom`, found {boards}");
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
                    format!("unknown harness {:?}: use claude or pi", a.harness),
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
        Ok(())
    }

    /// `--lead K` / `--workers K1,K2` replace the agents: lead (unless
    /// `none`) and worker-1.. in the board's agents tab (else the first one).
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
            .tabs
            .iter()
            .find(|t| t.kind == TabKind::Agents && t.board != Board::None)
            .or_else(|| self.tabs.iter().find(|t| t.kind == TabKind::Agents))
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
