---
id: 01MAEXQAP4BFSBD90SF9ZKC8S7
kind: convention
title: Board agent keys are a x n y and [ ]
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: worker-2
  task: board-team-keys
  branch: master
created: 2026-12-22T13:05:48Z
---

On the board, [ and ] select an agent (marked ▸). a opens an add form (role, harness, name, tab) that calls agentcmd::add with save. x confirms then agentcmd::stop. n renames via rename::run_with with save. y cycles that agent's tab preset (rows, columns, grid, main-top, main-left) through relayout::run_with with save. Those four keys are in the hint bar; it wraps at 60 columns and no longer fits on one 140-column line.
