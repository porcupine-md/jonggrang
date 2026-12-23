---
id: 01MAGCSS84VN524Q03RVDT3QPD
kind: decision
title: task done commits tracked deletions that match the task's own lease globs
about:
- crates/jg-core/src/lib.rs
- crates/jg-core/src/gate.rs
links: []
supersedes: []
by:
  agent: a11
  task: done-commits-deletions
  branch: master
created: 2026-12-23T02:48:32Z
---

finish_with adds gate::deleted_paths() (worktree and staged deletions relative to HEAD) filtered by the task's lease globs to the touched paths. Deletions outside the lease are never committed. This relies on leases still being held during phase 3; they are released in phase 4.
