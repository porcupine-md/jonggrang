---
id: 01MAQ0EA7BAAWB39YNFJ1REB9D
kind: gotcha
title: Partial commit is refused during a revert; roll back only the task's own files
about:
- crates/jg-cli/src/task/revert.rs
links: []
supersedes: []
by:
  agent: a6
  task: task-revert
  branch: master
created: 2026-12-25T16:27:14Z
---

revert.rs runs `git revert --no-commit`, then `git revert --quit` + `update-ref -d REVERT_HEAD` before jg_core::gate::commit_paths (a partial `git commit -- paths` is refused while git records a revert). On conflict it does not use `git revert --abort` (reset --merge touches the whole index); it resets and checks out only the task's files, which were verified clean first.
