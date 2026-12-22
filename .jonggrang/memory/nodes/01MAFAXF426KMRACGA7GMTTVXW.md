---
id: 01MAFAXF426KMRACGA7GMTTVXW
kind: gotcha
title: New Team fields also need the literal in globalsetup.rs Answers::to_team
about:
- crates/jg-cli/src/team.rs
- crates/jg-cli/src/globalsetup.rs
links: []
supersedes: []
by:
  agent: a6
  task: cli-scaffold-c
  branch: master
created: 2026-12-22T16:56:21Z
---

Team has no Default; globalsetup.rs builds it with a struct literal, so any new Team field breaks compilation there until it is set (currently automations: Default::default()).
