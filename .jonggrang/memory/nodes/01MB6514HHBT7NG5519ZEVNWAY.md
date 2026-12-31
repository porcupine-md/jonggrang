---
id: 01MB6514HHBT7NG5519ZEVNWAY
kind: fact
title: events_wait snapshot calls layout.export for every tab in scope
about:
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/tests_operator*.rs
links: []
supersedes: []
by:
  agent: a92
  task: op-layout-tree
  branch: master
created: 2026-12-31T13:36:02Z
---

Test fakes for candi must answer layout.export (tests_operator_candi.rs Fake::layout), or the call lands in the fake's catch-all and pollutes the recorded-calls assertions.
