---
id: 01MAP16TRYP7XDESX47T3JG90A
kind: gotcha
title: 'Never run `cargo fmt -p jg-cli` in the shared checkout: it reformats other tasks'' leased files'
about:
- crates/**
links: []
supersedes: []
by:
  agent: a12
  task: update-rollback-channel
  branch: master
created: 2026-12-25T07:21:23Z
---

It rewrites every file in the crate, triggers a LEASE VIOLATION on files other tasks hold, and marks unrelated files as touched by your task, so you cannot release those globs. Format only your own files: `rustfmt --edition 2021 <file>`.
