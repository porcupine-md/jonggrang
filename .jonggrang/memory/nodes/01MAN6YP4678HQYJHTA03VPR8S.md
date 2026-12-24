---
id: 01MAN6YP4678HQYJHTA03VPR8S
kind: gotcha
title: A gate failure noted on a task may come from another task's in-flight edits; rerun before changing code
about:
- crates/jg-cli/**
- candi/src/**
links: []
supersedes: []
by:
  agent: a11
  task: remote-stopped-session-agents
  branch: master
created: 2026-12-24T23:42:33Z
---

remote-stopped-session-agents and up-lead-none-file came back with gate failures (candi compile error, e2e_smoke timeout) caused by worker-2's uncommitted candi changes at the time. The earlier attempt's code was fine; rerunning the gate passed.
