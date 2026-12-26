---
id: 01MARP1WF14R5BKRQ51RASFMYG
kind: gotcha
title: 'Never run `cargo fmt --all` in the shared checkout: it rewrites other tasks'' leased files'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a30
  task: board-viewer-keys
  branch: master
created: 2026-12-26T08:04:10Z
---

It triggered a LEASE VIOLATION on another task's orchestrate.rs. Run `rustfmt --edition 2021 <your files>` instead. The gate's `cargo fmt --all --check` only checks and changes nothing.
