---
id: 01MAGJV5FBSQ507T41GBPXQ3VQ
kind: gotcha
title: '`cargo fmt -- <files>` in candi reformats the whole crate; remote/args.rs and attach.rs are not rustfmt-clean'
about:
- candi/**
links: []
supersedes: []
by:
  agent: a11
  task: drop-upload-toast
  branch: master
created: 2026-12-23T04:34:09Z
---

Running cargo fmt touched unrelated files (pure formatting) and would have put them in the task commit. Use `rustfmt --edition 2024 <file>` on just the files you changed.
