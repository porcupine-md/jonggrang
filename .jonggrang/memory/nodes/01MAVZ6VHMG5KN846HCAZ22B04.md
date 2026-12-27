---
id: 01MAVZ6VHMG5KN846HCAZ22B04
kind: gotcha
title: Ledger review_approve/reject need a registered reviewer agent; operator uses operator_approve/operator_reject
about:
- crates/jg-core/src/review*
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a48
  task: operator-core
  branch: master
created: 2026-12-27T14:41:53Z
---

tx_lane_of refuses anyone who is not a reviewer row. A person-level approve/reject without an agent is SqliteLedger::operator_approve / operator_reject (crates/jg-core/src/review/operator.rs). They move approval -> done (every lane counted approved) or back to queued for the assignee.
