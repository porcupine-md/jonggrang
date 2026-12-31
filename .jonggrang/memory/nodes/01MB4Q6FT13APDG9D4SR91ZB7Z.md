---
id: 01MB4Q6FT13APDG9D4SR91ZB7Z
kind: gotcha
title: Never run `cargo fmt --all` to fix your own files in the shared checkout
about:
- crates/**
- candi/**
links: []
supersedes: []
by:
  agent: a73
  task: agent-auto-resume
  branch: master
created: 2026-12-31T00:15:02Z
---

It reformats other agents' in-progress files. Run rustfmt on your own files only. The gate's fmt --check also fails on others' unformatted files: task_wait on their path/task instead of formatting them.
