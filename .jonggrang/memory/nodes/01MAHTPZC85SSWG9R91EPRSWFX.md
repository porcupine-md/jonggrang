---
id: 01MAHTPZC85SSWG9R91EPRSWFX
kind: decision
title: Tab order is one sorted placement block after the main tab; with_tabs re-sorts existing synthetic tabs too
about:
- crates/jg-cli/src/placement.rs
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a11
  task: fix-tab-order
  branch: master
created: 2026-12-23T16:10:54Z
---

with_tabs(team, agents, extra) removes existing synthetic tabs it has a key for (the agents' own tabs, workers/reviewers role tabs, extra runtime tabs) and re-inserts all of them sorted by (class, number, name) right after the main tab. Team-file tabs (synthetic=false) stay where they are. Anyone adding a placement tab must pass ALL placed agents (placement::placed_agents) to with_tabs/ensure_tab: a call that names only the new agent puts it first. A name without a trailing number ranks as 1.
