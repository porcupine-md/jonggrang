---
id: 01MAF9Q1XVJGEK8YTQXDA0CKMT
kind: decision
title: agent show recreates a gone home tab, else uses agents_tab()
about:
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a8
  task: t8
  branch: master
created: 2026-12-22T16:35:22Z
---

place_back moves the pane into the home tab in any workspace. If that tab is gone or has no pane to split, it pane.move's the pane into a new tab labelled with the home name (no extra shell pane). If candi refuses, it places the pane in Team::agents_tab() — never a kind: board tab — and relayouts that tab. park_hidden reuses a hidden tab in another workspace when that tab has a pane to split.
