---
id: 01MB5SENQT487C6MN5P4X9N4K8
kind: fact
title: task_done's gate runs in an isolated copy (HEAD + this task's files)
about:
- crates/**
links: []
supersedes: []
by:
  agent: a87
  task: handoff-reclaim-guard
  branch: master
created: 2026-12-31T10:13:42Z
---

Another agent's uncommitted lint/compile error in a file you do not lease does not fail your task_done gate. Run clippy to confirm the only errors are in their files, then call task_done instead of waiting on them.
