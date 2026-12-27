use super::*;

impl ClientContextMenuOverlay {
    /// Whether the menu is a centered dialog (the Sessions list and its row
    /// actions) rather than a popup at `x`, `y`. Rendering recenters it every
    /// frame, so it follows resizes and row changes.
    pub(super) fn centered(&self) -> bool {
        matches!(
            self.target,
            ClientContextMenuTarget::Sessions { .. }
                | ClientContextMenuTarget::SessionActions { .. }
                | ClientContextMenuTarget::RestartAgents { .. }
                | ClientContextMenuTarget::MoveToSession { .. }
        )
    }

    pub(super) fn items(&self) -> Vec<ClientContextMenuItem> {
        let mut items = self.target_items();
        if let ClientContextMenuTarget::Workspace {
            jonggrang: Some(_),
            board_hidden,
            ..
        } = &self.target
        {
            // The space runs a jonggrang team: its team actions.
            match board_hidden {
                Some(false) => items.push(ClientContextMenuItem {
                    label: "Hide board".into(),
                    action: ClientContextMenuAction::HideBoard,
                }),
                Some(true) => items.push(ClientContextMenuItem {
                    label: "Show board".into(),
                    action: ClientContextMenuAction::UnhideBoard,
                }),
                None => {}
            }
            items.push(ClientContextMenuItem {
                label: "Reset layout…".into(),
                action: ClientContextMenuAction::ResetLayout,
            });
            items.push(ClientContextMenuItem {
                label: "Apply team config…".into(),
                action: ClientContextMenuAction::ApplyTeamConfig,
            });
            items.push(ClientContextMenuItem {
                label: "Restart agents…".into(),
                action: ClientContextMenuAction::RestartAgents,
            });
            items.push(ClientContextMenuItem {
                label: "Move to session…".into(),
                action: ClientContextMenuAction::MoveToSession,
            });
            if crate::client::session_switch::remote_client() {
                // A team on another machine: the MCP servers kept on this one.
                items.push(ClientContextMenuItem {
                    label: "MCP servers…".into(),
                    action: ClientContextMenuAction::LocalMcp,
                });
            }
        }
        if matches!(self.target, ClientContextMenuTarget::Workspace { .. }) {
            // Every space menu reaches the session list.
            items.push(ClientContextMenuItem {
                label: "Sessions…".into(),
                action: ClientContextMenuAction::OpenSessions,
            });
        }
        items
    }

    fn target_items(&self) -> Vec<ClientContextMenuItem> {
        use ClientContextMenuAction as Action;

        let item = |label: &'static str, action| ClientContextMenuItem {
            label: label.into(),
            action,
        };
        match &self.target {
            ClientContextMenuTarget::Workspace { is_git: false, .. } => {
                vec![item("Rename", Action::Rename), item("Close", Action::Close)]
            }
            ClientContextMenuTarget::Workspace {
                is_linked_worktree: false,
                has_worktree_children: false,
                ..
            } => vec![
                item("Rename", Action::Rename),
                item("Close", Action::Close),
                item("New branch…", Action::NewClone),
            ],
            ClientContextMenuTarget::Workspace {
                is_linked_worktree: true,
                clone,
                ..
            } => {
                let mut items = vec![item("Rename", Action::Rename), item("Close", Action::Close)];
                if clone.is_some() {
                    items.push(item("Close branch…", Action::CloseClone));
                }
                items
            }
            ClientContextMenuTarget::Workspace {
                has_worktree_children: true,
                close_group,
                collapsed,
                ..
            } => vec![
                item("Rename", Action::Rename),
                item(
                    if *close_group { "Close group" } else { "Close" },
                    Action::Close,
                ),
                item("New branch…", Action::NewClone),
                item(
                    if *collapsed { "Expand" } else { "Collapse" },
                    Action::ToggleGroup,
                ),
            ],
            ClientContextMenuTarget::Tab { .. } => vec![
                item("New tab", Action::NewTab),
                item("Rename", Action::Rename),
                item("Close", Action::Close),
            ],
            ClientContextMenuTarget::Pane {
                source_pane_id,
                has_manual_label,
                right_click_passthrough,
                jonggrang,
                quote,
                ..
            } => {
                let mut items = vec![];
                // The selection first: right after selecting, it is what the
                // user came for.
                if *quote && jonggrang.is_some() {
                    items.push(item("Send to lead…", Action::SendToLead));
                }
                items.push(item("Rename pane", Action::RenamePane));
                if *has_manual_label {
                    items.push(item("Clear pane name", Action::ClearPaneName));
                }
                if source_pane_id.is_some() {
                    items.push(item("Swap with focused pane", Action::SwapWithFocusedPane));
                }
                items.extend([
                    item("Split right", Action::SplitRight),
                    item("Split down", Action::SplitDown),
                    item("Zoom", Action::Zoom),
                    item("Move to tab ▸", Action::MoveToTab),
                    item(
                        if *right_click_passthrough {
                            "Use Candi right-click menu"
                        } else {
                            "Send right-clicks to pane"
                        },
                        Action::ToggleRightClickPassthrough,
                    ),
                    item("Close pane", Action::ClosePane),
                ]);
                if let Some(jonggrang) = jonggrang {
                    match jonggrang.board_hidden {
                        Some(true) => items.push(item("Show board", Action::UnhideBoard)),
                        Some(false) => {
                            items.push(item("Show board", Action::ShowBoard));
                            items.push(item("Hide board", Action::HideBoard));
                        }
                        None => items.push(item("Show board", Action::ShowBoard)),
                    }
                    if let Some(restart) = jonggrang.restart {
                        items.push(item("Restart pane", Action::RestartPane));
                        if restart.resume {
                            items.push(item(
                                "Restart pane (resume chat)",
                                Action::RestartPaneResume,
                            ));
                        }
                    }
                    if jonggrang.agent.is_some() {
                        items.push(item("Rename agent…", Action::RenameAgent));
                        items.push(item("Stop agent", Action::StopAgent));
                        if !jonggrang.hidden {
                            items.push(item("Hide agent pane", Action::HideAgent));
                        }
                    }
                    if !jonggrang.hidden_agents.is_empty() {
                        items.push(item("Hidden agents ▸", Action::HiddenAgents));
                    }
                    items.push(item("Add worker (claude)", Action::AddWorkerClaude));
                    items.push(item("Add worker (pi)", Action::AddWorkerPi));
                }
                items
            }
            ClientContextMenuTarget::HiddenAgents { agents, .. } => {
                let mut items = agents
                    .iter()
                    .enumerate()
                    .map(|(index, name)| ClientContextMenuItem {
                        label: format!("Show {name}").into(),
                        action: Action::ShowHiddenAgent(index),
                    })
                    .collect::<Vec<_>>();
                if agents.len() > 1 {
                    items.push(item("Show all", Action::ShowAllHiddenAgents));
                }
                items
            }
            ClientContextMenuTarget::MoveToTab { tabs, .. } => {
                let mut items = tabs
                    .iter()
                    .enumerate()
                    .map(|(index, (_, label))| ClientContextMenuItem {
                        label: label.clone().into(),
                        action: Action::MovePaneToTab(index),
                    })
                    .collect::<Vec<_>>();
                items.push(item("New tab", Action::MovePaneToNewTab));
                items
            }
            ClientContextMenuTarget::Sessions { view } => super::sessions::session_menu_items(view),
            ClientContextMenuTarget::SessionActions { entry } => {
                super::sessions::session_action_items(entry)
            }
            ClientContextMenuTarget::RestartAgents { working, .. } => vec![
                item("Idle agents only (safe)", Action::RestartIdleAgents),
                ClientContextMenuItem {
                    label: restart_all_label(*working).into(),
                    action: Action::RestartAllAgents,
                },
                item("Cancel", Action::Cancel),
            ],
            ClientContextMenuTarget::MoveToSession {
                sessions, loading, ..
            } => move_to_session_items(sessions, *loading),
        }
    }
}

/// "Move to session…": a row per other session (`●` running, `○`
/// stopped), "New session…", "Cancel".
pub(super) fn move_to_session_items(
    sessions: &[crate::api::schema::SessionEntryInfo],
    loading: bool,
) -> Vec<ClientContextMenuItem> {
    let mut items: Vec<ClientContextMenuItem> = sessions
        .iter()
        .enumerate()
        .map(|(index, entry)| ClientContextMenuItem {
            label: if entry.running {
                format!("● {}", entry.name).into()
            } else {
                format!("○ {} (stopped)", entry.name).into()
            },
            action: ClientContextMenuAction::MoveToSessionRow(index),
        })
        .collect();
    if loading && sessions.is_empty() {
        items.push(ClientContextMenuItem {
            label: "loading sessions…".into(),
            action: ClientContextMenuAction::SessionsInfo,
        });
    }
    items.push(ClientContextMenuItem {
        label: "New session…".into(),
        action: ClientContextMenuAction::MoveToNewSession,
    });
    items.push(ClientContextMenuItem {
        label: "Cancel".into(),
        action: ClientContextMenuAction::Cancel,
    });
    items
}

/// The "All agents" choice: how many working agents lose their context.
pub(super) fn restart_all_label(working: usize) -> String {
    match working {
        0 => "All agents (none is working)".to_owned(),
        1 => "All agents — 1 is working and loses its current context".to_owned(),
        n => format!("All agents — {n} are working and lose their current context"),
    }
}

impl ClientShellState {
    pub(super) fn open_workspace_context_menu(&mut self, workspace_id: String, x: u16, y: u16) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(workspace) = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
        else {
            return;
        };
        let worktree = workspace.worktree.as_ref();
        let has_worktree_children = worktree.is_some_and(|worktree| {
            !worktree.is_linked_worktree
                && snapshot.workspaces.iter().any(|candidate| {
                    candidate.worktree.as_ref().is_some_and(|candidate| {
                        candidate.key == worktree.key && candidate.is_linked_worktree
                    })
                })
        });
        let close_group = super::sidebar::workspace_close_is_group(snapshot, workspace);
        let collapsed = worktree.is_some_and(|worktree| {
            self.group_is_collapsed(&self.active_endpoint_id, &worktree.key)
        });
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let jonggrang = super::jonggrang::workspace_project(snapshot, &workspace_id, roots);
        let board_hidden = jonggrang
            .as_ref()
            .and_then(|_| super::jonggrang::board_hidden(snapshot, &workspace_id));
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Workspace {
                workspace_id,
                is_git: worktree.is_some() || workspace.branch.is_some(),
                is_linked_worktree: worktree.is_some_and(|worktree| worktree.is_linked_worktree),
                has_worktree_children,
                close_group,
                collapsed,
                cwd: workspace.new_workspace_cwd.clone(),
                clone: super::jonggrang::clone_target(
                    workspace.branch.as_deref(),
                    &workspace.new_workspace_cwd,
                    worktree.is_some_and(|worktree| worktree.is_linked_worktree),
                ),
                jonggrang,
                board_hidden,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn open_tab_context_menu(&mut self, tab_id: String, x: u16, y: u16) {
        let Some(tab) = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.tabs.iter().find(|tab| tab.tab_id == tab_id))
        else {
            return;
        };
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Tab {
                tab_id,
                workspace_id: tab.workspace_id.clone(),
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn open_pane_context_menu(&mut self, pane_id: String, x: u16, y: u16) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane) = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id) else {
            return;
        };
        let source_pane_id = snapshot
            .focused_pane_id
            .clone()
            .filter(|focused| focused != &pane_id);
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let jonggrang =
            super::jonggrang::pane_context(snapshot, &pane_id, &self.jonggrang_ledgers, roots);
        // A project the server has not reported yet appears when it answers.
        self.jonggrang_root_refresh
            .extend(super::jonggrang::pane_dirs(pane).map(str::to_owned));
        if let Some(context) = &jonggrang {
            // Hidden agents only the server's ledger knows arrive with its answer.
            self.jonggrang_ledger_refresh
                .retain(|root| root != &context.root);
            self.jonggrang_ledger_refresh.push(context.root.clone());
        }
        let quote = self.can_quote(&pane_id);
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Pane {
                pane_id,
                workspace_id: pane.workspace_id.clone(),
                source_pane_id,
                has_manual_label: pane.label.is_some(),
                right_click_passthrough: pane.right_click_passthrough,
                jonggrang,
                quote,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn move_context_menu_selection(&mut self, delta: isize) {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() else {
            return;
        };
        let item_count = menu.items().len();
        if item_count == 0 {
            return;
        }
        menu.highlighted = (menu.highlighted as isize + delta)
            .clamp(0, item_count.saturating_sub(1) as isize) as usize;
    }

    pub(super) fn activate_context_menu_item(
        &mut self,
        index: usize,
        outcome: &mut ClientShellInput,
    ) {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.take() else {
            return;
        };
        let Some(action) = menu.items().get(index).map(|item| item.action) else {
            outcome.repaint = true;
            return;
        };
        if action == ClientContextMenuAction::OpenSessions {
            self.open_sessions_overlay(outcome);
            return;
        }
        if action == ClientContextMenuAction::LocalMcp {
            self.open_local_mcp(outcome);
            return;
        }
        if let (
            ClientContextMenuAction::ResetLayout,
            ClientContextMenuTarget::Workspace {
                jonggrang: Some(root),
                ..
            },
        ) = (action, &menu.target)
        {
            let confirm = super::jonggrang::JonggrangConfirm::reset_layout(root.clone());
            self.preview_jonggrang(confirm, outcome);
            return;
        }
        if let (
            ClientContextMenuAction::ApplyTeamConfig,
            ClientContextMenuTarget::Workspace {
                jonggrang: Some(root),
                ..
            },
        ) = (action, &menu.target)
        {
            let confirm = super::jonggrang::JonggrangConfirm::apply_team(root.clone());
            self.preview_jonggrang(confirm, outcome);
            return;
        }
        if let (
            ClientContextMenuAction::HideBoard | ClientContextMenuAction::UnhideBoard,
            ClientContextMenuTarget::Workspace {
                jonggrang: Some(root),
                ..
            },
        ) = (action, &menu.target)
        {
            let verb = if action == ClientContextMenuAction::HideBoard {
                "hide"
            } else {
                "show"
            };
            self.run_jonggrang(root.clone(), super::jonggrang::board_args(verb), outcome);
            outcome.repaint = true;
            return;
        }
        if let (
            ClientContextMenuAction::RestartAgents,
            ClientContextMenuTarget::Workspace {
                jonggrang: Some(root),
                ..
            },
        ) = (action, &menu.target)
        {
            self.ask_restart_agents(root.clone(), outcome);
            return;
        }
        if let (
            ClientContextMenuAction::MoveToSession,
            ClientContextMenuTarget::Workspace {
                jonggrang: Some(root),
                ..
            },
        ) = (action, &menu.target)
        {
            self.open_move_to_session(root.clone(), outcome);
            return;
        }
        if let ClientContextMenuTarget::MoveToSession { root, sessions, .. } = &menu.target {
            match action {
                ClientContextMenuAction::MoveToSessionRow(index) => {
                    if let Some(entry) = sessions.get(index) {
                        let name = entry.name.clone();
                        self.preview_move_session(root.clone(), &name, outcome);
                    }
                }
                ClientContextMenuAction::MoveToNewSession => {
                    self.prompt_move_to_new_session(root.clone());
                }
                ClientContextMenuAction::SessionsInfo => {
                    // The loading line: keep the list open.
                    self.overlay = Some(ClientShellOverlay::ContextMenu(menu));
                }
                _ => {}
            }
            outcome.repaint = true;
            return;
        }
        if let ClientContextMenuTarget::RestartAgents { root, .. } = &menu.target {
            // The lead is never restarted from the menu (no --include-lead).
            let all = match action {
                ClientContextMenuAction::RestartIdleAgents => Some(false),
                ClientContextMenuAction::RestartAllAgents => Some(true),
                _ => None,
            };
            if let Some(all) = all {
                let confirm = super::jonggrang::JonggrangConfirm::restart_agents(root.clone(), all);
                self.preview_jonggrang(confirm, outcome);
            }
            outcome.repaint = true;
            return;
        }
        let origin = (menu.x, menu.y);
        match menu.target {
            // Handled above.
            ClientContextMenuTarget::RestartAgents { .. }
            | ClientContextMenuTarget::MoveToSession { .. } => {}
            target @ (ClientContextMenuTarget::Sessions { .. }
            | ClientContextMenuTarget::SessionActions { .. }) => {
                self.activate_sessions_action(target, origin, action, outcome);
            }
            ClientContextMenuTarget::Workspace {
                workspace_id,
                close_group,
                cwd,
                clone,
                ..
            } => self.activate_workspace_context_action(
                workspace_id,
                close_group,
                (cwd, clone),
                action,
                outcome,
            ),
            ClientContextMenuTarget::Tab {
                tab_id,
                workspace_id,
            } => self.activate_tab_context_action(tab_id, workspace_id, action, outcome),
            ClientContextMenuTarget::Pane {
                pane_id,
                workspace_id,
                source_pane_id,
                right_click_passthrough,
                jonggrang,
                ..
            } => {
                if let Some(jonggrang) = jonggrang.filter(|_| {
                    matches!(
                        action,
                        ClientContextMenuAction::ShowBoard
                            | ClientContextMenuAction::HideBoard
                            | ClientContextMenuAction::UnhideBoard
                            | ClientContextMenuAction::RenameAgent
                            | ClientContextMenuAction::StopAgent
                            | ClientContextMenuAction::AddWorkerClaude
                            | ClientContextMenuAction::AddWorkerPi
                            | ClientContextMenuAction::HideAgent
                            | ClientContextMenuAction::RestartPane
                            | ClientContextMenuAction::RestartPaneResume
                            | ClientContextMenuAction::HiddenAgents
                            | ClientContextMenuAction::SendToLead
                    )
                }) {
                    self.activate_jonggrang_context_action(pane_id, jonggrang, action, outcome);
                } else {
                    self.activate_pane_context_action(
                        pane_id,
                        workspace_id,
                        source_pane_id,
                        right_click_passthrough,
                        action,
                        outcome,
                    )
                }
            }
            ClientContextMenuTarget::HiddenAgents { root, agents } => {
                self.activate_hidden_agents_action(root, agents, action, outcome)
            }
            ClientContextMenuTarget::MoveToTab {
                pane_id,
                workspace_id,
                tabs,
                new_tab_label,
            } => {
                self.activate_move_to_tab_action(
                    pane_id,
                    workspace_id,
                    tabs,
                    new_tab_label,
                    action,
                    outcome,
                );
            }
        }
        outcome.repaint = true;
    }

    /// The "Move to tab ▸" picker for `pane_id`: the other tabs of its
    /// workspace (never jonggrang's `hidden` parking tab) plus "New tab".
    pub(super) fn open_move_to_tab_menu(&mut self, pane_id: String, x: u16, y: u16) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane) = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id) else {
            return;
        };
        let tabs = snapshot
            .tabs
            .iter()
            .filter(|tab| {
                tab.workspace_id == pane.workspace_id
                    && tab.tab_id != pane.tab_id
                    && tab.label != "hidden"
            })
            .map(|tab| (tab.tab_id.clone(), tab.label.clone()))
            .collect();
        let new_tab_label = pane
            .label
            .clone()
            .or_else(|| pane.title.clone())
            .filter(|label| !label.trim().is_empty());
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::MoveToTab {
                workspace_id: pane.workspace_id.clone(),
                pane_id,
                tabs,
                new_tab_label,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    /// Moves the pane with `pane.move`. The server focuses the moved pane
    /// (`focus: true`) and closes the source tab if the move empties it.
    fn activate_move_to_tab_action(
        &mut self,
        pane_id: String,
        workspace_id: String,
        tabs: Vec<(String, String)>,
        new_tab_label: Option<String>,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::api::schema::{Method, PaneMoveDestination, PaneMoveParams, SplitDirection};

        let destination = match action {
            ClientContextMenuAction::MovePaneToTab(index) => match tabs.into_iter().nth(index) {
                Some((tab_id, _)) => PaneMoveDestination::Tab {
                    tab_id,
                    target_pane_id: None,
                    split: SplitDirection::Right,
                    ratio: None,
                },
                None => return,
            },
            ClientContextMenuAction::MovePaneToNewTab => PaneMoveDestination::NewTab {
                workspace_id: Some(workspace_id),
                label: new_tab_label,
            },
            _ => return,
        };
        self.push_endpoint_method(
            Method::PaneMove(PaneMoveParams {
                pane_id,
                destination,
                focus: true,
            }),
            outcome,
        );
    }

    fn activate_workspace_context_action(
        &mut self,
        workspace_id: String,
        close_group: bool,
        (cwd, clone): (String, Option<super::jonggrang::CloneTarget>),
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        match action {
            ClientContextMenuAction::Rename => {
                let label = self
                    .snapshot
                    .as_deref()
                    .and_then(|snapshot| {
                        snapshot
                            .workspaces
                            .iter()
                            .find(|workspace| workspace.workspace_id == workspace_id)
                    })
                    .map(|workspace| workspace.label.clone());
                if let Some(label) = label {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename workspace",
                        input: TextEditor::new(&label, false),
                        target: ClientRenameTarget::Workspace { workspace_id },
                    }));
                }
            }
            ClientContextMenuAction::Close => {
                self.request_workspace_close(workspace_id, Some(close_group), outcome);
            }
            ClientContextMenuAction::NewClone => self.prompt_new_clone(cwd),
            ClientContextMenuAction::CloseClone => {
                if let Some(target) = clone {
                    self.confirm_close_clone(target);
                }
            }
            ClientContextMenuAction::ToggleGroup => {
                let key = self.snapshot.as_deref().and_then(|snapshot| {
                    snapshot
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.workspace_id == workspace_id)
                        .and_then(|workspace| workspace.worktree.as_ref())
                        .map(|worktree| worktree.key.clone())
                });
                if let Some(key) = key {
                    let endpoint_id = self.active_endpoint_id.clone();
                    self.toggle_collapsed_group(&endpoint_id, key);
                    self.persist_chrome_preferences(outcome);
                }
            }
            _ => {}
        }
    }

    fn activate_tab_context_action(
        &mut self,
        tab_id: String,
        workspace_id: String,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::api::schema::{Method, TabTarget};

        self.push_endpoint_method(
            Method::TabFocus(TabTarget {
                tab_id: tab_id.clone(),
            }),
            outcome,
        );
        match action {
            ClientContextMenuAction::NewTab => {
                if self.config.prompt_new_tab_name {
                    let default_name = (self
                        .snapshot
                        .as_deref()
                        .map(|snapshot| {
                            snapshot
                                .tabs
                                .iter()
                                .filter(|tab| tab.workspace_id == workspace_id)
                                .count()
                        })
                        .unwrap_or(0)
                        + 1)
                    .to_string();
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "new tab",
                        input: TextEditor::new(&default_name, true),
                        target: ClientRenameTarget::NewTab {
                            workspace_id,
                            default_name,
                        },
                    }));
                } else {
                    self.push_endpoint_method(
                        Method::TabCreate(crate::api::schema::TabCreateParams {
                            workspace_id: Some(workspace_id),
                            cwd: None,
                            focus: true,
                            label: None,
                            env: Default::default(),
                        }),
                        outcome,
                    );
                }
            }
            ClientContextMenuAction::Rename => {
                let tab = self
                    .snapshot
                    .as_deref()
                    .and_then(|snapshot| snapshot.tabs.iter().find(|tab| tab.tab_id == tab_id));
                if let Some(tab) = tab {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename tab",
                        input: TextEditor::new(&tab.label, false),
                        target: ClientRenameTarget::Tab {
                            tab_id,
                            auto_name: !tab.custom_label,
                            original_name: tab.label.clone(),
                        },
                    }));
                }
            }
            ClientContextMenuAction::Close => {
                self.request_tab_close(tab_id, outcome);
            }
            _ => {}
        }
    }

    fn activate_pane_context_action(
        &mut self,
        pane_id: String,
        workspace_id: String,
        source_pane_id: Option<String>,
        right_click_passthrough: bool,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::api::schema::{
            Method, PaneInputSetParams, PaneRenameParams, PaneRightClickTarget, PaneSplitParams,
            PaneSwapParams, PaneTarget, PaneZoomMode, PaneZoomParams, SplitDirection,
        };

        match action {
            ClientContextMenuAction::RenamePane => {
                let label = self.snapshot.as_deref().and_then(|snapshot| {
                    snapshot
                        .panes
                        .iter()
                        .find(|pane| pane.pane_id == pane_id)
                        .and_then(|pane| pane.label.clone())
                });
                self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                    title: "rename pane",
                    input: TextEditor::new(label.as_deref().unwrap_or_default(), label.is_none()),
                    target: ClientRenameTarget::Pane { pane_id },
                }));
            }
            ClientContextMenuAction::ClearPaneName => self.push_endpoint_method(
                Method::PaneRename(PaneRenameParams {
                    pane_id,
                    label: None,
                }),
                outcome,
            ),
            ClientContextMenuAction::SwapWithFocusedPane => {
                if let Some(source_pane_id) = source_pane_id {
                    self.push_endpoint_method(
                        Method::PaneSwap(PaneSwapParams {
                            pane_id: None,
                            direction: None,
                            source_pane_id: Some(source_pane_id.clone()),
                            target_pane_id: Some(pane_id),
                        }),
                        outcome,
                    );
                    self.push_endpoint_method(
                        Method::PaneFocus(PaneTarget {
                            pane_id: source_pane_id,
                        }),
                        outcome,
                    );
                }
            }
            ClientContextMenuAction::SplitRight | ClientContextMenuAction::SplitDown => {
                self.push_endpoint_method(
                    Method::PaneSplit(PaneSplitParams {
                        workspace_id: Some(workspace_id),
                        target_pane_id: Some(pane_id),
                        direction: if action == ClientContextMenuAction::SplitRight {
                            SplitDirection::Right
                        } else {
                            SplitDirection::Down
                        },
                        ratio: None,
                        cwd: None,
                        focus: true,
                        right_click: Default::default(),
                        env: Default::default(),
                    }),
                    outcome,
                );
            }
            ClientContextMenuAction::Zoom => self.push_endpoint_method(
                Method::PaneZoom(PaneZoomParams {
                    pane_id: Some(pane_id),
                    mode: PaneZoomMode::Toggle,
                }),
                outcome,
            ),
            ClientContextMenuAction::ToggleRightClickPassthrough => self.push_endpoint_method(
                Method::PaneInputSet(PaneInputSetParams {
                    pane_id,
                    right_click: if right_click_passthrough {
                        PaneRightClickTarget::Candi
                    } else {
                        PaneRightClickTarget::Pane
                    },
                }),
                outcome,
            ),
            ClientContextMenuAction::ClosePane => self.request_pane_close(pane_id, outcome),
            ClientContextMenuAction::MoveToTab => {
                let (x, y) = self.pane_menu_origin(&pane_id);
                self.open_move_to_tab_menu(pane_id, x, y);
            }
            _ => {}
        }
    }

    fn activate_jonggrang_context_action(
        &mut self,
        pane_id: String,
        jonggrang: super::jonggrang::JonggrangPane,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        let add_worker = |harness: &str| {
            ["agent", "add", "--role", "worker", "--harness", harness]
                .map(str::to_owned)
                .to_vec()
        };
        match action {
            ClientContextMenuAction::SendToLead => self.quote_pane(pane_id, outcome),
            ClientContextMenuAction::ShowBoard => self.show_board(Some(pane_id), outcome),
            ClientContextMenuAction::HideBoard => self.run_jonggrang(
                jonggrang.root,
                super::jonggrang::board_args("hide"),
                outcome,
            ),
            ClientContextMenuAction::UnhideBoard => self.run_jonggrang(
                jonggrang.root,
                super::jonggrang::board_args("show"),
                outcome,
            ),
            ClientContextMenuAction::RenameAgent => {
                if let Some(name) = jonggrang.agent {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename agent",
                        input: TextEditor::new(&name, false),
                        target: ClientRenameTarget::Agent {
                            root: jonggrang.root,
                            name,
                        },
                    }));
                }
            }
            ClientContextMenuAction::StopAgent => {
                if let Some(name) = jonggrang.agent.clone() {
                    self.overlay = Some(ClientShellOverlay::ConfirmClose(
                        ClientConfirmCloseOverlay {
                            workspace_id: String::new(),
                            close_group: false,
                            tab_target: None,
                            title: format!("Stop agent {name}?"),
                            detail: "Closes its pane; its task goes back to the queue.".to_owned(),
                            stop_agent: Some(jonggrang),
                            close_clone: None,
                            session_action: None,
                            jonggrang_confirm: None,
                            clipboard_write: None,
                        },
                    ));
                }
            }
            ClientContextMenuAction::AddWorkerClaude => {
                self.run_jonggrang(jonggrang.root, add_worker("claude"), outcome)
            }
            ClientContextMenuAction::AddWorkerPi => {
                self.run_jonggrang(jonggrang.root, add_worker("pi"), outcome)
            }
            ClientContextMenuAction::HideAgent => {
                if let Some(name) = jonggrang.agent {
                    self.run_jonggrang(
                        jonggrang.root,
                        vec!["agent".into(), "hide".into(), name],
                        outcome,
                    );
                }
            }
            ClientContextMenuAction::RestartPane | ClientContextMenuAction::RestartPaneResume => {
                // The plan first: it runs at once when the program already
                // quit to a shell, else a confirm says what is lost.
                let resume = action == ClientContextMenuAction::RestartPaneResume;
                let confirm = super::jonggrang::JonggrangConfirm::restart_pane(
                    jonggrang.root,
                    pane_id,
                    resume,
                );
                self.preview_jonggrang(confirm, outcome);
            }
            ClientContextMenuAction::HiddenAgents => {
                let (x, y) = self.pane_menu_origin(&pane_id);
                self.open_hidden_agents_menu(jonggrang.root, jonggrang.hidden_agents, x, y);
            }
            _ => {}
        }
    }

    fn activate_hidden_agents_action(
        &mut self,
        root: String,
        agents: Vec<String>,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        let args = match action {
            ClientContextMenuAction::ShowHiddenAgent(index) => {
                match agents.into_iter().nth(index) {
                    Some(name) => vec!["agent".into(), "show".into(), name],
                    None => return,
                }
            }
            ClientContextMenuAction::ShowAllHiddenAgents => {
                vec!["agent".into(), "show".into(), "--all".into()]
            }
            _ => return,
        };
        self.run_jonggrang(root, args, outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::snapshot;
    use super::*;
    use crate::api::schema::{Method, PaneMoveDestination, SplitDirection};

    fn tab(tab_id: &str, workspace_id: &str, label: &str) -> ClientShellTab {
        ClientShellTab {
            tab_id: tab_id.into(),
            workspace_id: workspace_id.into(),
            number: 1,
            label: label.into(),
            custom_label: true,
            zoomed: false,
            focused: false,
            agent_status: crate::api::schema::AgentStatus::Idle,
        }
    }

    /// pane_1 (labeled "board") lives in tab_1 of ws_1, beside tabs "2",
    /// "hidden" and a tab of another workspace.
    fn state() -> ClientShellState {
        let mut snap = snapshot();
        snap.panes[0].label = Some("board".into());
        snap.tabs.push(tab("tab_2", "ws_1", "2"));
        snap.tabs.push(tab("tab_h", "ws_1", "hidden"));
        snap.tabs.push(tab("tab_x", "ws_2", "elsewhere"));
        let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
        state.set_snapshot(Box::new(snap));
        state
    }

    fn labels(state: &ClientShellState) -> Vec<String> {
        let Some(ClientShellOverlay::ContextMenu(menu)) = &state.overlay else {
            panic!("expected a context menu");
        };
        menu.items()
            .into_iter()
            .map(|i| i.label.into_owned())
            .collect()
    }

    fn activate(state: &mut ClientShellState, label: &str) -> ClientShellInput {
        let index = labels(state)
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("no {label:?} in {:?}", labels(state)));
        let mut outcome = ClientShellInput::default();
        state.activate_context_menu_item(index, &mut outcome);
        outcome
    }

    fn pane_moves(outcome: &ClientShellInput) -> Vec<crate::api::schema::PaneMoveParams> {
        outcome
            .actions
            .iter()
            .filter_map(|action| match action {
                ClientShellAction::Endpoint { request, .. } => match &request.method {
                    Method::PaneMove(params) => Some(params.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    fn open_picker(state: &mut ClientShellState) {
        state.open_pane_context_menu("pane_1".into(), 3, 3);
        let outcome = activate(state, "Move to tab ▸");
        assert!(outcome.actions.is_empty());
    }

    #[test]
    fn move_to_tab_lists_other_tabs_of_the_workspace_but_not_hidden() {
        let mut state = state();
        open_picker(&mut state);
        assert_eq!(labels(&state), ["2", "New tab"]);
    }

    #[test]
    fn move_to_existing_tab_moves_and_focuses_the_pane() {
        let mut state = state();
        open_picker(&mut state);
        let outcome = activate(&mut state, "2");
        let moves = pane_moves(&outcome);
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].pane_id, "pane_1");
        assert!(moves[0].focus, "focus follows the pane");
        assert_eq!(
            moves[0].destination,
            PaneMoveDestination::Tab {
                tab_id: "tab_2".into(),
                target_pane_id: None,
                split: SplitDirection::Right,
                ratio: None,
            }
        );
        assert!(state.overlay.is_none());
    }

    #[test]
    fn move_to_new_tab_names_it_after_the_pane() {
        let mut state = state();
        open_picker(&mut state);
        let moves = pane_moves(&activate(&mut state, "New tab"));
        assert_eq!(moves.len(), 1);
        assert!(moves[0].focus);
        assert_eq!(
            moves[0].destination,
            PaneMoveDestination::NewTab {
                workspace_id: Some("ws_1".into()),
                label: Some("board".into()),
            }
        );
    }

    #[test]
    fn move_to_new_tab_falls_back_to_title_then_server_default() {
        let mut state = state();
        let mut snap = state.snapshot.as_deref().unwrap().clone();
        snap.panes[0].label = None;
        snap.panes[0].title = Some("board".into());
        state.set_snapshot(Box::new(snap.clone()));
        open_picker(&mut state);
        let moves = pane_moves(&activate(&mut state, "New tab"));
        assert!(matches!(
            &moves[0].destination,
            PaneMoveDestination::NewTab { label: Some(l), .. } if l == "board"
        ));

        snap.panes[0].title = None;
        state.set_snapshot(Box::new(snap));
        open_picker(&mut state);
        let moves = pane_moves(&activate(&mut state, "New tab"));
        assert!(matches!(
            &moves[0].destination,
            PaneMoveDestination::NewTab { label: None, .. }
        ));
    }

    #[test]
    fn alone_in_its_workspace_the_picker_offers_only_a_new_tab() {
        let mut state = state();
        let mut snap = state.snapshot.as_deref().unwrap().clone();
        snap.tabs.retain(|tab| tab.tab_id != "tab_2");
        state.set_snapshot(Box::new(snap));
        open_picker(&mut state);
        assert_eq!(labels(&state), ["New tab"]);
    }
}
