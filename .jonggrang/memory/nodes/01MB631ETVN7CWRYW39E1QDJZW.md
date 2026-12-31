---
id: 01MB631ETVN7CWRYW39E1QDJZW
kind: gotcha
title: host.* events come from <session>/operator-confirm/events.jsonl, shared by all operator connections
about:
- crates/jg-mcp/src/operator_confirm.rs
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/operator_candi.rs
links: []
supersedes: []
by:
  agent: a90
  task: op-program-status-events
  branch: master
created: 2026-12-31T13:01:15Z
---

operator_confirm Broker and the notify tool append there; events_wait tails it. Tests must use a sandboxed session dir, never the user's real one.
