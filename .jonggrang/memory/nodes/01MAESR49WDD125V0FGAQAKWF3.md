---
id: 01MAESR49WDD125V0FGAQAKWF3
kind: convention
title: jg_mcp::serve has no liveness; the real server uses serve_live with a per-call probe
about:
- crates/jg-mcp/**
- crates/jg-cli/src/link.rs
links: []
supersedes: []
by:
  agent: worker-1
  task: mcp-liveness
  branch: master
created: 2026-12-22T11:56:20Z
---

serve_live takes Option<Probe> = &dyn Fn() -> Option<Box<dyn PaneProbe>>, called on each link_list because candi may start/stop while the MCP server runs. jg-cli's `jonggrang mcp` passes candi_at(root). Tests keep using serve (ledger statuses).
