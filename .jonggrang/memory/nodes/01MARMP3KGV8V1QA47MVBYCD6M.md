---
id: 01MARMP3KGV8V1QA47MVBYCD6M
kind: convention
title: 'Sidebar team summary: workspace token jonggrang_team, appended as its own space row'
about:
- candi/src/ui/sidebar/**
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a30
  task: toggle-board
  branch: master
created: 2026-12-26T07:40:15Z
---

ui/sidebar/tokens.rs space_rows appends $jonggrang_team as an extra row unless the configured rows place it. The board's Engine publishes it each round via placement::board::publish_summary (null clears it).
