---
id: 01MAN3VK5MP0W9NYPWTBG4Z34J
kind: gotcha
title: jonggrang branch asks 'Two team configs ... Use which?' whenever a global team file exists
about:
- crates/jg-cli/src/clone.rs
- docs/branches.md
- scripts/demo/**
links: []
supersedes: []
by:
  agent: a11
  task: anim-branches
  branch: master
created: 2026-12-24T22:48:26Z
---

clone.rs run() calls setup::auto_init in the new worktree, which writes jonggrang.yaml if the repo has none; up then finds project + global and asks. Scripts/demos driving `branch` at a terminal must answer it (Enter = project) or pass --config.
