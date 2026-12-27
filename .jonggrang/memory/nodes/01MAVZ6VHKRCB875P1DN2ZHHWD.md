---
id: 01MAVZ6VHKRCB875P1DN2ZHHWD
kind: module
title: Operator MCP lives in jg-mcp operator.rs (gate/config/log) + operator_tools.rs (tools)
about:
- crates/jg-mcp/src/operator*.rs
- crates/jg-mcp/src/tests_operator.rs
- docs/operator-mcp.md
links: []
supersedes: []
by:
  agent: a48
  task: operator-core
  branch: master
created: 2026-12-27T14:41:53Z
---

`gate(mode, tool, args)` is the single place for the read-only refusal and the confirm hook `needs_confirm` (CONFIRM_TOOLS); part 3 should swap the 'needs confirm (coming)' refusal for the candi prompt there. Tools set `op.touched` through `resolve()`, so the call is logged to that project's event log (kind operator.call, agent operator); otherwise it goes to $XDG_STATE_HOME/jonggrang/operator.ndjson. Tests inject a fake CLI closure (`Operator::new(cfg, &cli)`).
