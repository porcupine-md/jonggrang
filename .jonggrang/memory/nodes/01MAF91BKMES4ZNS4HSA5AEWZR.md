---
id: 01MAF91BKMES4ZNS4HSA5AEWZR
kind: decision
title: Pane menu "Move to tab ▸" is a MoveToTab submenu sending pane.move {focus:true}
about:
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/state.rs
links: []
supersedes: []
by:
  agent: a7
  task: t10
  branch: master
created: 2026-12-22T16:23:31Z
---

ClientContextMenuTarget::MoveToTab {pane_id, workspace_id, tabs:(id,label), new_tab_label}; actions MoveToTab / MovePaneToTab(index) / MovePaneToNewTab handled in context_menu.rs. Lists same-workspace tabs except the current one and the jonggrang `hidden` tab. The server's pane.move focuses the moved pane and closes an emptied source tab, so the client does nothing else. New tab label = pane label, else title, else server default.
