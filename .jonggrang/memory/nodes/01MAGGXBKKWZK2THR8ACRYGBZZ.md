---
id: 01MAGGXBKKWZK2THR8ACRYGBZZ
kind: gotcha
title: Shell tests in jonggrang_board.rs need a fake jonggrang.root answer before menus show jonggrang items
about:
- candi/src/client/shell/tests/**
links: []
supersedes: []
by:
  agent: a6
  task: shell-remote-root
  branch: master
created: 2026-12-23T04:00:23Z
---

state_with() there calls serve_roots(), which ticks and answers jonggrang.root from the test's temp dirs. A test that builds its own ClientShellState or changes the snapshot must answer again, or pass roots_of(&snap) to the free functions. Otherwise every pane counts as outside a project. clone_menu.rs's requests() helper filters out jonggrang.root lookups.
