---
id: 01MB63DN4TPC2THR15GRNT9C0Y
kind: decision
title: host.* event lines carry scope.projects; scoped operators see only overlapping ones
about:
- crates/jg-mcp/src/operator_events.rs
- crates/jg-mcp/src/operator_confirm.rs
- crates/jg-mcp/src/operator_candi.rs
links: []
supersedes: []
by:
  agent: a90
  task: op-program-status-events
  branch: master
created: 2026-12-31T13:07:55Z
---

operator_events::host_visible filters the session host log per operator: an operator with a project allowlist sees a line only if its scope.projects (canonical paths) overlaps; empty/missing scope = whole-session only. wait() strips scope and args before returning. Any new host_emit caller must add {"scope": {"projects": op_projects(op)}} or the event is hidden from scoped operators.
