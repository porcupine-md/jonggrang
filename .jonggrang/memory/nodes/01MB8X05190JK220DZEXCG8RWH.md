---
id: 01MB8X05190JK220DZEXCG8RWH
kind: decision
title: project.opened/closed come from diffing `jonggrang projects --json` between event snapshots
about:
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a114
  task: t31
  branch: master
created: 2027-01-01T15:13:24Z
---

Snap.running (project root → session, workspace), cached PROJECTS_EVERY=2 s in EventsState (ZERO under cfg(test)). Not emitted from up/down/board: the board re-execs and can die by SIGHUP, so closes would be missed. A move to another session yields closed then opened.
