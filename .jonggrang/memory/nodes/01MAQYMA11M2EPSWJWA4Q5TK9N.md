---
id: 01MAQYMA11M2EPSWJWA4Q5TK9N
kind: gotcha
title: 'Removing one clone worktree: use clone::remove_worktree, not clone::close, when other worktrees must stay untouched'
about:
- crates/jg-cli/src/clone.rs
- crates/jg-cli/src/bot/cleanup.rs
links: []
supersedes: []
by:
  agent: a18
  task: bot-cleanup
  branch: master
created: 2026-12-26T01:14:48Z
---

clone::close also runs `git worktree prune` and closes the candi workspace; remove_worktree only does `git worktree remove --force`, drops the record and an empty <repo>.clones/. clone::is_recorded tells whether jonggrang made a worktree.
