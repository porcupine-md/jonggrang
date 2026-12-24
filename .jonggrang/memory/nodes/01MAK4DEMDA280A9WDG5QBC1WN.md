---
id: 01MAK4DEMDA280A9WDG5QBC1WN
kind: convention
title: 'Lead/planning: never pre-lease docs/**, README.md or crates/jg-cli/src/main.rs just for the AGENTS.md docs rule'
about:
- docs/**
- README.md
- crates/jg-cli/src/main.rs
- .jonggrang/**
links: []
supersedes: []
by:
  agent: a11
  task: attach-session-picker-2
  branch: master
created: 2026-12-24T04:19:42Z
---

Lead/planning: keep task --paths to the code a task owns; never pre-lease docs/**, README.md or crates/jg-cli/src/main.rs just for the AGENTS.md docs rule: it makes every task conflict at claim time and the team runs one task at a time. Unleased files are auto-leased on first edit; if held, lease_request or task_wait {path}.
