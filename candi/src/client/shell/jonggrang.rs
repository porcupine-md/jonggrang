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
pub(super) fn hidden_agents(snapshot: &ClientShellSnapshot, root: &str) -> Vec<String> {
    hidden_agents_with(snapshot, root, &read_ledger_hidden(root))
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

/// `jonggrang --json agent list`, hidden rows only. The client binary is
/// jonggrang; tests (a different executable) skip the spawn.
fn read_ledger_hidden(root: &str) -> Vec<LedgerHidden> {
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let Some(file_name) = exe.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !file_name.starts_with("jonggrang") {
        return Vec::new();
    }
    let Ok(out) = std::process::Command::new(&exe)
        .args(["--root", root, "--json", "agent", "list"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(rows) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout) else {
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

pub(super) fn pane_context(snapshot: &ClientShellSnapshot, pane_id: &str) -> Option<JonggrangPane> {
    let pane = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id)?;
    let root = project_of_pane(snapshot, pane)?;
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)
        .and_then(|agent| agent.name.clone())
        .filter(|name| !name.is_empty());
    let hidden_agents = hidden_agents(snapshot, &root);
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

/// A jonggrang command running on its own thread: `Ok(summary)` or
/// `Err(error text)`.
pub(crate) struct JonggrangJob {
    pub(super) title: String,
    pub(super) result: std::sync::mpsc::Receiver<Result<String, String>>,
}

impl std::fmt::Debug for JonggrangJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JonggrangJob")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

/// `jonggrang --root <root> clone [name]`. `--root` keeps a `JG_ROOT`
/// inherited by the client from pointing the command at another project.
pub(super) fn clone_args(root: &str, name: &str) -> Vec<String> {
    let mut args = vec!["--root".into(), root.to_owned(), "clone".into()];
    if !name.is_empty() {
        args.push(name.to_owned());
    }
    args
}

/// `jonggrang --root <root> clone close <name> --no-push --yes`: there is no
/// terminal to answer its questions, and candi already asked.
pub(super) fn close_clone_args(target: &CloneTarget) -> Vec<String> {
    [
        "--root",
        &target.root,
        "clone",
        "close",
        &target.name,
        "--no-push",
        "--yes",
    ]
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

/// Run `jonggrang <args>` in `cwd` and wait for it (on a job thread).
fn run_captured(cwd: &str, args: &[String]) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|err| format!("jonggrang binary: {err}"))?;
    let output = std::process::Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| format!("run jonggrang: {err}"))?;
    job_summary(
        output.status.success(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
    .map_err(|err| {
        if err.is_empty() {
            format!("jonggrang exited with {}", output.status)
        } else {
            err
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
        match pane_context(snapshot, &pane_id) {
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
        match pane_context(snapshot, &pane_id) {
            Some(context) if !context.hidden_agents.is_empty() => {
                let (x, y) = self.pane_menu_origin(&pane_id);
                self.open_hidden_agents_menu(context.root, context.hidden_agents, x, y);
            }
            Some(_) => self.jonggrang_notice("No hidden agents."),
            None => self.jonggrang_notice(NOT_PROJECT),
        }
        outcome.repaint = true;
    }

    /// Run `jonggrang <args>` in `cwd` and report how it ended as a notice.
    pub(super) fn run_jonggrang_job(
        &mut self,
        cwd: String,
        args: Vec<String>,
        title: String,
        outcome: &mut ClientShellInput,
    ) {
        outcome
            .actions
            .push(ClientShellAction::RunJonggrangJob { cwd, args, title });
        outcome.repaint = true;
    }

    /// Start a `RunJonggrangJob`: the command runs on its own thread; the
    /// timer tick (`tick_jonggrang_jobs`) turns its result into a notice.
    pub(crate) fn start_jonggrang_job(&mut self, cwd: String, args: Vec<String>, title: String) {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("jonggrang-job".into())
            .spawn(move || {
                let _ = tx.send(run_captured(&cwd, &args));
            });
        match spawned {
            Ok(_) => {
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, &title, "Working…", 60);
                self.jonggrang_jobs.push(JonggrangJob { title, result: rx });
            }
            Err(err) => self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &title,
                &format!("could not start jonggrang: {err}"),
                10,
            ),
        }
    }

    /// Report the jobs that ended. Returns whether a notice changed.
    pub(super) fn tick_jonggrang_jobs(&mut self) -> bool {
        if self.jonggrang_jobs.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut running = Vec::new();
        for job in std::mem::take(&mut self.jonggrang_jobs) {
            match job.result.try_recv() {
                Ok(Ok(body)) => {
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Info,
                        &job.title,
                        &body,
                        6,
                    );
                    changed = true;
                }
                Ok(Err(body)) => {
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Rejected,
                        &format!("{} failed", job.title),
                        &body,
                        12,
                    );
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => running.push(job),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.jonggrang_notice_with(
                        ClientEndpointNoticeKind::Rejected,
                        &format!("{} failed", job.title),
                        "the command ended without a result",
                        12,
                    );
                    changed = true;
                }
            }
        }
        self.jonggrang_jobs = running;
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
        let args = clone_args(&root, name);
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

    /// Run `jonggrang <args>` in `root`, detached.
    pub(super) fn run_jonggrang(
        &mut self,
        root: String,
        args: Vec<String>,
        outcome: &mut ClientShellInput,
    ) {
        outcome
            .actions
            .push(ClientShellAction::RunJonggrang { cwd: root, args });
        outcome.repaint = true;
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
        let context = pane_context(&snap, "p_board").expect("board context");
        assert_eq!(context.root, root);
        assert!(
            !context.hidden_agents.is_empty(),
            "{:?}",
            context.hidden_agents
        );
        let shell_context = pane_context(&snap, "p_shell").unwrap();
        assert_eq!(shell_context.hidden_agents, context.hidden_agents);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
