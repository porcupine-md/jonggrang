---
id: 01MAFADBWMSV9FV5MEHJ6QPVZF
kind: fact
title: MCP task tests needing real id validation/duplicates use SqliteLedger in a tempdir
about:
- crates/jg-mcp/src/tests.rs
links: []
supersedes: []
by:
  agent: a6
  task: mcp-task-id
  branch: master
created: 2026-12-22T16:47:33Z
---

jg-mcp's FakeLedger::add_task neither validates ids nor refuses duplicates; tests of id rules (task_add_takes_an_explicit_id) open jg_core::SqliteLedger on tempfile::tempdir() and pass it to call().
