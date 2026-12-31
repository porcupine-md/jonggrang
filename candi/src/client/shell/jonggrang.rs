//! jonggrang integration: the "show board" action and the agent items of the
//! pane context menu. Everything about a project is answered by the session's
//! server (`jonggrang.root`, `jonggrang.exec`): under `jonggrang attach
//! --remote` the client's own filesystem and binary are the wrong machine.

use super::*;

/// Pane label (and jonggrang metadata title) of the board pane.
pub(super) const BOARD_LABEL: &str = "board";
/// Share kept by the agents when the board is split off to the right
/// (jg_runtime::layout::AGENTS_RATIO).
pub(super) const BOARD_SPLIT_RATIO: f32 = 0.64;
/// Label of the background tab `jonggrang agent hide` parks agent panes in.
pub(super) const HIDDEN_TAB_LABEL: &str = "hidden";

/// Project root of each directory, as the server answered `jonggrang.root`
/// (`None`: not in a project). A directory missing here is not known yet.
pub(super) type Roots = std::collections::HashMap<String, Option<String>>;

/// What one server said about jonggrang (`jonggrang.root`).
#[derive(Debug, Clone, Default)]
pub(crate) struct JonggrangServer {
    pub(super) roots: Roots,
    /// Directories asked about and not answered yet.
    pub(super) pending: std::collections::HashSet<String>,
    /// The server's jonggrang binary, and whether `jonggrang` on its PATH is it.
    pub(super) exe: Option<String>,
    pub(super) exe_on_path: bool,
    /// The server has no `jonggrang.root`: stop asking.
    pub(super) unsupported: bool,
    /// Snapshot (boot, revision) whose pane directories were last checked.
    pub(super) scanned: Option<(String, u64)>,
}

/// jonggrang project of a pane, from its foreground cwd or its cwd.
pub(super) fn pane_project_root(
    pane: &crate::protocol::ClientShellPane,
    roots: &Roots,
) -> Option<String> {
    [pane.foreground_cwd.as_deref(), pane.cwd.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|cwd| roots.get(cwd).cloned().flatten())
}

/// The directories of a pane the server is asked about.
pub(super) fn pane_dirs(pane: &crate::protocol::ClientShellPane) -> impl Iterator<Item = &str> {
    [pane.foreground_cwd.as_deref(), pane.cwd.as_deref()]
        .into_iter()
        .flatten()
        .filter(|cwd| !cwd.is_empty())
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
    /// The board of the pane's space: `Some(true)` hidden (`jonggrang
    /// board hide`), `Some(false)` shown, `None` no board pane there.
    pub(super) board_hidden: Option<bool>,
    /// "Restart pane": what jonggrang started runs (or ran) here.
    /// `None` on a plain shell.
    pub(super) restart: Option<PaneRestart>,
}

/// A pane "Restart pane" can put back (`jonggrang agent restart --pane`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PaneRestart {
    /// A claude agent: "Restart pane (resume chat)" (`--resume`) too.
    pub(super) resume: bool,
}

/// Titles (and labels) of the viewer panes jonggrang opens (`jonggrang
/// files`, `git`, `changes`, `issues`), whose command it records.
const VIEWER_TITLES: [&str; 4] = ["files", "git", "changes", "issues"];

/// A viewer pane: its label or title is a viewer name, or (teams started
/// before jonggrang recorded viewer launches: candi reports no title for
/// them) it is the first pane, in layout order, of a tab with a viewer
/// name; a shell split off it later is not. The same rule as `jonggrang
/// agent restart --pane` (`revive::viewer_fallback`).
fn is_viewer_pane(snapshot: &ClientShellSnapshot, pane: &crate::protocol::ClientShellPane) -> bool {
    let tab_name = snapshot
        .panes
        .iter()
        .find(|first| first.tab_id == pane.tab_id)
        .filter(|first| first.pane_id == pane.pane_id)
        .and_then(|_| snapshot.tabs.iter().find(|tab| tab.tab_id == pane.tab_id))
        .map(|tab| tab.label.as_str());
    [pane.label.as_deref(), pane.title.as_deref(), tab_name]
        .into_iter()
        .flatten()
        .any(|title| VIEWER_TITLES.contains(&title.trim()))
}

/// What "Restart pane" would restart in `pane`: an agent the ledger places
/// there (the lead too, also after its harness quit to a shell, when candi
/// no longer reports an agent), an agent candi names there, the board, or a
/// viewer. `None`: a plain shell.
pub(super) fn pane_restart(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
    ledger: &[LedgerAgent],
) -> Option<PaneRestart> {
    if let Some(row) = ledger
        .iter()
        .find(|row| !row.gone && row.pane_id.as_deref() == Some(pane.pane_id.as_str()))
    {
        return Some(PaneRestart {
            resume: row.kind.as_deref() == Some("claude"),
        });
    }
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane.pane_id)
        .filter(|agent| agent.name.as_deref().is_some_and(|name| !name.is_empty()));
    if let Some(agent) = agent {
        return Some(PaneRestart {
            resume: agent.agent.as_deref() == Some("claude"),
        });
    }
    (is_board_pane(pane) || is_viewer_pane(snapshot, pane)).then_some(PaneRestart { resume: false })
}

fn in_hidden_tab(snapshot: &ClientShellSnapshot, tab_id: &str) -> bool {
    snapshot
        .tabs
        .iter()
        .any(|tab| tab.tab_id == tab_id && tab.label == HIDDEN_TAB_LABEL)
}

/// An agent the ledger knows about (`jonggrang --json agent list`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct LedgerAgent {
    pub(super) name: String,
    pub(super) pane_id: Option<String>,
    /// Parked in the `hidden` tab.
    pub(super) hidden: bool,
    /// Its harness (`claude`, `pi`, …).
    pub(super) kind: Option<String>,
    /// Stopped or its pane died: its pane id may be stale.
    pub(super) gone: bool,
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
    roots: &Roots,
) -> Option<String> {
    if let Some(root) = pane_project_root(pane, roots) {
        return Some(root);
    }
    if pane.cwd.is_some() || pane.foreground_cwd.is_some() {
        return None;
    }
    let mut roots = snapshot
        .panes
        .iter()
        .filter(|other| other.workspace_id == pane.workspace_id)
        .filter_map(|other| pane_project_root(other, roots));
    let first = roots.next()?;
    roots.all(|root| root == first).then_some(first)
}

fn hidden_pane_belongs(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
    root: &str,
    ledger: &[LedgerAgent],
    roots: &Roots,
) -> bool {
    match pane_project_root(pane, roots) {
        Some(pane_root) => pane_root == root,
        None => {
            if ledger
                .iter()
                .any(|row| row.hidden && row.pane_id.as_deref() == Some(pane.pane_id.as_str()))
            {
                return true;
            }
            // The parking tab may live in another workspace, and a pane candi
            // did not detect may have no cwd. Count it for `root` unless that
            // workspace clearly belongs to a different project.
            let foreign = snapshot.panes.iter().any(|other| {
                other.workspace_id == pane.workspace_id
                    && pane_project_root(other, roots).is_some_and(|other_root| other_root != root)
            });
            !foreign
                && snapshot
                    .panes
                    .iter()
                    .any(|other| pane_project_root(other, roots).as_deref() == Some(root))
        }
    }
}

fn hidden_pane_name(
    snapshot: &ClientShellSnapshot,
    pane: &crate::protocol::ClientShellPane,
    ledger: &[LedgerAgent],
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
        .find(|row| row.hidden && row.pane_id.as_deref() == Some(pane.pane_id.as_str()))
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
    ledgers: &std::collections::HashMap<String, Vec<LedgerAgent>>,
    roots: &Roots,
) -> Vec<String> {
    hidden_agents_with(
        snapshot,
        root,
        ledgers.get(root).map(Vec::as_slice).unwrap_or_default(),
        roots,
    )
}

pub(super) fn hidden_agents_with(
    snapshot: &ClientShellSnapshot,
    root: &str,
    ledger: &[LedgerAgent],
    roots: &Roots,
) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for pane in &snapshot.panes {
        if !in_hidden_tab(snapshot, &pane.tab_id) {
            continue;
        }
        if !hidden_pane_belongs(snapshot, pane, root, ledger, roots) {
            continue;
        }
        if let Some(name) = hidden_pane_name(snapshot, pane, ledger) {
            push_name(&mut names, &mut seen, name);
        }
    }
    for row in ledger.iter().filter(|row| row.hidden) {
        push_name(&mut names, &mut seen, row.name.clone());
    }
    names
}

/// The rows of `jonggrang --json agent list` output.
pub(super) fn parse_ledger_agents(stdout: &str) -> Vec<LedgerAgent> {
    let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(stdout) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter_map(|row| {
            Some(LedgerAgent {
                name: row["name"].as_str()?.to_owned(),
                pane_id: row["pane_id"].as_str().map(str::to_owned),
                hidden: row["hidden"] == true,
                kind: row["kind"].as_str().map(str::to_owned),
                gone: row["status"] == "gone",
            })
        })
        .collect()
}

/// The ledger query `jonggrang.exec` runs for the hidden-agent list and
/// "Restart pane" (agent panes, harness kind).
pub(super) fn ledger_args() -> Vec<String> {
    ["--json", "agent", "list"].map(str::to_owned).to_vec()
}

pub(super) fn pane_context(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    ledgers: &std::collections::HashMap<String, Vec<LedgerAgent>>,
    roots: &Roots,
) -> Option<JonggrangPane> {
    let pane = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id)?;
    let root = project_of_pane(snapshot, pane, roots)?;
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)
        .and_then(|agent| agent.name.clone())
        .filter(|name| !name.is_empty());
    let hidden_agents = hidden_agents(snapshot, &root, ledgers, roots);
    let ledger = ledgers.get(&root).map(Vec::as_slice).unwrap_or_default();
    Some(JonggrangPane {
        hidden: in_hidden_tab(snapshot, &pane.tab_id),
        restart: pane_restart(snapshot, pane, ledger),
        root,
        agent,
        hidden_agents,
        board_hidden: board_hidden(snapshot, &pane.workspace_id),
    })
}

/// Is the board of space `workspace_id` hidden, i.e. parked in the `hidden`
/// tab by `jonggrang board hide`? `None`: the space has no board pane.
pub(super) fn board_hidden(snapshot: &ClientShellSnapshot, workspace_id: &str) -> Option<bool> {
    let mut boards = snapshot
        .panes
        .iter()
        .filter(|pane| pane.workspace_id == workspace_id && is_board_pane(pane))
        .peekable();
    boards.peek()?;
    Some(boards.all(|pane| in_hidden_tab(snapshot, &pane.tab_id)))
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
    /// The board is hidden: put it back (`jonggrang board show`).
    Unhide { root: String },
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
pub(super) fn resolve_board(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    roots: &Roots,
) -> BoardResolution {
    let Some(pane) = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id) else {
        return BoardResolution::NotProject;
    };
    let Some(root) = pane_project_root(pane, roots) else {
        return BoardResolution::NotProject;
    };
    let board = snapshot
        .panes
        .iter()
        .filter(|candidate| is_board_pane(candidate))
        .min_by_key(|candidate| candidate.workspace_id != pane.workspace_id);
    match board {
        Some(board) if in_hidden_tab(snapshot, &board.tab_id) => BoardResolution::Unhide { root },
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

/// Branch prefix of clones made before `jonggrang clone` kept the user's
/// branch name verbatim (`clone/<name>`): still recognised.
const LEGACY_CLONE_BRANCH_PREFIX: &str = "clone/";

/// Suffix of the folder beside a repository that holds its clones
/// (`<repo>.clones/<slug>`).
const CLONES_DIR_SUFFIX: &str = ".clones";

/// The clone a linked checkout at `cwd` on `branch` is, if any: a worktree
/// in (a folder directly under) `<repo>.clones/`, or one on an older
/// `clone/<name>` branch. It is closed by its branch, as the user typed it
/// (`feat/login`); an older one by its name, a detached one by its folder.
pub(super) fn clone_target(branch: Option<&str>, cwd: &str, linked: bool) -> Option<CloneTarget> {
    if !linked {
        return None;
    }
    let folder = std::path::Path::new(cwd).ancestors().find_map(|dir| {
        let parent = dir.parent()?.file_name()?.to_str()?;
        let in_clones =
            parent.len() > CLONES_DIR_SUFFIX.len() && parent.ends_with(CLONES_DIR_SUFFIX);
        in_clones.then(|| dir.file_name()?.to_str().map(str::to_owned))?
    });
    let legacy = branch
        .and_then(|branch| branch.strip_prefix(LEGACY_CLONE_BRANCH_PREFIX))
        .filter(|name| !name.is_empty());
    let name = match (legacy, folder, branch) {
        (Some(name), _, _) => name.to_owned(),
        (None, Some(_), Some(branch)) => branch.to_owned(),
        (None, Some(folder), None) => folder,
        (None, None, _) => return None,
    };
    Some(CloneTarget {
        root: cwd.to_owned(),
        name,
        branch: branch.map(str::to_owned),
    })
}

/// The branch worktree a "Close branch…" confirmation closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloneTarget {
    /// Directory the command runs in (the clone's space directory).
    pub(super) root: String,
    /// What `jonggrang branch close` is given: the branch, or the slug.
    pub(super) name: String,
    /// The clone's git branch, when it is on one.
    pub(super) branch: Option<String>,
}

/// What the client does with a `jonggrang.exec` job's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JonggrangPurpose {
    /// Show "Working…", then the outcome, as notices titled `title`.
    Report { title: String },
    /// "New branch…": like `Report`, then focus the workspace the clone's
    /// team was started in (named on `jonggrang branch`'s last line).
    NewClone { title: String },
    /// Show only a failure.
    Quiet { title: String },
    /// Refresh the hidden-agent ledger of `root`; failures stay silent.
    Ledger { root: String },
    /// "New tab": `--json tab kinds` for `root`; the open chooser gets the
    /// project's items (changes, issues). Failures stay silent.
    TabKinds { root: String },
    /// Auto compact's `jonggrang compact off` for `root` on `endpoint_id`:
    /// like `Quiet`, and the outcome goes back to auto compact.
    CompactOff {
        endpoint_id: ClientEndpointId,
        root: String,
    },
    /// Settings "Team": `--json harness list`.
    TeamHarnesses,
    /// Settings "Team": `--json team show [--global]`.
    TeamShow { global: bool },
    /// Settings "Team": `--json team set [--global] …`.
    TeamSet { global: bool },
    /// A space-menu team action's `--dry-run --json`: its plan opens a
    /// confirmation that runs `confirm` (nothing to change: a notice).
    Preview { confirm: JonggrangConfirm },
    /// Space menu "Restart agents…": `--json agent restart --all --dry-run`
    /// counts the working agents, then the idle / all choice opens.
    RestartChoice { root: String },
    /// The "Open project" picker's Recent rows: `--json projects`; any
    /// failure means no Recent, never a notice.
    Projects,
    /// The picker's Browse completion / folder check and New project:
    /// `--json projects ls|new …`; the outcome goes back to the picker.
    PickerFiles {
        query: super::overlay_input::project_picker::FilesQuery,
    },
    /// The picker's `up --session S --no-interactive` for the project `id`
    /// of `project_ups`: a loading screen, then the team's space.
    ProjectUp { id: u64 },
    /// The picker's Clone from git…: `--json projects clone URL` for the
    /// project `id` of `project_ups` (its loading screen shows git's
    /// progress); success runs `up` in the clone.
    ProjectClone { id: u64 },
    /// The picker's "already running in session X. Open it?": `up --session
    /// X` focuses the team's space there; then switch to `session`.
    ProjectSwitch { session: String },
    /// "Move to session…" / the picker's "move it here", confirmed:
    /// `session move SESSION --yes`; then this client goes to `session`
    /// (or focuses the moved space when it is already there).
    MoveSession { session: String, title: String },
}

/// A jonggrang command a confirmation runs (space menu team actions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JonggrangConfirm {
    pub(crate) root: String,
    /// The command (without `--dry-run`).
    pub(crate) args: Vec<String>,
    /// Confirmation title, e.g. "Reset layout?"; the job's notices use it
    /// without the question mark.
    pub(crate) title: String,
    /// The confirm button, e.g. " ↵ reset ".
    pub(crate) button: &'static str,
    /// A second way to confirm (`n`): "Apply team config…" applies now,
    /// interrupting busy agents. Kept only when the plan defers some.
    pub(crate) now: Option<Vec<String>>,
    /// The session the confirmed command moves the team to: this client
    /// switches there when it succeeds ("Move to session…").
    pub(crate) switch_to: Option<String>,
}

/// The confirmation's line under the plan when "apply now" is offered.
pub(crate) const APPLY_NOW_WARNING: &str = "n apply now: busy agents lose their current context \
     (their task and leases stay held; they get a ▶ resume prompt)";

impl JonggrangConfirm {
    /// "Reset layout…": `jonggrang layout reset`.
    pub(crate) fn reset_layout(root: String) -> Self {
        Self {
            root,
            args: vec!["layout".into(), "reset".into()],
            title: "Reset layout?".into(),
            button: " ↵ reset ",
            now: None,
            switch_to: None,
        }
    }

    /// "Apply team config…": `jonggrang team apply` (busy agents when idle),
    /// or `team apply --now`.
    pub(crate) fn apply_team(root: String) -> Self {
        Self {
            root,
            args: vec!["team".into(), "apply".into()],
            title: "Apply team config?".into(),
            button: " ↵ apply ",
            now: Some(vec!["team".into(), "apply".into(), "--now".into()]),
            switch_to: None,
        }
    }

    /// "Restart agents…" after the choice: `jonggrang agent restart --idle`
    /// or `--all` (never the lead).
    pub(crate) fn restart_agents(root: String, all: bool) -> Self {
        let mode = if all { "--all" } else { "--idle" };
        Self {
            root,
            args: vec!["agent".into(), "restart".into(), mode.into()],
            title: if all {
                "Restart all agents?".into()
            } else {
                "Restart idle agents?".into()
            },
            button: " ↵ restart ",
            now: None,
            switch_to: None,
        }
    }

    /// "Move to session…": `jonggrang session move SESSION --yes` (candi
    /// asked already), then this client switches to SESSION.
    pub(crate) fn move_session(root: String, session: String) -> Self {
        Self {
            root,
            args: vec![
                "session".into(),
                "move".into(),
                session.clone(),
                "--yes".into(),
            ],
            title: format!("Move the team to session {session}?"),
            button: " ↵ move ",
            now: None,
            switch_to: Some(session),
        }
    }

    /// "Restart pane": `jonggrang agent restart --pane PANE [--resume]
    /// --force`. `--force` because the menu asks first whenever the plan
    /// says something still runs there (`confirm: true`).
    pub(crate) fn restart_pane(root: String, pane_id: String, resume: bool) -> Self {
        let mut args = vec!["agent".into(), "restart".into(), "--pane".into(), pane_id];
        if resume {
            args.push("--resume".into());
        }
        args.push("--force".into());
        Self {
            root,
            args,
            title: if resume {
                "Restart pane (resume chat)?".into()
            } else {
                "Restart pane?".into()
            },
            button: " ↵ restart ",
            now: None,
            switch_to: None,
        }
    }

    /// The preview run first: `--json <args> --dry-run` (without `--yes`).
    pub(crate) fn preview_args(&self) -> Vec<String> {
        let mut v = vec!["--json".to_owned()];
        v.extend(self.args.iter().filter(|arg| *arg != "--yes").cloned());
        v.push("--dry-run".into());
        v
    }

    /// The job's notice title: the confirmation title without "?".
    pub(crate) fn job_title(&self) -> String {
        self.title.trim_end_matches('?').to_owned()
    }
}

/// A `--dry-run --json` plan: (anything to change, one line per change).
pub(super) fn parse_preview(stdout: &str) -> Option<(bool, Vec<String>)> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let lines = v
        .get("lines")?
        .as_array()?
        .iter()
        .filter_map(|l| l.as_str().map(str::to_owned))
        .collect();
    Some((v.get("changes")?.as_bool()?, lines))
}

/// A plan that runs at once, without a confirmation: `confirm: false`
/// ("Restart pane" on a pane whose program already quit to a shell).
pub(super) fn preview_runs_at_once(stdout: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(stdout.trim())
        .is_ok_and(|v| v.get("confirm") == Some(&serde_json::Value::Bool(false)))
}

/// The sessions a team can move to: every session but the one the client
/// is in, running ones first, then by name.
pub(super) fn move_targets(
    rows: &[crate::api::schema::SessionEntryInfo],
) -> Vec<crate::api::schema::SessionEntryInfo> {
    let mut v: Vec<_> = rows.iter().filter(|row| !row.current).cloned().collect();
    v.sort_by(|a, b| b.running.cmp(&a.running).then_with(|| a.name.cmp(&b.name)));
    v
}

/// How many changes a `--dry-run --json` plan defers (its `later` list).
pub(super) fn parse_deferred(stdout: &str) -> usize {
    serde_json::from_str::<serde_json::Value>(stdout.trim())
        .ok()
        .and_then(|v| v.get("later")?.as_array().map(Vec::len))
        .unwrap_or(0)
}

/// `agent restart --all --dry-run --json`: (anything to restart, how many
/// of them are working, the plan's first line).
pub(super) fn parse_restart_choice(stdout: &str) -> Option<(bool, usize, String)> {
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let first = v
        .get("lines")
        .and_then(|l| l.get(0))
        .and_then(|l| l.as_str())
        .unwrap_or_default()
        .to_owned();
    Some((
        v.get("changes")?.as_bool()?,
        usize::try_from(v.get("working")?.as_u64()?).ok()?,
        first,
    ))
}

/// The jonggrang project whose team runs in workspace `workspace_id`: the
/// one project its panes belong to.
pub(super) fn workspace_project(
    snapshot: &ClientShellSnapshot,
    workspace_id: &str,
    roots: &Roots,
) -> Option<String> {
    let mut found = snapshot
        .panes
        .iter()
        .filter(|pane| pane.workspace_id == workspace_id)
        .filter_map(|pane| pane_project_root(pane, roots));
    let first = found.next()?;
    found.all(|root| root == first).then_some(first)
}

impl JonggrangPurpose {
    /// A Settings "Team" job: its outcome goes to the Team section.
    pub(crate) fn is_team(&self) -> bool {
        matches!(
            self,
            Self::TeamHarnesses | Self::TeamShow { .. } | Self::TeamSet { .. }
        )
    }
}

/// A pending `jonggrang.exec` request or poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum JonggrangRequest {
    Start {
        purpose: JonggrangPurpose,
    },
    Poll {
        job: String,
    },
    /// `jonggrang.root` for `cwds` on `endpoint_id`.
    Roots {
        endpoint_id: ClientEndpointId,
        cwds: Vec<String>,
    },
    /// `session.list` / `session.stop` / `session.delete` ("Sessions…").
    SessionStart {
        intent: super::sessions::SessionIntent,
    },
    /// `session.job.result` for `job`.
    SessionPoll {
        job: String,
    },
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

/// `branch [name]` (the branch name as typed); the server adds
/// `--root <root>` (so a `JG_ROOT` it inherited cannot point the command at
/// another project).
pub(super) fn clone_args(name: &str) -> Vec<String> {
    let mut args = vec!["branch".to_owned()];
    if !name.is_empty() {
        args.push(name.to_owned());
    }
    args
}

/// Workspace a successful `jonggrang branch` started its team in: its line
/// `branch <name>: workspace <id> in session <session>` (the last such line;
/// an older jonggrang prints `clone <name>: …`).
pub(super) fn clone_workspace(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|line| {
        let line = line.trim();
        let rest = line
            .strip_prefix("branch ")
            .or_else(|| line.strip_prefix("clone "))?;
        let (_, rest) = rest.split_once(": workspace ")?;
        let id = rest.split_whitespace().next()?;
        (!id.is_empty()).then(|| id.to_owned())
    })
}

/// `branch close <branch-or-slug> --no-push --yes`: there is no terminal to answer its
/// questions, and candi already asked.
pub(super) fn close_clone_args(target: &CloneTarget) -> Vec<String> {
    ["branch", "close", &target.name, "--no-push", "--yes"]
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
pub(super) fn outcome_summary(
    outcome: &crate::api::schema::JonggrangExecOutcome,
) -> Result<String, String> {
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

/// What "New tab" offers before the project answered `jonggrang tab kinds`.
pub(super) const DEFAULT_TAB_KINDS: [&str; 4] = ["shell", "files", "git", "board"];

/// Every kind a new tab can run (the allowlist's `tab new` kinds and shell).
const TAB_KINDS: [&str; 6] = ["shell", "files", "git", "board", "changes", "issues"];

/// The chooser's row for `kind`.
pub(super) fn tab_kind_label(kind: &str) -> &'static str {
    match kind {
        "files" => "Files",
        "git" => "Git",
        "board" => "Board",
        "changes" => "Changes",
        "issues" => "Issues",
        _ => "Shell",
    }
}

/// `jonggrang --json tab kinds` → the kinds candi knows, Shell first (and
/// always there). `None`: no usable answer.
pub(super) fn parse_tab_kinds(stdout: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    let mut kinds = vec!["shell".to_owned()];
    for kind in value.get("kinds")?.as_array()? {
        let kind = kind.as_str()?;
        if TAB_KINDS.contains(&kind) && !kinds.iter().any(|k| k == kind) {
            kinds.push(kind.to_owned());
        }
    }
    Some(kinds)
}

/// The `jonggrang.exec` args that open a `kind` tab in `workspace_id`.
pub(super) fn tab_new_args(kind: &str, workspace_id: &str) -> Vec<String> {
    ["--json", "tab", "new", kind, "--workspace", workspace_id]
        .map(str::to_owned)
        .to_vec()
}

/// Shell line typed into the new board pane, which runs on the server: its
/// jonggrang binary, or plain `jonggrang` when that is on its PATH or the
/// server did not say.
pub(super) fn board_command(server: Option<&JonggrangServer>) -> String {
    match server {
        Some(JonggrangServer {
            exe: Some(exe),
            exe_on_path: false,
            ..
        }) => format!("{} board", shell_quote(exe)),
        _ => "jonggrang board".to_owned(),
    }
}

impl ClientShellState {
    /// "New tab" in `workspace_id` (key, tab bar `+`, tab menu, mobile): in
    /// a jonggrang project, the centered choice of what it runs (Shell
    /// first: Enter keeps today's plain shell); elsewhere, or when the
    /// server cannot run jonggrang, a plain shell at once.
    pub(super) fn begin_new_tab(&mut self, workspace_id: String, outcome: &mut ClientShellInput) {
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let root = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| workspace_project(snapshot, &workspace_id, roots));
        let probe =
            crate::api::schema::Method::JonggrangExec(crate::api::schema::JonggrangExecParams {
                root: String::new(),
                args: Vec::new(),
            });
        let Some(root) = root.filter(|_| {
            self.endpoint_is_online(&self.active_endpoint_id)
                && self.supports_endpoint_method(&probe)
        }) else {
            self.plain_new_tab(workspace_id, outcome);
            return;
        };
        let kinds = self
            .jonggrang_tab_kinds
            .get(&root)
            .cloned()
            .unwrap_or_else(|| DEFAULT_TAB_KINDS.map(str::to_owned).to_vec());
        let args = ["--json", "tab", "kinds"].map(str::to_owned).to_vec();
        self.start_jonggrang(
            root.clone(),
            args,
            JonggrangPurpose::TabKinds { root: root.clone() },
            outcome,
        );
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::NewTabKind {
                workspace_id,
                root,
                kinds,
            },
            x: 0,
            y: 0,
            highlighted: 0,
        }));
        outcome.repaint = true;
    }

    /// The chooser's pick: Shell is the plain new tab; the others run
    /// `jonggrang tab new KIND` on the server (a failure is a notice).
    pub(super) fn open_new_tab_kind(
        &mut self,
        workspace_id: String,
        root: String,
        kind: &str,
        outcome: &mut ClientShellInput,
    ) {
        if kind == "shell" {
            self.plain_new_tab(workspace_id, outcome);
            return;
        }
        let title = format!("New {} tab", kind);
        self.start_jonggrang(
            root,
            tab_new_args(kind, &workspace_id),
            JonggrangPurpose::Quiet { title },
            outcome,
        );
    }

    /// Keep what "New tab" offers in `root`, and update an open chooser.
    /// Returns whether to repaint.
    fn store_tab_kinds(&mut self, root: &str, kinds: Option<Vec<String>>) -> bool {
        let Some(kinds) = kinds else {
            return false;
        };
        self.jonggrang_tab_kinds
            .insert(root.to_owned(), kinds.clone());
        if let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() {
            if let ClientContextMenuTarget::NewTabKind {
                root: open,
                kinds: shown,
                ..
            } = &mut menu.target
            {
                if open == root && *shown != kinds {
                    let picked = shown.get(menu.highlighted).cloned();
                    menu.highlighted = picked
                        .and_then(|kind| kinds.iter().position(|k| *k == kind))
                        .unwrap_or(0);
                    *shown = kinds;
                    return true;
                }
            }
        }
        false
    }

    /// "Show board" from `pane_id`, or the focused pane.
    pub(super) fn show_board(&mut self, pane_id: Option<String>, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = pane_id.or_else(|| snapshot.focused_pane_id.clone()) else {
            return;
        };
        self.jonggrang_root_refresh.extend(
            snapshot
                .panes
                .iter()
                .filter(|pane| pane.pane_id == pane_id)
                .flat_map(pane_dirs)
                .map(str::to_owned),
        );
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        match resolve_board(snapshot, &pane_id, roots) {
            BoardResolution::Focus { pane_id } => self.push_endpoint_method(
                crate::api::schema::Method::PaneFocus(crate::api::schema::PaneTarget { pane_id }),
                outcome,
            ),
            BoardResolution::Unhide { root } => {
                self.run_jonggrang(root, board_args("show"), outcome);
            }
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
                text: board_command(self.jonggrang_servers.get(&self.active_endpoint_id)),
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

    /// `toggle_board` (`prefix+shift+a`): hide the space's board, or show it
    /// again (`jonggrang board toggle`). No board yet: "show board" makes one.
    pub(super) fn toggle_board(&mut self, pane_id: Option<String>, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = pane_id.or_else(|| snapshot.focused_pane_id.clone()) else {
            return;
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        match pane_context(snapshot, &pane_id, &self.jonggrang_ledgers, roots) {
            Some(JonggrangPane {
                root,
                board_hidden: Some(_),
                ..
            }) => self.run_jonggrang(root, board_args("toggle"), outcome),
            Some(_) => self.show_board(Some(pane_id), outcome),
            None => self.jonggrang_notice(NOT_PROJECT),
        }
        outcome.repaint = true;
    }

    /// Hide the focused agent pane (`jonggrang agent hide <agent>`).
    pub(super) fn hide_focused_agent(&mut self, outcome: &mut ClientShellInput) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane_id) = snapshot.focused_pane_id.clone() else {
            return;
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        match pane_context(snapshot, &pane_id, &self.jonggrang_ledgers, roots) {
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
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        match pane_context(snapshot, &pane_id, &self.jonggrang_ledgers, roots) {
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
        if matches!(
            purpose,
            JonggrangPurpose::Ledger { .. }
                | JonggrangPurpose::Projects
                | JonggrangPurpose::TabKinds { .. }
        ) && (!self.endpoint_is_online(&self.active_endpoint_id)
            || !self.supports_endpoint_method(&method))
        {
            // A background refresh never raises an "unavailable" notice.
            return;
        }
        let report = match &purpose {
            JonggrangPurpose::Report { title }
            | JonggrangPurpose::NewClone { title }
            | JonggrangPurpose::MoveSession { title, .. } => Some(title.clone()),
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
        self.tick_sessions(now, outcome);
        self.tick_activity(now, outcome);
        self.tick_project_up(now, outcome);
        self.tick_project_picker(now, outcome);
        self.tick_local_mcp(outcome);
        self.tick_local_mcp_confirm(now, outcome);
        self.request_jonggrang_roots(outcome);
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
                // A poll whose answer was dropped (its server was switched
                // away: boot mismatch) is no longer pending: poll again.
                (!job.polling || !self.jonggrang_poll_pending(&job.job))
                    && now >= job.next_poll
                    && self.endpoint_is_active(&job.endpoint_id)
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

    /// A `jonggrang.exec.result` poll for `job` awaits its answer.
    fn jonggrang_poll_pending(&self, job: &str) -> bool {
        self.pending_requests.values().any(|pending| {
            matches!(
                &pending.kind,
                PendingEndpointKind::Jonggrang(JonggrangRequest::Poll { job: polled })
                    if polled == job
            )
        })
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
            JonggrangRequest::Roots { endpoint_id, cwds } => (
                self.complete_jonggrang_roots(endpoint_id, cwds, result),
                Vec::new(),
            ),
            JonggrangRequest::SessionStart { intent } => {
                self.complete_session_start(intent, result)
            }
            JonggrangRequest::SessionPoll { job } => self.complete_session_poll(job, result),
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
                    None,
                ),
                Err(error) => self.finish_jonggrang(&purpose, Err(exec_error_text(&error)), None),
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
                    Ok(ResponseResult::JonggrangExecResult {
                        outcome: None,
                        progress,
                        ..
                    }) => {
                        let entry = &mut self.jonggrang_jobs[index];
                        entry.polling = false;
                        entry.next_poll = std::time::Instant::now() + JONGGRANG_POLL_INTERVAL;
                        if let (
                            JonggrangPurpose::ProjectUp { id }
                            | JonggrangPurpose::ProjectClone { id },
                            Some(progress),
                        ) = (&entry.purpose, progress)
                        {
                            let id = *id;
                            return (self.project_up_progress(id, progress), Vec::new());
                        }
                        (false, Vec::new())
                    }
                    Ok(ResponseResult::JonggrangExecResult {
                        outcome: Some(outcome),
                        ..
                    }) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        if let JonggrangPurpose::ProjectUp { id } = entry.purpose {
                            return self.project_up_finished(id, Ok(outcome));
                        }
                        if let JonggrangPurpose::ProjectClone { id } = entry.purpose {
                            return self.project_clone_finished(id, Ok(outcome));
                        }
                        if entry.purpose.is_team() {
                            let result = outcome_summary(&outcome).map(|_| outcome.stdout.clone());
                            return (self.complete_team_job(&entry.purpose, result), Vec::new());
                        }
                        if entry.purpose == JonggrangPurpose::Projects {
                            let rows = outcome
                                .success
                                .then(|| {
                                    super::overlay_input::project_picker::parse_projects(
                                        &outcome.stdout,
                                    )
                                })
                                .flatten();
                            return (self.store_recent_projects(rows), Vec::new());
                        }
                        if let JonggrangPurpose::TabKinds { root } = &entry.purpose {
                            let kinds = outcome
                                .success
                                .then(|| parse_tab_kinds(&outcome.stdout))
                                .flatten();
                            return (self.store_tab_kinds(root, kinds), Vec::new());
                        }
                        if let JonggrangPurpose::Ledger { root } = &entry.purpose {
                            let rows = if outcome.success {
                                parse_ledger_agents(&outcome.stdout)
                            } else {
                                Vec::new()
                            };
                            return (self.store_jonggrang_ledger(root, rows), Vec::new());
                        }
                        let summary = outcome_summary(&outcome);
                        self.finish_jonggrang(&entry.purpose, summary, Some(outcome.stdout))
                    }
                    Ok(_) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        self.finish_jonggrang(
                            &entry.purpose,
                            Err("the server returned an unexpected result".to_owned()),
                            None,
                        )
                    }
                    Err(error) => {
                        let entry = self.jonggrang_jobs.remove(index);
                        self.finish_jonggrang(&entry.purpose, Err(exec_error_text(&error)), None)
                    }
                }
            }
        }
    }

    /// Report how a job ended. Returns whether to repaint.
    /// `stdout` is the finished job's output (`None`: it did not run).
    fn finish_jonggrang(
        &mut self,
        purpose: &JonggrangPurpose,
        result: Result<String, String>,
        stdout: Option<String>,
    ) -> (bool, Vec<ClientShellAction>) {
        if let JonggrangPurpose::Preview { confirm } = purpose {
            let mut outcome = ClientShellInput::default();
            let repaint = self.preview_finished(confirm, result, stdout, &mut outcome);
            return (repaint || outcome.repaint, outcome.actions);
        }
        if let JonggrangPurpose::RestartChoice { root } = purpose {
            return (self.restart_choice_ready(root, result, stdout), Vec::new());
        }
        if let JonggrangPurpose::PickerFiles { query } = purpose {
            return self.picker_files_finished(query, result, stdout);
        }
        if let JonggrangPurpose::ProjectUp { id } = purpose {
            // It did not run (the server refused or failed the request).
            let error = result
                .err()
                .unwrap_or_else(|| "jonggrang up did not run".to_owned());
            return self.project_up_finished(*id, Err(error));
        }
        if let JonggrangPurpose::ProjectClone { id } = purpose {
            let error = result
                .err()
                .unwrap_or_else(|| "jonggrang projects clone did not run".to_owned());
            return self.project_clone_finished(*id, Err(error));
        }
        if let JonggrangPurpose::MoveSession { session, title } = purpose {
            return self.move_session_finished(session, title, result, stdout.as_deref());
        }
        if let JonggrangPurpose::ProjectSwitch { session } = purpose {
            // Switch whether or not `up` could focus the space there.
            self.pending_session_switch = Some(session.clone());
            return (true, Vec::new());
        }
        if *purpose == JonggrangPurpose::Projects {
            let rows = result
                .ok()
                .and(stdout)
                .and_then(|stdout| super::overlay_input::project_picker::parse_projects(&stdout));
            return (self.store_recent_projects(rows), Vec::new());
        }
        if let JonggrangPurpose::CompactOff { endpoint_id, root } = purpose {
            self.compact_off_finished(endpoint_id, root, result.is_ok());
        }
        if purpose.is_team() {
            let result = result.and_then(|_| Err("the job did not run".to_owned()));
            return (self.complete_team_job(purpose, result), Vec::new());
        }
        let repaint = match (purpose, result) {
            (
                JonggrangPurpose::Ledger { .. }
                | JonggrangPurpose::TabKinds { .. }
                | JonggrangPurpose::Preview { .. }
                | JonggrangPurpose::RestartChoice { .. }
                | JonggrangPurpose::Projects
                | JonggrangPurpose::PickerFiles { .. }
                | JonggrangPurpose::ProjectUp { .. }
                | JonggrangPurpose::ProjectClone { .. }
                | JonggrangPurpose::ProjectSwitch { .. }
                | JonggrangPurpose::MoveSession { .. },
                _,
            )
            | (
                JonggrangPurpose::TeamHarnesses
                | JonggrangPurpose::TeamShow { .. }
                | JonggrangPurpose::TeamSet { .. },
                _,
            )
            | (JonggrangPurpose::Quiet { .. } | JonggrangPurpose::CompactOff { .. }, Ok(_)) => {
                false
            }
            (JonggrangPurpose::CompactOff { .. }, Err(body)) => {
                self.jonggrang_notice_with(
                    ClientEndpointNoticeKind::Rejected,
                    "jonggrang compact off failed",
                    &body,
                    12,
                );
                true
            }
            (JonggrangPurpose::Report { title }, Ok(body)) => {
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, title, &body, 6);
                true
            }
            (JonggrangPurpose::NewClone { title }, Ok(body)) => {
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, title, &body, 6);
                if let Some(workspace_id) = stdout.as_deref().and_then(clone_workspace) {
                    let mut outcome = ClientShellInput::default();
                    self.push_endpoint_method(
                        crate::api::schema::Method::WorkspaceFocus(
                            crate::api::schema::WorkspaceTarget { workspace_id },
                        ),
                        &mut outcome,
                    );
                    return (true, outcome.actions);
                }
                true
            }
            (
                JonggrangPurpose::Report { title }
                | JonggrangPurpose::NewClone { title }
                | JonggrangPurpose::Quiet { title },
                Err(body),
            ) => {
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

    /// Keep the server's ledger rows for `root` and update an open pane menu.
    /// Returns whether to repaint.
    fn store_jonggrang_ledger(&mut self, root: &str, rows: Vec<LedgerAgent>) -> bool {
        self.jonggrang_ledgers.insert(root.to_owned(), rows);
        self.refresh_open_pane_menu()
    }

    /// Roots the server `endpoint_id` reported (empty when it said nothing).
    pub(super) fn server_roots<'a>(
        servers: &'a std::collections::HashMap<ClientEndpointId, JonggrangServer>,
        endpoint_id: &ClientEndpointId,
    ) -> &'a Roots {
        static EMPTY: std::sync::LazyLock<Roots> = std::sync::LazyLock::new(Roots::new);
        servers
            .get(endpoint_id)
            .map(|server| &server.roots)
            .unwrap_or(&EMPTY)
    }

    /// Recompute the jonggrang items of an open pane menu from what the
    /// server has reported so far. Returns whether they changed.
    fn refresh_open_pane_menu(&mut self) -> bool {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return false;
        };
        let Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target:
                ClientContextMenuTarget::Pane {
                    pane_id, jonggrang, ..
                },
            ..
        })) = self.overlay.as_mut()
        else {
            return false;
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let context = pane_context(snapshot, pane_id, &self.jonggrang_ledgers, roots);
        if *jonggrang == context {
            return false;
        }
        let new_root = context
            .as_ref()
            .filter(|context| {
                jonggrang
                    .as_ref()
                    .is_none_or(|old| old.root != context.root)
            })
            .map(|context| context.root.clone());
        *jonggrang = context;
        if let Some(root) = new_root {
            self.refresh_jonggrang_ledger(&root);
        }
        true
    }

    /// Ask the server which project the snapshot's pane directories belong
    /// to: directories it was not asked about yet, and queued refreshes.
    fn request_jonggrang_roots(&mut self, outcome: &mut ClientShellInput) {
        let endpoint_id = self.active_endpoint_id.clone();
        let refresh = std::mem::take(&mut self.jonggrang_root_refresh);
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let server = self
            .jonggrang_servers
            .entry(endpoint_id.clone())
            .or_default();
        if server.unsupported {
            return;
        }
        let revision = (snapshot.boot_id.clone(), snapshot.revision);
        let mut cwds: Vec<String> = Vec::new();
        let want = |cwd: &str, cwds: &mut Vec<String>| {
            if !server.pending.contains(cwd) && !cwds.iter().any(|queued| queued == cwd) {
                cwds.push(cwd.to_owned());
            }
        };
        for cwd in &refresh {
            want(cwd, &mut cwds);
        }
        let rescan = server.scanned.as_ref() != Some(&revision);
        if rescan {
            for cwd in snapshot.panes.iter().flat_map(pane_dirs) {
                if !server.roots.contains_key(cwd) {
                    want(cwd, &mut cwds);
                }
            }
        }
        server.scanned = Some(revision);
        cwds.truncate(crate::api::schema::JONGGRANG_ROOT_MAX_CWDS);
        if cwds.is_empty() {
            return;
        }
        let method =
            crate::api::schema::Method::JonggrangRoot(crate::api::schema::JonggrangRootParams {
                cwds: cwds.clone(),
            });
        if !self.endpoint_is_online(&endpoint_id) {
            // Ask again once it is back.
            if let Some(server) = self.jonggrang_servers.get_mut(&endpoint_id) {
                server.scanned = None;
            }
            return;
        }
        if !self.supports_endpoint_method(&method) {
            // Old server: no answer, so the jonggrang menus stay hidden.
            if let Some(server) = self.jonggrang_servers.get_mut(&endpoint_id) {
                server.unsupported = true;
            }
            return;
        }
        let sent = self.push_endpoint_method_with_kind(
            method,
            PendingEndpointKind::Jonggrang(JonggrangRequest::Roots {
                endpoint_id: endpoint_id.clone(),
                cwds: cwds.clone(),
            }),
            outcome,
        );
        if let (true, Some(server)) = (sent, self.jonggrang_servers.get_mut(&endpoint_id)) {
            server.pending.extend(cwds);
        }
    }

    /// The `jonggrang.root` answer arrived. Returns whether to repaint.
    fn complete_jonggrang_roots(
        &mut self,
        endpoint_id: ClientEndpointId,
        cwds: Vec<String>,
        result: Result<crate::api::schema::ResponseResult, ClientShellEndpointError>,
    ) -> bool {
        let server = self
            .jonggrang_servers
            .entry(endpoint_id.clone())
            .or_default();
        for cwd in &cwds {
            server.pending.remove(cwd);
        }
        match result {
            Ok(crate::api::schema::ResponseResult::JonggrangRoot {
                roots,
                exe,
                exe_on_path,
            }) => {
                for entry in roots {
                    server.roots.insert(entry.cwd, entry.root);
                }
                server.exe = exe;
                server.exe_on_path = exe_on_path;
            }
            Err(error)
                if matches!(
                    error.code.as_deref(),
                    Some("unsupported_method" | "unknown_method")
                ) =>
            {
                server.unsupported = true;
            }
            // No usable answer: these directories count as outside a project
            // until a menu asks again.
            _ => {
                for cwd in cwds {
                    server.roots.entry(cwd).or_insert(None);
                }
            }
        }
        endpoint_id == self.active_endpoint_id && self.refresh_open_pane_menu()
    }

    pub(super) fn jonggrang_notice_with(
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

    /// Space menu "New branch…": ask for the branch name.
    pub(super) fn prompt_new_clone(&mut self, root: String) {
        self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "Branch name (e.g. feat/login)",
            input: TextEditor::new("", false),
            target: ClientRenameTarget::NewClone { root },
        }));
    }

    /// `jonggrang branch [name]` for the repository at `root`.
    pub(super) fn create_clone(
        &mut self,
        root: String,
        name: &str,
        outcome: &mut ClientShellInput,
    ) {
        let args = clone_args(name);
        let title = if name.is_empty() {
            "New branch".to_owned()
        } else {
            format!("New branch {name}")
        };
        self.start_jonggrang(root, args, JonggrangPurpose::NewClone { title }, outcome);
    }

    /// Space menu "Close branch…": confirm first.
    pub(super) fn confirm_close_clone(&mut self, target: CloneTarget) {
        self.overlay = Some(ClientShellOverlay::ConfirmClose(
            ClientConfirmCloseOverlay {
                workspace_id: String::new(),
                close_group: false,
                tab_target: None,
                title: format!("Close branch {}?", target.name),
                detail: format!(
                    "Stops its team and deletes its folder (uncommitted changes are lost); {} stays.",
                    match &target.branch {
                        Some(branch) => format!("branch {branch}"),
                        None => "its branch".to_owned(),
                    }
                ),
                stop_agent: None,
                close_clone: Some(target),
                session_action: None,
                jonggrang_confirm: None,
                clipboard_write: None,
                open_url: None,
            },
        ));
    }

    /// `jonggrang branch close <name> --no-push --yes`: the user confirmed.
    pub(super) fn close_clone(&mut self, target: CloneTarget, outcome: &mut ClientShellInput) {
        let args = close_clone_args(&target);
        let title = format!("Close branch {}", target.name);
        self.run_jonggrang_job(target.root, args, title, outcome);
    }

    /// Run a confirmed team action. A move switches this client to the
    /// target session when it succeeds.
    pub(super) fn run_jonggrang_confirm(
        &mut self,
        run: JonggrangConfirm,
        outcome: &mut ClientShellInput,
    ) {
        let title = run.job_title();
        match run.switch_to {
            Some(session) => self.start_jonggrang(
                run.root,
                run.args,
                JonggrangPurpose::MoveSession { session, title },
                outcome,
            ),
            None => self.run_jonggrang_job(run.root, run.args, title, outcome),
        }
    }

    /// Space menu "Move to session…": the session list (the last one known
    /// right away, refreshed), then the plan of the picked one.
    pub(super) fn open_move_to_session(&mut self, root: String, outcome: &mut ClientShellInput) {
        let sessions = move_targets(
            self.sessions_last
                .as_ref()
                .map(|view| view.rows.as_slice())
                .unwrap_or_default(),
        );
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::MoveToSession {
                root,
                sessions,
                loading: true,
            },
            x: 0,
            y: 0,
            highlighted: 0,
        }));
        self.request_session_list(outcome);
        outcome.repaint = true;
    }

    /// "New session…" in the move list: ask for its name.
    pub(super) fn prompt_move_to_new_session(&mut self, root: String) {
        self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "New session name",
            input: TextEditor::new("", false),
            target: ClientRenameTarget::MoveToNewSession { root },
        }));
    }

    /// Ask for the plan of moving the team in `root` to `session`; its
    /// confirmation moves it and switches this client there.
    pub(super) fn preview_move_session(
        &mut self,
        root: String,
        session: &str,
        outcome: &mut ClientShellInput,
    ) {
        if !crate::api::schema::jonggrang_exec_allowed(&[
            "session".to_owned(),
            "move".to_owned(),
            session.to_owned(),
            "--yes".to_owned(),
        ]) {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                "Move to session",
                "A session name is letters, digits, `.`, `_` and `-`.",
                8,
            );
            outcome.repaint = true;
            return;
        }
        let confirm = JonggrangConfirm::move_session(root, session.to_owned());
        self.preview_jonggrang(confirm, outcome);
    }

    /// The move ended. Success: switch to the target session, or focus the
    /// moved space when this client is in it already. Returns whether to
    /// repaint and the actions to run.
    fn move_session_finished(
        &mut self,
        session: &str,
        title: &str,
        result: Result<String, String>,
        stdout: Option<&str>,
    ) -> (bool, Vec<ClientShellAction>) {
        if let Err(body) = result {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &format!("{title} failed"),
                &body,
                12,
            );
            return (true, Vec::new());
        }
        let here = crate::client::session_switch::current_session_name();
        if here == session {
            let mut outcome = ClientShellInput::default();
            if let Some(workspace_id) =
                stdout.and_then(super::overlay_input::project_picker::up::up_workspace)
            {
                self.push_endpoint_method(
                    crate::api::schema::Method::WorkspaceFocus(
                        crate::api::schema::WorkspaceTarget { workspace_id },
                    ),
                    &mut outcome,
                );
            }
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Info,
                title,
                &format!("The team now runs in this session ({session})."),
                6,
            );
            return (true, outcome.actions);
        }
        if self.active_endpoint_id.is_local() {
            self.pending_session_switch = Some(session.to_owned());
        } else {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Info,
                title,
                &format!("The team now runs in session {session}: Sessions… jumps there."),
                8,
            );
        }
        (true, Vec::new())
    }

    /// A space-menu team action: ask for its plan first (`--dry-run`).
    pub(super) fn preview_jonggrang(
        &mut self,
        confirm: JonggrangConfirm,
        outcome: &mut ClientShellInput,
    ) {
        let (root, args) = (confirm.root.clone(), confirm.preview_args());
        self.start_jonggrang(root, args, JonggrangPurpose::Preview { confirm }, outcome);
    }

    /// The plan arrived: confirm it (centered, one line per change), or say
    /// there is nothing to do, or show the failure. Returns whether to repaint.
    fn preview_finished(
        &mut self,
        confirm: &JonggrangConfirm,
        result: Result<String, String>,
        stdout: Option<String>,
        outcome: &mut ClientShellInput,
    ) -> bool {
        let title = confirm.job_title();
        if let Err(body) = result {
            self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &format!("{title} failed"),
                &body,
                12,
            );
            return true;
        }
        match stdout.as_deref().and_then(parse_preview) {
            Some((true, _)) if stdout.as_deref().is_some_and(preview_runs_at_once) => {
                // Nothing runs there any more: nothing to lose, no question.
                self.run_jonggrang_confirm(confirm.clone(), outcome);
            }
            Some((true, mut lines)) => {
                let mut confirm = confirm.clone();
                if stdout.as_deref().map_or(0, parse_deferred) == 0 {
                    // Nothing waits for a busy agent: "now" changes nothing.
                    confirm.now = None;
                }
                if confirm.now.is_some() {
                    lines.push(String::new());
                    lines.push(APPLY_NOW_WARNING.to_owned());
                }
                self.overlay = Some(ClientShellOverlay::ConfirmClose(
                    ClientConfirmCloseOverlay {
                        workspace_id: String::new(),
                        close_group: false,
                        tab_target: None,
                        title: confirm.title.clone(),
                        detail: lines.join("\n"),
                        stop_agent: None,
                        close_clone: None,
                        session_action: None,
                        jonggrang_confirm: Some(Box::new(confirm)),
                        clipboard_write: None,
                        open_url: None,
                    },
                ));
            }
            Some((false, lines)) => {
                let body = lines.first().cloned().unwrap_or_default();
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, &title, &body, 6);
            }
            None => self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &format!("{title} failed"),
                "jonggrang gave no plan: is it up to date?",
                12,
            ),
        }
        true
    }

    /// Space menu "Restart agents…": count the working agents first.
    pub(super) fn ask_restart_agents(&mut self, root: String, outcome: &mut ClientShellInput) {
        let args = ["--json", "agent", "restart", "--all", "--dry-run"]
            .map(str::to_owned)
            .to_vec();
        let purpose = JonggrangPurpose::RestartChoice { root: root.clone() };
        self.start_jonggrang(root, args, purpose, outcome);
    }

    /// The count arrived: open the centered idle / all / cancel choice, or
    /// say there is nothing to restart, or show the failure.
    fn restart_choice_ready(
        &mut self,
        root: &str,
        result: Result<String, String>,
        stdout: Option<String>,
    ) -> bool {
        const TITLE: &str = "Restart agents";
        if let Err(body) = result {
            let title = format!("{TITLE} failed");
            self.jonggrang_notice_with(ClientEndpointNoticeKind::Rejected, &title, &body, 12);
            return true;
        }
        match stdout.as_deref().and_then(parse_restart_choice) {
            Some((true, working, _)) => {
                self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
                    target: ClientContextMenuTarget::RestartAgents {
                        root: root.to_owned(),
                        working,
                    },
                    x: 0,
                    y: 0,
                    highlighted: 0,
                }));
            }
            Some((false, _, line)) => {
                self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, TITLE, &line, 6);
            }
            None => self.jonggrang_notice_with(
                ClientEndpointNoticeKind::Rejected,
                &format!("{TITLE} failed"),
                "jonggrang gave no plan: is it up to date?",
                12,
            ),
        }
        true
    }

    /// Whether `pane_id` has text "Send to lead…" can send: a selection on
    /// screen, or the text copied last from it.
    pub(super) fn can_quote(&self, pane_id: &str) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|s| s.pane_id == pane_id && s.is_visible())
            || self.last_copy.as_ref().is_some_and(|(p, _)| p == pane_id)
    }

    /// "Send to lead…" on `pane_id`: read a live selection first, else use
    /// the text copied last from the pane; then the comment box.
    pub(super) fn quote_pane(&mut self, pane_id: String, outcome: &mut ClientShellInput) {
        let live = self
            .selection
            .as_ref()
            .is_some_and(|s| s.pane_id == pane_id && s.is_visible());
        if live {
            self.request_selection_read(
                outcome,
                true,
                PendingEndpointKind::SelectionToLead { pane_id },
            );
        } else if self.last_copy.as_ref().is_some_and(|(p, _)| *p == pane_id) {
            self.open_send_to_lead(pane_id, outcome);
        } else {
            self.send_to_lead_notice("Select text in the pane first.");
        }
        outcome.repaint = true;
    }

    /// The key (`prefix+y`): send the text copied last, from whichever pane.
    pub(super) fn send_last_copy_to_lead(&mut self, outcome: &mut ClientShellInput) {
        match self.last_copy.as_ref().map(|(p, _)| p.clone()) {
            Some(pane_id) => self.open_send_to_lead(pane_id, outcome),
            None => {
                self.send_to_lead_notice("Select text in a pane first: it is copied, then sent.")
            }
        }
        outcome.repaint = true;
    }

    /// The comment box for the text copied last from `pane_id`.
    pub(super) fn open_send_to_lead(&mut self, pane_id: String, outcome: &mut ClientShellInput) {
        let Some(text) = self
            .last_copy
            .as_ref()
            .filter(|(p, _)| *p == pane_id)
            .map(|(_, t)| t.clone())
        else {
            return;
        };
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let Some(context) = pane_context(snapshot, &pane_id, &self.jonggrang_ledgers, roots) else {
            self.send_to_lead_notice(NOT_PROJECT);
            return;
        };
        self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "send to lead: comment",
            input: TextEditor::new("", false),
            target: ClientRenameTarget::SendToLead {
                root: context.root,
                pane_id,
                text,
            },
        }));
        outcome.repaint = true;
    }

    pub(super) fn send_to_lead_notice(&mut self, body: &str) {
        self.jonggrang_notice_with(ClientEndpointNoticeKind::Rejected, "Send to lead", body, 6);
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

/// `jonggrang board <action>` (hide, show, toggle).
pub(super) fn board_args(action: &str) -> Vec<String> {
    vec!["board".to_owned(), action.to_owned()]
}

/// `link quote` for text selected in `pane_id`, as the server allowlist
/// takes it: the text and comment as single `=` arguments, so neither can
/// be read as a flag.
pub(super) fn quote_args(pane_id: &str, text: &str, comment: &str) -> Vec<String> {
    let mut args = vec![
        "link".to_string(),
        "quote".into(),
        "--pane".into(),
        pane_id.into(),
        format!("--text={text}"),
    ];
    if !comment.trim().is_empty() {
        args.push(format!("--comment={}", comment.trim()));
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_args_pass_the_server_allowlist() {
        let args = quote_args("p3", "-rf\n```x```", "  why?  ");
        assert_eq!(args[4], "--text=-rf\n```x```");
        assert_eq!(args[5], "--comment=why?");
        assert!(crate::api::schema::jonggrang_exec_allowed(&args));
        let args = quote_args("p3", "ok", "");
        assert_eq!(args.len(), 5);
        assert!(crate::api::schema::jonggrang_exec_allowed(&args));
    }

    #[test]
    fn board_command_uses_the_server_binary() {
        assert_eq!(shell_quote("/usr/bin/jonggrang"), "/usr/bin/jonggrang");
        assert_eq!(shell_quote("/a b/jg"), "'/a b/jg'");
        // Old server, or no answer yet: PATH on the server.
        assert_eq!(board_command(None), "jonggrang board");
        let mut server = JonggrangServer {
            exe: Some("/opt/jg dev/jonggrang".into()),
            ..Default::default()
        };
        assert_eq!(
            board_command(Some(&server)),
            "'/opt/jg dev/jonggrang' board"
        );
        server.exe_on_path = true;
        assert_eq!(board_command(Some(&server)), "jonggrang board");
        // Never this client's own binary.
        let own = std::env::current_exe().unwrap().display().to_string();
        assert!(!board_command(None).contains(&own));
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

        let roots = Roots::from([(root.clone(), Some(root.clone()))]);
        let ledger = vec![
            LedgerAgent {
                name: "worker-4".into(),
                pane_id: Some("p_ledger".into()),
                hidden: true,
                ..Default::default()
            },
            LedgerAgent {
                name: "worker-5".into(),
                pane_id: Some("p_missing".into()),
                hidden: true,
                ..Default::default()
            },
        ];
        assert_eq!(
            hidden_agents_with(&snap, &root, &ledger, &roots),
            vec!["worker-2", "worker-3", "worker-4", "worker-5"]
        );

        // The board pane has no cwd: it still belongs to the project, so the
        // menu (which lists `hidden_agents`) appears on it.
        let ledgers = std::collections::HashMap::from([(root.clone(), ledger.clone())]);
        // Unanswered directories are outside every project.
        assert!(pane_context(&snap, "p_board", &ledgers, &Roots::new()).is_none());
        let context = pane_context(&snap, "p_board", &ledgers, &roots).expect("board context");
        assert_eq!(context.root, root);
        assert!(
            !context.hidden_agents.is_empty(),
            "{:?}",
            context.hidden_agents
        );
        let shell_context = pane_context(&snap, "p_shell", &ledgers, &roots).unwrap();
        assert_eq!(shell_context.hidden_agents, context.hidden_agents);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
