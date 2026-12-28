---
id: 01MAXA9Q2YK478JQ7S62CZBCVK
kind: decision
title: Pi gets local MCP via pi.registerMcpServer in the jonggrang extension, fed by the JG_PI_LOCAL_MCP pane var
about:
- crates/jg-hook/src/harness/pi.rs
- crates/jg-hook/assets/pi-extension.ts
- docs/local-mcp.md
links: []
supersedes: []
by:
  agent: a52
  task: local-mcp-pi
  branch: master
created: 2026-12-28T03:14:56Z
---

Pi >= 1.8 lets an extension register MCP servers for the session only. harness::pi::add_local_mcp sets JG_PI_LOCAL_MCP={"local-<name>":{command,args}} and pi-extension.ts registers each entry. Never write ~/.pi/agent/mcp.json or .pi/mcp.json. A same-named entry in those files overrides a registration.
