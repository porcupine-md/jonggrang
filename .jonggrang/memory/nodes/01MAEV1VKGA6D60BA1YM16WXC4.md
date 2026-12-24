---
id: 01MAEV1VKGA6D60BA1YM16WXC4
kind: gotcha
title: task commit adds the nearest dirty Cargo.lock above any touched Cargo.toml
about:
- crates/jg-core/src/gate.rs
- Cargo.lock
links: []
supersedes: []
by:
  agent: worker-1
  task: t1
  branch: master
created: 2026-12-22T12:19:08Z
---

gate::cargo_locks: for each touched Cargo.toml, the first Cargo.lock at/above it (root-relative) is committed when git status shows it changed. If another task changed the same lock concurrently, its lock lines ride along in this commit too.
