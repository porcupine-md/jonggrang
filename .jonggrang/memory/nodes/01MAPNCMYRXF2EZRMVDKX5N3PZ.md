---
id: 01MAPNCMYRXF2EZRMVDKX5N3PZ
kind: fact
title: 'Event attribution: task.added agent = caller; agent.added/agent.stopped agent = target, data.by = caller'
about:
- crates/jg-core/src/lib.rs
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/task.rs
- crates/jg-cli/src/agentcmd.rs
- e2e/**
links: []
supersedes: []
by:
  agent: a13
  task: e2e-pi-lead
  branch: master
created: 2026-12-25T13:14:05Z
---

task.added's agent is whoever called MCP task_add (its JG_AGENT) or ran `jonggrang task add` with JG_AGENT set (a pi lead plans with the CLI); a person at the CLI gives null. agent.added and agent.stopped keep agent = the agent added or stopped and put the caller in data.by. Use Ledger::add_task_by(t, by) when an agent adds a task.
