---
id: 01MAF9FAJT0EGNEZZB779R81FJ
kind: convention
title: 'New agents join Team::agents_tab(), never a kind: board tab'
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/globalsetup.rs
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a9
  task: t11
  branch: master
created: 2026-12-22T16:31:09Z
---

agents_tab() is the agents tab with board: right|bottom, else the first agents tab. agent add's default, autoscale (adds with no --tab), --lead/--workers, and a gone home-tab fallback must use it. Setup's board choice is right|bottom|tab (own and own-tab are aliases); tab writes a tab named board.
