---
id: 01MAP26VXEPB3MX4S0G6XX64VR
kind: gotcha
title: Regenerated TUI snapshots join your commit only if the Bash command names their paths
about:
- crates/jg-cli/src/snapshots/**
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a12
  task: cost-summary
  branch: master
created: 2026-12-25T07:38:53Z
---

TUI snapshots live in crates/jg-cli/src/snapshots/. A cargo run that rewrites them is not attributed to your task. lease_extend the glob, reset the files to HEAD, then regenerate in a Bash command that names each path. Otherwise the commit leaves them out and everyone's tui tests fail.
