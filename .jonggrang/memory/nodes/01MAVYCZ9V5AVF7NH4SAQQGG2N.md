---
id: 01MAVYCZ9V5AVF7NH4SAQQGG2N
kind: gotcha
title: 'jonggrang machine add/rm/rename/... are candi''s CLI: no --json, text errors'
about:
- crates/jg-cli/src/remote.rs
- candi/src/**
links: []
supersedes: []
by:
  agent: a47
  task: operator-audit
  branch: master
created: 2026-12-27T14:27:45Z
---

remote::machine_args passes --json only to list/status; the rest run candi's machine command, whose output is text. Fixing needs candi/ changes (Gap 1 in docs/agent-control.md).
