//! `jonggrang up`'s first-run wizard, and the `up` entry around it.
//!
//! In a project without its own `jonggrang.yaml` (or with `--setup`), on a
//! terminal, `up` asks before it writes or starts anything:
//!
//! 1. **Team**: Default (the global team when there is one, else the lead
//!    alone, which adds workers itself) or Customize (the onboard team
//!    fields, written to the project's `jonggrang.yaml`), or Quit.
//! 2. **Session**: the shared `default` session (first, preselected: every
//!    team in one session, one space per project), a new candi session (a
//!    name field pre-filled with the per-project name) or any other existing
//!    session (running ones first), where the team opens as a workspace.
//!    Hidden when `--session`, `$CANDI_SESSION` or a branch
//!    decides it.
//! 3. **Summary**: what would be written (`.jonggrang/`, `.gitignore`,
//!    harness wiring, `jonggrang.yaml` for Customize) and where the team
//!    starts; `w` writes and starts.
//!
//! The Session step is also hidden when this project already has a
//! session (the one in `.jonggrang/runtime.json`, running or stopped with
//! its state saved): `up` opens that one.
//!
//! Without the wizard (a project with its own `jonggrang.yaml`, or Default
//! chosen before), `up` on a terminal still asks where to run when nothing
//! decides it and the project has no session: the **Session picker**, the
//! Session step alone ([`UpWizard::session_only`], [`wants_session_picker`]).
//!
//! [`UpWizard`] is pure (keys in, [`UpOutcome`] out); [`up`] does the
//! writing and starting.
use super::checks::{self, Probe};
use super::model::{Field, Onboard, LANES};
use super::nav::{self, Button, Nav};
use crate::orchestrate::UpArgs;
use crate::team::{self, Team};
use crate::wizard::{self, Target, WizardArgs};
use jg_proto::Role;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use std::path::{Path, PathBuf};

/// The ledger meta key a first-run Default choice is remembered under, so
/// later `up`s start without asking again.
pub const DEFAULT_META: &str = "up.team";

/// One candi session, as the Session step lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub name: String,
    pub running: bool,
    /// Workspaces (spaces) and panes, when running.
    pub spaces: usize,
    pub panes: usize,
    /// The jonggrang teams in it (workspace labels `jonggrang:<project>`).
    pub teams: Vec<String>,
}

/// Every candi session on this machine: the default one (when its socket
/// exists) and each under the sessions directory, running ones first.
pub fn gather_sessions() -> Vec<SessionInfo> {
    let mut out = Vec::new();
    let Some(dir) = jg_runtime::sessions_dir() else {
        return out;
    };
    if let Some(cfg) = dir.parent() {
        let sock = cfg.join("candi.sock");
        if sock.exists() {
            out.push(session_info("default", &sock));
        }
    }
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() && jg_runtime::valid_session_name(&name) {
                out.push(session_info(&name, &e.path().join("candi.sock")));
            }
        }
    }
    sort_sessions(&mut out);
    out
}

fn sort_sessions(v: &mut [SessionInfo]) {
    v.sort_by(|a, b| b.running.cmp(&a.running).then(a.name.cmp(&b.name)));
}

fn session_info(name: &str, sock: &Path) -> SessionInfo {
    let mut s = SessionInfo {
        name: name.into(),
        running: false,
        spaces: 0,
        panes: 0,
        teams: vec![],
    };
    if !sock.exists() {
        return s;
    }
    let h = jg_runtime::Candi::with_socket(sock);
    if let Ok(v) = h.call("workspace.list", serde_json::json!({})) {
        s.running = true;
        let ws = v
            .get("workspaces")
            .or_else(|| v.pointer("/result/workspaces"))
            .and_then(|w| w.as_array())
            .cloned()
            .unwrap_or_default();
        s.spaces = ws.len();
        s.panes = ws
            .iter()
            .filter_map(|w| w.get("pane_count").and_then(|n| n.as_u64()))
            .sum::<u64>() as usize;
        s.teams = ws
            .iter()
            .filter_map(|w| w.get("label").and_then(|l| l.as_str()))
            .filter_map(|l| l.strip_prefix("jonggrang:"))
            .map(str::to_string)
            .collect();
    }
    s
}

/// One line describing a team: `lead claude:opus@max · 2 workers (pi) ·
/// reviewer codex (code, security)`.
pub fn team_summary(t: &Team) -> String {
    let sel = |a: &team::AgentSpec| wizard::Sel::of(a).spec();
    let mut parts = Vec::new();
    if let Some(l) = t.agents.iter().find(|a| a.role() == Role::Lead) {
        parts.push(format!("lead {}", sel(l)));
    }
    let w: Vec<String> = t
        .agents
        .iter()
        .filter(|a| a.role() == Role::Worker)
        .map(sel)
        .collect();
    if !w.is_empty() {
        let mut kinds = w.clone();
        kinds.dedup();
        parts.push(format!(
            "{} worker{} ({})",
            w.len(),
            if w.len() == 1 { "" } else { "s" },
            kinds.join(", ")
        ));
    }
    let r: Vec<&team::AgentSpec> = t
        .agents
        .iter()
        .filter(|a| a.role() == Role::Reviewer)
        .collect();
    if let Some(first) = r.first() {
        let lanes: Vec<&str> = r
            .iter()
            .map(|a| a.focus.as_deref().unwrap_or("code"))
            .collect();
        parts.push(format!("reviewer {} ({})", sel(first), lanes.join(", ")));
    }
    parts.push(format!("max_agents {}", t.max_agents));
    parts.join(" · ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpStep {
    Team,
    Session,
    Summary,
}

impl UpStep {
    pub fn title(self) -> &'static str {
        match self {
            UpStep::Team => "Team",
            UpStep::Session => "Session",
            UpStep::Summary => "Summary",
        }
    }

    fn about(self) -> &'static str {
        match self {
            UpStep::Team => "Who starts: the default team, or a team of your own for this project.",
            UpStep::Session => {
                "Where the team runs: the shared default session, a new one, or one that exists."
            }
            UpStep::Summary => "What would be written, and where the team starts. w goes ahead.",
        }
    }
}

/// The Team step's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamChoice {
    /// No project file: the global team or the lead alone. With a project
    /// file (`--setup`): keep it as it is.
    Keep,
    /// Edit the project's team (written to its jonggrang.yaml).
    Customize,
}

/// The Session step's choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionChoice {
    /// The shared `default` session: every team in one session.
    Shared,
    New(String),
    Existing(String),
}

/// What the wizard decided (after `w`).
#[derive(Debug, Clone)]
pub struct UpOutcome {
    /// The project's jonggrang.yaml, when Customize changes it.
    pub plan: Option<wizard::Plan>,
    /// Default chosen in a project without a team file: remember it.
    pub default_team: bool,
    /// `--session` for `up` (`None`: the session `up` picks itself).
    pub session: Option<String>,
}

/// What the terminal side must do after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpAction {
    Quit,
    Write,
}

/// The rows the Team step's Customize shows.
pub fn team_fields() -> Vec<Field> {
    let mut v = vec![Field::Lead, Field::Worker, Field::Workers, Field::Reviewer];
    v.extend(LANES.iter().map(|l| Field::Lane(l)));
    v.extend([Field::Autoscale, Field::Placement]);
    v
}

/// Radio rows above Customize's fields: Default/Keep, Customize, Quit.
const CHOICES: usize = 3;

pub struct UpWizard {
    pub project: String,
    pub step: UpStep,
    pub cursor: usize,
    /// The project already has jonggrang.yaml (`--setup`).
    pub has_file: bool,
    /// The global team, summarised, when it exists (Default uses it).
    pub global: Option<String>,
    pub choice: TeamChoice,
    orig_choice: TeamChoice,
    /// The project team, edited with the onboard fields.
    pub team: Onboard,
    /// `None`: the Session step is hidden.
    pub sessions: Option<Vec<SessionInfo>>,
    /// The per-project session name (the New session field's pre-fill).
    pub default_session: String,
    pub session: SessionChoice,
    /// The preselected choice (`s` skip goes back to it): Shared, or New
    /// with the per-project name under `[session] per_project = true`.
    orig_session: SessionChoice,
    /// The new-session name being typed.
    pub editing_session: Option<String>,
    /// `.jonggrang/`, `.gitignore`, harness wiring (setup::init_preview).
    pub preview: Vec<String>,
    pub no_start: bool,
    pub help: bool,
    pub flash: Option<String>,
    /// The focused navigation button (Tab), `None`: the rows.
    pub focus: Option<Button>,
    /// Only the Session step ([`UpWizard::session_only`]): `up` in a
    /// project that has no session yet, when the full wizard is not shown.
    pub only_session: bool,
}

impl UpWizard {
    /// `team` is the project's loaded jonggrang.yaml (or its template),
    /// `flags` the team flags `up` got (they pre-fill Customize).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        project: String,
        team_path: PathBuf,
        team: wizard::Loaded,
        has_file: bool,
        global: Option<&Team>,
        report: checks::Report,
        flags: &WizardArgs,
        sessions: Option<Vec<SessionInfo>>,
        default_session: String,
        preview: Vec<String>,
        no_start: bool,
    ) -> anyhow::Result<UpWizard> {
        let mut o = Onboard::new(team_path, team, None, report, flags)?;
        o.only = Some(team_fields());
        o.focus = None;
        o.cursor = usize::MAX;
        let choice = if flags.changes_team() {
            TeamChoice::Customize
        } else {
            TeamChoice::Keep
        };
        Ok(UpWizard {
            project,
            step: UpStep::Team,
            cursor: 0,
            has_file,
            global: global.map(team_summary),
            choice,
            orig_choice: TeamChoice::Keep,
            team: o,
            sessions,
            session: SessionChoice::Shared,
            orig_session: SessionChoice::Shared,
            default_session,
            editing_session: None,
            preview,
            no_start,
            help: false,
            flash: None,
            focus: None,
            only_session: false,
        })
    }

    /// The Session step alone, as the picker `up` shows when this project
    /// has no session yet and the full wizard is not shown: ↵ on a row (or
    /// Apply) starts the team there, the team itself is left as it is.
    pub fn session_only(mut self) -> UpWizard {
        self.only_session = true;
        self.choice = TeamChoice::Keep;
        self.orig_choice = TeamChoice::Keep;
        self.step = UpStep::Session;
        self.set_cursor(0);
        self
    }

    /// `[session] per_project = true`: preselect a new per-project session
    /// instead of the shared one.
    pub fn with_per_project(mut self, on: bool) -> UpWizard {
        if on {
            self.session = SessionChoice::New(self.default_session.clone());
            self.orig_session = self.session.clone();
        }
        self
    }

    /// The shared `default` session, as gathered (`None`: not on disk yet).
    pub fn shared(&self) -> Option<&SessionInfo> {
        self.sessions
            .as_ref()?
            .iter()
            .find(|s| s.name == crate::runtime::SHARED_SESSION)
    }

    /// The sessions listed below the New row: all but `default`, which is
    /// the first row.
    pub fn others(&self) -> Vec<&SessionInfo> {
        self.sessions
            .as_ref()
            .map(|v| {
                v.iter()
                    .filter(|s| s.name != crate::runtime::SHARED_SESSION)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn steps(&self) -> Vec<UpStep> {
        if self.only_session {
            return vec![UpStep::Session];
        }
        let mut v = vec![UpStep::Team];
        if self.sessions.is_some() {
            v.push(UpStep::Session);
        }
        v.push(UpStep::Summary);
        v
    }

    fn go(&mut self, s: UpStep) {
        self.step = s;
        self.set_cursor(0);
        self.editing_session = None;
        self.team.editing = None;
        self.team.picker = None;
    }

    pub fn next(&mut self) {
        let st = self.steps();
        let i = st.iter().position(|s| *s == self.step).unwrap_or(0);
        self.go(st[(i + 1).min(st.len() - 1)]);
    }

    pub fn back(&mut self) {
        let st = self.steps();
        let i = st.iter().position(|s| *s == self.step).unwrap_or(0);
        self.go(st[i.saturating_sub(1)]);
    }

    /// Skip: keep what is there, then next.
    pub fn skip(&mut self) {
        match self.step {
            UpStep::Team => {
                self.choice = self.orig_choice;
                self.team.cur = self.team.orig.clone();
            }
            UpStep::Session => self.session = self.orig_session.clone(),
            UpStep::Summary => {}
        }
        self.next();
    }

    /// Rows of the current step.
    pub fn rows(&self) -> usize {
        match self.step {
            UpStep::Team => {
                CHOICES
                    + if self.choice == TeamChoice::Customize {
                        team_fields().len()
                    } else {
                        0
                    }
            }
            UpStep::Session => 2 + self.others().len(),
            UpStep::Summary => self.summary_lines().len(),
        }
    }

    fn set_cursor(&mut self, c: usize) {
        self.cursor = c;
        self.team.cursor = if self.step == UpStep::Team {
            c.checked_sub(CHOICES).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
    }

    pub fn up(&mut self) {
        self.set_cursor(self.cursor.saturating_sub(1));
    }

    pub fn down(&mut self) {
        if self.cursor + 1 < self.rows() {
            self.set_cursor(self.cursor + 1);
        }
    }

    /// Space or ↵ on the selected row.
    fn select(&mut self, enter: bool) -> Option<UpAction> {
        match self.step {
            UpStep::Team => match self.cursor {
                0 => self.choice = TeamChoice::Keep,
                1 => self.choice = TeamChoice::Customize,
                2 => return Some(UpAction::Quit),
                _ if enter => self.team.edit(),
                _ => self.team.toggle(),
            },
            UpStep::Session if self.only_session => match self.cursor {
                // Space chooses, ↵ chooses and starts the team there.
                0 => {
                    self.session = SessionChoice::Shared;
                    return enter.then_some(UpAction::Write);
                }
                1 => {
                    let now = match &self.session {
                        SessionChoice::New(n) => n.clone(),
                        _ => self.default_session.clone(),
                    };
                    self.editing_session = Some(now);
                }
                c => {
                    if let Some(name) = self.others().get(c - 2).map(|s| s.name.clone()) {
                        self.session = SessionChoice::Existing(name);
                        return enter.then_some(UpAction::Write);
                    }
                }
            },
            UpStep::Session => match self.cursor {
                0 => {
                    self.session = SessionChoice::Shared;
                    self.next();
                }
                1 => {
                    let now = match &self.session {
                        SessionChoice::New(n) => n.clone(),
                        _ => self.default_session.clone(),
                    };
                    self.editing_session = Some(now);
                }
                c => {
                    if let Some(name) = self.others().get(c - 2).map(|s| s.name.clone()) {
                        self.session = SessionChoice::Existing(name);
                        self.next();
                    }
                }
            },
            UpStep::Summary => {}
        }
        None
    }

    /// Commit the typed session name: a valid name that is not an existing
    /// session (unless it is this project's own).
    fn commit_session(&mut self) {
        let Some(name) = self.editing_session.clone() else {
            return;
        };
        let name = name.trim().to_string();
        let taken = self
            .sessions
            .as_ref()
            .is_some_and(|v| v.iter().any(|s| s.name == name));
        if name == crate::runtime::SHARED_SESSION {
            // `default` typed by name: the first row.
            self.session = SessionChoice::Shared;
            self.editing_session = None;
            self.flash = None;
            self.next();
        } else if !jg_runtime::valid_session_name(&name) {
            self.flash = Some(format!(
                "{name:?}: a session name is letters, digits, `.`, `_` and `-` (at most 64)"
            ));
        } else if taken && name != self.default_session {
            self.flash = Some(format!(
                "session {name} exists: pick it from the list below to use it"
            ));
        } else {
            self.session = SessionChoice::New(name);
            self.editing_session = None;
            self.flash = None;
            self.next();
        }
    }

    /// The result of the choices.
    pub fn outcome(&self) -> anyhow::Result<UpOutcome> {
        let plan = match self.choice {
            TeamChoice::Customize => self.team.changes()?.team,
            TeamChoice::Keep => None,
        };
        // Hidden step: `up` picks (flag, env or branch decided it).
        let session = self.sessions.as_ref().map(|_| match &self.session {
            SessionChoice::Shared => crate::runtime::SHARED_SESSION.to_string(),
            SessionChoice::New(n) | SessionChoice::Existing(n) => n.clone(),
        });
        Ok(UpOutcome {
            plan,
            default_team: self.choice == TeamChoice::Keep && !self.has_file && !self.only_session,
            session,
        })
    }

    fn keep_label(&self) -> String {
        if self.has_file {
            "Keep this project's jonggrang.yaml as it is".into()
        } else if let Some(g) = &self.global {
            format!("Default: your global team ({g})")
        } else {
            format!(
                "Default: the lead alone; it adds workers itself, up to max_agents {}",
                team::DEFAULT_MAX_AGENTS
            )
        }
    }

    pub fn summary_lines(&self) -> Vec<String> {
        let mut out = self.preview.clone();
        match self.outcome() {
            Err(e) => {
                out.push(format!("error: {e:#}"));
                out.push("b goes back to fix it.".into());
                return out;
            }
            Ok(o) => {
                match (&o.plan, self.choice) {
                    (Some(p), _) => {
                        out.push(String::new());
                        if let Some((was, now)) = self.team.max_agents_fit() {
                            out.push(format!(
                                "max_agents {was} → {now} (fits the {now} agents chosen)"
                            ));
                        }
                        out.extend(p.diff().lines().map(str::to_string));
                        out.push(String::new());
                    }
                    (None, TeamChoice::Customize) | (None, TeamChoice::Keep) if self.has_file => {
                        out.push("jonggrang.yaml: unchanged".into())
                    }
                    (None, _) => out.push(match &self.global {
                        Some(g) => format!("team: your global team ({g}); no jonggrang.yaml is written"),
                        None => "team: the lead alone (it adds workers itself); no jonggrang.yaml is written".into(),
                    }),
                }
                if self.sessions.is_some() {
                    out.push(match &self.session {
                        SessionChoice::Shared => format!(
                            "session: {} (shared): the team opens as a space in it",
                            crate::runtime::SHARED_SESSION
                        ),
                        SessionChoice::New(n) => format!("session: new candi session {n}"),
                        SessionChoice::Existing(n) => {
                            let running = self
                                .sessions
                                .as_ref()
                                .and_then(|v| v.iter().find(|s| &s.name == n))
                                .is_some_and(|s| s.running);
                            if running {
                                format!(
                                    "session: {n} (running): the team opens as a workspace in it"
                                )
                            } else {
                                format!(
                                    "session: {n} (stopped): started, then the team opens in it"
                                )
                            }
                        }
                    });
                }
                out.push(if self.no_start {
                    "--no-start: set up only; `jonggrang up` starts the team".into()
                } else {
                    "then: start the team".into()
                });
            }
        }
        while out.first().is_some_and(|l| l.is_empty()) {
            out.remove(0);
        }
        out
    }

    pub fn step_changed(&self, s: UpStep) -> bool {
        match s {
            UpStep::Team => {
                self.choice != self.orig_choice
                    || (self.choice == TeamChoice::Customize && self.team.cur != self.team.orig)
            }
            UpStep::Session => self.session != self.orig_session,
            UpStep::Summary => false,
        }
    }

    /// This step's Next applies (w, Apply): the Summary, or the Session
    /// picker.
    pub fn applies(&self) -> bool {
        self.step == UpStep::Summary || self.only_session
    }

    /// The line under the step bar.
    pub fn about(&self) -> &'static str {
        if self.only_session {
            "This project has no session yet: pick where its team runs. ↵ starts it there."
        } else {
            self.step.about()
        }
    }
}

/// One key.
pub fn key(w: &mut UpWizard, k: KeyEvent) -> Option<UpAction> {
    if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
        return Some(UpAction::Quit);
    }
    if w.help {
        w.help = false;
        return None;
    }
    if let Some(text) = w.editing_session.as_mut() {
        match k.code {
            KeyCode::Enter => {
                w.commit_session();
                // The Session picker: a good name starts the team there.
                if w.only_session && w.editing_session.is_none() && w.flash.is_none() {
                    return Some(UpAction::Write);
                }
            }
            KeyCode::Esc => {
                w.editing_session = None;
                w.flash = None;
            }
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char(c) => text.push(c),
            _ => {}
        }
        return None;
    }
    if super::tui::picker_key(&mut w.team, k) {
        w.flash = w.team.flash.take();
        return None;
    }
    if let Some((_, text)) = w.team.editing.as_mut() {
        match k.code {
            KeyCode::Enter => {
                w.team.commit();
                w.flash = w.team.flash.take();
                if w.flash.is_some() {
                    // Still editing: keep the error shown.
                }
            }
            KeyCode::Esc => {
                w.team.editing = None;
                w.flash = None;
            }
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char(c) => text.push(c),
            _ => {}
        }
        return None;
    }
    w.flash = None;
    if k.code == KeyCode::Enter {
        if let Some(b) = w.focus {
            return press(w, b);
        }
    }
    let act = key_rows(w, k);
    w.focus = nav_of(w).fix(w.focus);
    // A lane turned on may lower the workers count: say so.
    if w.flash.is_none() {
        w.flash = w.team.flash.take();
    }
    act
}

/// The buttons this step shows.
pub fn nav_of(w: &UpWizard) -> Nav {
    let next = match (w.applies(), w.no_start) {
        (true, true) => "Apply",
        (true, false) => "Apply + start",
        _ => nav::NEXT,
    };
    Nav::back_next(w.step != UpStep::Team && !w.only_session, next)
}

/// Press a navigation button: Back, Next, or on the Summary Apply (as w).
pub fn press(w: &mut UpWizard, b: Button) -> Option<UpAction> {
    let act = match b {
        Button::Back | Button::Defaults => {
            w.back();
            None
        }
        Button::Next if w.applies() => match w.outcome() {
            Ok(_) => Some(UpAction::Write),
            Err(e) => {
                w.flash = Some(format!("cannot apply: {e:#}"));
                None
            }
        },
        Button::Next => {
            w.next();
            None
        }
    };
    w.focus = nav_of(w).fix(w.focus);
    act
}

/// A left click at (`col`, `row`) on a screen of `area`: presses the
/// button under it (focusing it), when no overlay or edit is open.
pub fn click(w: &mut UpWizard, area: Rect, col: u16, row: u16) -> Option<UpAction> {
    if w.help || w.editing_session.is_some() || w.team.editing.is_some() {
        return None;
    }
    if w.team.picker.is_some() {
        super::tui::picker_click(&mut w.team, area, col, row);
        w.flash = w.team.flash.take();
        return None;
    }
    let b = nav_of(w).hit(areas(area)[3], col, row)?;
    w.flash = None;
    w.focus = Some(b);
    press(w, b)
}

/// A key for the rows (no button focused, or one that is not ↵).
fn key_rows(w: &mut UpWizard, k: KeyEvent) -> Option<UpAction> {
    match k.code {
        KeyCode::Tab => w.focus = nav_of(w).tab(w.focus, false),
        KeyCode::BackTab => w.focus = nav_of(w).tab(w.focus, true),
        KeyCode::Char('q') | KeyCode::Esc => return Some(UpAction::Quit),
        KeyCode::Char('?') => w.help = true,
        KeyCode::Up | KeyCode::Char('k') => {
            w.focus = None;
            w.up()
        }
        KeyCode::Down | KeyCode::Char('j') => {
            w.focus = None;
            w.down()
        }
        // The Session picker has one step: nothing to move to or skip.
        KeyCode::Char('n' | 'b' | 's') | KeyCode::Right | KeyCode::Left if w.only_session => {}
        KeyCode::Char('n') | KeyCode::Right => w.next(),
        KeyCode::Char('b') | KeyCode::Left => w.back(),
        KeyCode::Char('s') => w.skip(),
        KeyCode::Char(' ') => return w.select(false),
        KeyCode::Enter => return w.select(true),
        KeyCode::Char('+') | KeyCode::Char('=') => w.team.bump(true),
        KeyCode::Char('-') => w.team.bump(false),
        KeyCode::Char('w') if w.applies() => match w.outcome() {
            Ok(_) => return Some(UpAction::Write),
            Err(e) => w.flash = Some(format!("cannot write: {e:#}")),
        },
        _ => {}
    }
    None
}

// ---------------------------------------------------------------------
// Drawing.

const ACCENT: Color = Color::Cyan;

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

fn bar(w: &UpWizard) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, s) in w.steps().iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", dim()));
        }
        let mark = if w.step_changed(*s) { "•" } else { "" };
        let style = if *s == w.step {
            Style::default()
                .fg(Color::Black)
                .bg(ACCENT)
                .add_modifier(Modifier::BOLD)
        } else if w.step_changed(*s) {
            Style::default().fg(Color::Yellow)
        } else {
            dim()
        };
        spans.push(Span::styled(
            format!("{} {}{mark}", i + 1, s.title()),
            style,
        ));
    }
    Line::from(spans)
}

fn radio(sel: bool, on: bool, text: String) -> Line<'static> {
    let st = if sel {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default()
    };
    Line::from(vec![
        Span::styled(if sel { "› " } else { "  " }, Style::default().fg(ACCENT)),
        Span::styled(
            if on { "● " } else { "○ " },
            Style::default().fg(if on { ACCENT } else { Color::DarkGray }),
        ),
        Span::styled(text, st),
    ])
}

fn team_lines(w: &UpWizard, width: usize) -> Vec<Line<'static>> {
    let t = |s: String| crate::style::trunc(&s, width.saturating_sub(6));
    let mut out = vec![
        radio(w.cursor == 0, w.choice == TeamChoice::Keep, t(w.keep_label())),
        radio(
            w.cursor == 1,
            w.choice == TeamChoice::Customize,
            t("Customize: lead, workers, reviewer lanes, autoscale, placement (written to jonggrang.yaml)".into()),
        ),
        radio(w.cursor == 2, false, "Quit: write nothing, start nothing".into()),
    ];
    if w.choice == TeamChoice::Customize {
        out.push(Line::raw(""));
        out.extend(super::tui::field_lines(&w.team, width));
    }
    out
}

/// `2 spaces · 5 panes  team: api, web` for a running session.
fn session_detail(s: &SessionInfo) -> String {
    let teams = if s.teams.is_empty() {
        String::new()
    } else {
        format!("  team: {}", s.teams.join(", "))
    };
    format!(
        "{} space{} · {} pane{}{teams}",
        s.spaces,
        if s.spaces == 1 { "" } else { "s" },
        s.panes,
        if s.panes == 1 { "" } else { "s" },
    )
}

fn session_lines(w: &UpWizard, width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let shared = crate::runtime::SHARED_SESSION;
    let mut first = radio(
        w.cursor == 0,
        w.session == SessionChoice::Shared,
        format!("Default session: {shared}  "),
    );
    match w.shared() {
        Some(s) if s.running => {
            first
                .spans
                .push(Span::styled("running  ", Style::default().fg(Color::Green)));
            first.spans.push(Span::styled(
                crate::style::trunc(&session_detail(s), width.saturating_sub(36)),
                dim(),
            ));
        }
        Some(_) => first
            .spans
            .push(Span::styled("stopped: it is started", dim())),
        None => first
            .spans
            .push(Span::styled("not there yet: it is created", dim())),
    }
    out.push(first);
    out.push(Line::styled(
        crate::style::trunc("    all teams together, one space per project", width),
        dim(),
    ));
    let new_on = matches!(w.session, SessionChoice::New(_));
    let name = match (&w.editing_session, &w.session) {
        (Some(t), _) => format!("{t}▏"),
        (None, SessionChoice::New(n)) => n.clone(),
        (None, _) => w.default_session.clone(),
    };
    let mut second = radio(w.cursor == 1, new_on, "New session: ".into());
    second.spans.push(Span::styled(
        format!("[ {name} ]"),
        if w.editing_session.is_some() {
            Style::default().fg(Color::Black).bg(Color::White)
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        },
    ));
    out.push(second);
    let list = w.others();
    out.push(Line::raw(""));
    out.push(Line::styled(
        if list.is_empty() {
            "  No other candi sessions.".to_string()
        } else {
            "  Other sessions (the team opens as a workspace; a stopped one is started):"
                .to_string()
        },
        dim(),
    ));
    let nw = list
        .iter()
        .map(|s| s.name.chars().count())
        .max()
        .unwrap_or(4)
        + 2;
    for (i, s) in list.iter().enumerate() {
        let sel = w.cursor == i + 2;
        let on = w.session == SessionChoice::Existing(s.name.clone());
        let mut l = radio(sel, on, format!("{:<nw$}", s.name));
        if s.running {
            l.spans
                .push(Span::styled("running  ", Style::default().fg(Color::Green)));
            l.spans.push(Span::styled(
                crate::style::trunc(&session_detail(s), width.saturating_sub(nw + 16)),
                dim(),
            ));
        } else {
            l.spans.push(Span::styled("stopped", dim()));
        }
        out.push(l);
    }
    out
}

/// Keep row `cursor` (plus `extra` rows before the list) visible in `h`.
fn offset(row: usize, h: usize) -> usize {
    if h == 0 {
        0
    } else {
        row.saturating_sub(h - 1)
    }
}

fn keys_line(w: &UpWizard) -> Line<'static> {
    if let Some(f) = &w.flash {
        return Line::styled(format!(" {f}"), Style::default().fg(Color::Yellow));
    }
    let k = |key: &str, what: &str| {
        vec![
            Span::styled(format!(" {key}"), Style::default().fg(ACCENT)),
            Span::styled(format!(" {what} "), dim()),
        ]
    };
    let mut v = Vec::new();
    if w.team.picker.is_some() {
        v.extend(k("↑↓", "move"));
        v.extend(k("↵", "choose"));
        v.extend(k("esc", "cancel"));
        return Line::from(v);
    }
    if w.editing_session.is_some() || w.team.editing.is_some() {
        v.extend(k("↵", "done"));
        v.extend(k("esc", "cancel"));
        return Line::from(v);
    }
    let apply = if w.no_start { "apply" } else { "apply + start" };
    if let Some(b) = w.focus {
        v.extend(k(
            "↵",
            match b {
                Button::Back | Button::Defaults => "back",
                Button::Next if w.applies() => apply,
                Button::Next => "next",
            },
        ));
        v.extend(k("tab", "move"));
        v.extend(k("q", "quit"));
        return Line::from(v);
    }
    match w.step {
        _ if w.only_session => {
            v.extend(k("↵", apply));
            v.extend(k("space", "choose"));
        }
        UpStep::Summary => {
            v.extend(k("w", apply));
            v.extend(k("↑↓", "scroll"));
        }
        _ => {
            v.extend(k("space/↵", "choose"));
            v.extend(k("s", "skip"));
            v.extend(k("n", "next"));
        }
    }
    if w.step != UpStep::Team && !w.only_session {
        v.extend(k("b", "back"));
    }
    v.extend(k("tab", "buttons"));
    v.extend(k("q", "quit"));
    v.extend(k("?", "help"));
    Line::from(v)
}

const HELP: &[(&str, &str)] = &[
    ("↑↓ / j k", "move"),
    ("space / ↵", "choose the row (↵ on a harness: a list)"),
    ("+ / -", "workers count"),
    ("s", "skip the step: keep what is there"),
    ("n / →", "next step"),
    ("b / ←", "previous step"),
    ("tab", "focus ‹ Back / Next ›; ↵ or a click presses"),
    ("w", "Summary: write, then start the team"),
    ("q / esc", "quit: write nothing, start nothing"),
];

/// The Session picker's keys.
const HELP_SESSION: &[(&str, &str)] = &[
    ("↑↓ / j k", "move"),
    ("↵", "start the team in the session on the row"),
    ("space", "choose the row (on New session: type a name)"),
    ("w", "start the team in the chosen session"),
    ("tab", "focus the Apply button; ↵ or a click presses"),
    ("q / esc", "quit: start nothing"),
];

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

/// The screen's rows: step bar, about line, body, buttons, key line.
pub fn areas(area: Rect) -> [Rect; 5] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area)
}

pub fn draw(f: &mut Frame, w: &UpWizard) {
    let area = f.area();
    let [top, about, body, buttons, keys] = areas(area);
    f.render_widget(Paragraph::new(bar(w)), top);
    f.render_widget(
        Paragraph::new(Line::styled(format!(" {}", w.about()), dim())),
        about,
    );
    let idx = w.steps().iter().position(|s| *s == w.step).unwrap_or(0) + 1;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim())
        .title(Span::styled(
            format!(" {idx} · {} ", w.step.title()),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::styled(
            format!(" jonggrang up · {} ", w.project),
            dim(),
        ));
    let inner = block.inner(body);
    f.render_widget(block, body);
    let (width, h) = (inner.width as usize, inner.height as usize);
    let (lines, skip) = match w.step {
        UpStep::Team => {
            // The selected row: a radio row, or a field (after a blank).
            let row = if w.cursor < CHOICES {
                w.cursor
            } else {
                w.cursor + 1
            };
            (team_lines(w, width), offset(row, h))
        }
        UpStep::Session => {
            // Default row, its hint, New row, blank, header, the others.
            let row = match w.cursor {
                0 => 0,
                1 => 2,
                c => c + 3,
            };
            (session_lines(w, width), offset(row, h))
        }
        UpStep::Summary => {
            let lines: Vec<Line> = w
                .summary_lines()
                .into_iter()
                .map(|l| {
                    let st = if l.starts_with("+++") || l.starts_with("---") {
                        Style::default().add_modifier(Modifier::BOLD)
                    } else if l.starts_with('+') {
                        Style::default().fg(Color::Green)
                    } else if l.starts_with('-') {
                        Style::default().fg(Color::Red)
                    } else if l.starts_with("@@") {
                        Style::default().fg(ACCENT)
                    } else if l.starts_with("error:") {
                        Style::default().fg(Color::Red)
                    } else {
                        Style::default()
                    };
                    Line::styled(format!(" {l}"), st)
                })
                .collect();
            let skip = w.cursor.min(lines.len().saturating_sub(1));
            (lines, skip)
        }
    };
    let shown: Vec<Line> = lines.into_iter().skip(skip).take(h).collect();
    f.render_widget(Paragraph::new(shown), inner);
    nav_of(w).render(f, buttons, w.focus, ACCENT);
    f.render_widget(Paragraph::new(keys_line(w)), keys);
    if w.team.picker.is_some() {
        super::tui::draw_picker(f, &w.team, area);
    }
    if w.help {
        let help = if w.only_session { HELP_SESSION } else { HELP };
        let r = centered(area, 56, help.len() as u16 + 2);
        f.render_widget(Clear, r);
        let lines: Vec<Line> = help
            .iter()
            .map(|(k, what)| {
                Line::from(vec![
                    Span::styled(format!(" {k:<10}"), Style::default().fg(ACCENT)),
                    Span::raw(*what),
                ])
            })
            .collect();
        f.render_widget(
            Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(" keys · any key closes "),
            ),
            r,
        );
    }
}

/// Run the wizard on this terminal: `Some` after `w`, `None` on quit.
pub fn run_tui(mut w: UpWizard) -> anyhow::Result<Option<UpOutcome>> {
    let mut term = ratatui::init();
    crate::onboard::mouse(true);
    let res = (|| -> anyhow::Result<Option<UpOutcome>> {
        loop {
            term.draw(|f| draw(f, &w))?;
            let act = match crate::onboard::read_event("jonggrang up")? {
                Event::Key(k) if k.kind == KeyEventKind::Press => key(&mut w, k),
                Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                    let s = term.size()?;
                    click(&mut w, Rect::new(0, 0, s.width, s.height), m.column, m.row)
                }
                _ => continue,
            };
            match act {
                Some(UpAction::Quit) => return Ok(None),
                Some(UpAction::Write) => return Ok(Some(w.outcome()?)),
                None => {}
            }
        }
    })();
    crate::onboard::mouse(false);
    ratatui::restore();
    res
}

// ---------------------------------------------------------------------
// The `up` entry.

/// Whether `up` opens the wizard: a person at a terminal, no flag that
/// says otherwise, and either `--setup` or a project without a team file
/// that never chose Default.
pub fn wants_wizard(interactive: bool, a: &UpArgs, has_file: bool, chose_default: bool) -> bool {
    let off = !interactive || a.default || a.no_interactive || a.dry_run;
    if off {
        return false;
    }
    a.setup || !(has_file || chose_default)
}

/// Whether `up` asks where to run with the Session picker (the wizard's
/// Session step alone), when the full wizard is not shown: a person at a
/// terminal, a team that starts, and nothing that decides the session:
/// no `--session`, no `$CANDI_SESSION`, not a branch (`decided`), and no
/// session this project already has (`known`: its recorded one, running
/// or stopped with its state saved). `--default`, `--no-interactive`,
/// `--dry-run` and `--no-start` never ask.
pub fn wants_session_picker(interactive: bool, a: &UpArgs, decided: bool, known: bool) -> bool {
    let off = !interactive || a.default || a.no_interactive || a.dry_run || a.no_start;
    !off && a.session.is_none() && !decided && !known
}

/// `$CANDI_SESSION` (inside a candi pane) or a branch decides the session.
fn session_decided(root: &Path) -> bool {
    std::env::var("CANDI_SESSION").is_ok_and(|s| !s.is_empty())
        || crate::clone::clone_of(root).is_some()
}

/// The team flags of `up` as the wizard's: `--reviewer`, `--max-agents`,
/// `--placement` always; `--lead` / `--workers` too when `with_agents`
/// (the wizard pre-fill, `--no-start`), where they shape the file instead
/// of only this run.
pub fn team_flags(a: &UpArgs, with_agents: bool) -> WizardArgs {
    let mut w = WizardArgs {
        reviewer: a.reviewer.clone(),
        max_agents: a.max_agents,
        placement: a.placement.clone(),
        ..WizardArgs::default()
    };
    if with_agents {
        if let Some(l) = a
            .lead
            .as_ref()
            .filter(|l| !l.trim().eq_ignore_ascii_case("none"))
        {
            w.lead = Some(l.clone());
        }
        w.no_files = a.no_files;
        w.no_git = a.no_git;
        // `--workers N`: a count, as `team set --workers`.
        if let Some(n) = a.workers.as_deref().and_then(|ws| match ws {
            [one] => one.trim().parse::<usize>().ok(),
            _ => None,
        }) {
            w.workers = Some(n);
        } else if let Some(ws) = &a.workers {
            w.worker = ws
                .iter()
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .collect();
            if w.worker.is_empty() {
                w.workers = Some(0);
            }
        }
    }
    w
}

/// `--lead none`: a team without a lead.
fn lead_is_none(a: &UpArgs) -> bool {
    a.lead
        .as_deref()
        .is_some_and(|l| l.trim().eq_ignore_ascii_case("none"))
}

/// `team` with its lead entry removed.
fn without_lead(team: &crate::team::Team) -> crate::team::Team {
    let mut t = team.clone();
    t.agents.retain(|s| s.role != "lead");
    t
}

/// A probe without `--version` runs or candi status: the wizard only needs
/// which harnesses are on PATH, at once.
struct Quick;

impl Probe for Quick {
    fn lookup(&self, cmd: &str) -> Option<PathBuf> {
        checks::System.lookup(cmd)
    }
    fn version(&self, _: &Path, _: &str) -> Option<String> {
        None
    }
    fn var(&self, name: &str) -> Option<String> {
        checks::System.var(name)
    }
    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }
    fn current_exe(&self) -> Option<PathBuf> {
        None
    }
    fn candi_status(&self) -> Option<String> {
        None
    }
}

/// The Session picker on this terminal: the session chosen (`None`: q).
/// Choosing the per-project name claims it, as `up` would.
fn pick_session(root: &Path, a: &UpArgs) -> anyhow::Result<Option<String>> {
    let file = team::path(root);
    let project_session = crate::runtime::default_session(root, false);
    let w = UpWizard::new(
        crate::project::project_name(root),
        file.clone(),
        wizard::load(&Target::project(root))?,
        file.is_file(),
        None,
        checks::report(&Quick, None),
        &WizardArgs::default(),
        Some(gather_sessions()),
        project_session.clone(),
        Vec::new(),
        a.no_start,
    )?
    .with_per_project(crate::runtime::per_project())
    .session_only();
    let Some(out) = run_tui(w)? else {
        return Ok(None);
    };
    let s = out
        .session
        .unwrap_or_else(|| crate::runtime::SHARED_SESSION.into());
    if s == project_session {
        crate::runtime::default_session(root, true);
    }
    Ok(Some(s))
}

/// `jonggrang up`: the wizard when [`wants_wizard`], else today's setup
/// (auto-init, team flags written to jonggrang.yaml); then start the team
/// unless `--no-start`.
pub fn up(root: &Path, mut a: UpArgs, json: bool) -> anyhow::Result<i32> {
    use std::io::IsTerminal;
    let tty = std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
        && std::io::stderr().is_terminal();
    if let Some(s) = a.session.as_deref() {
        if !jg_runtime::valid_session_name(s) {
            anyhow::bail!(
                "--session {s:?}: a session name is letters, digits, `.`, `_` and `-` (at most 64)"
            );
        }
    }
    // This project's team already runs (or is stopped) in its recorded
    // session: join it, never start a second team or show the wizard.
    if !a.no_start && !a.dry_run {
        if let Some(code) = crate::orchestrate::join_running(root, a.session.as_deref(), tty, json)?
        {
            return Ok(code);
        }
    }
    let file = team::path(root);
    let has_file = file.is_file();
    let chose_default = crate::project::is_initialised(root)
        && crate::project::open(root)
            .ok()
            .and_then(|p| p.ledger.get_meta(DEFAULT_META).ok().flatten())
            .is_some_and(|v| v == "default");
    if wants_wizard(tty && !json, &a, has_file, chose_default) {
        let kinds = crate::setup::wire_kinds(a.agents.as_deref())?;
        let target = Target::project(root);
        let loaded = wizard::load(&target)?;
        let global = team::global_path()
            .filter(|g| g.is_file())
            .and_then(|g| Team::load_source(&team::Source::Global(g)).ok());
        // A session the project already has is never asked about either.
        let hidden = a.session.is_some()
            || session_decided(root)
            || crate::runtime::project_known_session(root).is_some();
        let sessions = (!hidden).then(gather_sessions);
        let project_session = crate::runtime::default_session(root, false);
        let w = UpWizard::new(
            crate::project::project_name(root),
            file.clone(),
            loaded,
            has_file,
            if has_file { None } else { global.as_ref() },
            checks::report(&Quick, None),
            &team_flags(&a, true),
            sessions,
            project_session.clone(),
            crate::setup::init_preview(root, &kinds)?,
            a.no_start,
        )?
        .with_per_project(crate::runtime::per_project());
        let Some(out) = run_tui(w)? else {
            println!("up: quit, nothing written");
            return Ok(0);
        };
        crate::setup::auto_init_with(root, a.agents.as_deref(), false)?;
        if let Some(p) = &out.plan {
            wizard::write_and_tell(p, json)?;
        }
        if out.default_team {
            crate::project::open(root)?
                .ledger
                .set_meta(DEFAULT_META, "default")?;
        }
        if let Some(s) = out.session {
            // The per-project name chosen: claim it, as `up` would.
            if s == project_session && !a.no_start {
                crate::runtime::default_session(root, true);
            }
            a.session = Some(s);
        }
    } else if a.no_start && !a.dry_run {
        let flags = team_flags(&a, true);
        let no_lead = lead_is_none(&a);
        let plan = if flags.changes_team() || no_lead {
            let target = Target::project(root);
            let loaded = wizard::load(&target)?;
            let p = wizard::from_flags(target.path(), &loaded, &flags)?;
            // The wizard's answers always hold a lead: `--lead none` drops
            // it from the team that is written.
            Some(if no_lead {
                wizard::plan_team(target.path(), &loaded, &without_lead(&p.team))?
            } else {
                p
            })
        } else {
            None
        };
        return crate::setup::set_up(root, a.agents.as_deref(), plan.as_ref(), json);
    } else {
        // No wizard: still ask where to run when nothing decides it and the
        // project has no session yet (before anything is written).
        if wants_session_picker(
            tty && !json,
            &a,
            session_decided(root),
            crate::runtime::project_known_session(root).is_some(),
        ) {
            let Some(s) = pick_session(root, &a)? else {
                println!("up: quit, nothing started");
                return Ok(0);
            };
            a.session = Some(s);
        }
        let example = a.config.is_none() && !a.dry_run;
        crate::setup::auto_init_with(root, a.agents.as_deref(), example)?;
        let flags = team_flags(&a, a.no_start);
        if flags.changes_team() && !a.dry_run {
            let target = Target::project(root);
            let p = wizard::from_flags(target.path(), &wizard::load(&target)?, &flags)?;
            if p.changed() {
                wizard::write_and_tell(&p, json)?;
            }
        }
    }
    if a.no_start {
        if !json {
            println!(
                "set up {}; start the team with `jonggrang up`",
                root.display()
            );
        }
        return Ok(0);
    }
    crate::orchestrate::up(&crate::project::open(root)?, a, json)
}

#[cfg(test)]
mod tests;
