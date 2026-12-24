---
id: 01MAFBE2JSVDDCVS0PH60Y0R2S
kind: gotcha
title: jg-cli gates run clippy on the whole crate, so another task's half-edited file fails yours
about:
- crates/jg-cli/**
links: []
supersedes: []
by:
  agent: a6
  task: automations
  branch: master
created: 2026-12-22T17:05:25Z
---

When clippy/build errors are only in files another task leases (e.g. report.rs, board.rs, jg-hook), task_wait on that task instead of touching them. The lease hook may also blame your Bash command for a concurrent edit by the holder: check git diff before undoing anything.
