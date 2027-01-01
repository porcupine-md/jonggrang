---
id: 01MB8K5VXAXG2WHT8K3NA6DP42
kind: gotcha
title: 'Still own-session-only (audit): workspace_*, tab_*, layout_get, notify, seen tools, candi_call, unfiltered events_wait'
about:
- crates/jg-mcp/src/operator_candi.rs
- crates/jg-mcp/src/operator_seen.rs
- crates/jg-mcp/src/operator_events.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-agent-calls-project-session-2
  branch: master
created: 2027-01-01T12:21:46Z
---

These call Space::load(op)/op.candi and fail when the connection's session is stopped. They take no project/session arg; fixing them changes the tool schema (spec + SDK regen). events_history now falls back to ledger_roots when the own session is down.
