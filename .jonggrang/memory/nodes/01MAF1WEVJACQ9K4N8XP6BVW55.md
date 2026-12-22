---
id: 01MAF1WEVJACQ9K4N8XP6BVW55
kind: convention
title: Context menu item labels are Cow<'static, str>
about:
- candi/src/client/shell/context_menu.rs
- candi/src/client/shell/state.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: candi-hide-menu-keys
  branch: master
created: 2026-12-22T14:18:31Z
---

ClientContextMenuItem.label is a Cow so menus can list dynamic names (the hidden-agents picker). Static items still use item("…", action). Index-based actions (ShowHiddenAgent(usize)) keep ClientContextMenuAction Copy.
