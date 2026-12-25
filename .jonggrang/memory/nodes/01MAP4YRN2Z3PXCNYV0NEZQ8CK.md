---
id: 01MAP4YRN2Z3PXCNYV0NEZQ8CK
kind: decision
title: task_done commits never include paths another task leases at commit time, nor touched files back at HEAD
about:
- crates/jg-core/src/lib.rs
- crates/jg-core/src/gate.rs
links: []
supersedes: []
by:
  agent: a11
  task: done-sweep-foreign-files
  branch: master
created: 2026-12-25T08:26:53Z
---

finish_with filters the touched list plus the extras against current leases of other tasks. Dropped paths go to GateResult.left_out ('path (leased by task tN)') and a task.commit_left_out event. The touched list is history and can be stale after a retry; leases decide ownership.
