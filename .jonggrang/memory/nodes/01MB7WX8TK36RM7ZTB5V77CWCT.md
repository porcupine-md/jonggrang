---
id: 01MB7WX8TK36RM7ZTB5V77CWCT
kind: decision
title: '`jonggrang hook notification` is handled in jg-cli before HookEvent::parse, not a new HookEvent'
about:
- crates/jg-cli/src/hook.rs
- crates/jg-proto/src/lib.rs
links: []
supersedes: []
by:
  agent: a101
  task: agent-state-core
  branch: master
created: 2027-01-01T05:52:35Z
---

Keeps jg-proto and every harness render match unchanged; it is state-only (prints nothing, exit 0). An older binary given this event prints 'unknown event' and exits 0, so stale settings are harmless.
