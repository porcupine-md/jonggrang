---
id: 01MAP46QPDJZ2DB8CBTNQK57FD
kind: convention
title: 'Board/task-list ''ready'' means claimable now: use board::claimable(ready_tasks, leases), not ready_tasks() alone'
about:
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/tui.rs
- crates/jg-core/src/handoff.rs
links: []
supersedes: []
by:
  agent: a13
  task: nudge-lease-aware
  branch: master
created: 2026-12-25T08:13:46Z
---

ready_tasks() only checks deps. board::claimable also applies task_next's lease-overlap rule and returns task -> blocking task (shown as 'waits lease: <task>', JSON 'waits_lease'). Anything that tells a user or agent a task is ready should go through it. The rule must stay in step with jg_core::handoff::claim_blocked.
