---
id: 01MAW4AS8HWAAM2SDR6VVR81T3
kind: gotcha
title: events_wait must skip its own operator.call log entries or every wait wakes the next
about:
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-lead-tools-3
  branch: master
created: 2026-12-27T16:11:25Z
---

A project-scoped events_wait is logged as operator.call in that project's ledger after it returns. Since operator.* is a board kind, the next wait would report it at once. board_events filters operator.call entries whose data.tool is events_wait.
