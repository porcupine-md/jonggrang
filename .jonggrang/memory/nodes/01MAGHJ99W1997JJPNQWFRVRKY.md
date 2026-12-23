---
id: 01MAGHJ99W1997JJPNQWFRVRKY
kind: decision
title: 'jonggrang diff: committed tasks show `git show <note sha>`, others touched + untouched-under-lease worktree diff'
about:
- crates/jg-core/src/lib.rs
- crates/jg-core/src/gate.rs
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/tui.rs
links: []
supersedes: []
by:
  agent: a11
  task: diff-shows-commit
  branch: master
created: 2026-12-23T04:11:49Z
---

jg_core::task_diff returns TaskDiff{source: commit|worktree, commit, untouched, text}. For approval/done the task note is the commit sha (verified with rev-parse ^{commit}); memory nodes (.jonggrang/memory) are shown after the code. Worktree mode marks extra lease paths with `untouched under lease: <path>` lines. --json carries source/commit/untouched.
