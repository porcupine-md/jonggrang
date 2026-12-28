---
id: 01MAXAWZQTGYTK0E004F8EYN82
kind: fact
title: agy MCP calls are lazy call_mcp_tool {ServerName, ToolName}; normalize maps them to mcp__<server>__<tool>
about:
- crates/jg-hook/src/harness/antigravity.rs
- crates/jg-hook/src/localmcp.rs
links: []
supersedes: []
by:
  agent: a53
  task: antigravity-harness
  branch: master
created: 2026-12-28T03:25:27Z
---

So the local MCP guard (localmcp::parse_tool) sees mcp__local-<name>__<tool> unchanged. Eager tools are mcp_<server>_<tool>; list_resources/read_resource on a server map to mcp__<server>__<that name>. Hook payloads are camelCase (conversationId, toolCall{name,args}, args CommandLine/Path).
