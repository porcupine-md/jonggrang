---
id: 01MAW283G1FB7CKSVXBKM36NF6
kind: gotcha
title: rustfmt on main.rs/lib.rs formats the whole module tree
about:
- crates/**
links: []
supersedes: []
by:
  agent: a48
  task: review-cli-2
  branch: master
created: 2026-12-27T15:35:00Z
---

`rustfmt --edition 2021 crates/jg-cli/src/main.rs` rewrites every submodule, including files other tasks lease. Check `git status` afterwards; format leaf files only, or rely on cargo fmt --check.
