---
id: 01MAGPZYHWRHKYG2389ZVS503H
kind: decision
title: pane_run and typing into non-own panes are lead only; pane.owner meta no longer grants send
about:
- crates/jg-cli/src/pane.rs
- crates/jg-mcp/src/tools_pane.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a11
  task: pane-guard-holes
  branch: master
created: 2026-12-23T05:46:40Z
---

A pane opened with pane run is a plain shell that no hook (bash guard, lease guard) watches, so a worker could write other tasks' leased files there. Workers and the reviewer: list/read/wait anywhere in the space, send/keys only to their own agent pane.
