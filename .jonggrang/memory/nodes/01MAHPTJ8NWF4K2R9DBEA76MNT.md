---
id: 01MAHPTJ8NWF4K2R9DBEA76MNT
kind: decision
title: Placement tabs are synthetic TabSpecs in an augmented Team (placement::live_team/augment); never saved
about:
- crates/jg-cli/src/placement.rs
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/relayout.rs
links: []
supersedes: []
by:
  agent: a11
  task: agent-tab-placement
  branch: master
created: 2026-12-23T15:02:58Z
---

home_tab checks placement first. Use placement::live_team(p) (not Team::load) wherever running agents are laid out, hidden or shown, or derived tabs are missing. Team::compacted() drops synthetic tabs, so saves never write them.
