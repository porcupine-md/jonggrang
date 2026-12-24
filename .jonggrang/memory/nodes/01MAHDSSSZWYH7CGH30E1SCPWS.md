---
id: 01MAHDSSSZWYH7CGH30E1SCPWS
kind: convention
title: 'Pi extension: tools with no CLI command use mcpTool() → `jonggrang mcp` over stdin JSON-RPC'
about:
- crates/jg-hook/assets/pi-extension.ts
- crates/jg-cli/src/skill.rs
links: []
supersedes: []
by:
  agent: a11
  task: pi-reviewer
  branch: master
created: 2026-12-23T12:25:15Z
---

mcpTool(name, …) in pi-extension.ts runs initialize + tools/call against `jonggrang mcp` (exits on stdin EOF; identity from JG_AGENT/JG_ROLE). Prefer it over adding CLI subcommands for MCP-only tools. Add new tool names to MCP_NAMES so bare names in answers become jg_*. skill.rs pi_tools() parses both cliTool( and mcpTool(.
