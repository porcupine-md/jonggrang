//! jonggrang integration: the "show board" action and the agent items of the
//! pane context menu. candi is embedded in the `jonggrang` binary, so
//! `std::env::current_exe()` is the jonggrang CLI.

use super::*;

/// Pane label (and jonggrang metadata title) of the board pane.
pub(super) const BOARD_LABEL: &str = "board";
/// Share kept by the agents when the board is split off to the right
/// (jg_runtime::layout::AGENTS_RATIO).
pub(super) const BOARD_SPLIT_RATIO: f32 = 0.64;
/// Label of the background tab `jonggrang agent hide` parks agent panes in.
pub(super) const HIDDEN_TAB_LABEL: &str = "hidden";

/// Root of the jonggrang project containing `cwd`: the nearest ancestor
/// holding a `.jonggrang/` directory.
pub(super) fn project_root(cwd: &str) -> Option<String> {
    if cwd.is_empty() {
        return None;
    }
    std::path::Path::new(cwd)
        .ancestors()
        .find(|dir| dir.join(".jonggrang").is_dir())
        .map(|dir| dir.display().to_string())
}

/// jonggrang project of a pane, from its foreground cwd or its cwd.
pub(super) fn pane_project_root(pane: &crate::protocol::ClientShellPane) -> Option<String> {
    [pane.foreground_cwd.as_deref(), pane.cwd.as_deref()]
        .into_iter()
        .flatten()
        .find_map(project_root)
}

/// jonggrang context of a pane for its context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JonggrangPane {
    pub(super) root: String,
    /// Agent name when the pane runs an agent.
    pub(super) agent: Option<String>,
    /// The pane sits in the `hidden` tab.
    pub(super) hidden: bool,
    /// Hidden agents of the same project, in panel order.
    pub(super) hidden_agents: Vec<String>,
}

fn in_hidden_tab(snapshot: &ClientShellSnapshot, tab_id: &str) -> bool {
    snapshot
        .tabs
        .iter()
        .any(|tab| tab.tab_id == tab_id && tab.label == HIDDEN_TAB_LABEL)
}

/// A hidden agent the ledger knows about (`jonggrang agent list`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LedgerHidden {
    pub(super) name: String,
    pub(super) pane_id: Option<String>,
}

fn looks_like_agent_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('a'..='z'))
        && name.len() <= 32
        && chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_'))
}

fn name_from_title(title: &str) -> Option<String> {
    let name = title.split(" · ").next()?.trim();
    looks_like_agent_name(name).then(|| name.to_owned())
}

fn push_name(names: &mut Vec<String>, seen: &mut std::collections::HashSet<String>, name: String) {
    if looks_like_agent_name(&name) && seen.insert(name.clone()) {
        names.push(name);
    }
}

/// Project of a pane. A pane with no cwd (the board, often) inherits the
/// single project of its workspace, so the menu shows on every pane of the
/// project, not only ones candi gave a directory.
fn project_of_pane(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
) -> Option<String> {
    if let Some(root) = pane_project_root(pane) {
        return Some(root);
    }
    if pane.cwd.is_some() || pane.foreground_cwd.is_some() {
        return None;
    }
    let mut roots = snapshot
        .panes
        .iter()
        .filter(|other| other.workspace_id == pane.workspace_id)
        .filter_map(pane_project_root);
    let first = roots.next()?;
    roots.all(|root| root == first).then_some(first)
}

fn hidden_pane_belongs(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
    root: &str,
    ledger: &[LedgerHidden],
) -> bool {
    match pane_project_root(pane) {
        Some(pane_root) => pane_root == root,
        None => {
            if ledger
                .iter()
                .any(|row| row.pane_id.as_deref() == Some(pane.pane_id.as_str()))
            {
                return true;
            }
            // The parking tab may live in another workspace, and a pane candi
            // did not detect may have no cwd. Count it for `root` unless that
            // workspace clearly belongs to a different project.
            let foreign = snapshot.panes.iter().any(|other| {
                other.workspace_id == pane.workspace_id
                    && pane_project_root(other).is_some_and(|other_root| other_root != root)
            });
            !foreign
                && snapshot
                    .panes
                    .iter()
                    .any(|other| pane_project_root(other).as_deref() == Some(root))
        }
    }
}

fn hidden_pane_name(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
    ledger: &[LedgerHidden],
) -> Option<String> {
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane.pane_id);
    if let Some(name) = agent
        .and_then(|agent| agent.name.clone())
        .filter(|name| looks_like_agent_name(name))
    {
        return Some(name);
    }
    if let Some(name) = pane
        .label
        .as_deref()
        .filter(|name| looks_like_agent_name(name))
    {
        return Some(name.to_owned());
    }
    let titles = [
        pane.title.as_deref(),
        agent.and_then(|agent| agent.title.as_deref()),
        agent.and_then(|agent| agent.terminal_title.as_deref()),
        agent.and_then(|agent| agent.terminal_title_stripped.as_deref()),
    ];
    if let Some(name) = titles.into_iter().flatten().find_map(name_from_title) {
        return Some(name);
    }
    ledger
        .iter()
        .find(|row| row.pane_id.as_deref() == Some(pane.pane_id.as_str()))
        .map(|row| row.name.clone())
}

/// Names of agents parked in a `hidden` tab of this project (any workspace).
/// A pane candi did not detect, or whose agent name is empty, still counts:
/// its pane label, its title (`worker-2 · pi · …`) or the ledger supplies
/// the name. Ledger rows are included even when the snapshot has no pane.
/// `ledgers` holds the rows the server last reported per project root.
pub(super) fn hidden_agents(
    snapshot: &ClientShellSnapshot,
    root: &str,
    ledgers: &std::collections::HashMap<String, Vec<LedgerHidden>>,
) -> Vec<String> {
    hidden_agents_with(
        snapshot,
        root,
        ledgers.get(root).map(Vec::as_slice).unwrap_or_default(),
    )
}

pub(super) fn hidden_agents_with(
    snapshot: &ClientShellSnapshot,
    root: &str,
    ledger: &[LedgerHidden],
) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for pane in &snapshot.panes {
        if !in_hidden_tab(snapshot, &pane.tab_id) {
            continue;
        }
        if !hidden_pane_belongs(snapshot, pane, root, ledger) {
            continue;
        }
        if let Some(name) = hidden_pane_name(snapshot, pane, ledger) {
            push_name(&mut names, &mut seen, name);
        }
    }
    for row in ledger {
        push_name(&mut names, &mut seen, row.name.clone());
    }
    names
}

/// Hidden rows of `jonggrang --json agent list` output.
pub(super) fn parse_ledger_hidden(stdout: &str) -> Vec<LedgerHidden> {
    let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(stdout) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(|row| row["hidden"] == true)
        .filter_map(|row| {
            Some(LedgerHidden {
                name: row["name"].as_str()?.to_owned(),
                pane_id: row["pane_id"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// The ledger query `jonggrang.exec` runs for the hidden-agent list.
pub(super) fn ledger_args() -> Vec<String> {
    ["--json", "agent", "list"].map(str::to_owned).to_vec()
}

pub(super) fn pane_context(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    ledgers: &std::collections::HashMap<String, Vec<LedgerHidden>>,
) -> Option<JonggrangPane> {
    let pane = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id)?;
    let root = project_of_pane(snapshot, pane)?;
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)
        .and_then(|agent| agent.name.clone())
        .filter(|name| !name.is_empty());
    let hidden_agents = hidden_agents(snapshot, &root, ledgers);
    Some(JonggrangPane {
        hidden: in_hidden_tab(snapshot, &pane.tab_id),
        root,
        agent,
        hidden_agents,
    })
}

fn is_board_pane(pane: &crate::protocol::ClientShellPane) -> bool {
    pane.label.as_deref() == Some(BOARD_LABEL)
        || pane
            .title
            .as_deref()
            .is_some_and(|title| title == BOARD_LABEL || title.starts_with("board "))
}

/// What "show board" does from a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum BoardResolution {
    /// A board pane exists: focus it (its tab follows).
    Focus { pane_id: String },
    /// No board: split `target_pane_id` to the right and start one.
    Create {
        workspace_id: String,
        target_pane_id: String,
        root: String,
    },
    /// The pane is not inside a jonggrang project.
    NotProject,
}

/// Resolve "show board" from `pane_id` (the focused pane by default). A
/// board in the pane's workspace wins over one elsewhere.
pub(super) fn resolve_board(snapshot: &ClientShellSnapshot, pane_id: &str) -> BoardResolution {
    let Some(pane) = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id) else {
        return BoardResolution::NotProject;
    };
    let Some(root) = pane_project_root(pane) else {
        return BoardResolution::NotProject;
    };
    let board = snapshot
        .panes
        .iter()
        .filter(|candidate| is_board_pane(candidate))
        .min_by_key(|candidate| candidate.workspace_id != pane.workspace_id);
    match board {
        Some(board) => BoardResolution::Focus {
            pane_id: board.pane_id.clone(),
        },
        None => BoardResolution::Create {
            workspace_id: pane.workspace_id.clone(),
            target_pane_id: pane.pane_id.clone(),
            root,
        },
    }
}

const NOT_PROJECT: &str =
    "This pane is not inside a jonggrang project (no .jonggrang/ above its directory).";

/// The jonggrang executable (candi runs inside it).
pub(super) fn jonggrang_exe() -> String {
    std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "jonggrang".to_owned())
}

/// Branch prefix of jonggrang clones (`jonggrang clone <name>` makes
/// `clone/<name>`).
const CLONE_BRANCH_PREFIX: &str = "clone/";

/// Clone name of a space on `branch` when it is a linked checkout.
pub(super) fn clone_name(branch: Option<&str>, linked: bool) -> Option<String> {
    let name = branch?.strip_prefix(CLONE_BRANCH_PREFIX)?;
    (linked && !name.is_empty()).then(|| name.to_owned())
}

/// The clone a "Close clone…" confirmation closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloneTarget {
    /// Directory the command runs in (the clone's space directory).
    pub(super) root: String,
    pub(super) name: String,
}

/// What the client does with a `jonggrang.exec` job's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JonggrangPurpose {
    /// Show "Working…", then the outcome, as notices titled `title`.
    Report { title: String },
    /// Show only a failure.
    Quiet { title: String },
    /// Refresh the hidden-agent ledger of `root`; failures stay silent.
    Ledger { root: String },
}

/// A pending `jonggrang.exec` request or poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JonggrangRequest {
    Start { purpose: JonggrangPurpose },
    Poll { job: String },
}

/// A jonggrang command running on the server, polled until it ends.
#[derive(Debug, Clone)]
pub(crate) struct JonggrangJob {
    pub(super) job: String,
    pub(super) purpose: JonggrangPurpose,
    /// Server the job runs on: it is polled only while that endpoint is active.
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) next_poll: std::time::Instant,
    pub(super) polling: bool,
}

/// Delay between polls of a running job.
pub(super) const JONGGRANG_POLL_INTERVAL: std::time::Duration =
    std::time::Duration::from_millis(300);

/// `clone [name]`; the server adds `--root <root>` (so a `JG_ROOT` it
/// inherited cannot point the command at another project).
pub(super) fn clone_args(name: &str) -> Vec<String> {
    let mut args = vec!["clone".to_owned()];
    if !name.is_empty() {
        args.push(name.to_owned());
    }
    args
}

/// `clone close <name> --no-push --yes`: there is no terminal to answer its
/// questions, and candi already asked.
pub(super) fn close_clone_args(target: &CloneTarget) -> Vec<String> {
    ["clone", "close", &target.name, "--no-push", "--yes"]
        .map(str::to_owned)
        .to_vec()
}

/// Last non-empty lines of `text`, at most `max`.
fn tail_lines(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(max)..].join("\n")
}

/// Notice text for a finished jonggrang command.
pub(super) fn job_summary(success: bool, stdout: &str, stderr: &str) -> Result<String, String> {
    if success {
        let out = tail_lines(stdout, 2);
        Ok(if out.is_empty() {
            match tail_lines(stderr, 2) {
                err if err.is_empty() => "Done.".to_owned(),
                err => err,
            }
        } else {
            out
        })
    } else {
        let err = tail_lines(stderr, 6)
            .lines()
            .map(|line| line.strip_prefix("Error: ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n");
        Err(if err.is_empty() {
            tail_lines(stdout, 6)
        } else {
            err
        })
    }
}

/// Notice body for an error a server returned for `jonggrang.exec`.
fn exec_error_text(error: &ClientShellEndpointError) -> String {
    match error.code.as_deref() {
        Some("unsupported_method" | "unknown_method") => "This server's jonggrang is too old to run jonggrang commands. Update jonggrang on the server and restart it.".to_owned(),
        _ => error.message.clone(),
    }
}

/// Notice body for a finished job.
fn outcome_summary(outcome: &crate::api::schema::JonggrangExecOutcome) -> Result<String, String> {
    job_summary(outcome.success, &outcome.stdout, &outcome.stderr).map_err(|err| {
        if !err.is_empty() {
            err
        } else if let Some(code) = outcome.exit_code {
            format!("jonggrang exited with code {code}")
        } else {
            "jonggrang did not exit normally".to_owned()
        }
    })
}

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value.chars().all(|ch| {
            ch.is_ascii_alphanumeric()
                || matches!(ch, '_' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
        })
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Shell line typed into the new board pane.
pub(super) fn board_command() -> String {
    format!("{} board", shell_quote(&jonggrang_exe()))
}

impl ClientShellState {
    /// "Show board" from `pane_id`, or the focused pane.
    pub(super) fn show_board(&mut self, pane_id: Option<String>, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = pane_id.or_else(|| snapshot.focused_pane_id.clone()) else {
            return;
        };
        match resolve_board(snapshot, &pane_id) {
            BoardResolution::Focus { pane_id } => self.push_endpoint_method(
                crate::api::schema::Method::PaneFocus(crate::api::schema::PaneTarget { pane_id }),
                outcome,
            ),
            BoardResolution::Create {
                workspace_id,
                target_pane_id,
                root,
            } => {
                self.push_endpoint_method_with_kind(
                    crate::api::schema::Method::PaneSplit(crate::api::schema::PaneSplitParams {
                        workspace_id: Some(workspace_id),
                        target_pane_id: Some(target_pane_id),
                        direction: crate::api::schema::SplitDirection::Right,
                        ratio: Some(BOARD_SPLIT_RATIO),
                        cwd: Some(root),
                        focus: true,
                        right_click: Default::default(),
                        env: Default::default(),
                    }),
                    PendingEndpointKind::BoardSplit,
                    outcome,
                );
            }
            BoardResolution::NotProject => {
                self.push_endpoint_notice(
                    ClientEndpointNoticeKind::Rejected,
                    "jonggrang_board",
                    "No jonggrang project",
                    NOT_PROJECT,
                );
            }
        }
        outcome.repaint = true;
    }

    /// The board pane was split off: label it and start `jonggrang board`.
    pub(super) fn complete_board_split(
        &mut self,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> (bool, Vec<ClientShellAction>) {
        let Ok(crate::api::schema::ResponseResult::PaneInfo { pane }) = result else {
            return (true, Vec::new());
        };
        let mut outcome = ClientShellInput::default();
        self.push_endpoint_method(
            crate::api::schema::Method::PaneRename(crate::api::schema::PaneRenameParams {
                pane_id: pane.pane_id.clone(),
                label: Some(BOARD_LABEL.to_owned()),
            }),
            &mut outcome,
        );
        self.push_endpoint_method(
            crate::api::schema::Method::PaneSendInput(crate::api::schema::PaneSendInputParams {
                pane_id: pane.pane_id,
                text: board_command(),
                keys: vec!["Enter".to_owned()],
            }),
            &mut outcome,
        );
        (true, outcome.actions)
    }

    /// Top-left of the pane's on-screen area: where the keyboard pane menu opens.
    pub(super) fn pane_menu_origin(&self, pane_id: &str) -> (u16, u16) {
        self.hits
            .panes
            .iter()
            .find(|hit| hit.pane_id == pane_id)
            .map(|hit| {
                (
                    hit.inner_rect.x.saturating_add(1),
                    hit.inner_rect.y.saturating_add(1),
                )
            })
            .unwrap_or((1, 1))
    }

    /// The right-click pane menu for the focused pane, opened by a key.
    pub(super) fn open_focused_pane_menu(&mut self, outcome: &mut ClientShellInput) {
        let Some(pane_id) = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.focused_pane_id.clone())
        else {
            return;
        };
        let (x, y) = self.pane_menu_origin(&pane_id);
        self.open_pane_context_menu(pane_id, x, y);
        outcome.repaint = true;
    }

    pub(super) fn open_hidden_agents_menu(
        &mut self,
        root: String,
        agents: Vec<String>,
        x: u16,
        y: u16,
    ) {
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::HiddenAgents { root, agents },
            x,
            y,
            highlighted: 0,
        }));
    }

    fn jonggrang_notice(&mut self, body: &str) {
        self.push_endpoint_notice(
            ClientEndpointNoticeKind::Rejected,
            "jonggrang_agent",
            "jonggrang",
            body,
        );
    }

    /// Hide the focused agent pane (`jonggrang agent hide <agent>`).
    pub(super) fn hide_focused_agent(&mut self, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = snapshot.focused_pane_id.clone() else {
            return;
        };
        match pane_context(snapshot, &pane_id, &self.jonggrang_ledgers) {
            Some(JonggrangPane {
                root,
                agent: Some(name),
                hidden: false,
                ..
            }) => self.run_jonggrang(root, vec!["agent".into(), "hide".into(), name], outcome),
            Some(JonggrangPane { hidden: true, .. }) => {
                self.jonggrang_notice("This agent pane is already hidden.")
            }
            Some(_) => self.jonggrang_notice("The focused pane is not a jonggrang agent."),
            None => self.jonggrang_notice(NOT_PROJECT),
        }
        outcome.repaint = true;
    }

    /// Picker of hidden agents to show again (`jonggrang agent show`).
    pub(super) fn pick_hidden_agent(&mut self, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = snapshot.focused_pane_id.clone() else {
            return;
        };
        match pane_context(snapshot, &pane_id, &self.jonggrang_ledgers) {
            Some(context) if !context.hidden_agents.is_empty() => {
                self.refresh_jonggrang_ledger(&context.root);
                let (x, y) = self.pane_menu_origin(&pane_id);
                self.open_hidden_agents_menu(context.root, context.hidden_agents, x, y);
            }
            Some(context) => {
                // The server's ledger may know agents the snapshot does not show.
                self.refresh_jonggrang_ledger(&context.root);
                self.jonggrang_notice("No hidden agents.")
            }
            None => self.jonggrang_notice(NOT_PROJECT),
        }
        outcome.repaint = true;
    }

    /// Run `jonggrang <args>` in `root` on the server and report how it ended.
    pub(super) fn run_jonggrang_job(
        &mut self,
        root: String,
        args: Vec<String>,
        title: String,
        outcome: &mut ClientShellInput,
    ) {
        self.start_jonggrang(root, args, JonggrangPurpose::Report { title }, outcome);
    }

    /// Send `jonggrang.exec`; `tick_jonggrang` polls the job it starts.
    pub(super) fn start_jonggrang(
        &mut self,
        root: String,
        args: Vec<String>,
        purpose: JonggrangPurpose,
        outcome: &mut ClientShellInput,
    ) {
        let method =
            crate::api::schema::Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
                root,
                args,
            });
        if matches!(purpose, JonggrangPurpose::Ledger { .. })
            && (!self.endpoint_is_online(&self.active_endpoint_id)
                || !self.supports_endpoint_method(&method))
        {
            // A background refresh never raises an "unavailable" notice.
            return;
        }
        let report = match &purpose {
            JonggrangPurpose::Report { title } => Some(title.clone()),
            _ => None,
        };
        let sent = self.push_endpoint_method_with_kind(
            method,
            PendingEndpointKind::Jonggrang(JonggrangRequest::Start { purpose }),
            outcome,
        );
        if let (true, Some(title)) = (sent, report) {
            self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, &title, "Working…", 60);
        }
        outcome.repaint = true;
    }

    /// Timer tick: query queued ledgers and poll running jobs that are due.
    pub(crate) fn tick_jonggrang(
        &mut self,
        now: std::time::Instant,
        outcome: &mut ClientShellInput,
    ) {
        for root in std::mem::take(&mut self.jonggrang_ledger_refresh) {
            self.start_jonggrang(
                root.clone(),
                ledger_args(),
                JonggrangPurpose::Ledger { root },
                outcome,
            );
        }
        let due: Vec<String> = self
            .jonggrang_jobs
            .iter()
            .filter(|job| {
                !job.polling && now >= job.next_poll && self.endpoint_is_active(&job.endpoint_id)
            })
            .map(|job| job.job.clone())
            .collect();
        for job in due {
            let sent = self.push_endpoint_method_with_kind(
                crate::api::schema::Method::JonggrangExecResult(
                    crate::api::schema::JonggrangExecResultParams { job: job.clone() },
                ),
                PendingEndpointKind::Jonggrang(JonggrangRequest::Poll { job: job.clone() }),
                outcome,
            );
            if let Some(entry) = self
                .jonggrang_jobs
                .iter_mut()
                .find(|entry| entry.job == job)
            {
                if sent {
                    entry.polling = true;
                } else {
                    entry.next_poll = now + JONGGRANG_POLL_INTERVAL;
                }
            }
        }
    }

    /// Queue a ledger query for `root` (sent on the next tick).
    pub(super) fn refresh_jonggrang_ledger(&mut self, root: &str) {
        if !self
            .jonggrang_ledger_refresh
            .iter()
            .any(|queued| queued == root)
        {
            self.jonggrang_ledger_refresh.push(root.to_owned());
        }
    }

    /// A `jonggrang.exec` or `jonggrang.exec.result` response arrived.
    pub(super) fn complete_jonggrang_request(
        &mut self,
        request: JonggrangRequest,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> (bool, Vec<ClientShellAction>) {
        use crate::api::schema::ResponseResult;
        match request {
            JonggrangRequest::Start { purpose } => match result {
                Ok(ResponseResult::JonggrangExecStarted { job }) => {
                    self.jonggrang_jobs.push(JonggrangJob {
                        job,
                        purpose,
                        endpoint_id: self.active_endpoint_id.clone(),
                        next_poll: std::time::Instant::now() + JONGGRANG_POLL_INTERVAL,
                        polling: false,
                    });
                    (false, Vec::new())
                }
                Ok(_) => self.finish_jonggrang(
                    &purpose,
                    Err("the server returned an unexpected result".to_owned()),
                ),
                Err(error) => self.finish_jonggrang(&purpose, Err(exec_error_text(&error))),
            },
            JonggrangRequest::Poll { job } => {
                let Some(index) = self
                    .jonggrang_jobs
                    .iter()
                    .position(|entry| entry.job == job)
                else {
                    return (false, Vec::new());
                };
                match result {
                    Ok(ResponseResult::JonggrangExecResult { outcome: None, .. }) => {
                        let entry = &mut self.jonggrang_jobs[index];
                        entry.polling = false;
                        entry.next_poll = std::time::Instant::now() + JONGGRANG_POLL_INTERVAL;
                        (false, Vec::new())
                    }
                    Ok(ResponseResult::JonggrangExecResult {
                        outcome: Some(outcome),
                        ..
                    }) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        if let JonggrangPurpose::Ledger { root } = &entry.purpose {
                            let rows = if outcome.success {
                                parse_ledger_hidden(&outcome.stdout)
                            } else {
                                Vec::new()
                            };
                            return (self.store_jonggrang_ledger(root, rows), Vec::new());
                        }
                        self.finish_jonggrang(&entry.purpose, outcome_summary(&outcome))
                    }
                    Ok(_) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        self.finish_jonggrang(
                            &entry.purpose,
                            Err("the server returned an unexpected result".to_owned()),
                        )
                    }
                    Err(error) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        self.finish_jonggrang(&entry.purpose, Err(exec_error_text(&error)))
                    }
                }
            }
        }
    }

    /// Report how a job ended. Returns whether to repaint.
    fn finish_jonggrang(
        &mut self,
        purpose: &JonggrangPurpose,
        result: Result<String, String>,
    ) -> (bool, Vec<ClientShellAction>) {
        let repaint = match (purpose, result) {
            (JonggrangPurpose::Ledger { .. }, _) | (JonggrangPurpose::Quiet { .. }, Ok(_)) => false,
            (JonggrangPurpose::Report { title }, Ok(body)) => {
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, title, &body, 6);
                true
            }
            (JonggrangPurpose::Report { title } | JonggrangPurpose::Quiet { title }, Err(body)) => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Rejected,
                    &format!("{title} failed"),
                    &body,
                    12,
                );
                true
            }
        };
        (repaint, Vec::new())
    }

    /// Keep the server's ledger rows for `root` and update an open pane menu
    /// of that project. Returns whether to repaint.
    fn store_jonggrang_ledger(&mut self, root: &str, rows: Vec<LedgerHidden>) -> bool {
        self.jonggrang_ledgers.insert(root.to_owned(), rows);
        let Some(snapshot) = self.snapshot.as_deref() else {
            return false;
        };
        let Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target:
                ClientContextMenuTarget::Pane {
                    jonggrang: Some(context),
                    ..
                },
            ..
        })) = self.overlay.as_mut()
        else {
            return false;
        };
        if context.root != root {
            return false;
        }
        let hidden_agents = hidden_agents(snapshot, root, &self.jonggrang_ledgers);
        let changed = context.hidden_agents != hidden_agents;
        context.hidden_agents = hidden_agents;
        changed
    }

    fn jonggrang_notice_with(
        &mut self,
        kind: ClientEndpointNoticeKind,
        title: &str,
        body: &str,
        seconds: u64,
    ) {
        self.visible_endpoint_notice = Some(ClientVisibleEndpointNotice {
            key: ClientEndpointNoticeKey {
                boot_id: "jonggrang".into(),
                kind,
                code: "jonggrang_job".into(),
            },
            title: title.to_owned(),
            body: body.to_owned(),
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(seconds),
        });
    }

    /// Space menu "New clone…": ask for the clone's name.
    pub(super) fn prompt_new_clone(&mut self, root: String) {
        self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "new clone (empty: generated name)",
            input: TextEditor::new("", false),
            target: ClientRenameTarget::NewClone { root },
        }));
    }

    /// `jonggrang clone [name]` for the repository at `root`.
    pub(super) fn create_clone(
        &mut self,
        root: String,
        name: &str,
        outcome: &mut ClientShellInput,
    ) {
        let args = clone_args(name);
        let title = if name.is_empty() {
            "New clone".to_owned()
        } else {
            format!("New clone {name}")
        };
        self.run_jonggrang_job(root, args, title, outcome);
    }

    /// Space menu "Close clone…": confirm first.
    pub(super) fn confirm_close_clone(&mut self, target: CloneTarget) {
        self.overlay = Some(ClientShellOverlay::ConfirmClose(ClientConfirmCloseOverlay {
            workspace_id: String::new(),
            close_group: false,
            tab_target: None,
            title: format!("Close clone {}?", target.name),
            detail: format!(
                "Stops its team and deletes its folder (uncommitted changes are lost); branch clone/{} stays.",
                target.name
            ),
            stop_agent: None,
            close_clone: Some(target),
        }));
    }

    /// `jonggrang clone close <name> --no-push --yes`: the user confirmed.
    pub(super) fn close_clone(&mut self, target: CloneTarget, outcome: &mut ClientShellInput) {
        let args = close_clone_args(&target);
        let title = format!("Close clone {}", target.name);
        self.run_jonggrang_job(target.root, args, title, outcome);
    }

    /// Run `jonggrang <args>` in `root` on the server; only a failure is shown.
    pub(super) fn run_jonggrang(
        &mut self,
        root: String,
        args: Vec<String>,
        outcome: &mut ClientShellInput,
    ) {
        let title = format!("jonggrang {}", args.join(" "));
        self.start_jonggrang(root, args, JonggrangPurpose::Quiet { title }, outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_root_finds_the_nearest_jonggrang_dir() {
        let dir = std::env::temp_dir().join(format!("candi-jg-root-{}", std::process::id()));
        let nested = dir.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(project_root(nested.to_str().unwrap()), None);
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        assert_eq!(
            project_root(nested.to_str().unwrap()),
            Some(dir.display().to_string())
        );
        assert_eq!(project_root(""), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn board_command_quotes_the_exe() {
        assert_eq!(shell_quote("/usr/bin/jonggrang"), "/usr/bin/jonggrang");
        assert_eq!(shell_quote("/a b/jg"), "'/a b/jg'");
        assert!(board_command().ends_with(" board"));
    }

    fn empty_snapshot() -> ClientShellSnapshot {
        ClientShellSnapshot {
            boot_id: "boot".into(),
            revision: 1,
            config_diagnostic: None,
            server_keybindings_toml: None,
            integration_updates_available: false,
            worktree_directory: String::new(),
            focused_workspace_id: None,
            focused_tab_id: None,
            focused_pane_id: None,
            tab_bar_right: Vec::new(),
            tab_bar_right_separator: " ".into(),
            agent_view_label: None,
            agent_order: Vec::new(),
            workspaces: Vec::new(),
            tabs: Vec::new(),
            panes: Vec::new(),
            agents: Vec::new(),
            commands: Vec::new(),
        }
    }

    fn pane(id: &str, ws: &str, tab: &str, cwd: Option<&str>) -> crate::protocol::ClientShellPane {
        crate::protocol::ClientShellPane {
            pane_id: id.into(),
            workspace_id: ws.into(),
            tab_id: tab.into(),
            label: None,
            title: None,
            cwd: cwd.map(str::to_owned),
            foreground_cwd: cwd.map(str::to_owned),
            focused: false,
            right_click_passthrough: false,
        }
    }

    fn hidden_tab(id: &str, ws: &str) -> crate::protocol::ClientShellTab {
        crate::protocol::ClientShellTab {
            tab_id: id.into(),
            workspace_id: ws.into(),
            number: 2,
            label: "hidden".into(),
            custom_label: true,
            zoomed: false,
            focused: false,
            agent_status: crate::api::schema::AgentStatus::Idle,
        }
    }

    #[test]
    fn hidden_agents_use_labels_titles_and_the_ledger_across_workspaces() {
        let dir = std::env::temp_dir().join(format!("candi-jg-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".jonggrang")).unwrap();
        let root = dir.display().to_string();
        let mut snap = empty_snapshot();
        snap.tabs.push(hidden_tab("tab_h", "ws_other"));
        let mut labelled = pane("p_label", "ws_other", "tab_h", None);
        labelled.label = Some("worker-2".into());
        let mut titled = pane("p_title", "ws_other", "tab_h", Some(&root));
        titled.title = Some("worker-3 · pi · t1".into());
        let mut unnamed = pane("p_ledger", "ws_other", "tab_h", None);
        unnamed.label = Some("not an agent".into());
        let mut home = pane("p_board", "ws_1", "tab_1", None);
        home.title = Some("board".into());
        home.label = Some("board".into());
        let shell = pane("p_shell", "ws_1", "tab_1", Some(&root));
        snap.panes = vec![labelled, titled, unnamed, home, shell];
        snap.tabs.push(crate::protocol::ClientShellTab {
            tab_id: "tab_1".into(),
            workspace_id: "ws_1".into(),
            number: 1,
            label: "team".into(),
            custom_label: true,
            zoomed: false,
            focused: true,
            agent_status: crate::api::schema::AgentStatus::Idle,
        });

        let ledger = vec![
            LedgerHidden {
                name: "worker-4".into(),
                pane_id: Some("p_ledger".into()),
            },
            LedgerHidden {
                name: "worker-5".into(),
                pane_id: Some("p_missing".into()),
            },
        ];
        assert_eq!(
            hidden_agents_with(&snap, &root, &ledger),
            vec!["worker-2", "worker-3", "worker-4", "worker-5"]
        );

        // The board pane has no cwd: it still belongs to the project, so the
        // menu (which lists `hidden_agents`) appears on it.
        let ledgers = std::collections::HashMap::from([(root.clone(), ledger.clone())]);
        let context = pane_context(&snap, "p_board", &ledgers).expect("board context");
        assert_eq!(context.root, root);
        assert!(
            !context.hidden_agents.is_empty(),
            "{:?}",
            context.hidden_agents
        );
        let shell_context = pane_context(&snap, "p_shell", &ledgers).unwrap();
        assert_eq!(shell_context.hidden_agents, context.hidden_agents);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
