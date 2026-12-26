//! The team wizard: one engine behind `jonggrang setup` (the global
//! `~/.config/jonggrang/jonggrang.yaml`), `jonggrang up` (the project's
//! `jonggrang.yaml`) and `jonggrang team show|set`.
//!
//! - An existing file is loaded and every question is pre-filled with its
//!   current value (Enter keeps it). Writing edits that file in place:
//!   only the top-level keys whose value changed are re-rendered
//!   ([`edit_yaml`]); everything else (comments, order, keys the wizard does
//!   not ask about such as `autoscale:` or `automations:`) stays byte for
//!   byte. Comments inside a re-rendered key are lost: then the old file is
//!   kept as `jonggrang.yaml.bak` and the run says so.
//! - A new file starts from a template (the global header, or the
//!   commented project example) and is edited the same way.
//! - The change is shown as a diff and confirmed before writing.
//! - Without a terminal, or with `--yes`, flags drive it ([`WizardArgs`]):
//!   they override the file's values, unspecified keys keep them.
//!
//! An agent is given as a SPEC: `KIND[:MODEL][@EFFORT]` (`claude`,
//! `claude:opus@max`, `pi:openai/gpt-5.5@high`, `codex@high`), split on the
//! first `:` and the last `@` ([`Sel::parse`]). `up --lead/--workers` and
//! `agent add --spec` use the same parser.
use crate::team::{
    self, AgentSpec, Profile, TabKind, TabSpec, Team, DEFAULT_MAX_AGENTS, DEFAULT_TAB,
};
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::Role;
use jg_runtime::layout::{Board, Preset};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// What an agent runs: a harness, optionally a model and an effort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sel {
    pub harness: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

pub const SPEC_FORM: &str = "KIND[:MODEL][@EFFORT]";

impl Sel {
    pub fn kind(h: &str) -> Sel {
        Sel {
            harness: h.into(),
            model: None,
            effort: None,
        }
    }

    /// Parse a SPEC: `KIND[:MODEL][@EFFORT]`, split on the first `:` and
    /// the last `@`. The harness must be available and able to run the
    /// model at that effort.
    pub fn parse(s: &str) -> anyhow::Result<Sel> {
        let s = s.trim();
        let (head, effort) = match s.rsplit_once('@') {
            Some((h, e)) => {
                if e.trim().is_empty() {
                    bail!("empty effort after '@' (use {SPEC_FORM})");
                }
                (h, Some(e.trim()))
            }
            None => (s, None),
        };
        let (kind, model) = match head.split_once(':') {
            Some((k, m)) => {
                if m.trim().is_empty() {
                    bail!("empty model after ':' (use {SPEC_FORM})");
                }
                (k, Some(m.trim().to_string()))
            }
            None => (head, None),
        };
        let kind = kind.trim().to_lowercase();
        if kind.is_empty() {
            bail!("no harness (use {SPEC_FORM}, e.g. claude:opus@high)");
        }
        let effort = team::parse_effort(effort)?.map(|e| e.to_string());
        team::check_selection(&kind, model.as_deref(), effort.as_deref())?;
        Ok(Sel {
            harness: kind,
            model,
            effort,
        })
    }

    /// [`Sel::parse`] with the flag (or question) named in the error.
    pub fn parse_for(flag: &str, s: &str) -> anyhow::Result<Sel> {
        Sel::parse(s).map_err(|e| anyhow::anyhow!("{flag} {s:?}: {e:#}"))
    }

    /// Back to SPEC form.
    pub fn spec(&self) -> String {
        let mut s = self.harness.clone();
        if let Some(m) = &self.model {
            s.push(':');
            s.push_str(m);
        }
        if let Some(e) = &self.effort {
            s.push('@');
            s.push_str(e);
        }
        s
    }

    pub(crate) fn of(a: &AgentSpec) -> Sel {
        Sel {
            harness: a.harness.clone(),
            model: a.model.clone(),
            effort: a.effort.clone(),
        }
    }

    fn of_profile(p: &Profile) -> Sel {
        Sel {
            harness: p.harness.clone(),
            model: p.model.clone(),
            effort: p.effort.clone(),
        }
    }

    fn profile(&self) -> Profile {
        Profile {
            harness: self.harness.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
        }
    }

    /// Put this selection on `a`. A profile the agent names is kept only
    /// when it still gives exactly this selection.
    pub(crate) fn set_on(&self, a: &mut AgentSpec, profiles: &BTreeMap<String, Profile>) {
        a.harness = self.harness.clone();
        a.model = self.model.clone();
        a.effort = self.effort.clone();
        if let Some(p) = a.profile.as_ref().and_then(|n| profiles.get(n)) {
            if Sel::of_profile(p) != *self {
                a.profile = None;
            }
        }
    }
}

impl std::fmt::Display for Sel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.spec())
    }
}

/// The flags shared by `onboard` and `team set` (`up` maps its own onto them).
#[derive(Args, Default, Debug, Clone)]
pub struct WizardArgs {
    /// The lead, as KIND[:MODEL][@EFFORT] (e.g. `claude:opus@max`).
    #[arg(long, value_name = "SPEC")]
    pub lead: Option<String>,
    /// A starter worker, as KIND[:MODEL][@EFFORT]; repeat for more. Replaces
    /// the file's workers.
    #[arg(long = "worker", value_name = "SPEC")]
    pub worker: Vec<String>,
    /// How many starter workers: with --worker, the last one is repeated up
    /// to N; alone, the file's workers are cut or the last one repeated.
    #[arg(long = "workers", value_name = "N")]
    pub workers: Option<usize>,
    /// The reviewer, as KIND[:MODEL][@EFFORT], or `none`.
    #[arg(long, value_name = "SPEC|none")]
    pub reviewer: Option<String>,
    /// A profile, NAME=KIND[:MODEL][@EFFORT] (NAME=none removes it); repeat
    /// for more. Other profiles are kept.
    #[arg(long = "profile", value_name = "NAME=SPEC")]
    pub profile: Vec<String>,
    /// The most agents a team may have, the lead included.
    #[arg(long, value_name = "N")]
    pub max_agents: Option<usize>,
    /// Team tab layout: rows | columns | grid | main-top | main-left.
    #[arg(long)]
    pub layout: Option<String>,
    /// Board: right | bottom | tab (a full-size tab of its own).
    #[arg(long)]
    pub board: Option<String>,
    /// No `files` tab (and no `changes` tab unless `--changes`).
    #[arg(long, conflicts_with = "files")]
    pub no_files: bool,
    /// A `files` tab.
    #[arg(long)]
    pub files: bool,
    /// No `changes` tab (recent task commits).
    #[arg(long, conflicts_with = "changes")]
    pub no_changes: bool,
    /// A `changes` tab.
    #[arg(long)]
    pub changes: bool,
    /// No `git` tab.
    #[arg(long, conflicts_with = "git")]
    pub no_git: bool,
    /// A `git` tab.
    #[arg(long)]
    pub git: bool,
    /// `reuse_gone: false`: `agent add` always adds a new agent instead of
    /// restarting a gone one of the same role and harness.
    #[arg(long, conflicts_with = "reuse_gone")]
    pub no_reuse_gone: bool,
    /// `reuse_gone: true` (the default).
    #[arg(long)]
    pub reuse_gone: bool,
    /// Where workers and reviewers go: tab (a tab each, the default) |
    /// role (a workers and a reviewers tab) | pane (shared agents tab).
    #[arg(long, value_name = "tab|role|pane")]
    pub placement: Option<String>,
    /// Write without asking (no questions, even on a terminal).
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Print the resulting file and write nothing.
    #[arg(long)]
    pub print: bool,
}

impl WizardArgs {
    /// Any flag that changes the team.
    pub fn changes_team(&self) -> bool {
        self.lead.is_some()
            || !self.worker.is_empty()
            || self.workers.is_some()
            || self.reviewer.is_some()
            || !self.profile.is_empty()
            || self.max_agents.is_some()
            || self.layout.is_some()
            || self.board.is_some()
            || self.no_files
            || self.files
            || self.no_changes
            || self.changes
            || self.no_git
            || self.git
            || self.no_reuse_gone
            || self.reuse_gone
            || self.placement.is_some()
    }
}

/// What the wizard asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Answers {
    pub lead: Sel,
    pub workers: Vec<Sel>,
    pub reviewer: Option<Sel>,
    pub profiles: BTreeMap<String, Profile>,
    pub max_agents: usize,
    pub layout: Preset,
    pub board: Board,
    /// The board TUI in its own full-size tab (`kind: board`), not beside
    /// the agents. `board` is then unused.
    pub board_tab: bool,
    pub files: bool,
    pub changes: bool,
    pub git: bool,
    /// An `issues` tab (open issues). No flag of its own: `--no-files`
    /// drops it with the other viewer tabs.
    pub issues: bool,
    pub reuse_gone: bool,
    pub placement: crate::placement::Placement,
}

impl Default for Answers {
    fn default() -> Self {
        Answers {
            lead: Sel::kind("claude"),
            workers: vec![],
            reviewer: None,
            profiles: BTreeMap::new(),
            max_agents: DEFAULT_MAX_AGENTS,
            layout: Preset::MainTop,
            board: Board::Right,
            board_tab: false,
            files: true,
            changes: true,
            git: true,
            issues: true,
            reuse_gone: true,
            placement: crate::placement::Placement::Tab,
        }
    }
}

fn preset(s: &str) -> anyhow::Result<Preset> {
    s.trim().parse::<Preset>().map_err(anyhow::Error::msg)
}

/// `right` | `bottom` place the board on the agents tab; `tab` (also
/// `own`) gives it a full-size tab of its own.
pub fn board_choice(s: &str) -> anyhow::Result<(Board, bool)> {
    match s.trim().to_lowercase().as_str() {
        "tab" | "own" | "own-tab" => Ok((Board::Right, true)),
        other => {
            let b = other.parse::<Board>().map_err(anyhow::Error::msg)?;
            if b == Board::None {
                bail!("use right, bottom or tab (tab: the board in its own full-size tab)");
            }
            Ok((b, false))
        }
    }
}

fn is_none_word(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "" | "none" | "-" | "no")
}

/// `NAME=SPEC`; `None` value = remove (`NAME=none`).
fn profile_entry(flag: &str, s: &str) -> anyhow::Result<(String, Option<Profile>)> {
    let (name, spec) = s
        .split_once('=')
        .with_context(|| format!("{flag} {s:?}: use NAME={SPEC_FORM}"))?;
    let name = name.trim().to_string();
    if !jg_core::valid_profile_name(&name) {
        bail!("{flag} {s:?}: {name:?} is not a profile name (letters, digits, `-`, `_`)");
    }
    if crate::setup::KINDS.contains(&name.as_str()) {
        bail!("{flag} {s:?}: a profile cannot be named like a harness");
    }
    if is_none_word(spec) {
        return Ok((name, None));
    }
    Ok((name, Some(Sel::parse_for(flag, spec)?.profile())))
}

/// The index of [`Team::agents_tab`].
fn agents_tab_idx(t: &Team) -> Option<usize> {
    t.tabs
        .iter()
        .position(|x| x.kind == TabKind::Agents && x.board != Board::None)
        .or_else(|| t.tabs.iter().position(|x| x.kind == TabKind::Agents))
}

fn extra_tab(name: &str, kind: TabKind) -> TabSpec {
    TabSpec {
        name: name.into(),
        layout: Preset::MainTop,
        board: Board::None,
        kind,
        synthetic: false,
    }
}

/// `base` unless a tab or agent (per `taken`) already has it, else
/// `base-2`, `base-3`, …
pub(crate) fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    (2..)
        .map(|i| format!("{base}-{i}"))
        .find(|n| !taken(n))
        .expect("a free name")
}

impl Answers {
    /// Pre-fill from a team: its lead, workers and first reviewer, the
    /// agents tab new agents join ([`Team::agents_tab`]), files/git tabs.
    pub fn from_team(t: &Team) -> Answers {
        let own = t.tabs.iter().any(|x| x.kind == TabKind::Board);
        let tab = t.agents_tab();
        Answers {
            lead: t
                .agents
                .iter()
                .find(|a| a.role() == Role::Lead)
                .map(Sel::of)
                .unwrap_or_else(|| Sel::kind("claude")),
            workers: t
                .agents
                .iter()
                .filter(|a| a.role() == Role::Worker)
                .map(Sel::of)
                .collect(),
            reviewer: t
                .agents
                .iter()
                .find(|a| a.role() == Role::Reviewer)
                .map(Sel::of),
            profiles: t.profiles.clone(),
            max_agents: t.max_agents,
            layout: tab.map(|x| x.layout).unwrap_or(Preset::MainTop),
            board: if own {
                Board::Right
            } else {
                tab.map(|x| x.board)
                    .filter(|b| *b != Board::None)
                    .unwrap_or(Board::Right)
            },
            board_tab: own,
            files: t.tabs.iter().any(|x| x.kind == TabKind::Files),
            changes: t.tabs.iter().any(|x| x.kind == TabKind::Changes),
            git: t.tabs.iter().any(|x| x.kind == TabKind::Git),
            issues: t.tabs.iter().any(|x| x.kind == TabKind::Issues),
            reuse_gone: t.reuse_gone,
            placement: t.placement,
        }
    }

    /// What a new worker runs when nothing says: the last worker's, else
    /// the lead's harness.
    fn next_worker(&self) -> Sel {
        self.workers
            .last()
            .cloned()
            .unwrap_or_else(|| Sel::kind(&self.lead.harness))
    }

    /// Flags override. Errors name the flag.
    pub fn apply(&mut self, a: &WizardArgs) -> anyhow::Result<()> {
        if let Some(l) = &a.lead {
            self.lead = Sel::parse_for("--lead", l)?;
        }
        if !a.worker.is_empty() {
            self.workers = a
                .worker
                .iter()
                .map(|w| Sel::parse_for("--worker", w))
                .collect::<anyhow::Result<_>>()?;
        }
        if let Some(n) = a.workers {
            if n < a.worker.len() {
                bail!(
                    "--workers {n} is fewer than the {} --worker given",
                    a.worker.len()
                );
            }
            let fill = self.next_worker();
            self.workers.resize(n, fill);
        }
        if let Some(r) = &a.reviewer {
            self.reviewer = if is_none_word(r) {
                None
            } else {
                Some(Sel::parse_for("--reviewer", r)?)
            };
        }
        for p in &a.profile {
            match profile_entry("--profile", p)? {
                (name, Some(prof)) => {
                    self.profiles.insert(name, prof);
                }
                (name, None) => {
                    self.profiles.remove(&name);
                }
            }
        }
        if let Some(n) = a.max_agents {
            if n == 0 {
                bail!("--max-agents: at least 1");
            }
            self.max_agents = n;
        }
        if let Some(l) = &a.layout {
            self.layout = preset(l).map_err(|e| anyhow::anyhow!("--layout: {e}"))?;
        }
        if let Some(b) = &a.board {
            let (board, own) = board_choice(b).map_err(|e| anyhow::anyhow!("--board: {e}"))?;
            self.board = board;
            self.board_tab = own;
        }
        if a.no_files {
            // These tabs all run the file viewer: --no-files drops them.
            self.files = false;
            self.changes = false;
            self.issues = false;
        }
        if a.files {
            self.files = true;
        }
        if a.no_changes {
            self.changes = false;
        }
        if a.changes {
            self.changes = true;
        }
        if a.no_git {
            self.git = false;
        }
        if a.git {
            self.git = true;
        }
        if a.no_reuse_gone {
            self.reuse_gone = false;
        }
        if a.reuse_gone {
            self.reuse_gone = true;
        }
        if let Some(p) = &a.placement {
            self.placement = p
                .parse()
                .map_err(|e: String| anyhow::anyhow!("--placement {e}"))?;
        }
        Ok(())
    }

    /// `base` with these answers applied, changing only what differs from
    /// `base`'s own answers: other tabs, agents beyond the asked ones,
    /// agent names and tabs, autoscale, automations… are kept. Not yet
    /// validated (see [`edit_yaml`]).
    pub fn apply_to(&self, base: &Team) -> Team {
        let before = Answers::from_team(base);
        let mut t = base.clone();
        t.max_agents = self.max_agents;
        t.reuse_gone = self.reuse_gone;
        t.placement = self.placement;
        t.profiles = self.profiles.clone();

        // Tabs.
        if self.layout != before.layout {
            if let Some(i) = agents_tab_idx(&t) {
                t.tabs[i].layout = self.layout;
            }
        }
        if self.board_tab != before.board_tab || (!self.board_tab && self.board != before.board) {
            if self.board_tab {
                for x in t.tabs.iter_mut().filter(|x| x.kind == TabKind::Agents) {
                    x.board = Board::None;
                }
                let at = agents_tab_idx(&t).map(|i| i + 1).unwrap_or(t.tabs.len());
                let name = free_name("board", |n| t.tabs.iter().any(|x| x.name == n));
                t.tabs.insert(at, extra_tab(&name, TabKind::Board));
            } else {
                t.tabs.retain(|x| x.kind != TabKind::Board);
                if let Some(i) = agents_tab_idx(&t) {
                    t.tabs[i].board = self.board;
                }
            }
        }
        if self.files != before.files {
            if self.files {
                let name = free_name("files", |n| t.tabs.iter().any(|x| x.name == n));
                let at = t
                    .tabs
                    .iter()
                    .position(|x| {
                        matches!(x.kind, TabKind::Changes | TabKind::Git | TabKind::Issues)
                    })
                    .unwrap_or(t.tabs.len());
                t.tabs.insert(at, extra_tab(&name, TabKind::Files));
            } else {
                t.tabs.retain(|x| x.kind != TabKind::Files);
            }
        }
        if self.changes != before.changes {
            if self.changes {
                let name = free_name("changes", |n| t.tabs.iter().any(|x| x.name == n));
                let at = t
                    .tabs
                    .iter()
                    .position(|x| matches!(x.kind, TabKind::Git | TabKind::Issues))
                    .unwrap_or(t.tabs.len());
                t.tabs.insert(at, extra_tab(&name, TabKind::Changes));
            } else {
                t.tabs.retain(|x| x.kind != TabKind::Changes);
            }
        }
        if self.git != before.git {
            if self.git {
                let name = free_name("git", |n| t.tabs.iter().any(|x| x.name == n));
                let at = t
                    .tabs
                    .iter()
                    .position(|x| x.kind == TabKind::Issues)
                    .unwrap_or(t.tabs.len());
                t.tabs.insert(at, extra_tab(&name, TabKind::Git));
            } else {
                t.tabs.retain(|x| x.kind != TabKind::Git);
            }
        }
        if self.issues != before.issues {
            if self.issues {
                let name = free_name("issues", |n| t.tabs.iter().any(|x| x.name == n));
                t.tabs.push(extra_tab(&name, TabKind::Issues));
            } else {
                t.tabs.retain(|x| x.kind != TabKind::Issues);
            }
        }

        // Agents.
        let tab = t
            .agents_tab()
            .map(|x| x.name.clone())
            .unwrap_or_else(|| DEFAULT_TAB.into());
        let profiles = t.profiles.clone();
        let new_agent = |t: &Team, name: &str, role: &str, s: &Sel| AgentSpec {
            name: free_name(name, |n| t.agents.iter().any(|a| a.name == n)),
            role: role.into(),
            harness: s.harness.clone(),
            tab: tab.clone(),
            model: s.model.clone(),
            effort: s.effort.clone(),
            profile: None,
            focus: None,
            placement: None,
        };
        if self.lead != before.lead {
            match t.agents.iter().position(|a| a.role() == Role::Lead) {
                Some(i) => self.lead.set_on(&mut t.agents[i], &profiles),
                None => {
                    let a = new_agent(&t, "lead", "lead", &self.lead);
                    t.agents.insert(0, a);
                }
            }
        }
        if self.workers != before.workers {
            let idx: Vec<usize> = (0..t.agents.len())
                .filter(|&i| t.agents[i].role() == Role::Worker)
                .collect();
            for (i, s) in idx.iter().zip(&self.workers) {
                if Sel::of(&t.agents[*i]) != *s {
                    s.set_on(&mut t.agents[*i], &profiles);
                }
            }
            if self.workers.len() < idx.len() {
                for &i in idx[self.workers.len()..].iter().rev() {
                    t.agents.remove(i);
                }
            }
            for s in self.workers.iter().skip(idx.len()) {
                let n = (1..)
                    .map(|k| format!("worker-{k}"))
                    .find(|n| !t.agents.iter().any(|a| &a.name == n))
                    .expect("a free name");
                let a = new_agent(&t, &n, "worker", s);
                // After the last worker (else at the end).
                let at = t
                    .agents
                    .iter()
                    .rposition(|a| a.role() != Role::Reviewer)
                    .map(|i| i + 1)
                    .unwrap_or(t.agents.len());
                t.agents.insert(at, a);
            }
        }
        if self.reviewer != before.reviewer {
            let i = t.agents.iter().position(|a| a.role() == Role::Reviewer);
            match (&self.reviewer, i) {
                (None, _) => t.agents.retain(|a| a.role() != Role::Reviewer),
                (Some(s), Some(i)) => s.set_on(&mut t.agents[i], &profiles),
                (Some(s), None) => {
                    let a = new_agent(&t, "reviewer", "reviewer", s);
                    t.agents.push(a);
                }
            }
        }
        t
    }
}

// ---------------------------------------------------------------------------
// Editing the YAML in place.

/// The top-level keys the wizard writes, in file order.
const MANAGED: &[&str] = &[
    "max_agents",
    "placement",
    "tabs",
    "agents",
    "profiles",
    "autoscale",
    "reuse_gone",
    "auto_restart_stale",
];

/// The result of [`edit_yaml`].
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub src: String,
    /// The keys re-rendered (changed, added or removed).
    pub keys: Vec<String>,
    /// Comment lines inside re-rendered keys were dropped (or the file was
    /// rewritten whole): the old file deserves a backup.
    pub lost_comments: bool,
}

fn mapping(t: &Team) -> anyhow::Result<serde_yaml::Mapping> {
    match serde_yaml::to_value(t.compacted())? {
        serde_yaml::Value::Mapping(m) => Ok(m),
        _ => bail!("team does not serialize to a mapping"),
    }
}

fn is_top_key(line: &str, key: &str) -> bool {
    line.strip_prefix(key)
        .and_then(|r| r.strip_prefix(':'))
        .is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t']))
}

fn is_continuation(line: &str) -> bool {
    line.starts_with([' ', '\t']) || line == "-" || line.starts_with("- ")
}

/// Lines `[start, end)` of top-level `key`: its line plus the indented (or
/// `- ` list) lines under it; comments and blanks between them count,
/// trailing ones do not.
fn block(lines: &[&str], key: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| is_top_key(l, key))?;
    let mut end = start + 1;
    for (j, l) in lines.iter().enumerate().skip(start + 1) {
        let t = l.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if is_continuation(l) {
            end = j + 1;
        } else {
            break;
        }
    }
    Some((start, end))
}

fn render(key: &str, v: &serde_yaml::Value) -> anyhow::Result<Vec<String>> {
    let mut m = serde_yaml::Mapping::new();
    m.insert(serde_yaml::Value::String(key.into()), v.clone());
    Ok(serde_yaml::to_string(&m)?
        .lines()
        .map(String::from)
        .collect())
}

/// `old_src` (which parses to `old`) edited so it parses to `new`: each
/// [`MANAGED`] key whose value differs is re-rendered in place, added
/// after the managed key before it, or removed; all other lines stay.
/// When the edited text would not parse back to `new` (unusual YAML:
/// anchors, flow style spanning keys…), the file is rewritten whole,
/// keeping its leading comment block. The result is validated.
pub fn edit_yaml(old_src: &str, old: &Team, new: &Team) -> anyhow::Result<Edit> {
    // Validate the new team first: its error is the useful one.
    let full = serde_yaml::to_string(&new.compacted())?;
    let want = Team::parse(&full)?;
    let om = mapping(old)?;
    let nm = mapping(new)?;
    let mut lines: Vec<String> = old_src.lines().map(String::from).collect();
    let mut keys = Vec::new();
    let mut lost = false;
    for (ki, key) in MANAGED.iter().enumerate() {
        let k = serde_yaml::Value::String((*key).into());
        if om.get(&k) == nm.get(&k) {
            continue;
        }
        keys.push(key.to_string());
        let (at, after) = {
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            let at = block(&refs, key);
            if let Some((s, e)) = at {
                lost |= refs[s..e].iter().any(|l| l.contains('#'));
            }
            let after = MANAGED[..ki]
                .iter()
                .rev()
                .find_map(|p| block(&refs, p))
                .map(|(_, e)| e);
            (at, after)
        };
        let fresh = match nm.get(&k) {
            Some(v) => render(key, v)?,
            None => vec![],
        };
        match at {
            Some((s, e)) => {
                lines.splice(s..e, fresh);
            }
            None if !fresh.is_empty() => match after {
                Some(e) => {
                    lines.splice(e..e, fresh);
                }
                None => {
                    while lines.last().is_some_and(|l| l.trim().is_empty()) {
                        lines.pop();
                    }
                    lines.extend(fresh);
                }
            },
            None => {}
        }
    }
    let mut src = lines.join("\n");
    src.push('\n');
    let same = Team::parse(&src)
        .ok()
        .is_some_and(|t| mapping(&t).ok() == mapping(&want).ok());
    if !same {
        let header: Vec<&str> = old_src
            .lines()
            .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            .collect();
        src = if header.is_empty() {
            full
        } else {
            format!("{}\n{full}", header.join("\n"))
        };
        Team::parse(&src)?;
        lost = true;
        keys = MANAGED.iter().map(|k| k.to_string()).collect();
    }
    if src == old_src {
        keys.clear();
    }
    Ok(Edit {
        src,
        keys,
        lost_comments: lost,
    })
}

/// A unified diff of `old` → `new`, labelled with `path`.
pub fn diff(path: &Path, old: &str, new: &str) -> String {
    let p = path.display().to_string();
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(2)
        .header(&p, &p)
        .to_string()
}

// ---------------------------------------------------------------------------
// Which file.

/// The file a run edits.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// `~/.config/jonggrang/jonggrang.yaml` (`setup`, `team … --global`).
    Global(PathBuf),
    /// `<root>/jonggrang.yaml` (`up`, `team …`).
    Project(PathBuf),
}

impl Target {
    pub fn global() -> anyhow::Result<Target> {
        team::global_path()
            .map(Target::Global)
            .context("neither $XDG_CONFIG_HOME nor $HOME is set: no place for the global config")
    }

    pub fn project(root: &Path) -> Target {
        Target::Project(team::path(root))
    }

    /// The target whose file is `path`: the global file, else a project's.
    pub fn at(path: &Path) -> Target {
        if team::global_path().as_deref() == Some(path) {
            Target::Global(path.to_path_buf())
        } else {
            Target::Project(path.to_path_buf())
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Target::Global(p) | Target::Project(p) => p,
        }
    }

    pub fn scope(&self) -> &'static str {
        match self {
            Target::Global(_) => "global",
            Target::Project(_) => "project",
        }
    }

    /// The text a new file starts from.
    pub fn template(&self) -> String {
        match self {
            Target::Project(_) => team::EXAMPLE.to_string(),
            Target::Global(_) => {
                let body = serde_yaml::to_string(&Team::default_team().compacted())
                    .expect("default team serializes");
                format!("{GLOBAL_HEADER}{body}")
            }
        }
    }
}

const GLOBAL_HEADER: &str = "\
# jonggrang global team: what `jonggrang up` starts in a project
# without its own jonggrang.yaml (with both, up asks; or pass
# --config project|global). Same format as the project file.
# Written by `jonggrang setup`; edit freely (comments are kept).
";

/// The file as loaded: its text (or the template), parsed.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub src: String,
    pub team: Team,
    pub exists: bool,
    /// The file exists but does not parse: `src` is the template.
    pub broken: Option<String>,
}

pub fn load(t: &Target) -> anyhow::Result<Loaded> {
    let p = t.path();
    let (src, exists) = match std::fs::read_to_string(p) {
        Ok(s) => (s, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (t.template(), false),
        Err(e) => return Err(e).with_context(|| format!("read {}", p.display())),
    };
    match Team::parse(&src) {
        Ok(team) => Ok(Loaded {
            src,
            team,
            exists,
            broken: None,
        }),
        Err(e) if exists => {
            let src = t.template();
            Ok(Loaded {
                team: Team::parse(&src)?,
                src,
                exists,
                broken: Some(format!("{e:#}")),
            })
        }
        Err(e) => Err(e),
    }
}

/// What a run would write.
#[derive(Debug, Clone)]
pub struct Plan {
    pub path: PathBuf,
    pub old: Option<String>,
    pub edit: Edit,
    pub team: Team,
}

impl Plan {
    pub fn changed(&self) -> bool {
        self.old.as_deref() != Some(self.edit.src.as_str())
    }

    /// The old file needs a backup: it exists and the edit loses
    /// something (comments in re-rendered keys, or it did not parse).
    pub fn needs_backup(&self) -> bool {
        self.old.is_some() && self.changed() && self.edit.lost_comments
    }

    pub fn backup_path(&self) -> PathBuf {
        let mut s = self.path.clone().into_os_string();
        s.push(".bak");
        PathBuf::from(s)
    }

    pub fn diff(&self) -> String {
        diff(
            &self.path,
            self.old.as_deref().unwrap_or(""),
            &self.edit.src,
        )
    }

    /// Write it (atomically), with the backup when needed. Returns the
    /// backup's path.
    pub fn write(&self) -> anyhow::Result<Option<PathBuf>> {
        let bak = if self.needs_backup() {
            let b = self.backup_path();
            std::fs::write(&b, self.old.as_deref().unwrap_or(""))
                .with_context(|| format!("write {}", b.display()))?;
            Some(b)
        } else {
            None
        };
        write_atomic(&self.path, &self.edit.src)?;
        Ok(bak)
    }
}

/// The edit for `answers` over `l`.
pub fn plan(path: &Path, l: &Loaded, answers: &Answers) -> anyhow::Result<Plan> {
    plan_team(path, l, &answers.apply_to(&l.team))
}

/// The edit that turns `l` into `new` (only the keys that differ are
/// rewritten; see [`edit_yaml`]).
pub fn plan_team(path: &Path, l: &Loaded, new: &Team) -> anyhow::Result<Plan> {
    let new = new.clone();
    let mut edit = edit_yaml(&l.src, &l.team, &new)?;
    if l.broken.is_some() {
        edit.lost_comments = true;
    }
    let old = if l.exists {
        Some(std::fs::read_to_string(path).unwrap_or_default())
    } else {
        None
    };
    let team = Team::parse(&edit.src)?;
    Ok(Plan {
        path: path.to_path_buf(),
        old,
        edit,
        team,
    })
}

/// Write `src` to `path` atomically: a temp file beside it, then rename.
pub fn write_atomic(path: &Path, src: &str) -> anyhow::Result<()> {
    let dir = path.parent().context("config path has no parent")?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let tmp = dir.join(format!(".{}.tmp.{}", team::TEAM_FILE, std::process::id()));
    std::fs::write(&tmp, src).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename to {}", path.display())
    })
}

// ---------------------------------------------------------------------------
// Questions.

/// Ask one question on `out`, read the answer from `inp`. Empty = default;
/// a bad answer is asked again; end of input takes the default.
pub fn ask<T>(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    q: &str,
    default: &str,
    parse: impl Fn(&str) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    loop {
        write!(out, "{q} [{default}]: ")?;
        out.flush()?;
        let mut line = String::new();
        let n = inp.read_line(&mut line)?;
        let a = line.trim();
        if n == 0 || a.is_empty() {
            return parse(default);
        }
        match parse(a) {
            Ok(v) => return Ok(v),
            Err(e) => writeln!(out, "  {e:#}")?,
        }
    }
}

pub fn yes_no(s: &str) -> anyhow::Result<bool> {
    match s.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        _ => bail!("answer y or n"),
    }
}

fn yn(b: bool) -> &'static str {
    if b {
        "y"
    } else {
        "n"
    }
}

fn spec_q(s: &str) -> anyhow::Result<Sel> {
    Sel::parse(s)
}

fn profiles_text(p: &BTreeMap<String, Profile>) -> String {
    if p.is_empty() {
        return "none".into();
    }
    p.iter()
        .map(|(n, x)| format!("{n}={}", Sel::of_profile(x)))
        .collect::<Vec<_>>()
        .join(",")
}

/// The questions, pre-filled from `d`.
pub fn interview(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    d: &Answers,
) -> anyhow::Result<Answers> {
    let kinds = crate::setup::KINDS.join("/");
    let lead = ask(
        inp,
        out,
        &format!("Lead, {SPEC_FORM} ({kinds})"),
        &d.lead.spec(),
        spec_q,
    )?;
    let n = ask(
        inp,
        out,
        "Starter workers (0 = the lead adds them)",
        &d.workers.len().to_string(),
        |s| s.trim().parse::<usize>().context("a number"),
    )?;
    let fill = |i: usize| {
        d.workers
            .get(i)
            .cloned()
            .or_else(|| d.workers.last().cloned())
            .unwrap_or_else(|| Sel::kind(&lead.harness))
    };
    let workers = if n == 0 {
        vec![]
    } else if n == 1 {
        vec![ask(
            inp,
            out,
            &format!("Worker, {SPEC_FORM}"),
            &fill(0).spec(),
            spec_q,
        )?]
    } else {
        let all_same = d.workers.len() <= 1 || d.workers.iter().all(|w| *w == d.workers[0]);
        let same = ask(inp, out, "All workers the same (y/n)", yn(all_same), yes_no)?;
        if same {
            let s = ask(
                inp,
                out,
                &format!("Workers, {SPEC_FORM}"),
                &fill(0).spec(),
                spec_q,
            )?;
            vec![s; n]
        } else {
            (0..n)
                .map(|i| {
                    ask(
                        inp,
                        out,
                        &format!("Worker {}, {SPEC_FORM}", i + 1),
                        &fill(i).spec(),
                        spec_q,
                    )
                })
                .collect::<anyhow::Result<_>>()?
        }
    };
    let reviewer = ask(
        inp,
        out,
        &format!("Reviewer, {SPEC_FORM} or none"),
        &d.reviewer
            .as_ref()
            .map(Sel::spec)
            .unwrap_or_else(|| "none".into()),
        |s| {
            if is_none_word(s) {
                Ok(None)
            } else {
                Sel::parse(s).map(Some)
            }
        },
    )?;
    let profiles = ask(
        inp,
        out,
        &format!("Profiles, NAME={SPEC_FORM} comma separated, or none"),
        &profiles_text(&d.profiles),
        |s| {
            if is_none_word(s) {
                return Ok(BTreeMap::new());
            }
            let mut m = BTreeMap::new();
            for e in s.split(',').filter(|e| !e.trim().is_empty()) {
                if let (name, Some(p)) = profile_entry("profile", e.trim())? {
                    m.insert(name, p);
                }
            }
            Ok(m)
        },
    )?;
    let max_agents = ask(
        inp,
        out,
        "Most agents in a team, the lead included",
        &d.max_agents.to_string(),
        |s| {
            let n: usize = s.trim().parse().context("a number, at least 1")?;
            if n == 0 {
                bail!("at least 1");
            }
            Ok(n)
        },
    )?;
    let layout = ask(
        inp,
        out,
        "Team tab layout (rows/columns/grid/main-top/main-left)",
        &d.layout.to_string(),
        preset,
    )?;
    let (board, board_tab) = ask(
        inp,
        out,
        "Board (right/bottom/tab \u{2014} tab is its own full-size tab)",
        &if d.board_tab {
            "tab".to_string()
        } else {
            d.board.to_string()
        },
        board_choice,
    )?;
    let files = ask(inp, out, "A files tab (y/n)", yn(d.files), yes_no)?;
    let changes = ask(
        inp,
        out,
        "A changes tab: recent task commits (y/n)",
        yn(d.changes),
        yes_no,
    )?;
    let git = ask(inp, out, "A git tab (y/n)", yn(d.git), yes_no)?;
    let reuse_gone = ask(
        inp,
        out,
        "agent add restarts a gone agent before adding a new one (y/n)",
        yn(d.reuse_gone),
        yes_no,
    )?;
    let placement = ask(
        inp,
        out,
        "Agent placement (tab: a tab each / role: workers and reviewers tabs / pane: shared team tab)",
        d.placement.as_str(),
        |s| s.parse::<crate::placement::Placement>().map_err(anyhow::Error::msg),
    )?;
    Ok(Answers {
        lead,
        workers,
        reviewer,
        profiles,
        max_agents,
        layout,
        board,
        board_tab,
        files,
        changes,
        git,
        issues: d.issues,
        reuse_gone,
        placement,
    })
}

/// The interactive run: questions pre-filled from the file (and flags),
/// the diff, confirm. `None` = write nothing.
pub fn interactive(
    inp: &mut impl BufRead,
    out: &mut impl Write,
    path: &Path,
    l: &Loaded,
    flags: &WizardArgs,
) -> anyhow::Result<Option<Plan>> {
    if let Some(e) = &l.broken {
        writeln!(out, "{} does not parse: {e}", path.display())?;
        let go = ask(
            inp,
            out,
            "Start over from the defaults (the old file is kept as .bak)? (y/n)",
            "n",
            yes_no,
        )?;
        if !go {
            return Ok(None);
        }
    } else if l.exists {
        writeln!(
            out,
            "Editing {} (Enter keeps the current value; comments and other keys stay)",
            path.display()
        )?;
    } else {
        writeln!(out, "New {}", path.display())?;
    }
    let mut defaults = Answers::from_team(&l.team);
    defaults.apply(flags)?;
    loop {
        let a = interview(inp, out, &defaults)?;
        match plan(path, l, &a) {
            Ok(p) => {
                if !p.changed() {
                    writeln!(out, "\nno changes: {} stays as it is", path.display())?;
                    return Ok(None);
                }
                if p.old.is_some() {
                    writeln!(out, "\n{}", p.diff())?;
                } else {
                    writeln!(out, "\n{}", p.edit.src)?;
                }
                if p.needs_backup() {
                    writeln!(
                        out,
                        "(comments inside {} are not kept; the old file is saved as {})",
                        p.edit.keys.join(", "),
                        p.backup_path().display()
                    )?;
                }
                let go = ask(
                    inp,
                    out,
                    &format!("Write {}? (y/n)", path.display()),
                    "y",
                    yes_no,
                )?;
                return Ok(go.then_some(p));
            }
            Err(e) => {
                // At end of input every question takes its default, so
                // asking again would fail the same way forever (a test
                // once looped for 19 hours, growing `out` to 44 GB).
                if inp.fill_buf()?.is_empty() {
                    bail!("{e:#} (input ended before a valid answer)");
                }
                writeln!(out, "  {e:#}\n  (answer again)")?;
                defaults = a;
            }
        }
    }
}

/// The non-interactive run: flags over the file. A file that does not
/// parse is an error unless `--yes` (then it starts over, with a backup).
pub fn from_flags(path: &Path, l: &Loaded, flags: &WizardArgs) -> anyhow::Result<Plan> {
    if let Some(e) = &l.broken {
        if !flags.yes || flags.print {
            bail!("{} does not parse: {e}", path.display());
        }
        eprintln!(
            "note: {} does not parse ({e}); starting over (old file kept as .bak)",
            path.display()
        );
    }
    let mut a = Answers::from_team(&l.team);
    a.apply(flags)?;
    plan(path, l, &a)
}

/// Write `p` and say so on stderr (`json`: nothing printed).
pub fn write_and_tell(p: &Plan, quiet: bool) -> anyhow::Result<Option<PathBuf>> {
    let bak = p.write()?;
    if !quiet {
        eprintln!("wrote {}", p.path.display());
        if let Some(b) = &bak {
            eprintln!(
                "  comments inside {} were not kept; the old file is {}",
                p.edit.keys.join(", "),
                b.display()
            );
        }
    }
    Ok(bak)
}

/// The answers as `team show --json` reports them.
pub fn answers_json(a: &Answers) -> serde_json::Value {
    json!({
        "lead": a.lead.spec(),
        "workers": a.workers.iter().map(Sel::spec).collect::<Vec<_>>(),
        "reviewer": a.reviewer.as_ref().map(Sel::spec),
        "profiles": a.profiles.iter().map(|(n, p)| (n.clone(), Sel::of_profile(p).spec())).collect::<BTreeMap<_, _>>(),
        "max_agents": a.max_agents,
        "layout": a.layout.to_string(),
        "board": if a.board_tab { "tab".to_string() } else { a.board.to_string() },
        "files": a.files,
        "changes": a.changes,
        "git": a.git,
        "reuse_gone": a.reuse_gone,
        "placement": a.placement.as_str(),
    })
}

// ---------------------------------------------------------------------------
// `jonggrang team show|set`.

#[derive(clap::Subcommand, Debug)]
pub enum TeamCmd {
    /// The team config as the wizard sees it: lead, workers, reviewer (as
    /// KIND[:MODEL][@EFFORT]), profiles, max_agents, tabs. Default: the
    /// project's jonggrang.yaml (the built-in team when there is none).
    Show {
        /// The global config (~/.config/jonggrang/jonggrang.yaml).
        #[arg(long)]
        global: bool,
    },
    /// Change the team config without questions, with the same flags as
    /// `onboard` / `up`; only the keys that change are rewritten (comments
    /// and other keys stay).
    ///
    /// Example:
    ///   jonggrang team set --lead claude:opus@max --worker pi:openai/gpt-5.5@high --workers 2
    ///   jonggrang team set --global --reviewer none --profile deep=pi@high
    #[command(verbatim_doc_comment)]
    Set {
        /// The global config (~/.config/jonggrang/jonggrang.yaml).
        #[arg(long)]
        global: bool,
        #[command(flatten)]
        team: Box<WizardArgs>,
    },
    /// Make the running team match its team file: agents whose harness,
    /// model, effort, role or focus changed are restarted with the new spec,
    /// agents in the file but not running are added, running agents no
    /// longer in it are stopped (workers added at runtime are kept within
    /// max_agents), then placement is applied. Busy agents are restarted
    /// when they are idle, unless --now. The lead is never restarted.
    ///
    /// Example:
    ///   jonggrang team apply --dry-run
    ///   jonggrang team apply --now
    #[command(verbatim_doc_comment)]
    Apply(crate::team::apply::ApplyArgs),
}

fn target_for(root: &Path, global: bool) -> anyhow::Result<Target> {
    if global {
        Target::global()
    } else {
        Ok(Target::project(root))
    }
}

pub fn team_cmd(root: &Path, cmd: TeamCmd, json_out: bool) -> anyhow::Result<i32> {
    match cmd {
        TeamCmd::Apply(a) => crate::team::apply::run(&crate::project::open(root)?, a, json_out),
        TeamCmd::Show { global } => {
            let t = target_for(root, global)?;
            let l = load(&t)?;
            if let Some(e) = &l.broken {
                bail!("{} does not parse: {e}", t.path().display());
            }
            let a = Answers::from_team(&l.team);
            if json_out {
                crate::task::print_json(&json!({
                    "scope": t.scope(),
                    "path": t.path(),
                    "exists": l.exists,
                    "answers": answers_json(&a),
                    "team": l.team,
                }));
                return Ok(0);
            }
            let specs = |v: &[Sel]| {
                if v.is_empty() {
                    "none".to_string()
                } else {
                    v.iter().map(Sel::spec).collect::<Vec<_>>().join(", ")
                }
            };
            println!(
                "{} {}{}",
                t.scope(),
                t.path().display(),
                if l.exists {
                    ""
                } else {
                    " (none: the built-in team)"
                }
            );
            println!("  lead        {}", a.lead);
            println!("  workers     {}", specs(&a.workers));
            println!(
                "  reviewer    {}",
                a.reviewer
                    .as_ref()
                    .map(Sel::spec)
                    .unwrap_or_else(|| "none".into())
            );
            println!("  profiles    {}", profiles_text(&a.profiles));
            println!("  max_agents  {}", a.max_agents);
            println!(
                "  tabs        layout {}, board {}, files {}, changes {}, git {}",
                a.layout,
                if a.board_tab {
                    "tab".to_string()
                } else {
                    a.board.to_string()
                },
                yn(a.files),
                yn(a.changes),
                yn(a.git)
            );
            println!("  reuse_gone  {}", yn(a.reuse_gone));
            println!("  placement   {}", a.placement);
            Ok(0)
        }
        TeamCmd::Set { global, team } => {
            let t = target_for(root, global)?;
            let l = load(&t)?;
            let p = from_flags(t.path(), &l, &team)?;
            let write = !team.print && p.changed();
            let bak = if write { p.write()? } else { None };
            // A new placement moves the running team's agents now.
            let moved = (write && p.team.placement != l.team.placement)
                .then(|| crate::placement::reapply(root, t.path()))
                .flatten();
            if json_out {
                crate::task::print_json(&json!({
                    "scope": t.scope(),
                    "path": t.path(),
                    "written": write,
                    "moved": moved,
                    "changed": p.changed(),
                    "backup": bak,
                    "diff": p.diff(),
                    "answers": answers_json(&Answers::from_team(&p.team)),
                    "team": p.team,
                }));
            } else if team.print {
                print!("{}", p.edit.src);
            } else if write {
                print!("{}", p.diff());
                println!("wrote {}", t.path().display());
                if let Some(b) = bak {
                    println!(
                        "  comments inside {} were not kept; the old file is {}",
                        p.edit.keys.join(", "),
                        b.display()
                    );
                }
                for m in moved.iter().flatten() {
                    println!("moved {} to tab {} (from {})", m.name, m.to, m.from);
                }
            } else {
                println!("{} unchanged", t.path().display());
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(s: &str) -> std::io::Cursor<Vec<u8>> {
        std::io::Cursor::new(s.as_bytes().to_vec())
    }

    /// Output for the interactive tests, capped at 1 MiB: past it every
    /// write fails, so a question loop that never ends fails the test at
    /// once instead of growing without bound (one ran 19 hours, 44 GB).
    #[derive(Default)]
    struct Capped(Vec<u8>);

    impl Write for Capped {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.0.len() + b.len() > 1 << 20 {
                return Err(std::io::Error::other("test output over 1 MiB: a loop?"));
            }
            self.0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Capped {
        fn text(&self) -> String {
            String::from_utf8(self.0.clone()).unwrap()
        }
    }

    fn loaded(src: &str) -> Loaded {
        Loaded {
            src: src.into(),
            team: Team::parse(src).unwrap(),
            exists: true,
            broken: None,
        }
    }

    #[test]
    fn spec_parses_kind_model_effort() {
        assert_eq!(Sel::parse("codex").unwrap(), Sel::kind("codex"));
        let s = Sel::parse("pi:openai/gpt-5.5@high").unwrap();
        assert_eq!(
            (s.harness.as_str(), s.model.as_deref(), s.effort.as_deref()),
            ("pi", Some("openai/gpt-5.5"), Some("high"))
        );
        let s = Sel::parse(" Claude:opus@max ").unwrap();
        assert_eq!(s.spec(), "claude:opus@max");
        assert_eq!(Sel::parse("claude@high").unwrap().spec(), "claude@high");
        for bad in ["", ":opus", "claude:", "claude@", "nosuch", "claude@turbo"] {
            assert!(Sel::parse(bad).is_err(), "{bad:?} accepted");
        }
        let e = Sel::parse_for("--worker", "nosuch")
            .unwrap_err()
            .to_string();
        assert!(e.starts_with("--worker \"nosuch\""), "{e}");
    }

    #[test]
    fn flags_override_and_name_their_flag() {
        let mut a = Answers::default();
        a.apply(&WizardArgs {
            lead: Some("pi:openai/gpt-5.5@high".into()),
            worker: vec!["claude:sonnet".into()],
            workers: Some(3),
            reviewer: Some("codex".into()),
            profile: vec!["deep=pi@high".into()],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(a.workers.len(), 3);
        assert!(a.workers.iter().all(|w| w.spec() == "claude:sonnet"));
        assert_eq!(a.reviewer.as_ref().map(Sel::spec).as_deref(), Some("codex"));
        assert_eq!(a.profiles["deep"].effort.as_deref(), Some("high"));
        // --workers alone cuts.
        a.apply(&WizardArgs {
            workers: Some(1),
            profile: vec!["deep=none".into()],
            reviewer: Some("none".into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(a.workers.len(), 1);
        assert!(a.profiles.is_empty() && a.reviewer.is_none());
        for (flags, name) in [
            (
                WizardArgs {
                    lead: Some("x".into()),
                    ..Default::default()
                },
                "--lead",
            ),
            (
                WizardArgs {
                    worker: vec!["pi@nope".into()],
                    ..Default::default()
                },
                "--worker",
            ),
            (
                WizardArgs {
                    reviewer: Some("y:".into()),
                    ..Default::default()
                },
                "--reviewer",
            ),
            (
                WizardArgs {
                    profile: vec!["p".into()],
                    ..Default::default()
                },
                "--profile",
            ),
            (
                WizardArgs {
                    worker: vec!["pi".into(), "pi".into()],
                    workers: Some(1),
                    ..Default::default()
                },
                "--workers",
            ),
        ] {
            let e = Answers::default().apply(&flags).unwrap_err().to_string();
            assert!(e.starts_with(name), "{name}: {e}");
        }
    }

    #[test]
    fn new_file_defaults_are_the_lead_alone() {
        let t = Target::Global(PathBuf::from("/nonexistent/jonggrang.yaml"));
        let l = Loaded {
            src: t.template(),
            team: Team::parse(&t.template()).unwrap(),
            exists: false,
            broken: None,
        };
        let mut out = Capped::default();
        let a = interview(&mut feed(""), &mut out, &Answers::from_team(&l.team)).unwrap();
        assert_eq!(a, Answers::default());
        let p = plan(t.path(), &l, &a).unwrap();
        assert_eq!(p.edit.src, t.template(), "nothing to change");
        assert_eq!(p.team, Team::default_team());
    }

    const EDITED: &str = "\
# my team
max_agents: 6  # keep it small
tabs:
  - name: team
    layout: main-top
    board: right
  # the viewer
  - name: files
    kind: files
agents:
  - name: lead
    role: lead
    harness: claude
    tab: team
# idle workers stop after 5 minutes
autoscale:
  enabled: true
  idle_secs: 300
env_passthrough: [DATABASE_URL]
";

    #[test]
    fn editing_keeps_comments_and_unknown_keys() {
        let l = loaded(EDITED);
        let mut a = Answers::from_team(&l.team);
        a.apply(&WizardArgs {
            max_agents: Some(8),
            ..Default::default()
        })
        .unwrap();
        let p = plan(Path::new("j.yaml"), &l, &a).unwrap();
        // Only that line changes; its trailing comment goes with it.
        assert_eq!(p.edit.keys, ["max_agents"]);
        assert_eq!(
            p.edit.src,
            EDITED.replace("max_agents: 6  # keep it small", "max_agents: 8")
        );
        assert!(p.edit.lost_comments, "the trailing comment went");

        // Workers + a profile: agents re-rendered, profiles added after it;
        // tabs (with its comment), autoscale and env_passthrough untouched.
        a.apply(&WizardArgs {
            worker: vec!["pi:openai/gpt-5.5@high".into()],
            profile: vec!["quick=claude:sonnet@low".into()],
            ..Default::default()
        })
        .unwrap();
        let p = plan(Path::new("j.yaml"), &l, &a).unwrap();
        assert_eq!(p.edit.keys, ["max_agents", "agents", "profiles"]);
        let src = &p.edit.src;
        for keep in [
            "# my team\n",
            "  # the viewer\n  - name: files\n",
            "# idle workers stop after 5 minutes\nautoscale:\n  enabled: true\n",
            "env_passthrough: [DATABASE_URL]\n",
        ] {
            assert!(src.contains(keep), "lost {keep:?}:\n{src}");
        }
        assert!(
            src.contains("name: worker-1") && src.contains("model: openai/gpt-5.5"),
            "{src}"
        );
        let pi = src.find("profiles:").unwrap();
        assert!(
            src.find("agents:").unwrap() < pi && pi < src.find("# idle").unwrap(),
            "{src}"
        );
        assert!(p.team.autoscale.enabled);
        assert_eq!(p.team.agents.len(), 2);
        // Back from the result: the same answers.
        assert_eq!(Answers::from_team(&p.team), a);

        // Dropping the files tab re-renders tabs: its comment is lost.
        a.files = false;
        let p = plan(Path::new("j.yaml"), &l, &a).unwrap();
        assert!(p.edit.lost_comments && p.edit.keys.contains(&"tabs".to_string()));
        assert!(!p.edit.src.contains("kind: files"));
        // No change: the same text.
        let same = plan(Path::new("j.yaml"), &l, &Answers::from_team(&l.team)).unwrap();
        assert_eq!(same.edit.src, EDITED);
        assert!(same.edit.keys.is_empty());
    }

    #[test]
    fn interactive_prefills_and_shows_a_diff() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("jonggrang.yaml");
        std::fs::write(&p, EDITED).unwrap();
        let l = loaded(EDITED);
        let flags = WizardArgs::default();
        let mut out = Capped::default();
        // Every Enter keeps the file.
        let r = interactive(&mut feed(""), &mut out, &p, &l, &flags).unwrap();
        assert!(r.is_none());
        assert!(out.text().contains("no changes"));
        // lead, workers=2, same? n, w1, w2, reviewer, profiles, max, then
        // Enter for the rest (… reuse_gone, placement), confirm.
        let mut out = Capped::default();
        let plan = interactive(
            &mut feed("pi@high\n2\nn\nclaude\ncodex@low\nclaude:opus@max\n\n\n\n\n\n\n\n\n\ny\n"),
            &mut out,
            &p,
            &l,
            &flags,
        )
        .unwrap()
        .unwrap();
        let out = out.text();
        assert!(out.contains("[claude]"), "lead pre-filled: {out}");
        assert!(out.contains("-    harness: claude"), "diff shown: {out}");
        let t = &plan.team;
        let specs: Vec<String> = t
            .agents
            .iter()
            .map(|a| format!("{}={}", a.name, Sel::of(a)))
            .collect();
        assert_eq!(
            specs,
            [
                "lead=pi@high",
                "worker-1=claude",
                "worker-2=codex@low",
                "reviewer=claude:opus@max"
            ]
        );
        assert!(plan
            .edit
            .src
            .contains("# idle workers stop after 5 minutes"));
        // Bad answers are asked again; max below the agents re-asks all.
        let mut out = Capped::default();
        let r = interactive(
            &mut feed(concat!(
                "nosuch\n\n3\ny\n\n\n\n1\n\n\n\n\n\n\n\n",
                "\n\n\n\n\n\n6\n\n\n\n\n\n\n\nn\n"
            )),
            &mut out,
            &p,
            &l,
            &flags,
        )
        .unwrap();
        assert!(r.is_none(), "declined");
        let out = out.text();
        assert!(out.contains("unknown harness \"nosuch\""), "{out}");
        assert!(out.contains("answer again"), "{out}");
    }

    /// Input that ends while the answers still fail (max below the agents)
    /// is an error, not the same questions again forever.
    #[test]
    fn input_ending_on_a_bad_answer_is_an_error_not_a_loop() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("jonggrang.yaml");
        std::fs::write(&p, EDITED).unwrap();
        let l = loaded(EDITED);
        let mut out = Capped::default();
        let e = interactive(
            &mut feed("\n3\ny\n\n\n\n1\n"),
            &mut out,
            &p,
            &l,
            &WizardArgs::default(),
        )
        .unwrap_err();
        assert!(format!("{e:#}").contains("input ended"), "{e:#}");
        assert_eq!(out.text().matches("(answer again)").count(), 0);
    }

    #[test]
    fn board_tab_files_and_git_toggle() {
        let base = Team::default_team();
        let mut a = Answers::from_team(&base);
        a.board_tab = true;
        a.git = false;
        let t = a.apply_to(&base);
        let names: Vec<&str> = t.tabs.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["team", "board", "files", "changes", "issues"]);
        assert_eq!(t.tabs[0].board, Board::None);
        let back = Answers::from_team(&t);
        assert_eq!(back, a);
        let mut b = back.clone();
        b.board_tab = false;
        b.board = Board::Bottom;
        b.git = true;
        let t2 = b.apply_to(&t);
        let names: Vec<&str> = t2.tabs.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["team", "files", "changes", "git", "issues"]);
        assert_eq!(t2.tabs[0].board, Board::Bottom);
        assert!(board_choice("none").is_err());
    }
}
