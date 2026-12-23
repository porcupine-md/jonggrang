---
id: 01MAGEM0G0Y0ZT1VE8PE60VJA3
kind: gotcha
title: '`cargo fmt -- <files>` in candi also reformats unrelated files (src/remote/*)'
about:
- candi/**
links: []
supersedes: []
by:
  agent: a11
  task: space-menu-clone
  branch: master
created: 2026-12-23T03:20:20Z
---

Running cargo fmt with file arguments still touched candi/src/remote/args.rs and attach.rs, which are not rustfmt-clean, and auto-leased them to the task. Run rustfmt on the exact files instead, or check git status afterwards.
