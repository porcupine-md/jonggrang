---
id: 01MB8T93PJYA1N2AJZ0VSGD2VH
kind: convention
title: events cursor retention is CURSOR_KEEP (operator_events.rs); docs and events_wait description must match it
about:
- crates/jg-mcp/src/operator_events.rs
- docs/operator-mcp.md
- docs/protocol.md
links: []
supersedes: []
by:
  agent: a115
  task: events-gaps
  branch: master
created: 2027-01-01T14:25:52Z
---

One operator process keeps the last CURSOR_KEEP (32) cursors in memory, with no time limit; each answer and push notification makes one. A test asserts that the events_wait description says 'the last {CURSOR_KEEP} '. Document changes in operator-mcp.md#watching and protocol.md.
