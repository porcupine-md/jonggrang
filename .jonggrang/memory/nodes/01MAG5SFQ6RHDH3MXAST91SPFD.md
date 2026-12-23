---
id: 01MAG5SFQ6RHDH3MXAST91SPFD
kind: decision
title: 'Clones: <repo-parent>/<repo>.clones/<name>, branch clone/<name>, session <repo>-<name>; close keeps the branch'
about:
- crates/jg-cli/src/clone.rs
links: []
supersedes: []
by:
  agent: a6
  task: clone-session
  branch: master
created: 2026-12-23T00:46:02Z
---

list = `git worktree list --porcelain` entries on refs/heads/clone/*. main_repo() goes through --git-common-dir, so every clone command works from inside a clone. Base = origin's HEAD branch from `git ls-remote --symref origin HEAD` (no reliance on local origin/HEAD), else local main/master.
