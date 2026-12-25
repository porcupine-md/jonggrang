---
id: 01MAQ4AYYVYFHGPV5MNPP2HTAK
kind: gotcha
title: '`jonggrang branch` (and issues pickup) waits 90s in e2e unless --settle-secs is passed'
about:
- e2e/**
- crates/jg-cli/src/issues.rs
- crates/jg-cli/src/clone.rs
links: []
supersedes: []
by:
  agent: a11
  task: issues-tab
  branch: master
created: 2026-12-25T17:35:19Z
---

The e2e fake lead never reports idle, so up's default settle (90s) runs out. Scenarios pass `--settle-secs 1`; `issues pickup` has a hidden --settle-secs pass-through for this.
