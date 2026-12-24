---
id: 01MAFB7RC2W64KST90Z4YCYY84
kind: gotcha
title: 'The ledger has no ''session started'' event: `agent.started` (only emitted by `jonggrang up`) marks it'
about:
- crates/jg-cli/src/report.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a7
  task: session-report
  branch: master
created: 2026-12-22T17:01:58Z
---

report.rs::last_up treats the last burst of agent.started events (no task.* event between them, <=120s apart) as the session start. `agent add`/restart emit agent.added/agent.restarted instead, so they don't open a new session. If a real `up` event is ever added, switch last_up to it.
