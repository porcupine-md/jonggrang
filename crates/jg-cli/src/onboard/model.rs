//! The state behind `jonggrang onboard`, without any terminal: the six
//! steps, the values each one edits (pre-filled from the existing global
//! team file and candi's config.toml), skip/back/next, and what a write
//! would change ([`Onboard::changes`]). The TUI ([`super::tui`]) draws it
//! and feeds it keys; nothing here writes until [`apply`].
use super::candi_cfg::{self, Prefs};
use super::checks::{self, Candi, Report};
use crate::placement::Placement;
use crate::team::{AgentSpec, Team, DEFAULT_TAB};
use crate::wizard::{self, Answers, Sel};
use jg_proto::Role;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Checks,
    Harnesses,
    Team,
    Integrations,
    Preferences,
    Summary,
}

impl Step {
    pub const ALL: [Step; 6] = [
        Step::Checks,
        Step::Harnesses,
        Step::Team,
        Step::Integrations,
        Step::Preferences,
        Step::Summary,
    ];

    pub fn index(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).expect("a step")
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Checks => "Checks",
            Step::Harnesses => "Harnesses",
            Step::Team => "Team",
            Step::Integrations => "Integrations",
            Step::Preferences => "Preferences",
            Step::Summary => "Summary",
        }
    }

    /// The step's intro under its header: what it is for, and what most
    /// people should do. (The Summary's second line, the paths Apply
    /// writes, is added by the TUI.)
    pub fn about(self) -> &'static str {
        match self {
            Step::Checks => {
                "What this machine has. Nothing to change here; install anything marked missing, then press Next."
            }
            Step::Harnesses => {
                "Which AI CLI the lead, workers and reviewer run. The defaults are fine; press Next to keep them."
            }
            Step::Team => {
                "How many workers start beside the lead, which review lanes run, autoscale and placement. The defaults are fine; press Next."
            }
            Step::Integrations => {
                "candi hooks that show each agent's state (working, idle) in candi. Turn on the ones marked missing or outdated, or press Next."
            }
            Step::Preferences => {
                "candi's theme and prefix key, session upgrades, restarts, notifications and an SSH machine. All optional; press Next to keep them."
            }
            Step::Summary => {
                "Every change, before anything is written. Nothing is written until you press Apply."
            }
        }
    }

    /// "Step N of 6 · Title".
    pub fn header(self) -> String {
        format!(
            "Step {} of {} · {}",
            self.index() + 1,
            Step::ALL.len(),
            self.title()
        )
    }

    pub fn next(self) -> Step {
        Step::ALL[(self.index() + 1).min(Step::ALL.len() - 1)]
    }

    pub fn prev(self) -> Step {
        Step::ALL[self.index().saturating_sub(1)]
    }
}

/// The review lanes onboard offers (a reviewer's `focus`; `code` is the
/// default and written without one).
pub const LANES: &[&str] = &["code", "security", "e2e"];

/// The most agents onboard (and `up`'s wizard) raises `max_agents` to, the
/// lead and reviewers included. A larger `max_agents` already in the file
/// is kept.
pub const MAX_AGENTS_CAP: usize = 10;

/// The most workers the count goes up to (the lead takes one slot; review
/// lanes take more, see [`Onboard::workers_cap`]).
pub const MAX_WORKERS: usize = MAX_AGENTS_CAP - 1;

/// Everything the steps edit.
#[derive(Debug, Clone, PartialEq)]
pub struct Values {
    pub lead: Sel,
    /// What the workers run (the first worker's, else the lead's harness).
    pub worker: Sel,
    pub workers: usize,
    pub reviewer: Option<Sel>,
    /// Lanes with a reviewer; empty exactly when `reviewer` is `None`.
    pub lanes: BTreeSet<String>,
    pub autoscale: bool,
    pub placement: Placement,
    pub auto_restart_stale: bool,
    /// Notifications on (the team file's `notify: enabled`).
    pub notifications: bool,
    pub prefs: Prefs,
    /// Harnesses whose candi integration to install or update.
    pub integrations: BTreeSet<String>,
    /// An SSH target to save as a machine (empty: none).
    pub machine: String,
}

fn lane_of(a: &AgentSpec) -> &str {
    a.focus.as_deref().unwrap_or("code")
}

impl Values {
    fn new(a: &Answers, team: &Team, prefs: &Prefs) -> Values {
        let lanes: BTreeSet<String> = if a.reviewer.is_some() {
            let l: BTreeSet<String> = team
                .agents
                .iter()
                .filter(|x| x.role() == Role::Reviewer)
                .map(|x| lane_of(x).to_string())
                .collect();
            if l.is_empty() {
                // A reviewer the flags added.
                ["code".to_string()].into()
            } else {
                l
            }
        } else {
            BTreeSet::new()
        };
        Values {
            lead: a.lead.clone(),
            worker: a
                .workers
                .first()
                .cloned()
                .unwrap_or_else(|| Sel::kind(&a.lead.harness)),
            workers: a.workers.len(),
            reviewer: a.reviewer.clone(),
            lanes,
            autoscale: team.autoscale.enabled,
            placement: a.placement,
            auto_restart_stale: team.auto_restart_stale,
            notifications: team.notify.enabled.unwrap_or(true),
            prefs: prefs.clone(),
            integrations: BTreeSet::new(),
            machine: String::new(),
        }
    }
}

/// One editable row of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Lead,
    Worker,
    Reviewer,
    Workers,
    Lane(&'static str),
    Autoscale,
    Placement,
    Integration(&'static str),
    Theme,
    Prefix,
    AutoUpgrade,
    AutoRestartStale,
    Notifications,
    Machine,
}

impl Field {
    pub fn label(&self) -> String {
        match self {
            Field::Lead => "Lead".into(),
            Field::Worker => "Workers run".into(),
            Field::Reviewer => "Reviewer".into(),
            Field::Workers => "Workers".into(),
            Field::Lane(l) => format!("Review lane: {l}"),
            Field::Autoscale => "Autoscale".into(),
            Field::Placement => "Placement".into(),
            Field::Integration(k) => (*k).into(),
            Field::Theme => "candi theme".into(),
            Field::Prefix => "candi prefix key".into(),
            Field::AutoUpgrade => "Upgrade sessions".into(),
            Field::AutoRestartStale => "Restart stale agents".into(),
            Field::Notifications => "Notifications".into(),
            Field::Machine => "Add SSH machine".into(),
        }
    }

    /// Edited as text (↵), not only cycled.
    pub fn is_text(&self) -> bool {
        matches!(
            self,
            Field::Lead
                | Field::Worker
                | Field::Reviewer
                | Field::Workers
                | Field::Prefix
                | Field::Machine
        )
    }
}

fn on_off(b: bool) -> String {
    if b { "on" } else { "off" }.into()
}

/// What a write changes.
#[derive(Debug, Clone)]
pub struct Changes {
    /// The global team file, when it changes.
    pub team: Option<wizard::Plan>,
    /// candi's config.toml: path, old text (`None`: new file), new text.
    pub candi: Option<(PathBuf, Option<String>, String)>,
    /// candi integrations to install: harness and the file it writes.
    pub installs: Vec<(String, Option<PathBuf>)>,
    /// An SSH machine to add.
    pub machine: Option<String>,
    /// `max_agents` raised to fit the agents chosen: (was, now).
    pub fit: Option<(usize, usize)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.team.is_none()
            && self.candi.is_none()
            && self.installs.is_empty()
            && self.machine.is_none()
    }

    /// The summary: diffs and commands, one line each.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some((was, now)) = self.fit {
            out.push(format!(
                "max_agents {was} → {now} (fits the {now} agents chosen)"
            ));
            out.push(String::new());
        }
        if let Some(p) = &self.team {
            out.extend(p.diff().lines().map(str::to_string));
            if p.needs_backup() {
                out.push(format!(
                    "(comments inside {} are not kept: the old file is saved as {})",
                    p.edit.keys.join(", "),
                    p.backup_path().display()
                ));
            }
            out.push(String::new());
        }
        if let Some((path, old, new)) = &self.candi {
            let d = wizard::diff(path, old.as_deref().unwrap_or(""), new);
            out.extend(d.lines().map(str::to_string));
            out.push(String::new());
        }
        for (k, at) in &self.installs {
            let at = at
                .as_ref()
                .map(|p| format!("  (writes {})", p.display()))
                .unwrap_or_default();
            out.push(format!(
                "run: jonggrang runtime integration install {k}{at}"
            ));
        }
        if let Some(m) = &self.machine {
            out.push(format!("run: jonggrang machine add {m}"));
        }
        if self.is_empty() {
            out.push("Nothing to change: every step keeps what is there.".into());
        }
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        out
    }
}

/// The wizard's whole state.
#[derive(Debug, Clone)]
pub struct Onboard {
    pub step: Step,
    /// The selected row of the step (the Summary's scroll offset).
    pub cursor: usize,
    /// As found (files and machine).
    pub orig: Values,
    /// As edited so far.
    pub cur: Values,
    pub team_path: PathBuf,
    pub team: wizard::Loaded,
    /// The answers the flags gave (or the file's): everything the steps do
    /// not ask about comes from here.
    base: Answers,
    pub candi: Option<candi_cfg::Loaded>,
    pub report: Report,
    /// A text field being edited, and its text.
    pub editing: Option<(Field, String)>,
    pub help: bool,
    pub confirm_quit: bool,
    /// One line of feedback (errors, "copied").
    pub flash: Option<String>,
    /// The rows, whatever the step (`up`'s wizard edits a project team
    /// with a subset of the fields).
    pub only: Option<Vec<Field>>,
    /// The focused navigation button (Tab), `None`: the rows.
    pub focus: Option<super::nav::Button>,
    /// The harness picker open on a Lead / Workers run / Reviewer row (↵).
    pub picker: Option<Picker>,
}

/// One entry of the harness picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// A harness kind (first list).
    Harness { kind: String, installed: bool },
    /// The reviewer row's "no reviewer".
    NoReviewer,
    /// A model/effort preset of the picked harness (second list); a bare
    /// kind is "keep the harness default".
    Spec(Sel),
    /// Type a SPEC in the text box.
    Custom,
}

impl Pick {
    /// The entry as listed, and a note after it (dimmed).
    pub fn label(&self) -> (String, &'static str) {
        match self {
            Pick::Harness { kind, installed } => (
                kind.clone(),
                if *installed { "" } else { "(not installed)" },
            ),
            Pick::NoReviewer => ("none".into(), "(no reviewer)"),
            Pick::Spec(s) if s.model.is_none() && s.effort.is_none() => {
                (s.spec(), "(harness default)")
            }
            Pick::Spec(s) => (s.spec(), ""),
            Pick::Custom => ("Custom…".into(), "(type a SPEC)"),
        }
    }
}

/// The list popup ↵ opens on a harness row: first the harnesses, then
/// the picked harness's model/effort presets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub field: Field,
    /// The harness picked in the first list (`None`: still choosing one).
    pub harness: Option<String>,
    pub items: Vec<Pick>,
    /// The highlighted entry.
    pub sel: usize,
    /// The entry the row has now (marked), if listed.
    pub current: Option<usize>,
}

impl Picker {
    pub fn title(&self) -> String {
        match &self.harness {
            None => format!(" {}: harness ", self.field.label()),
            Some(k) => format!(" {}: {k} model / effort ", self.field.label()),
        }
    }
}

/// What the terminal side must do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Quit,
    Write,
    Recheck,
    /// Put this on the clipboard (OSC 52).
    Copy(String),
}

impl Onboard {
    /// From the loaded files; `flags` (the `setup` flags) pre-fill on top.
    pub fn new(
        team_path: PathBuf,
        team: wizard::Loaded,
        candi: Option<candi_cfg::Loaded>,
        report: Report,
        flags: &wizard::WizardArgs,
    ) -> anyhow::Result<Onboard> {
        let prefs = candi.as_ref().map(|c| c.prefs.clone()).unwrap_or_default();
        let file = Answers::from_team(&team.team);
        let orig = Values::new(&file, &team.team, &prefs);
        let mut base = file;
        base.apply(flags)?;
        let cur = Values::new(&base, &base.apply_to(&team.team), &prefs);
        let cur = Values {
            autoscale: orig.autoscale,
            auto_restart_stale: orig.auto_restart_stale,
            notifications: orig.notifications,
            lanes: if cur.reviewer.is_some() && orig.reviewer.is_some() {
                orig.lanes.clone()
            } else {
                cur.lanes
            },
            ..cur
        };
        Ok(Onboard {
            step: Step::Checks,
            cursor: 0,
            orig,
            cur,
            team_path,
            team,
            base,
            candi,
            report,
            editing: None,
            help: false,
            confirm_quit: false,
            flash: None,
            only: None,
            // Next is focused from the start: ↵ through every step, then
            // Apply, is the quick path.
            focus: Some(super::nav::Button::Next),
            picker: None,
        })
    }

    /// Harnesses jonggrang supports and this machine has (cycled through by
    /// space), plus the current one.
    pub fn choices(&self, current: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .report
            .harnesses
            .iter()
            .filter(|h| h.supported && h.installed)
            .map(|h| h.kind.to_string())
            .collect();
        if v.is_empty() {
            v = crate::setup::KINDS.iter().map(|k| k.to_string()).collect();
        }
        if !v.iter().any(|k| k == current) {
            v.insert(0, current.to_string());
        }
        v
    }

    /// Harnesses candi can hook, installed here: the Integrations rows.
    pub fn integration_kinds(&self) -> Vec<&'static str> {
        self.report
            .harnesses
            .iter()
            .filter(|h| h.supported && h.installed && h.candi != Candi::Unknown)
            .map(|h| h.kind)
            .collect()
    }

    /// The Checks rows: tools, then supported harnesses.
    pub fn check_rows(&self) -> usize {
        self.report.tools.len() + self.report.harnesses.iter().filter(|h| h.supported).count()
    }

    /// The install hint of the selected Checks row, when it is missing.
    pub fn selected_hint(&self) -> Option<&'static str> {
        let n = self.report.tools.len();
        if self.cursor < n {
            let t = &self.report.tools[self.cursor];
            return t.hint.filter(|_| !t.ok);
        }
        let h = self
            .report
            .harnesses
            .iter()
            .filter(|h| h.supported)
            .nth(self.cursor - n)?;
        h.hint.filter(|_| !h.installed)
    }

    pub fn fields(&self) -> Vec<Field> {
        if let Some(f) = &self.only {
            return f.clone();
        }
        match self.step {
            Step::Checks | Step::Summary => vec![],
            Step::Harnesses => vec![Field::Lead, Field::Worker, Field::Reviewer],
            Step::Team => {
                let mut v = vec![Field::Workers];
                v.extend(LANES.iter().map(|l| Field::Lane(l)));
                v.extend([Field::Autoscale, Field::Placement]);
                v
            }
            Step::Integrations => self
                .integration_kinds()
                .into_iter()
                .map(Field::Integration)
                .collect(),
            Step::Preferences => {
                let mut v = vec![];
                if self.candi_editable() {
                    v.extend([Field::Theme, Field::Prefix, Field::AutoUpgrade]);
                }
                v.extend([
                    Field::AutoRestartStale,
                    Field::Notifications,
                    Field::Machine,
                ]);
                v
            }
        }
    }

    /// candi's config can be edited (a path, and it parses).
    pub fn candi_editable(&self) -> bool {
        self.candi.as_ref().is_some_and(|c| c.broken.is_none())
    }

    /// How many rows the step has (for the cursor).
    pub fn rows(&self) -> usize {
        match self.step {
            Step::Checks => self.check_rows(),
            Step::Summary => self.summary_lines().len(),
            _ => self.fields().len(),
        }
    }

    /// A field's value in `v`, as shown.
    pub fn value(&self, f: &Field, v: &Values) -> String {
        match f {
            Field::Lead => v.lead.spec(),
            Field::Worker => v.worker.spec(),
            Field::Reviewer => v.reviewer.as_ref().map_or("none".into(), Sel::spec),
            Field::Workers => v.workers.to_string(),
            Field::Lane(l) => on_off(v.lanes.contains(*l)),
            Field::Autoscale => on_off(v.autoscale),
            Field::Placement => v.placement.as_str().into(),
            Field::Integration(k) => {
                if v.integrations.contains(*k) {
                    match self.candi_state(k) {
                        Candi::Installed => "reinstall".into(),
                        Candi::Outdated => "update".into(),
                        _ => "install".into(),
                    }
                } else {
                    "keep".into()
                }
            }
            Field::Theme => v.prefs.theme_shown().into(),
            Field::Prefix => v.prefs.prefix_shown().into(),
            Field::AutoUpgrade => on_off(v.prefs.auto_upgrade_on()),
            Field::AutoRestartStale => on_off(v.auto_restart_stale),
            Field::Notifications => on_off(v.notifications),
            Field::Machine => {
                if v.machine.is_empty() {
                    "none".into()
                } else {
                    v.machine.clone()
                }
            }
        }
    }

    pub fn candi_state(&self, kind: &str) -> Candi {
        self.report
            .harnesses
            .iter()
            .find(|h| h.kind == kind)
            .map_or(Candi::Unknown, |h| h.candi)
    }

    /// The step has changes.
    pub fn step_changed(&self, s: Step) -> bool {
        let (o, c) = (&self.orig, &self.cur);
        match s {
            Step::Checks | Step::Summary => false,
            Step::Harnesses => o.lead != c.lead || o.worker != c.worker || o.reviewer != c.reviewer,
            Step::Team => {
                o.workers != c.workers
                    || o.lanes != c.lanes
                    || o.autoscale != c.autoscale
                    || o.placement != c.placement
            }
            Step::Integrations => o.integrations != c.integrations,
            Step::Preferences => {
                o.prefs != c.prefs
                    || o.auto_restart_stale != c.auto_restart_stale
                    || o.notifications != c.notifications
                    || o.machine != c.machine
            }
        }
    }

    pub fn has_changes(&self) -> bool {
        self.changes().map(|c| !c.is_empty()).unwrap_or(true)
    }

    // -----------------------------------------------------------------
    // Moving.

    pub fn go(&mut self, s: Step) {
        self.step = s;
        self.cursor = 0;
        self.editing = None;
        self.picker = None;
    }

    pub fn next(&mut self) {
        self.go(self.step.next());
    }

    pub fn back(&mut self) {
        self.go(self.step.prev());
    }

    /// Skip the step: keep what is there (undo its edits) and go on.
    pub fn skip(&mut self) {
        let o = self.orig.clone();
        let c = &mut self.cur;
        match self.step {
            Step::Checks | Step::Summary => {}
            Step::Harnesses => {
                c.lead = o.lead;
                c.worker = o.worker;
                c.reviewer = o.reviewer;
                c.lanes = o.lanes;
            }
            Step::Team => {
                c.workers = o.workers;
                c.autoscale = o.autoscale;
                c.placement = o.placement;
                if c.reviewer.is_some() != o.reviewer.is_some() {
                    c.reviewer = o.reviewer;
                }
                c.lanes = o.lanes;
            }
            Step::Integrations => c.integrations = o.integrations,
            Step::Preferences => {
                c.prefs = o.prefs;
                c.auto_restart_stale = o.auto_restart_stale;
                c.notifications = o.notifications;
                c.machine = o.machine;
            }
        }
        self.next();
    }

    pub fn up(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn down(&mut self) {
        let n = self.rows();
        if self.cursor + 1 < n {
            self.cursor += 1;
        }
    }

    fn field(&self) -> Option<Field> {
        self.fields().get(self.cursor).cloned()
    }

    // -----------------------------------------------------------------
    // Editing.

    /// Space: cycle or toggle the selected field (text fields that cannot
    /// be cycled start editing).
    pub fn toggle(&mut self) {
        let Some(f) = self.field() else { return };
        let c = &mut self.cur;
        match &f {
            Field::Lead => {
                let ch = self.choices(&self.cur.lead.harness);
                self.cur.lead = Sel::kind(&cycle(&ch, &self.cur.lead.harness));
            }
            Field::Worker => {
                let ch = self.choices(&self.cur.worker.harness);
                self.cur.worker = Sel::kind(&cycle(&ch, &self.cur.worker.harness));
            }
            Field::Reviewer => {
                let cur = self.cur.reviewer.as_ref().map(|s| s.harness.clone());
                let mut ch = self.choices(cur.as_deref().unwrap_or("none"));
                ch.retain(|k| k != "none");
                ch.push("none".into());
                let next = cycle(&ch, cur.as_deref().unwrap_or("none"));
                self.set_reviewer((next != "none").then(|| Sel::kind(&next)));
            }
            Field::Workers => {
                let cap = self.workers_cap();
                self.cur.workers = (self.cur.workers + 1) % (cap + 1);
            }
            Field::Lane(l) => {
                if !c.lanes.remove(*l) {
                    c.lanes.insert(l.to_string());
                }
                if c.lanes.is_empty() {
                    c.reviewer = None;
                } else if c.reviewer.is_none() {
                    c.reviewer = Some(Sel::kind(&c.lead.harness));
                }
                self.fit_workers();
            }
            Field::Autoscale => c.autoscale = !c.autoscale,
            Field::Placement => {
                c.placement = match c.placement {
                    Placement::Tab => Placement::Role,
                    Placement::Role => Placement::Pane,
                    Placement::Pane => Placement::Tab,
                }
            }
            Field::Integration(k) => {
                if !c.integrations.remove(*k) {
                    c.integrations.insert(k.to_string());
                }
            }
            Field::Theme => {
                let now = c.prefs.theme_shown().to_string();
                let next = cycle(
                    &candi_cfg::THEMES
                        .iter()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>(),
                    &now,
                );
                c.prefs.theme = Some(next);
                if self.orig.prefs.theme.is_none()
                    && self.cur.prefs.theme.as_deref() == Some(candi_cfg::DEFAULT_THEME)
                {
                    self.cur.prefs.theme = None;
                }
            }
            Field::AutoUpgrade => {
                let on = !c.prefs.auto_upgrade_on();
                c.prefs.auto_upgrade = if on && self.orig.prefs.auto_upgrade.is_none() {
                    None
                } else {
                    Some(on)
                };
            }
            Field::AutoRestartStale => c.auto_restart_stale = !c.auto_restart_stale,
            Field::Notifications => c.notifications = !c.notifications,
            Field::Prefix | Field::Machine => self.edit(),
        }
    }

    fn set_reviewer(&mut self, r: Option<Sel>) {
        let c = &mut self.cur;
        match (&r, c.reviewer.is_some()) {
            (None, _) => c.lanes.clear(),
            (Some(_), false) => {
                c.lanes = if self.orig.lanes.is_empty() {
                    ["code".to_string()].into()
                } else {
                    self.orig.lanes.clone()
                }
            }
            _ => {}
        }
        c.reviewer = r;
        self.fit_workers();
    }

    /// The most agents the team may grow to here: [`MAX_AGENTS_CAP`], or
    /// the file's (or flags') larger `max_agents`.
    pub fn agent_limit(&self) -> usize {
        MAX_AGENTS_CAP.max(self.base.max_agents)
    }

    /// The most workers that fit under [`Self::agent_limit`] beside the
    /// lead, the reviewers and any other agents of the team.
    pub fn workers_cap(&self) -> usize {
        let t = self.new_team();
        let others = t.agents.iter().filter(|a| a.role() != Role::Worker).count();
        MAX_WORKERS.min(self.agent_limit().saturating_sub(others))
    }

    /// A reviewer lane added: lower the workers count when it no longer
    /// fits (said in `flash`).
    fn fit_workers(&mut self) {
        let cap = self.workers_cap();
        if self.cur.workers > cap {
            self.cur.workers = cap;
            self.flash = Some(format!(
                "workers lowered to {cap}: a team has at most {} agents",
                self.agent_limit()
            ));
        }
    }

    /// `max_agents` raised to fit the agents chosen, as (was, now).
    pub fn max_agents_fit(&self) -> Option<(usize, usize)> {
        let now = self.new_team().max_agents;
        (now != self.base.max_agents).then_some((self.base.max_agents, now))
    }

    /// ↵: a harness row opens the picker; a text field is edited (its
    /// current value pre-filled); anything else toggles.
    pub fn edit(&mut self) {
        let Some(f) = self.field() else { return };
        if matches!(f, Field::Lead | Field::Worker | Field::Reviewer) {
            return self.open_picker(f);
        }
        if !f.is_text() {
            return self.toggle();
        }
        let text = match &f {
            Field::Prefix => self.cur.prefs.prefix.clone().unwrap_or_default(),
            Field::Machine => self.cur.machine.clone(),
            _ => self.value(&f, &self.cur),
        };
        self.editing = Some((f, text));
    }

    // -----------------------------------------------------------------
    // The harness picker.

    /// What a harness row has now (`None`: no reviewer).
    pub fn sel_of(&self, f: &Field) -> Option<Sel> {
        match f {
            Field::Lead => Some(self.cur.lead.clone()),
            Field::Worker => Some(self.cur.worker.clone()),
            Field::Reviewer => self.cur.reviewer.clone(),
            _ => None,
        }
    }

    /// The first list: harnesses installed here, then any the team names
    /// (this row's, as found or as edited, and the other rows') that are
    /// not installed, marked; the reviewer row ends with `none`.
    pub fn harness_picks(&self, f: &Field) -> Vec<Pick> {
        let installed: Vec<&str> = self
            .report
            .harnesses
            .iter()
            .filter(|h| h.supported && h.installed)
            .map(|h| h.kind)
            .collect();
        let mut v: Vec<Pick> = installed
            .iter()
            .map(|k| Pick::Harness {
                kind: k.to_string(),
                installed: true,
            })
            .collect();
        let named = [
            self.sel_of(f).map(|s| s.harness),
            match f {
                Field::Lead => Some(self.orig.lead.harness.clone()),
                Field::Worker => Some(self.orig.worker.harness.clone()),
                _ => self.orig.reviewer.as_ref().map(|s| s.harness.clone()),
            },
            Some(self.cur.lead.harness.clone()),
            Some(self.cur.worker.harness.clone()),
            self.cur.reviewer.as_ref().map(|s| s.harness.clone()),
        ];
        for k in named.into_iter().flatten() {
            let listed = v
                .iter()
                .any(|p| matches!(p, Pick::Harness { kind, .. } if *kind == k));
            if !listed {
                v.push(Pick::Harness {
                    kind: k,
                    installed: false,
                });
            }
        }
        if v.is_empty() {
            // Nothing found (a check that could not run): every kind.
            v = crate::setup::KINDS
                .iter()
                .map(|k| Pick::Harness {
                    kind: k.to_string(),
                    installed: false,
                })
                .collect();
        }
        if *f == Field::Reviewer {
            v.push(Pick::NoReviewer);
        }
        v
    }

    /// The second list for harness `kind`: the harness default first, the
    /// model/effort selections the team already uses with it (its agents,
    /// its profiles, this row), each effort the harness takes, `Custom…`.
    /// No model name here is made up: models come from the team only.
    pub fn presets(&self, f: &Field, kind: &str) -> Vec<Pick> {
        let mut sels = vec![Sel::kind(kind)];
        let mut add = |s: Sel| {
            if s.harness == kind && !sels.contains(&s) {
                sels.push(s);
            }
        };
        if let Some(s) = self.sel_of(f) {
            add(s);
        }
        let was = match f {
            Field::Lead => Some(self.orig.lead.clone()),
            Field::Worker => Some(self.orig.worker.clone()),
            _ => self.orig.reviewer.clone(),
        };
        if let Some(s) = was {
            add(s);
        }
        let t = &self.team.team;
        for a in &t.agents {
            add(Sel::of(a));
        }
        for p in t.profiles.values() {
            add(Sel {
                harness: p.harness.clone(),
                model: p.model.clone(),
                effort: p.effort.clone(),
            });
        }
        for e in jg_hook::harness::Effort::ALL {
            let e = e.as_str();
            if crate::team::check_selection(kind, None, Some(e)).is_ok() {
                add(Sel {
                    harness: kind.into(),
                    model: None,
                    effort: Some(e.into()),
                });
            }
        }
        let mut v: Vec<Pick> = sels.into_iter().map(Pick::Spec).collect();
        v.push(Pick::Custom);
        v
    }

    /// ↵ on a harness row: the harness list, the row's harness marked and
    /// highlighted.
    pub fn open_picker(&mut self, f: Field) {
        let items = self.harness_picks(&f);
        let now = self.sel_of(&f);
        let current = items.iter().position(|p| match (p, &now) {
            (Pick::Harness { kind, .. }, Some(s)) => *kind == s.harness,
            (Pick::NoReviewer, None) => true,
            _ => false,
        });
        self.flash = None;
        self.picker = Some(Picker {
            field: f,
            harness: None,
            sel: current.unwrap_or(0),
            current,
            items,
        });
    }

    /// ↑ / ↓ in the picker (wrapping).
    pub fn pick_move(&mut self, up: bool) {
        if let Some(p) = self.picker.as_mut() {
            let n = p.items.len().max(1);
            p.sel = if up {
                (p.sel + n - 1) % n
            } else {
                (p.sel + 1) % n
            };
        }
    }

    /// Esc: close the picker, changing nothing.
    pub fn pick_cancel(&mut self) {
        self.picker = None;
    }

    /// ↵ (or a click) on entry `i`: a harness opens its presets; a preset
    /// or `none` sets the row and closes; `Custom…` opens the SPEC box.
    pub fn pick(&mut self, i: usize) {
        let Some(p) = self.picker.clone() else { return };
        let Some(item) = p.items.get(i).cloned() else {
            return;
        };
        let f = p.field.clone();
        let now = self.sel_of(&f);
        match item {
            Pick::Harness { kind, .. } => {
                let items = self.presets(&f, &kind);
                // The row's own selection when it keeps its harness, else
                // the harness default: one ↵ finishes either way.
                let current = now.as_ref().and_then(|s| {
                    items
                        .iter()
                        .position(|x| matches!(x, Pick::Spec(y) if y == s))
                });
                self.picker = Some(Picker {
                    field: f,
                    harness: Some(kind),
                    sel: current.unwrap_or(0),
                    current,
                    items,
                });
            }
            Pick::NoReviewer => {
                self.picker = None;
                self.set_reviewer(None);
            }
            Pick::Spec(s) => {
                self.picker = None;
                match f {
                    Field::Lead => self.cur.lead = s,
                    Field::Worker => self.cur.worker = s,
                    Field::Reviewer => self.set_reviewer(Some(s)),
                    _ => {}
                }
            }
            Pick::Custom => {
                self.picker = None;
                let kind = p.harness.unwrap_or_default();
                let text = match now {
                    Some(s) if s.harness == kind => s.spec(),
                    _ => kind,
                };
                self.editing = Some((f, text));
            }
        }
    }

    /// ↵ in the picker: pick the highlighted entry.
    pub fn pick_selected(&mut self) {
        if let Some(i) = self.picker.as_ref().map(|p| p.sel) {
            self.pick(i);
        }
    }

    /// Commit the text being edited. Bad input keeps editing, with the
    /// error in `flash`.
    pub fn commit(&mut self) {
        let Some((f, text)) = self.editing.clone() else {
            return;
        };
        let t = text.trim();
        let res: anyhow::Result<()> = (|| {
            match &f {
                Field::Lead => self.cur.lead = Sel::parse(t)?,
                Field::Worker => self.cur.worker = Sel::parse(t)?,
                Field::Reviewer => {
                    let none = matches!(t.to_lowercase().as_str(), "" | "none" | "-" | "no");
                    let r = if none { None } else { Some(Sel::parse(t)?) };
                    self.set_reviewer(r);
                }
                Field::Workers => {
                    let cap = self.workers_cap();
                    let n: usize = t
                        .parse()
                        .map_err(|_| anyhow::anyhow!("workers: a number from 0 to {cap}"))?;
                    if n > cap {
                        anyhow::bail!(
                            "workers: at most {cap} (a team has at most {} agents, the lead and reviewers included)",
                            self.agent_limit()
                        );
                    }
                    self.cur.workers = n;
                }
                Field::Prefix => {
                    if t.contains(['"', '\n']) {
                        anyhow::bail!("prefix: a key like ctrl+b, ctrl+a or f12");
                    }
                    self.cur.prefs.prefix = if t.is_empty() {
                        None
                    } else if self.orig.prefs.prefix.as_deref() == Some(t) {
                        self.orig.prefs.prefix.clone()
                    } else {
                        Some(t.to_string())
                    };
                }
                Field::Machine => {
                    if t.starts_with('-') || t.contains(char::is_whitespace) {
                        anyhow::bail!(
                            "machine: an SSH target like user@host or an ssh config host"
                        );
                    }
                    self.cur.machine = t.to_string();
                }
                _ => {}
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.editing = None;
                self.flash = None;
            }
            Err(e) => self.flash = Some(format!("{e:#}")),
        }
    }

    /// `+` / `-` on the workers count.
    pub fn bump(&mut self, up: bool) {
        if self.field() == Some(Field::Workers) {
            let cap = self.workers_cap();
            let w = &mut self.cur.workers;
            *w = if up {
                (*w + 1).min(cap)
            } else {
                w.saturating_sub(1)
            };
        }
    }

    // -----------------------------------------------------------------
    // The result.

    /// The team the current values give (not validated).
    pub fn new_team(&self) -> Team {
        let (o, c) = (&self.orig, &self.cur);
        let mut a = self.base.clone();
        a.lead = c.lead.clone();
        if c.worker != o.worker {
            a.workers = vec![c.worker.clone(); c.workers];
        } else if c.workers != a.workers.len() {
            a.workers.resize(c.workers, c.worker.clone());
        }
        a.reviewer = c.reviewer.clone();
        a.placement = c.placement;
        let mut t = a.apply_to(&self.team.team);
        if let Some(rs) = &c.reviewer {
            let tab = t
                .agents_tab()
                .map(|x| x.name.clone())
                .unwrap_or_else(|| DEFAULT_TAB.into());
            for lane in LANES {
                let at = t
                    .agents
                    .iter()
                    .position(|x| x.role() == Role::Reviewer && lane_of(x) == *lane);
                match (c.lanes.contains(*lane), at) {
                    (true, None) => {
                        let base = if *lane == "code" {
                            "reviewer".to_string()
                        } else {
                            format!("reviewer-{lane}")
                        };
                        let name =
                            wizard::free_name(&base, |n| t.agents.iter().any(|x| x.name == n));
                        t.agents.push(AgentSpec {
                            name,
                            role: "reviewer".into(),
                            harness: rs.harness.clone(),
                            tab: tab.clone(),
                            model: rs.model.clone(),
                            effort: rs.effort.clone(),
                            profile: None,
                            focus: (*lane != "code").then(|| lane.to_string()),
                            placement: None,
                        });
                    }
                    (false, Some(i)) => {
                        t.agents.remove(i);
                    }
                    _ => {}
                }
            }
            if c.reviewer != o.reviewer {
                let profiles = t.profiles.clone();
                for x in t.agents.iter_mut().filter(|x| x.role() == Role::Reviewer) {
                    rs.set_on(x, &profiles);
                }
            }
        }
        t.autoscale.enabled = c.autoscale;
        t.auto_restart_stale = c.auto_restart_stale;
        if t.notify.enabled.unwrap_or(true) != c.notifications {
            // On is the default: leave the key out rather than write `true`.
            t.notify.enabled = (!c.notifications).then_some(false);
        }
        // More agents than max_agents: raise it to fit them (never past the
        // limit, never lowered), else Team::validate rejects the file.
        let need = t.agents.len().max(1);
        if need > t.max_agents {
            t.max_agents = need.min(self.agent_limit()).max(t.max_agents);
        }
        t
    }

    /// What a write would do.
    pub fn changes(&self) -> anyhow::Result<Changes> {
        let l = &self.team;
        let new = self.new_team();
        let mut edit = wizard::edit_yaml(&l.src, &l.team, &new)?;
        if l.broken.is_some() {
            edit.lost_comments = true;
        }
        let old = match (l.exists, &l.broken) {
            (false, _) => None,
            (true, None) => Some(l.src.clone()),
            (true, Some(_)) => Some(std::fs::read_to_string(&self.team_path).unwrap_or_default()),
        };
        let plan = wizard::Plan {
            path: self.team_path.clone(),
            team: Team::parse(&edit.src)?,
            old,
            edit,
        };
        let candi = match &self.candi {
            Some(c) if c.broken.is_none() && self.cur.prefs != self.orig.prefs => {
                let new = candi_cfg::edit(&c.src, &self.orig.prefs, &self.cur.prefs)?;
                (new != c.src).then(|| (c.path.clone(), c.exists.then(|| c.src.clone()), new))
            }
            _ => None,
        };
        let installs = self
            .cur
            .integrations
            .iter()
            .map(|k| {
                let at = self
                    .report
                    .harnesses
                    .iter()
                    .find(|h| h.kind == k)
                    .and_then(|h| h.candi_path.clone());
                (k.clone(), at)
            })
            .collect();
        Ok(Changes {
            team: plan.changed().then_some(plan),
            candi,
            installs,
            machine: (!self.cur.machine.is_empty()).then(|| self.cur.machine.clone()),
            fit: self.max_agents_fit(),
        })
    }

    /// The Summary's lines (an error line when the values do not make a
    /// valid team).
    pub fn summary_lines(&self) -> Vec<String> {
        match self.changes() {
            Ok(c) => c.lines(),
            Err(e) => {
                let s = error_step(&format!("{e:#}")).title();
                vec![
                    format!("error: {s}: {e:#}"),
                    format!(
                        "Fix it on the {s} step: press ‹ Go to {s} below (b goes back one step)."
                    ),
                ]
            }
        }
    }

    /// The step to fix the Summary's error on, when there is one.
    pub fn error_step(&self) -> Option<Step> {
        self.changes().err().map(|e| error_step(&format!("{e:#}")))
    }
}

/// The step whose values an error message is about: candi's config is the
/// Preferences step, harness specs the Harnesses step, the rest (agent
/// counts, max_agents, lanes) the Team step.
fn error_step(msg: &str) -> Step {
    let m = msg.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&["candi", "config.toml", "prefix", "theme", "machine"]) {
        Step::Preferences
    } else if has(&["harness", "model", "effort", "spec", "profile"]) {
        Step::Harnesses
    } else {
        Step::Team
    }
}

fn cycle(choices: &[String], cur: &str) -> String {
    let i = choices.iter().position(|c| c == cur);
    match i {
        Some(i) => choices[(i + 1) % choices.len()].clone(),
        None => choices.first().cloned().unwrap_or_else(|| cur.to_string()),
    }
}

/// Runs `jonggrang <args>` (the integration installs, `machine add`);
/// returns its exit code.
pub type Runner<'a> = dyn FnMut(&[&str]) -> anyhow::Result<i32> + 'a;

/// Write `c`: the team file (with its backup when needed), candi's config,
/// then the integration installs and the machine. Returns one line per
/// thing done; a failing command is reported and the rest still runs.
pub fn apply(c: &Changes, run: &mut Runner) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    if let Some(p) = &c.team {
        let bak = p.write()?;
        out.push(format!("wrote {}", p.path.display()));
        if let Some(b) = bak {
            out.push(format!(
                "  comments inside {} were not kept; the old file is {}",
                p.edit.keys.join(", "),
                b.display()
            ));
        }
    }
    if let Some((path, _, new)) = &c.candi {
        write_file(path, new)?;
        out.push(format!("wrote {}", path.display()));
    }
    for (k, _) in &c.installs {
        let code = run(&["runtime", "integration", "install", k])?;
        out.push(if code == 0 {
            format!("installed the candi integration for {k}")
        } else {
            format!("candi integration for {k} failed (exit {code}): run `jonggrang runtime integration install {k}`")
        });
    }
    if let Some(m) = &c.machine {
        let code = run(&["machine", "add", m])?;
        out.push(if code == 0 {
            format!("saved SSH machine {m}")
        } else {
            format!("adding machine {m} failed (exit {code}): run `jonggrang machine add {m}`")
        });
    }
    if out.is_empty() {
        out.push("nothing changed".into());
    }
    Ok(out)
}

/// Write atomically (temp file beside it, then rename).
fn write_file(path: &Path, src: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    let dir = path.parent().context("config path has no parent")?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let tmp = dir.join(format!(".onboard.tmp.{}", std::process::id()));
    std::fs::write(&tmp, src).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| {
        let _ = std::fs::remove_file(&tmp);
        format!("rename to {}", path.display())
    })
}

/// The real report: [`checks::System`].
pub fn system_report() -> Report {
    checks::report(&checks::System, crate::team::global_path())
}
