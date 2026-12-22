---
id: 01MAEXFCNHZ8FNRDP7RQTWY7QX
kind: convention
title: Agent rename is jg_mcp::rename_and_tell
about:
- crates/jg-mcp/src/lib.rs
- crates/jg-cli/src/rename.rs
- crates/jg-hook/assets/pi-extension.ts
links: []
supersedes: []
by:
  agent: worker-2
  task: agent-rename
  branch: master
created: 2026-12-22T13:01:28Z
---

CLI `jonggrang agent rename` and MCP `agent_rename` (lead only; Pi `jg_agent_rename`) both call jg_mcp::rename_and_tell: ledger rename (old name becomes an alias), then Candi rename_agent + rename_pane when a pane is known, then a `*` broadcast and a message to the agent's id. `--save` rewrites that agent's name in jonggrang.yaml. MCP unit tests must leave pane_id empty or Candi::connect may hit a live session.
