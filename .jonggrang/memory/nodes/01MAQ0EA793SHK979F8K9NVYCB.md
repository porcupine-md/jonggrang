---
id: 01MAQ0EA793SHK979F8K9NVYCB
kind: decision
title: A reverted task is `cancelled` with note/reason `reverted` (jg_core::cancel::REVERTED), not a new status
about:
- crates/jg-cli/src/task/revert.rs
- crates/jg-core/src/cancel.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a6
  task: task-revert
  branch: master
created: 2026-12-25T16:27:14Z
---

`task revert` calls SqliteLedger::mark_reverted: done -> cancelled, cancels row reason `reverted`, event `task.reverted` {by, commit}, queued dependents blocked like a cancel. Check note == REVERTED to tell a revert from a cancel.
