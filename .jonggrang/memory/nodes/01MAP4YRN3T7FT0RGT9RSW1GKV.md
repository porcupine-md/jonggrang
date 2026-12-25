---
id: 01MAP4YRN3T7FT0RGT9RSW1GKV
kind: decision
title: Cancel removes the task's untracked memory nodes; `memory doctor --prune` cleans older orphans
about:
- crates/jg-core/src/cancel.rs
- crates/jg-cli/src/memory.rs
- .jonggrang/memory/**
links: []
supersedes: []
by:
  agent: a11
  task: done-sweep-foreign-files
  branch: master
created: 2026-12-25T08:26:53Z
---

SqliteLedger::prune_cancelled_memory(task) deletes node files whose by.task is a cancelled task and that git does not track. Committed nodes and nodes of non-cancelled tasks are never touched. task cancel lists them as dropped_memory. Any agent may run --prune.
