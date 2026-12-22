---
id: 01MAFACBTHQ0BXB53R8GXH8THP
kind: convention
title: Pi extension tools must mirror MCP tool args/descriptions in crates/jg-mcp/src/tools_*.rs
about:
- crates/jg-hook/assets/pi-extension.ts
- crates/jg-mcp/src/tools_agent.rs
links: []
supersedes: []
by:
  agent: a7
  task: pi-agent-add-reuse
  branch: master
created: 2026-12-22T16:47:00Z
---

pi-extension.ts cliTool definitions map params to jonggrang CLI flags; omit a flag when the param is absent instead of hard-coding a default, since the CLI's default (e.g. harness matching for reuse) differs from passing an explicit value. tests/pi_extension.rs string-checks the generated source.
