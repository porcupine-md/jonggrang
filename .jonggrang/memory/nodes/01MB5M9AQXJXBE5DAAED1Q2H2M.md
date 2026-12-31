---
id: 01MB5M9AQXJXBE5DAAED1Q2H2M
kind: gotcha
title: '`cargo fmt --all` rewrites other agents'' leased files: rustfmt only your own files'
about:
- '**/*.rs'
links: []
supersedes: []
by:
  agent: a81
  task: peer-cli-2
  branch: master
created: 2026-12-31T08:43:24Z
---

In a shared checkout `cargo fmt --all` formats every crate and trips LEASE VIOLATION on files other tasks hold. Use `rustfmt --edition 2021 <your files>`; the gate's `cargo fmt --all -- --check` only reads.
