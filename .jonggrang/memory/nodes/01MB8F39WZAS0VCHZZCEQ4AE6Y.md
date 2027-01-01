---
id: 01MB8F39WZAS0VCHZZCEQ4AE6Y
kind: decision
title: task_split adds new parts to the deps of every open dependent of the split task
about:
- crates/jg-core/src/handoff.rs
- crates/jg-mcp/src/tools_handoff.rs
links: []
supersedes: []
by:
  agent: a108
  task: split-propagates-deps
  branch: master
created: 2027-01-01T11:10:27Z
---

handoff::tx_propagate_deps runs inside tx_split: each task (not done/cancelled, not one of the new parts) whose deps contain X gets the new part ids appended; event task.deps_added {task, added, because}. Chained splits follow naturally. task_handoff creates no successor task, so it needs no propagation.
