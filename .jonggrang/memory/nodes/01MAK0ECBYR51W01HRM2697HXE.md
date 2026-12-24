---
id: 01MAK0ECBYR51W01HRM2697HXE
kind: gotcha
title: Long chains of `!a && !b && ...` trip clippy nonminimal_bool on older clippy; use named bools
about:
- crates/**/*.rs
links: []
supersedes: []
by:
  agent: a11
  task: ci-toolchain-pin
  branch: master
created: 2026-12-24T03:10:19Z
---

clippy 1.96 flagged dump_token in jg-hook security.rs while 1.100 did not. Write `let excluded = a || b || c; !excluded`. Check with `cargo +1.96.1 clippy` and a separate CARGO_TARGET_DIR if you need older-clippy compatibility.
