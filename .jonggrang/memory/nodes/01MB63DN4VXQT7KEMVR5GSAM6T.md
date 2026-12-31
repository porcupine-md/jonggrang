---
id: 01MB63DN4VXQT7KEMVR5GSAM6T
kind: convention
title: Never write confirm args to the host log; use operator_confirm::pending_data
about:
- crates/jg-mcp/src/operator_confirm.rs
links: []
supersedes: []
by:
  agent: a90
  task: op-program-status-events
  branch: master
created: 2026-12-31T13:07:55Z
---

Ask.args (redacted summary, may still contain pane_send text) goes only to attached candi clients. The host log line comes from pending_data(): id, client, tool, why, secs, pane?, scope.
