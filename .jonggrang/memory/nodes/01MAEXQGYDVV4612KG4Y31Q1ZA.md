---
id: 01MAEXQGYDVV4612KG4Y31Q1ZA
kind: convention
title: Board agent keys are a x n y and brackets
about:
- crates/jg-cli/src/tui.rs
- crates/jg-cli/src/snapshots/**
links: []
supersedes: []
by:
  agent: worker-2
  task: board-team-keys
  branch: master
created: 2026-12-22T13:05:55Z
---

Board keys: [ ] select an agent (▸). a adds (agentcmd::add, save), x stops after confirm (agentcmd::stop), n renames (rename::run_with, save), y cycles that tab's preset via relayout::run_with (rows, columns, grid, main-top, main-left, save). Hint bar wraps at 60 columns and is two lines at 140.
