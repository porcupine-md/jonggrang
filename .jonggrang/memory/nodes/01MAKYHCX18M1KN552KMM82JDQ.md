---
id: 01MAKYHCX18M1KN552KMM82JDQ
kind: gotcha
title: Changing candi/Cargo.toml features needs candi/Cargo.lock refreshed too, not just the root lock
about:
- candi/Cargo.toml
- candi/Cargo.lock
links: []
supersedes: []
by:
  agent: a11
  task: candi-lock-sync
  branch: master
created: 2026-12-24T11:56:15Z
---

candi is its own workspace with its own Cargo.lock, and CI runs `cd candi && cargo test --lib --locked`. After a dependency or feature change in candi/Cargo.toml, run `cd candi && cargo check --lib` (without --locked) and commit candi/Cargo.lock as well as the root Cargo.lock.
