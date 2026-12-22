---
id: 01MAESDGQ2EZ9K3CGTKAQ75XP5
kind: decision
title: Leases instead of worktrees
about:
- crates/jg-core/**
- crates/jg-hook/src/decide.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

All agents share one checkout. Claiming a task leases its path globs; the hooks block edits outside your leases and to other tasks' leases. task_done runs the accept gate, then commits only the paths the task touched. Waiting on another task (task_wait) keeps your leases.
