---
id: 01MAFB7RC4BVDY6XR1CWQA5SPE
kind: gotcha
title: Event.agent holds an id in new events but a display name in old ones
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a7
  task: session-report
  branch: master
created: 2026-12-22T17:01:58Z
---

Older ledgers recorded names (worker-1) in events.agent; newer record ids (a7). Map both through list_agents ids, names and aliases (report.rs::name_map) before grouping by agent.
