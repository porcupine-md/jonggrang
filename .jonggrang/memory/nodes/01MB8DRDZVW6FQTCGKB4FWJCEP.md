---
id: 01MB8DRDZVW6FQTCGKB4FWJCEP
kind: convention
title: Operator acts for a lease holder through the holder's agent id, not a new core API
about:
- crates/jg-mcp/src/operator_leases.rs
- crates/jg-core/src/leasereq.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-leases-task-detail
  branch: master
created: 2027-01-01T10:47:02Z
---

operator lease_release resolves the task's assignee, checks it is that agent's current task, then calls SqliteLedger::release_lease / release_lease_commit(holder, glob) and rewrites "your task" to "the task" in refusals. Link messages go out from the pseudo-agent `operator` via Board.inbox (no live delivery).
