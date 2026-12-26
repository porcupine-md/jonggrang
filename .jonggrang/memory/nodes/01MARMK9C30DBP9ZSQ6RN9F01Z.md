---
id: 01MARMK9C30DBP9ZSQ6RN9F01Z
kind: decision
title: Checkpoint notes are `task.note` events; jg_core::task reads the latest; MCP shows it as `checkpoint` in task JSON
about:
- crates/jg-core/src/task.rs
- crates/jg-mcp/src/**
- crates/jg-cli/src/watchdog.rs
links: []
supersedes: []
by:
  agent: a31
  task: context-checkpoint
  branch: master
created: 2026-12-26T07:38:43Z
---

SqliteLedger::add_task_note / task_note / ask_checkpoint (jg-core task.rs). The MCP Server::task_json adds `checkpoint` only when the root has a ledger db (tools_note::sqlite never creates one). task_handoff without note reuses the latest note. The watchdog asks once per task+agent in the band [context_checkpoint, context_handoff).
