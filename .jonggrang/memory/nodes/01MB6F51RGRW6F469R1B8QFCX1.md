---
id: 01MB6F51RGRW6F469R1B8QFCX1
kind: gotcha
title: 'macOS build detection: an lsof miss is usually a process that already exited'
about:
- crates/jg-cli/src/clean.rs
links: []
supersedes: []
by:
  agent: a98
  task: ci-macos-clean-auto
  branch: master
created: 2026-12-31T16:32:56Z
---

ps then lsof races with short-lived rustc. builds_from_ps now treats an unknown cwd as busy only if the pid is alive (kill 0/EPERM) and, when lsof ran, owned by our uid; lsof missing entirely stays fail safe. lsof exits 1 if any listed pid is gone, so its output is used regardless of status.
