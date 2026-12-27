---
id: 01MAWY72Z1FF2MNP8NZSV795QS
kind: decision
title: '`jonggrang tab new board` never starts a second board: it shows/focuses the running one'
about:
- crates/jg-cli/src/newtab.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a50
  task: new-tab-kind
  branch: master
created: 2026-12-27T23:43:47Z
---

Every `jonggrang board` runs Engine ticks (an orchestrator). newtab.rs checks runtime.json board_pane alive, runs placement::board::show if hidden and focuses it. Only with no live board does it open a board tab (recorded as pane.launch viewer).
