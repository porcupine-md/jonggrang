---
id: 01MAS5YQ5QGV48WJ0PZ34K7CE8
kind: convention
title: Team-restart flows must kill the old panes before touching ledger/inbox/runtime.json
about:
- crates/jg-cli/src/session.rs
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a36
  task: move-session
  branch: master
created: 2026-12-26T12:42:03Z
---

Close the space first and bail on error with state untouched; marking agents gone or queueing ▶ resume while panes still live lets hooks read the prompt (lost) or flip status back, and a stale runtime.json makes retries/up start a second team.
