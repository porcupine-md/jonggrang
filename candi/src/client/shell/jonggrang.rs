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

/// Names of the agents parked in a `hidden` tab whose pane belongs to the
/// project at `root`.
pub(super) fn hidden_agents(snapshot: &ClientShellSnapshot, root: &str) -> Vec<String> {
    snapshot
        .agents
        .iter()
        .filter(|agent| in_hidden_tab(snapshot, &agent.tab_id))
        .filter(|agent| {
            snapshot
                .panes
                .iter()
                .find(|pane| pane.pane_id == agent.pane_id)
                .and_then(pane_project_root)
                .is_some_and(|pane_root| pane_root == root)
        })
        .filter_map(|agent| agent.name.clone().filter(|name| !name.is_empty()))
        .collect()
}

pub(super) fn pane_context(snapshot: &ClientShellSnapshot, pane_id: &str) -> Option<JonggrangPane> {
    let pane = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id)?;
    let root = pane_project_root(pane)?;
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
}
