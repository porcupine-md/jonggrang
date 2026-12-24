---
id: 01MAN6PH8MBEJGQJDQ895DD5FG
kind: decision
title: 'Branch spaces get marked as linked worktrees via workspace.create {worktree: true}, sent for <repo>.clones/ cwds'
about:
- candi/src/app/api/workspaces.rs
- crates/jg-runtime/src/lib.rs
- candi/src/client/shell/context_menu.rs
links: []
supersedes:
- 01MAN53R6YKFDW6ZP18TWZV64Y
by:
  agent: a13
  task: branch-close-menu
  branch: master
created: 2026-12-24T23:38:06Z
---

candi marks only if git says the cwd is a linked worktree (linked_worktree_membership in candi/src/app/api/workspaces.rs). jg-runtime's in_branch_clone decides when to send it. The parent space is deliberately not marked, which keeps its normal menu. clone_target still needs the .clones folder or a legacy branch to offer Close branch….
