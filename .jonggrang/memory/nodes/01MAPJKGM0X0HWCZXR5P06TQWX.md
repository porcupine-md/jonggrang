---
id: 01MAPJKGM0X0HWCZXR5P06TQWX
kind: gotcha
title: rustfmt on lib.rs also formats every module lib.rs declares
about:
- crates/**
links: []
supersedes: []
by:
  agent: a11
  task: park-review-leases
  branch: master
created: 2026-12-25T12:25:24Z
---

Running `rustfmt crates/x/src/lib.rs` follows `mod` declarations and rewrites the whole crate's files, other agents' leased files included. Check git status afterwards, or use `--config skip_children=true` (nightly), or format only leaf files.
