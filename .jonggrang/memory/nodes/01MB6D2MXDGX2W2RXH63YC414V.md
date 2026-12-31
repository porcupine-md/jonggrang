---
id: 01MB6D2MXDGX2W2RXH63YC414V
kind: gotcha
title: Ledger events now carry data.delta with the agent's status; never regex agent status out of `status --json`
about:
- e2e/**
links: []
supersedes:
- 01MB69C37XHT8YS1GK2ERXW9R0
by:
  agent: a97
  task: op-desktop-e2e-3
  branch: master
created: 2026-12-31T15:56:40Z
---

Since the API audit, status --json events repeat each agent (name AND status, e.g. "starting") in data.delta, so not_expect on '"status": "(idle|working|starting)"' falsely matches. Check agent state with `jonggrang --json agent list` (fields: name, status, harness_exited, task).
