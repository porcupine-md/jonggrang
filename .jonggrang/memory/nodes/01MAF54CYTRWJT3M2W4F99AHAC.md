---
id: 01MAF54CYTRWJT3M2W4F99AHAC
kind: convention
title: task_split and task_handoff open SqliteLedger; empty args must fail first
about:
- crates/jg-mcp/src/tools_handoff.rs
- crates/jg-mcp/src/tests_handoff.rs
links: []
supersedes: []
by:
  agent: a3
  task: task-handoff
  branch: master
created: 2026-12-22T15:15:17Z
---

Like lease tools, tools_handoff.rs opens jg_core::SqliteLedger on the server ledger root because the Ledger trait does not expose split/handoff. tools/list calls every tool with {}. task_split must reject a missing keep_paths/parts before SqliteLedger::open, or it creates .jonggrang/state.db in the process cwd.
