---
id: 01MAGEM0FZTFFGWEKP51NF0C5K
kind: gotcha
title: Pass --root when candi runs jonggrang for a space
about:
- candi/src/client/shell/jonggrang.rs
links: []
supersedes: []
by:
  agent: a11
  task: space-menu-clone
  branch: master
created: 2026-12-23T03:20:20Z
---

The candi client process may inherit JG_ROOT from where it was launched, and jonggrang resolves its root from JG_ROOT before cwd. clone_args/close_clone_args therefore pass `--root <space dir>` explicitly.
