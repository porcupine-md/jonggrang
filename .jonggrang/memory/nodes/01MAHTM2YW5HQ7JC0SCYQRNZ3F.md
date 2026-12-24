---
id: 01MAHTM2YW5HQ7JC0SCYQRNZ3F
kind: decision
title: compact decides per agent from placement::of, never from team.placement alone
about:
- crates/jg-cli/src/compact.rs
- crates/jg-cli/src/agentcmd*
links: []
supersedes: []
by:
  agent: a13
  task: fix-compact-live-placement
  branch: master
created: 2026-12-23T16:09:20Z
---

Agents whose live placement is tab (ledger override placement.agent.<id> from agent place / agent add, else team file) are never hidden by compact on or hide_new. Nothing left to hide + any tab-placed agent => no-op (state not saved, board not moved). compact.rs has its own to_hide filter mirroring agentcmd::hide_visible; keep them in sync.
