---
id: 01MB8TXG9NQFH77M5ZX8ZF5NQ1
kind: gotcha
title: launch_ask falls back to the hook-reported permission_mode when no mode is recorded (older teams)
about:
- crates/jg-core/src/agents.rs
links: []
supersedes: []
by:
  agent: a102
  task: ask-survives-restart
  branch: master
created: 2027-01-01T14:37:00Z
---

With no agent.permission record, a reported mode other than bypassPermissions means ask. For a new agent with no team record, any live unrecorded agent in ask mode makes the team ask. A recorded value always wins. `down` clears team.permission only; agent records stay, so a gone --ask agent restarted later still asks.
