---
id: 01MAGCSS83DAJ5RCYES6Q0ARFS
kind: gotcha
title: '`git add -A -- p` fails for an already-staged deletion; `git commit -- p` commits it'
about:
- crates/jg-core/src/gate.rs
links: []
supersedes: []
by:
  agent: a11
  task: done-commits-deletions
  branch: master
created: 2026-12-23T02:48:32Z
---

A path removed with `git rm` is in neither the index nor the worktree, so `git add -A -- p` exits 128 with 'pathspec did not match'. `git commit -- p` still commits the deletion, because the pathspec is matched against HEAD. commit_paths_wait detects such paths with `git ls-tree HEAD -- p` and skips them in add and unstage.
