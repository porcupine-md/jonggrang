---
id: 01MAN53R6YKFDW6ZP18TWZV64Y
kind: gotcha
title: candi's 'Close branch…' never appears on spaces made by jonggrang branch
about:
- candi/src/client/shell/context_menu.rs
- crates/jg-runtime/src/lib.rs
- crates/jg-cli/src/clone.rs
- docs/branches.md
links: []
supersedes: []
by:
  agent: a11
  task: anim-branches-candi
  branch: master
created: 2026-12-24T23:10:22Z
---

context_menu.rs offers CloseClone only when Workspace.worktree_space says linked worktree; candi sets that only for worktrees it registers itself (worktree.create/open, restore). jonggrang creates branch spaces with plain workspace.create, so the menu shows Rename/Close/New branch… instead.
