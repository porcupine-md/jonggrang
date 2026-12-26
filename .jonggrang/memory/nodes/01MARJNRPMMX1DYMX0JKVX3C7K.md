---
id: 01MARJNRPMMX1DYMX0JKVX3C7K
kind: decision
title: Cancelled tasks' uncommitted memory nodes are pending memory, adopted at the next gate pass
about:
- crates/jg-core/src/cancel.rs
- crates/jg-core/src/lib.rs
- crates/jg-cli/src/memory.rs
- docs/memory.md
links: []
supersedes: []
by:
  agent: a28
  task: cancel-keeps-memory
  branch: master
created: 2026-12-26T07:05:07Z
---

task cancel no longer deletes nodes. SqliteLedger::adopt_pending_memory runs in finish_with Phase 3 (gate passed): it record_base()s pending node files into the finishing task when cancels.replaced_by names it or about/cancelled-task paths overlap its paths/leases. Pending = by.task is a cancelled task and the file is untracked and exists. Removal only via `memory drop` / `memory doctor --prune` (lead or human).
