---
id: 01MAK8A1JEDAYKY0G120ECS7BG
kind: fact
title: 'e2e: a task with --accept "sleep N" keeps its worker busy (claimed, inside task_done) for restart/apply tests'
about:
- e2e/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-v031
  branch: master
created: 2026-12-24T05:27:45Z
---

The fake harness claims the task and runs task_done at once, so the task stays `claimed` while the gate sleeps. Save the status with wait/expect and reuse it as ${ST} in task: checks (status and assignee expand variables).
