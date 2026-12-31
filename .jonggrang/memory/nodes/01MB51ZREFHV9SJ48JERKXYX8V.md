---
id: 01MB51ZREFHV9SJ48JERKXYX8V
kind: gotcha
title: 'Cargo in a dir nested in the project reads .cargo/config.toml twice: rustflags double, every unit rebuilds'
about:
- crates/jg-core/src/gate/**
- crates/jg-cli/src/clean.rs
- .cargo/**
links: []
supersedes: []
by:
  agent: a77
  task: gate-disk-hygiene
  branch: master
created: 2026-12-31T03:23:36Z
---

Cargo merges config from every ancestor dir, concatenating arrays. A gate copy under .git/jg-gate/ had its own .cargo/config.toml plus the project's (ancestor), so rustflags had 4 entries vs 2 in the shared tree and every unit, crates.io deps included, got a second hash. IsolatedTree::dedupe_cargo_config removes the slot's top-level copy when it equals the shared one. Measured: 3 units -> 6 without it, 3 with it. On cargo 1.101 the copy PATH itself does not change unit hashes (workspace-relative).
