---
id: 01MAF4SDRSCBG7F8TZ8PRH58YT
kind: convention
title: agentcmd::launch() spawns, registers, kicks off and starts an agent; add and restart share it
about:
- crates/jg-cli/src/agentcmd.rs
links: []
supersedes: []
by:
  agent: a1
  task: agent-lifecycle
  branch: master
created: 2026-12-22T15:09:17Z
---

launch(p, r, team, tab, member, kickoff) splits beside the tab's last visible agent pane (else the board), registers the agent as starting with the given id, records the kickoff and starts the harness. Reuse it for any new spawn path rather than copying add().
