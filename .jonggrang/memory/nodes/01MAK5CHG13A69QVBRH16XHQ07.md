---
id: 01MAK5CHG13A69QVBRH16XHQ07
kind: gotcha
title: '`up --workers` with a single number is a count (written with --no-start); otherwise it is a list of SPECs'
about:
- crates/jg-cli/src/onboard/up.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a12
  task: remove-init-2
  branch: master
created: 2026-12-24T04:36:41Z
---

team_flags maps `--workers 0` / `--workers 2` to WizardArgs.workers. --no-files/--no-git apply to the run (tabs left out), and with --no-start they are written to jonggrang.yaml instead.
