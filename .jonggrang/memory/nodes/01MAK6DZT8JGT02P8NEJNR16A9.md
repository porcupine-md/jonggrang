---
id: 01MAK6DZT8JGT02P8NEJNR16A9
kind: gotcha
title: agentcmd::add refuses a name the team file lists but the ledger lacks
about:
- crates/jg-cli/src/agentcmd.rs
- crates/jg-cli/src/team/**
links: []
supersedes: []
by:
  agent: a11
  task: team-apply-config
  branch: master
created: 2026-12-24T04:54:57Z
---

add bails 'agent name X is taken' when team.agents has X, so it cannot start a file agent that never ran. team apply starts those itself (assign_ids + agentcmd::launch + hide_new + relayout); use that path, not add.
