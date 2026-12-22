---
id: 01MAF1WEVH6MH1JCXQV7HCR5SQ
kind: decision
title: 'candi jonggrang keys: a board, i hide, I hidden picker, m/shift+F10/Menu pane menu'
about:
- candi/src/client/shell/**
- candi/src/config/**
- candi/src/input/**
links: []
supersedes: []
by:
  agent: worker-1
  task: candi-hide-menu-keys
  branch: master
created: 2026-12-22T14:18:31Z
---

Defaults: hide_agent prefix+i, show_hidden_agent prefix+shift+i, pane_menu [prefix+m, shift+f10, menu]; all appear in the hint bar and cheat sheet. Hidden agents are agents whose tab label is "hidden" (jonggrang parks them there) and whose pane is in the same project. The picker is a ClientContextMenuTarget::HiddenAgents menu running `jonggrang agent show <name>` or `--all`. The keyboard pane menu opens at the pane's inner_rect + (1,1). Key name "menu" parses to KeyCode::Menu; legacy CSI 29~ (also with modifiers) maps to Menu.
