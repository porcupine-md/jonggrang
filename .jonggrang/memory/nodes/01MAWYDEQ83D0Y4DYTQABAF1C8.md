---
id: 01MAWYDEQ83D0Y4DYTQABAF1C8
kind: gotcha
title: Any code that opens a board pane must write it to runtime.json board_pane
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a50
  task: new-tab-kind
  branch: master
created: 2026-12-27T23:47:15Z
---

`jonggrang board` has no lock and always runs the orchestrator; reuse, board hide/show, compact, relayout and Restart pane all find the board only via runtime.json board_pane. Write it (keep other keys) before starting the board, as placement/reset.rs and newtab.rs record_board_pane do.
