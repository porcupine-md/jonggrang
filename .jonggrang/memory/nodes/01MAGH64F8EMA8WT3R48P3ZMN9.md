---
id: 01MAGH64F8EMA8WT3R48P3ZMN9
kind: decision
title: task_done commits every git-visible change under the task's own lease globs, not just touched paths
about:
- crates/jg-core/src/gate.rs
- crates/jg-core/src/lib.rs
- crates/jg-hook/src/bashwatch.rs
links: []
supersedes: []
by:
  agent: a11
  task: done-commits-lease-changes
  branch: master
created: 2026-12-23T04:05:11Z
---

gate::changed_paths: tracked paths that differ from HEAD (worktree or index, deletions included) plus untracked files that are neither ignored nor build output. Those matching the task's leases are added to the commit, and the extras are reported in a task.commit_extra {commit, paths} event. This replaces the deletions-only gate::deleted_paths. Keep gate::is_build_artifact in step with jg-hook bashwatch::is_build_artifact.
