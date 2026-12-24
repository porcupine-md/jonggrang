//! Settings "Team": the harnesses the server's machine has, and the team
//! config (`jonggrang.yaml`) of the focused space's project or the global
//! one (`~/.config/jonggrang/jonggrang.yaml`).
//!
//! Every command runs on the SERVER through `jonggrang.exec` (so it works
//! under `jonggrang attach --remote`): `--json harness list`,
//! `--json team show [--global]`, `--json team set [--global] …` (the team
//! wizard edits the file in place) and `agent add --role R --spec SPEC`.
//! The client never runs jonggrang itself.
use super::super::jonggrang::JonggrangPurpose;
use super::super::render::put_text;
use super::*;

/// Effort levels, low to high (jonggrang's `Effort`).
pub(crate) const EFFORTS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The effort levels `kind` can express: jonggrang's rules for the
/// harnesses it knows (claude low..max; codex and opencode off..xhigh);
/// every level otherwise (the CLI refuses what the harness cannot do, and
/// the refusal is shown).
pub(crate) fn efforts_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "claude" => &EFFORTS[2..],
        "codex" | "opencode" => &EFFORTS[..6],
        _ => &EFFORTS,
    }
}

/// One `jonggrang harness list --json` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HarnessRow {
    pub(crate) kind: String,
    /// jonggrang can run it.
    pub(crate) available: bool,
    /// Its CLI is on the server's PATH.
    pub(crate) installed: bool,
    pub(crate) version: Option<String>,
}

pub(crate) fn parse_harnesses(stdout: &str) -> Result<Vec<HarnessRow>, String> {
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).map_err(|error| format!("harness list: {error}"))?;
    let rows = value
        .as_array()
        .ok_or_else(|| "harness list: not a list".to_owned())?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(HarnessRow {
                kind: row["kind"].as_str()?.to_owned(),
                available: row["available"].as_bool().unwrap_or(false),
                installed: row["installed"].as_bool().unwrap_or(false),
                version: row["version"].as_str().map(str::to_owned),
            })
        })
        .collect())
}

/// An agent as `KIND[:MODEL][@EFFORT]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct AgentSel {
    pub(crate) harness: String,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
}

impl AgentSel {
    pub(crate) fn kind(harness: &str) -> Self {
        Self {
            harness: harness.to_owned(),
            model: None,
            effort: None,
        }
    }

    /// Split on the first `:` and the last `@`, as jonggrang does.
    pub(crate) fn parse(spec: &str) -> Self {
        let spec = spec.trim();
        let (head, effort) = match spec.rsplit_once('@') {
            Some((head, effort)) => (head, Some(effort.to_owned())),
            None => (spec, None),
        };
        let (kind, model) = match head.split_once(':') {
            Some((kind, model)) => (kind, Some(model.to_owned())),
            None => (head, None),
        };
        Self {
            harness: kind.to_owned(),
            model: model.filter(|model| !model.is_empty()),
            effort: effort.filter(|effort| !effort.is_empty()),
        }
    }

    pub(crate) fn spec(&self) -> String {
        let mut spec = self.harness.clone();
        if let Some(model) = &self.model {
            spec.push(':');
            spec.push_str(model);
        }
        if let Some(effort) = &self.effort {
            spec.push('@');
            spec.push_str(effort);
        }
        spec
    }
}

/// The team config as `team show --json` reports its `answers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TeamForm {
    pub(crate) lead: AgentSel,
    pub(crate) workers: Vec<AgentSel>,
    pub(crate) reviewer: Option<AgentSel>,
    pub(crate) profiles: Vec<(String, AgentSel)>,
    pub(crate) max_agents: usize,
    /// Where workers and reviewers go: tab | role | pane.
    pub(crate) placement: String,
    pub(crate) layout: String,
    pub(crate) board: String,
    pub(crate) files: bool,
    pub(crate) git: bool,
}

pub(crate) const LAYOUTS: [&str; 5] = ["main-top", "main-left", "rows", "columns", "grid"];
/// `tab`: a tab per agent; `role`: a workers and a reviewers tab; `pane`:
/// agents share the team tab.
pub(crate) const PLACEMENTS: [&str; 3] = ["tab", "role", "pane"];
pub(crate) const BOARDS: [&str; 3] = ["right", "bottom", "tab"];

/// `team show --json` / `team set --json`: the answers and the file.
pub(crate) fn parse_team(stdout: &str) -> Result<(TeamForm, String, bool), String> {
    let value: serde_json::Value =
        serde_json::from_str(stdout.trim()).map_err(|error| format!("team config: {error}"))?;
    let answers = &value["answers"];
    let lead = answers["lead"]
        .as_str()
        .ok_or_else(|| "team config: no lead".to_owned())?;
    let specs = |v: &serde_json::Value| -> Vec<AgentSel> {
        v.as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| s.as_str().map(AgentSel::parse))
                    .collect()
            })
            .unwrap_or_default()
    };
    let profiles = answers["profiles"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(name, spec)| Some((name.clone(), AgentSel::parse(spec.as_str()?))))
                .collect()
        })
        .unwrap_or_default();
    let form = TeamForm {
        lead: AgentSel::parse(lead),
        workers: specs(&answers["workers"]),
        reviewer: answers["reviewer"].as_str().map(AgentSel::parse),
        profiles,
        max_agents: answers["max_agents"].as_u64().unwrap_or(6) as usize,
        placement: answers["placement"].as_str().unwrap_or("tab").to_owned(),
        layout: answers["layout"].as_str().unwrap_or("main-top").to_owned(),
        board: answers["board"].as_str().unwrap_or("right").to_owned(),
        files: answers["files"].as_bool().unwrap_or(true),
        git: answers["git"].as_bool().unwrap_or(true),
    };
    let path = value["path"].as_str().unwrap_or_default().to_owned();
    // `team set` has no `exists`: it just wrote the file.
    let exists = value["exists"].as_bool().unwrap_or(true);
    Ok((form, path, exists))
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

pub(crate) fn harness_list_args() -> Vec<String> {
    strings(&["--json", "harness", "list"])
}

pub(crate) fn team_show_args(global: bool) -> Vec<String> {
    let mut args = strings(&["--json", "team", "show"]);
    if global {
        args.push("--global".into());
    }
    args
}

/// `--json team set [--global] …` for the whole form: the wizard rewrites
/// only what differs from the file. Profiles in `loaded` but no longer in
/// `form` are removed (`NAME=none`).
pub(crate) fn team_set_args(
    form: &TeamForm,
    loaded: Option<&TeamForm>,
    global: bool,
) -> Vec<String> {
    let mut args = strings(&["--json", "team", "set"]);
    if global {
        args.push("--global".into());
    }
    args.extend(["--lead".into(), form.lead.spec()]);
    if form.workers.is_empty() {
        args.extend(["--workers".into(), "0".into()]);
    }
    for worker in &form.workers {
        args.extend(["--worker".into(), worker.spec()]);
    }
    args.extend([
        "--reviewer".into(),
        form.reviewer
            .as_ref()
            .map(AgentSel::spec)
            .unwrap_or_else(|| "none".into()),
    ]);
    for (name, profile) in &form.profiles {
        args.extend(["--profile".into(), format!("{name}={}", profile.spec())]);
    }
    for (name, _) in loaded.map(|l| l.profiles.as_slice()).unwrap_or_default() {
        if !form.profiles.iter().any(|(kept, _)| kept == name) {
            args.extend(["--profile".into(), format!("{name}=none")]);
        }
    }
    args.extend(["--max-agents".into(), form.max_agents.to_string()]);
    args.extend(["--placement".into(), form.placement.clone()]);
    args.extend(["--layout".into(), form.layout.clone()]);
    args.extend(["--board".into(), form.board.clone()]);
    args.push(if form.files { "--files" } else { "--no-files" }.into());
    args.push(if form.git { "--git" } else { "--no-git" }.into());
    args
}

/// `agent add --role ROLE` with a profile, else a SPEC.
pub(crate) fn agent_add_args(role: &str, profile: Option<&str>, sel: &AgentSel) -> Vec<String> {
    let mut args = strings(&["agent", "add", "--role", role]);
    match profile {
        Some(profile) => args.extend(["--profile".into(), profile.to_owned()]),
        None => args.extend(["--spec".into(), sel.spec()]),
    }
    args
}

/// Whose harness / model / effort a row edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    Lead,
    Worker(usize),
    Reviewer,
    Profile(usize),
    /// The agent "Add worker" / "Add reviewer" start.
    New,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Harness,
    Model,
    Effort,
}

/// One selectable line of the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    Scope,
    Agent(Who, Field),
    Workers,
    Reviewer,
    AddProfile,
    MaxAgents,
    Placement,
    Layout,
    Board,
    Files,
    Git,
    Save,
    NewProfile,
    AddWorker,
    AddReviewer,
}

/// What a row's activation asks the shell to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TeamCommand {
    /// Load the config of the (new) scope.
    Reload,
    /// `team set` with the form.
    Save,
    /// `agent add` with this role.
    AddAgent(&'static str),
}

/// The Team section's state.
#[derive(Debug, Default)]
pub(crate) struct TeamSettings {
    /// Edit the global config, not the project's.
    pub(crate) global: bool,
    /// The focused space's jonggrang project (on the server).
    pub(crate) root: Option<String>,
    /// A server directory for commands outside a project (the space's cwd).
    pub(crate) cwd: Option<String>,
    pub(crate) harnesses: Vec<HarnessRow>,
    pub(crate) harnesses_loaded: bool,
    pub(crate) loading_harnesses: bool,
    /// The config as last loaded (or saved).
    pub(crate) loaded: Option<TeamForm>,
    /// The form being edited.
    pub(crate) form: Option<TeamForm>,
    pub(crate) path: Option<String>,
    pub(crate) exists: bool,
    pub(crate) loading: bool,
    pub(crate) saving: bool,
    pub(crate) error: Option<String>,
    pub(crate) new_agent: AgentSel,
    /// A profile name for the new agent (its harness/model/effort then come
    /// from the profile).
    pub(crate) new_profile: Option<String>,
    /// A text field being typed into: the row and its editor.
    pub(crate) editing: Option<(Row, TextEditor)>,
}

fn cycle<T: Clone + PartialEq>(choices: &[T], current: &T, step: isize) -> T {
    if choices.is_empty() {
        return current.clone();
    }
    let at = choices.iter().position(|c| c == current);
    let next = match at {
        Some(i) => (i as isize + step).rem_euclid(choices.len() as isize) as usize,
        None if step < 0 => choices.len() - 1,
        None => 0,
    };
    choices[next].clone()
}

impl TeamSettings {
    pub(crate) fn new_agent_default() -> AgentSel {
        AgentSel::kind("claude")
    }

    /// The lines of the section, in order.
    pub(crate) fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::Scope];
        let agent = |rows: &mut Vec<Row>, who: Who| {
            for field in [Field::Harness, Field::Model, Field::Effort] {
                rows.push(Row::Agent(who, field));
            }
        };
        if let Some(form) = &self.form {
            agent(&mut rows, Who::Lead);
            rows.push(Row::Workers);
            for i in 0..form.workers.len() {
                agent(&mut rows, Who::Worker(i));
            }
            rows.push(Row::Reviewer);
            if form.reviewer.is_some() {
                agent(&mut rows, Who::Reviewer);
            }
            for i in 0..form.profiles.len() {
                agent(&mut rows, Who::Profile(i));
            }
            rows.push(Row::AddProfile);
            rows.extend([
                Row::MaxAgents,
                Row::Placement,
                Row::Layout,
                Row::Board,
                Row::Files,
                Row::Git,
                Row::Save,
            ]);
        }
        if self.root.is_some() {
            rows.push(Row::NewProfile);
            if self.new_profile.is_none() {
                agent(&mut rows, Who::New);
            }
            rows.extend([Row::AddWorker, Row::AddReviewer]);
        }
        rows
    }

    pub(crate) fn sel(&self, who: Who) -> Option<&AgentSel> {
        let form = self.form.as_ref();
        match who {
            Who::Lead => form.map(|f| &f.lead),
            Who::Worker(i) => form.and_then(|f| f.workers.get(i)),
            Who::Reviewer => form.and_then(|f| f.reviewer.as_ref()),
            Who::Profile(i) => form.and_then(|f| f.profiles.get(i)).map(|(_, p)| p),
            Who::New => Some(&self.new_agent),
        }
    }

    fn sel_mut(&mut self, who: Who) -> Option<&mut AgentSel> {
        if who == Who::New {
            return Some(&mut self.new_agent);
        }
        let form = self.form.as_mut()?;
        match who {
            Who::Lead => Some(&mut form.lead),
            Who::Worker(i) => form.workers.get_mut(i),
            Who::Reviewer => form.reviewer.as_mut(),
            Who::Profile(i) => form.profiles.get_mut(i).map(|(_, p)| p),
            Who::New => None,
        }
    }

    /// Harnesses an agent may be given: supported by jonggrang and
    /// installed on the server; before the list arrives (or when none is
    /// installed) the supported ones.
    pub(crate) fn harness_choices(&self) -> Vec<String> {
        let ready: Vec<String> = self
            .harnesses
            .iter()
            .filter(|h| h.available && h.installed)
            .map(|h| h.kind.clone())
            .collect();
        if !ready.is_empty() {
            return ready;
        }
        let supported: Vec<String> = self
            .harnesses
            .iter()
            .filter(|h| h.available)
            .map(|h| h.kind.clone())
            .collect();
        if supported.is_empty() {
            vec!["claude".into(), "pi".into()]
        } else {
            supported
        }
    }

    /// Activate `row` (Enter: `step` 1; `+` / `-`: ±1). Returns a command
    /// for the shell, if any. Text rows open an editor instead.
    pub(crate) fn activate(&mut self, row: Row, step: isize) -> Option<TeamCommand> {
        self.error = None;
        match row {
            Row::Scope => {
                if self.root.is_none() && !self.global {
                    self.error = Some("no jonggrang project in this space".into());
                    self.global = true;
                } else if self.root.is_some() {
                    self.global = !self.global;
                }
                self.form = None;
                self.loaded = None;
                return Some(TeamCommand::Reload);
            }
            Row::Agent(who, Field::Harness) => {
                let choices = self.harness_choices();
                if let Some(sel) = self.sel_mut(who) {
                    sel.harness = cycle(&choices, &sel.harness, step);
                    // An effort the new harness cannot express is dropped.
                    if let Some(effort) = &sel.effort {
                        if !efforts_for(&sel.harness).contains(&effort.as_str()) {
                            sel.effort = None;
                        }
                    }
                }
            }
            Row::Agent(who, Field::Model) => {
                let current = self
                    .sel(who)
                    .and_then(|s| s.model.clone())
                    .unwrap_or_default();
                self.editing = Some((row, TextEditor::new(&current, false)));
            }
            Row::Agent(who, Field::Effort) => {
                if let Some(sel) = self.sel_mut(who) {
                    let mut levels: Vec<Option<String>> = vec![None];
                    levels.extend(
                        efforts_for(&sel.harness)
                            .iter()
                            .map(|e| Some((*e).to_owned())),
                    );
                    sel.effort = cycle(&levels, &sel.effort, step);
                }
            }
            Row::Workers => {
                let lead = self.form.as_ref().map(|f| f.lead.harness.clone());
                if let Some(form) = self.form.as_mut() {
                    if step < 0 {
                        form.workers.pop();
                    } else {
                        let next = form
                            .workers
                            .last()
                            .cloned()
                            .unwrap_or_else(|| AgentSel::kind(&lead.unwrap_or_default()));
                        form.workers.push(next);
                    }
                }
            }
            Row::Reviewer => {
                if let Some(form) = self.form.as_mut() {
                    form.reviewer = match form.reviewer {
                        Some(_) => None,
                        None => Some(AgentSel::kind(&form.lead.harness)),
                    };
                }
            }
            Row::AddProfile => self.editing = Some((row, TextEditor::new("", false))),
            Row::MaxAgents => {
                if let Some(form) = self.form.as_mut() {
                    form.max_agents = (form.max_agents as isize + step).max(1) as usize;
                }
            }
            Row::Placement => {
                if let Some(form) = self.form.as_mut() {
                    let all: Vec<String> = PLACEMENTS.iter().map(|s| (*s).to_owned()).collect();
                    form.placement = cycle(&all, &form.placement, step);
                }
            }
            Row::Layout => {
                if let Some(form) = self.form.as_mut() {
                    let layouts: Vec<String> = LAYOUTS.iter().map(|s| (*s).to_owned()).collect();
                    form.layout = cycle(&layouts, &form.layout, step);
                }
            }
            Row::Board => {
                if let Some(form) = self.form.as_mut() {
                    let boards: Vec<String> = BOARDS.iter().map(|s| (*s).to_owned()).collect();
                    form.board = cycle(&boards, &form.board, step);
                }
            }
            Row::Files => {
                if let Some(form) = self.form.as_mut() {
                    form.files = !form.files;
                }
            }
            Row::Git => {
                if let Some(form) = self.form.as_mut() {
                    form.git = !form.git;
                }
            }
            Row::Save => {
                if self.form.is_some() && !self.saving {
                    return Some(TeamCommand::Save);
                }
            }
            Row::NewProfile => {
                let mut names: Vec<Option<String>> = vec![None];
                if let Some(form) = &self.form {
                    names.extend(form.profiles.iter().map(|(n, _)| Some(n.clone())));
                }
                self.new_profile = cycle(&names, &self.new_profile, step);
            }
            Row::AddWorker => return Some(TeamCommand::AddAgent("worker")),
            Row::AddReviewer => return Some(TeamCommand::AddAgent("reviewer")),
        }
        None
    }

    /// Remove the profile on `row` (`x` / Delete). Returns whether it did.
    pub(crate) fn remove_at(&mut self, row: Row) -> bool {
        let Row::Agent(Who::Profile(i), _) = row else {
            return false;
        };
        let Some(form) = self.form.as_mut() else {
            return false;
        };
        if i >= form.profiles.len() {
            return false;
        }
        let (name, _) = form.profiles.remove(i);
        if self.new_profile.as_deref() == Some(name.as_str()) {
            self.new_profile = None;
        }
        true
    }

    /// The editor's text is accepted.
    pub(crate) fn commit_edit(&mut self) {
        let Some((row, editor)) = self.editing.take() else {
            return;
        };
        let text = editor.as_str().trim().to_owned();
        match row {
            Row::Agent(who, Field::Model) => {
                let bad = text.chars().any(|c| c.is_whitespace() || c == '@');
                if bad {
                    self.error = Some("a model has no spaces and no '@'".into());
                    return;
                }
                if let Some(sel) = self.sel_mut(who) {
                    sel.model = (!text.is_empty()).then_some(text);
                }
            }
            Row::AddProfile => {
                if text.is_empty() {
                    return;
                }
                let valid = text.len() <= 64
                    && text
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if !valid {
                    self.error = Some("a profile name is letters, digits, '-' and '_'".into());
                    return;
                }
                let choices = self.harness_choices();
                if let Some(form) = self.form.as_mut() {
                    if form.profiles.iter().any(|(n, _)| *n == text) {
                        self.error = Some(format!("profile {text} exists"));
                        return;
                    }
                    let harness = choices.first().cloned().unwrap_or_else(|| "claude".into());
                    form.profiles.push((text, AgentSel::kind(&harness)));
                }
            }
            _ => {}
        }
    }

    /// The form differs from what was loaded.
    pub(crate) fn dirty(&self) -> bool {
        self.form.is_some() && self.form != self.loaded
    }

    /// The label and value of a row, for drawing.
    pub(crate) fn describe(&self, row: Row) -> (String, String) {
        let none = || "default".to_owned();
        let who_label = |who: Who| match who {
            Who::Lead => "lead".to_owned(),
            Who::Worker(i) => format!("worker {}", i + 1),
            Who::Reviewer => "reviewer".to_owned(),
            Who::Profile(i) => format!(
                "profile {}",
                self.form
                    .as_ref()
                    .and_then(|f| f.profiles.get(i))
                    .map(|(n, _)| n.as_str())
                    .unwrap_or("?")
            ),
            Who::New => "new agent".to_owned(),
        };
        let form = self.form.as_ref();
        let yn = |b: bool| if b { "yes" } else { "no" }.to_owned();
        match row {
            Row::Scope => (
                "config".into(),
                if self.global {
                    "global".into()
                } else {
                    "this project".into()
                },
            ),
            Row::Agent(who, field) => {
                let sel = self.sel(who);
                match field {
                    Field::Harness => (
                        format!("{} harness", who_label(who)),
                        sel.map(|s| s.harness.clone()).unwrap_or_default(),
                    ),
                    Field::Model => (
                        "  model".into(),
                        sel.and_then(|s| s.model.clone()).unwrap_or_else(none),
                    ),
                    Field::Effort => (
                        "  effort".into(),
                        sel.and_then(|s| s.effort.clone()).unwrap_or_else(none),
                    ),
                }
            }
            Row::Workers => (
                "starter workers".into(),
                form.map(|f| f.workers.len().to_string())
                    .unwrap_or_default(),
            ),
            Row::Reviewer => (
                "reviewer".into(),
                form.map(|f| if f.reviewer.is_some() { "one" } else { "none" }.to_owned())
                    .unwrap_or_default(),
            ),
            Row::AddProfile => ("add profile…".into(), String::new()),
            Row::MaxAgents => (
                "max agents".into(),
                form.map(|f| f.max_agents.to_string()).unwrap_or_default(),
            ),
            Row::Placement => (
                "placement".into(),
                form.map(|f| f.placement.clone()).unwrap_or_default(),
            ),
            Row::Layout => (
                "layout".into(),
                form.map(|f| f.layout.clone()).unwrap_or_default(),
            ),
            Row::Board => (
                "board".into(),
                form.map(|f| f.board.clone()).unwrap_or_default(),
            ),
            Row::Files => (
                "files tab".into(),
                form.map(|f| yn(f.files)).unwrap_or_default(),
            ),
            Row::Git => (
                "git tab".into(),
                form.map(|f| yn(f.git)).unwrap_or_default(),
            ),
            Row::Save => (
                if self.saving {
                    "saving…".into()
                } else {
                    "save config".into()
                },
                if self.dirty() {
                    "changed".into()
                } else {
                    String::new()
                },
            ),
            Row::NewProfile => (
                "new agent profile".into(),
                self.new_profile.clone().unwrap_or_else(|| "none".into()),
            ),
            Row::AddWorker => ("add worker now".into(), self.new_agent_label()),
            Row::AddReviewer => ("add reviewer now".into(), self.new_agent_label()),
        }
    }

    fn new_agent_label(&self) -> String {
        match &self.new_profile {
            Some(profile) => format!("profile {profile}"),
            None => self.new_agent.spec(),
        }
    }
}

impl ClientShellState {
    fn team_settings(&self) -> Option<&TeamSettings> {
        match self.overlay.as_ref() {
            Some(ClientShellOverlay::Settings(settings)) => Some(&*settings.team),
            _ => None,
        }
    }

    fn team_settings_mut(&mut self) -> Option<&mut TeamSettings> {
        match self.overlay.as_mut() {
            Some(ClientShellOverlay::Settings(settings)) => Some(&mut *settings.team),
            _ => None,
        }
    }

    /// The focused space's jonggrang project and a directory of it on the
    /// server, from the panes' directories as the server resolved them.
    fn team_dirs(&self) -> (Option<String>, Option<String>) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return (None, None);
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let focused = snapshot
            .focused_pane_id
            .as_deref()
            .and_then(|id| snapshot.panes.iter().find(|pane| pane.pane_id == id));
        let workspace_id = focused.map(|pane| pane.workspace_id.clone()).or_else(|| {
            snapshot
                .workspaces
                .iter()
                .find(|ws| ws.focused)
                .map(|ws| ws.workspace_id.clone())
        });
        let mut root =
            focused.and_then(|pane| super::super::jonggrang::pane_project_root(pane, roots));
        if root.is_none() {
            root = snapshot
                .panes
                .iter()
                .filter(|pane| Some(&pane.workspace_id) == workspace_id.as_ref())
                .find_map(|pane| super::super::jonggrang::pane_project_root(pane, roots));
        }
        let cwd = focused
            .and_then(|pane| pane.cwd.clone().or_else(|| pane.foreground_cwd.clone()))
            .or_else(|| {
                snapshot
                    .workspaces
                    .iter()
                    .find(|ws| Some(&ws.workspace_id) == workspace_id.as_ref())
                    .map(|ws| ws.new_workspace_cwd.clone())
            })
            .filter(|cwd| cwd.starts_with('/'));
        (root, cwd)
    }

    /// The Team section was opened: find the project, load the harnesses,
    /// the config and the candi integrations.
    pub(in crate::client::shell) fn open_team_section(&mut self, outcome: &mut ClientShellInput) {
        let (root, cwd) = self.team_dirs();
        let Some(team) = self.team_settings_mut() else {
            return;
        };
        if team.root.is_none() && team.cwd.is_none() {
            team.global = root.is_none();
            team.new_agent = TeamSettings::new_agent_default();
        }
        if team.root.is_none() {
            team.root = root;
        }
        if team.cwd.is_none() {
            team.cwd = cwd;
        }
        let want_harnesses = !team.harnesses_loaded && !team.loading_harnesses;
        let want_team = team.form.is_none() && !team.loading;
        if want_harnesses {
            self.run_team_job(
                harness_list_args(),
                JonggrangPurpose::TeamHarnesses,
                outcome,
            );
        }
        if want_team {
            self.load_team(outcome);
        }
        let integrations = matches!(
            self.overlay,
            Some(ClientShellOverlay::Settings(ClientSettingsOverlay {
                loading_integrations: false,
                installing_integrations: false,
                ..
            }))
        ) && self
            .team_settings()
            .is_some_and(|_| self.integrations_unloaded());
        if integrations {
            self.queue_integration_list(outcome, false);
        }
    }

    fn integrations_unloaded(&self) -> bool {
        matches!(
            self.overlay.as_ref(),
            Some(ClientShellOverlay::Settings(settings)) if settings.integrations.is_empty()
        )
    }

    fn load_team(&mut self, outcome: &mut ClientShellInput) {
        let global = self.team_settings().is_some_and(|t| t.global);
        if let Some(team) = self.team_settings_mut() {
            team.loading = true;
        }
        self.run_team_job(
            team_show_args(global),
            JonggrangPurpose::TeamShow { global },
            outcome,
        );
    }

    /// Start `jonggrang <args>` on the server for the Team section: in the
    /// project for project scope, else in the project or the space's cwd.
    fn run_team_job(
        &mut self,
        args: Vec<String>,
        purpose: JonggrangPurpose,
        outcome: &mut ClientShellInput,
    ) {
        let Some(team) = self.team_settings() else {
            return;
        };
        let needs_project = !team.global || matches!(purpose, JonggrangPurpose::Report { .. });
        let dir = if needs_project {
            team.root.clone()
        } else {
            team.root.clone().or_else(|| team.cwd.clone())
        };
        let Some(dir) = dir else {
            if let Some(team) = self.team_settings_mut() {
                team.loading = false;
                team.loading_harnesses = false;
                team.saving = false;
                team.error = Some(if needs_project {
                    "no jonggrang project in this space".into()
                } else {
                    "no directory on the server to run jonggrang in".into()
                });
            }
            outcome.repaint = true;
            return;
        };
        if matches!(purpose, JonggrangPurpose::TeamHarnesses) {
            if let Some(team) = self.team_settings_mut() {
                team.loading_harnesses = true;
            }
        }
        self.start_jonggrang(dir, args, purpose, outcome);
    }

    /// Enter on the selected row.
    pub(in crate::client::shell) fn apply_team_choice(
        &mut self,
        step: isize,
        outcome: &mut ClientShellInput,
    ) {
        let selected = match self.overlay.as_ref() {
            Some(ClientShellOverlay::Settings(settings)) => settings.selected,
            _ => return,
        };
        let Some(team) = self.team_settings_mut() else {
            return;
        };
        let rows = team.rows();
        let Some(row) = rows.get(selected).copied() else {
            return;
        };
        let command = team.activate(row, step);
        // Rows may have come or gone: keep the selection in range.
        let count = team.rows().len();
        if let Some(ClientShellOverlay::Settings(settings)) = self.overlay.as_mut() {
            settings.selected = settings.selected.min(count.saturating_sub(1));
        }
        match command {
            Some(TeamCommand::Reload) => self.load_team(outcome),
            Some(TeamCommand::Save) => self.save_team(outcome),
            Some(TeamCommand::AddAgent(role)) => self.add_team_agent(role, outcome),
            None => {}
        }
        outcome.repaint = true;
    }

    fn save_team(&mut self, outcome: &mut ClientShellInput) {
        let Some(team) = self.team_settings_mut() else {
            return;
        };
        let Some(form) = team.form.as_ref() else {
            return;
        };
        let global = team.global;
        let args = team_set_args(form, team.loaded.as_ref(), global);
        team.saving = true;
        self.run_team_job(args, JonggrangPurpose::TeamSet { global }, outcome);
    }

    fn add_team_agent(&mut self, role: &'static str, outcome: &mut ClientShellInput) {
        let Some(team) = self.team_settings() else {
            return;
        };
        let args = agent_add_args(role, team.new_profile.as_deref(), &team.new_agent);
        let title = format!("Add {role}");
        self.run_team_job(args, JonggrangPurpose::Report { title }, outcome);
    }

    /// Keys of the Team section before the generic settings keys: the
    /// text editor, `+` / `-`, `x` / Delete. Returns whether it took the key.
    pub(in crate::client::shell) fn route_team_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) -> bool {
        let on_team = matches!(
            self.overlay,
            Some(ClientShellOverlay::Settings(ClientSettingsOverlay {
                section: ClientSettingsSection::Team,
                ..
            }))
        );
        if !on_team {
            return false;
        }
        let (code, modifiers) = crate::config::normalize_key_combo((key.code, key.modifiers));
        let selected = match self.overlay.as_ref() {
            Some(ClientShellOverlay::Settings(settings)) => settings.selected,
            _ => 0,
        };
        let Some(team) = self.team_settings_mut() else {
            return false;
        };
        if let Some((_, editor)) = team.editing.as_mut() {
            match code {
                KeyCode::Enter => team.commit_edit(),
                KeyCode::Esc => team.editing = None,
                _ => {
                    editor.handle_key(key);
                }
            }
            outcome.repaint = true;
            return true;
        }
        if !modifiers
            .difference(crossterm::event::KeyModifiers::SHIFT)
            .is_empty()
        {
            return false;
        }
        match code {
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.apply_team_choice(1, outcome);
                true
            }
            KeyCode::Char('-') => {
                self.apply_team_choice(-1, outcome);
                true
            }
            KeyCode::Char('x') | KeyCode::Delete => {
                let row = team.rows().get(selected).copied();
                if row.is_some_and(|row| team.remove_at(row)) {
                    let count = team.rows().len();
                    if let Some(ClientShellOverlay::Settings(settings)) = self.overlay.as_mut() {
                        settings.selected = settings.selected.min(count.saturating_sub(1));
                    }
                    outcome.repaint = true;
                }
                true
            }
            _ => false,
        }
    }

    /// A Team job ended: `Ok(stdout)` or `Err(message)`. Returns whether to
    /// repaint.
    pub(in crate::client::shell) fn complete_team_job(
        &mut self,
        purpose: &JonggrangPurpose,
        result: Result<String, String>,
    ) -> bool {
        let saved = match (purpose, &result) {
            (JonggrangPurpose::TeamSet { .. }, Ok(_)) => Some(true),
            (JonggrangPurpose::TeamSet { .. }, Err(_)) => Some(false),
            _ => None,
        };
        let Some(team) = self.team_settings_mut() else {
            // The overlay closed meanwhile; still report a save.
            return self.report_team_save(saved, &result);
        };
        match purpose {
            JonggrangPurpose::TeamHarnesses => {
                team.loading_harnesses = false;
                team.harnesses_loaded = true;
                match result.clone().and_then(|stdout| parse_harnesses(&stdout)) {
                    Ok(rows) => team.harnesses = rows,
                    Err(error) => team.error = Some(error),
                }
            }
            JonggrangPurpose::TeamShow { global } | JonggrangPurpose::TeamSet { global } => {
                let is_set = matches!(purpose, JonggrangPurpose::TeamSet { .. });
                if is_set {
                    team.saving = false;
                } else {
                    team.loading = false;
                }
                // A scope switched meanwhile: this answer is stale.
                if *global != team.global {
                    return true;
                }
                match result.as_deref().map_err(Clone::clone).and_then(parse_team) {
                    Ok((form, path, exists)) => {
                        team.loaded = Some(form.clone());
                        team.form = Some(form);
                        team.path = Some(path);
                        team.exists = exists;
                    }
                    Err(error) if !is_set => team.error = Some(error),
                    Err(_) => {}
                }
            }
            _ => {}
        }
        self.report_team_save(saved, &result);
        true
    }

    fn report_team_save(&mut self, saved: Option<bool>, result: &Result<String, String>) -> bool {
        match (saved, result) {
            (Some(true), _) => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Info,
                    "Team config saved",
                    "applies on next up",
                    6,
                );
                true
            }
            (Some(false), Err(error)) => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Rejected,
                    "Team config not saved",
                    error,
                    12,
                );
                true
            }
            _ => false,
        }
    }
}

/// Draw the Team section into `area`; returns the row hits.
pub(crate) fn render(
    buffer: &mut Buffer,
    area: Rect,
    settings: &ClientSettingsOverlay,
    palette: &Palette,
) -> Vec<(Rect, usize)> {
    let team = &settings.team;
    let bold = Style::default()
        .fg(palette.text)
        .bg(palette.panel_bg)
        .add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(palette.overlay1).bg(palette.panel_bg);
    let faint = Style::default().fg(palette.overlay0).bg(palette.panel_bg);
    let mut y = area.y;
    let line = |buffer: &mut Buffer, y: &mut u16, text: &str, style: Style| {
        if *y < area.bottom() {
            put_text(buffer, area.x, *y, area.width, text, style);
        }
        *y = y.saturating_add(1);
    };
    line(buffer, &mut y, "harnesses on the server", bold);
    if team.loading_harnesses {
        line(buffer, &mut y, " loading…", dim);
    } else if team.harnesses.is_empty() {
        line(buffer, &mut y, " none reported", dim);
    }
    let shown: Vec<&HarnessRow> = team
        .harnesses
        .iter()
        .filter(|h| h.available || h.installed)
        .collect();
    for h in &shown {
        let candi = settings
            .integrations
            .iter()
            .find(|i| i.label.eq_ignore_ascii_case(&h.kind) || i.command == h.kind)
            .map(|i| match i.state {
                crate::api::schema::IntegrationState::Current => "candi ✓",
                crate::api::schema::IntegrationState::Outdated => "candi ↻",
                crate::api::schema::IntegrationState::NotInstalled => "candi ✗",
            })
            .unwrap_or("");
        let installed = if h.installed { "✓" } else { "✗" };
        let version = h.version.as_deref().unwrap_or("");
        let version: String = version.chars().take(18).collect();
        let (support, style) = match (h.available, h.installed) {
            (true, _) => ("jonggrang ✓".to_owned(), dim),
            (false, _) => ("not supported by jonggrang yet".to_owned(), faint),
        };
        let text = format!(
            " {installed} {:<10} {:<18} {support}  {candi}",
            h.kind, version
        );
        line(buffer, &mut y, &text, style);
    }
    let hidden = team.harnesses.len() - shown.len();
    if hidden > 0 {
        line(
            buffer,
            &mut y,
            &format!(" + {hidden} more jonggrang knows, not installed or supported"),
            faint,
        );
    }
    y = y.saturating_add(1);
    let scope = match (&team.path, team.exists) {
        (Some(path), true) => path.clone(),
        (Some(path), false) => format!("{path} (new)"),
        (None, _) => String::new(),
    };
    line(buffer, &mut y, &format!("team config  {scope}"), bold);
    if team.loading {
        line(buffer, &mut y, " loading…", dim);
    }
    let footer = team
        .error
        .clone()
        .or_else(|| {
            team.editing
                .as_ref()
                .map(|_| "type, ↵ accept, esc cancel".to_owned())
        })
        .unwrap_or_else(|| "↵ change  +/- step  x remove profile".to_owned());
    let list = Rect::new(
        area.x,
        y,
        area.width,
        area.bottom().saturating_sub(y).saturating_sub(1),
    );
    let rows = team.rows();
    let visible = usize::from(list.height);
    let scroll = settings.selected.saturating_sub(visible.saturating_sub(1));
    let mut hits = Vec::new();
    for (offset, (index, row)) in rows
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible)
        .enumerate()
    {
        let rect = Rect::new(list.x, list.y + offset as u16, list.width, 1);
        let selected = index == settings.selected;
        let (label, mut value) = team.describe(*row);
        if let Some((editing, editor)) = &team.editing {
            if editing == row {
                value = format!("{}▏", editor.as_str());
            }
        }
        let style = if selected {
            Style::default()
                .fg(palette.accent_foreground())
                .bg(palette.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.text).bg(palette.panel_bg)
        };
        buffer.set_style(rect, style);
        let marker = if selected { "▸" } else { " " };
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width,
            &format!(" {marker} {label:<22} {value}"),
            style,
        );
        hits.push((rect, index));
    }
    let footer_style = if team.error.is_some() {
        Style::default().fg(palette.red).bg(palette.panel_bg)
    } else {
        dim
    };
    put_text(
        buffer,
        area.x,
        area.bottom().saturating_sub(1),
        area.width,
        &format!(" {footer}"),
        footer_style,
    );
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> TeamForm {
        TeamForm {
            lead: AgentSel::parse("claude:opus@max"),
            workers: vec![AgentSel::parse("pi:openai/gpt-5.5@high")],
            reviewer: None,
            profiles: vec![("deep".into(), AgentSel::parse("pi@high"))],
            max_agents: 6,
            placement: "tab".into(),
            layout: "main-top".into(),
            board: "right".into(),
            files: true,
            git: true,
        }
    }

    #[test]
    fn spec_round_trip() {
        for spec in [
            "claude",
            "claude:opus@max",
            "pi:openai/gpt-5.5@high",
            "codex@low",
        ] {
            assert_eq!(AgentSel::parse(spec).spec(), spec);
        }
        let s = AgentSel::parse("pi:openai/gpt-5.5@high");
        assert_eq!(s.model.as_deref(), Some("openai/gpt-5.5"));
    }

    #[test]
    fn harness_rows_parse_from_json() {
        let rows = parse_harnesses(
            r#"[{"kind":"claude","available":true,"installed":true,"path":"/bin/claude","version":"2.1","integration":"x"},
                {"kind":"gemini","available":false,"installed":true,"path":"/bin/gemini","version":null,"integration":"y"},
                {"kind":"codex","available":true,"installed":false,"path":null,"version":null,"integration":"z"}]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].version.as_deref(), Some("2.1"));
        assert!(!rows[1].available && rows[1].installed);
        let team = TeamSettings {
            harnesses: rows,
            ..TeamSettings::default()
        };
        assert_eq!(
            team.harness_choices(),
            ["claude"],
            "supported and installed"
        );
        assert!(parse_harnesses("nope").is_err());
    }

    #[test]
    fn team_show_json_parses() {
        let (form, path, exists) = parse_team(
            r#"{"scope":"project","path":"/p/jonggrang.yaml","exists":false,
                "answers":{"lead":"claude:opus@max","workers":["pi:openai/gpt-5.5@high"],
                "reviewer":null,"profiles":{"deep":"pi@high"},"max_agents":6,
                "layout":"main-top","board":"right","files":true,"git":true,"reuse_gone":true}}"#,
        )
        .unwrap();
        assert_eq!(form, self::form());
        assert_eq!((path.as_str(), exists), ("/p/jonggrang.yaml", false));
    }

    #[test]
    fn save_builds_the_team_set_argv() {
        let loaded = form();
        let mut edited = form();
        edited.workers.clear();
        edited.reviewer = Some(AgentSel::parse("codex@high"));
        edited.profiles.clear();
        edited.files = false;
        assert_eq!(
            team_set_args(&edited, Some(&loaded), true),
            strings(&[
                "--json",
                "team",
                "set",
                "--global",
                "--lead",
                "claude:opus@max",
                "--workers",
                "0",
                "--reviewer",
                "codex@high",
                "--profile",
                "deep=none",
                "--max-agents",
                "6",
                "--placement",
                "tab",
                "--layout",
                "main-top",
                "--board",
                "right",
                "--no-files",
                "--git",
            ])
        );
        let args = team_set_args(&loaded, Some(&loaded), false);
        assert!(!args.contains(&"--global".to_owned()));
        assert!(args
            .windows(2)
            .any(|w| w == ["--worker", "pi:openai/gpt-5.5@high"]));
        assert!(args.windows(2).any(|w| w == ["--profile", "deep=pi@high"]));
        assert!(args.windows(2).any(|w| w == ["--reviewer", "none"]));
        assert_eq!(
            agent_add_args("worker", None, &AgentSel::parse("pi@high")),
            strings(&["agent", "add", "--role", "worker", "--spec", "pi@high"])
        );
        assert_eq!(
            agent_add_args("reviewer", Some("deep"), &AgentSel::kind("claude")),
            strings(&["agent", "add", "--role", "reviewer", "--profile", "deep"])
        );
    }

    #[test]
    fn rows_edit_the_form() {
        let mut team = TeamSettings {
            root: Some("/p".into()),
            harnesses: vec![
                HarnessRow {
                    kind: "claude".into(),
                    available: true,
                    installed: true,
                    version: None,
                },
                HarnessRow {
                    kind: "pi".into(),
                    available: true,
                    installed: true,
                    version: None,
                },
            ],
            loaded: Some(form()),
            form: Some(form()),
            ..TeamSettings::default()
        };
        // lead harness → pi: max stays (pi takes every level).
        team.activate(Row::Agent(Who::Lead, Field::Harness), 1);
        assert_eq!(team.form.as_ref().unwrap().lead.spec(), "pi:opus@max");
        // effort cycles through pi's levels, from default.
        team.form.as_mut().unwrap().lead.effort = None;
        team.activate(Row::Agent(Who::Lead, Field::Effort), 1);
        assert_eq!(
            team.form.as_ref().unwrap().lead.effort.as_deref(),
            Some("off")
        );
        // codex cannot do max: switching drops it.
        team.form.as_mut().unwrap().workers[0] = AgentSel::parse("claude@max");
        team.harnesses.push(HarnessRow {
            kind: "codex".into(),
            available: true,
            installed: true,
            version: None,
        });
        team.activate(Row::Agent(Who::Worker(0), Field::Harness), -1);
        assert_eq!(team.form.as_ref().unwrap().workers[0].spec(), "codex");
        // model: an editor; commit sets it.
        team.activate(Row::Agent(Who::Worker(0), Field::Model), 1);
        let (_, editor) = team.editing.as_mut().unwrap();
        editor.insert("gpt-5.5");
        team.commit_edit();
        assert_eq!(
            team.form.as_ref().unwrap().workers[0].spec(),
            "codex:gpt-5.5"
        );
        // workers +/-; reviewer toggles; profiles add / remove.
        team.activate(Row::Workers, 1);
        assert_eq!(team.form.as_ref().unwrap().workers.len(), 2);
        team.activate(Row::Workers, -1);
        team.activate(Row::Reviewer, 1);
        assert!(team
            .rows()
            .contains(&Row::Agent(Who::Reviewer, Field::Effort)));
        team.activate(Row::AddProfile, 1);
        team.editing.as_mut().unwrap().1.insert("quick");
        team.commit_edit();
        assert_eq!(team.form.as_ref().unwrap().profiles.len(), 2);
        assert!(team.remove_at(Row::Agent(Who::Profile(0), Field::Model)));
        assert!(team.dirty());
        assert_eq!(team.activate(Row::Save, 1), Some(TeamCommand::Save));
        // Scope: toggles and reloads.
        assert_eq!(team.activate(Row::Scope, 1), Some(TeamCommand::Reload));
        assert!(team.global && team.form.is_none());
        // Without a project, no add-agent rows and global only.
        let mut alone = TeamSettings::default();
        assert!(!alone.rows().contains(&Row::AddWorker));
        alone.activate(Row::Scope, 1);
        assert!(alone.global && alone.error.is_some());
    }
}
