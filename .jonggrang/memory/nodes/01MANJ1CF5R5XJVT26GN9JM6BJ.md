---
id: 01MANJ1CF5R5XJVT26GN9JM6BJ
kind: gotcha
title: 'Version bump: never sed 0.31.x across Cargo.lock; the nix crate has a matching version'
about:
- Cargo.toml
- Cargo.lock
- candi/Cargo.lock
links: []
supersedes: []
by:
  agent: a11
  task: release-0-31-5
  branch: master
created: 2026-12-25T02:56:16Z
---

Cargo.lock holds `nix 0.31.4` as a dependency. Bump only the workspace version in Cargo.toml and let `cargo build` rewrite the lock. candi/Cargo.lock does not list the workspace crates and needs no change.
