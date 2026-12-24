---
id: 01MAGK79ZM5JHQTE024Z4G0W79
kind: decision
title: Cancelled is a terminal TaskStatus; who/why/when live in the `cancels` table, the reason also in the task note
about:
- crates/jg-core/**
- crates/jg-proto/src/lib.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/tui.rs
- crates/jg-mcp/**
links: []
supersedes: []
by:
  agent: a6
  task: task-cancel
  branch: master
created: 2026-12-23T04:40:46Z
---

jg_core::cancel::cancel_task (an inherent SqliteLedger method, not on the Ledger trait) handles leases, waits, an idle assignee and blocking queued dependents. Callers (CLI task.rs, MCP tools_cancel.rs) send the assignee its link message using cancel::assignee_notice. Use TaskStatus::is_finished() (done or cancelled) for progress and 'all done' checks, not == Done; a cancelled dep never makes a task ready.
