---
id: 01MB69C37XHT8YS1GK2ERXW9R0
kind: gotcha
title: 'e2e: don''t count agents by regex over `status --json`; events repeat agents in data.delta'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a94
  task: ci-red-0-48
  branch: master
created: 2026-12-31T14:51:55Z
---

status --json includes recent events whose data.delta.agent has the agent's name, so `"name": "lead".*"name": "lead"` matches with one agent. Use `jonggrang --json agent list` (one object per agent).
