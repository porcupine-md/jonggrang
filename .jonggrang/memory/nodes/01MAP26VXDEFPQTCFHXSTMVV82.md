---
id: 01MAP26VXDEFPQTCFHXSTMVV82
kind: module
title: 'Usage (tokens/cost): hook reads session files via cursor; ledger table `usage` per (agent, task)'
about:
- crates/jg-hook/src/usage.rs
- crates/jg-core/src/usage.rs
- crates/jg-cli/src/report.rs
- crates/jg-cli/src/board.rs
- crates/jg-cli/src/tui.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: a12
  task: cost-summary
  branch: master
created: 2026-12-25T07:38:53Z
---

jg_hook::usage::{source, read_new, scan, Cursor} is called from decide.rs heartbeat → record_usage. Source is payload transcript_path (Claude) or session_file (Pi extension). The cursor is JSON {offset, last_id, cost_total} in table usage_cursors. Totals come from Ledger::usage_totals (jg-core usage.rs). report::usage_summary and board::usage_cell/usage_by_agent display them. A harness without a session file shows '—'.
