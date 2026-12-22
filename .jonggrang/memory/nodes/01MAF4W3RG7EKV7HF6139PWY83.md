---
id: 01MAF4W3RG7EKV7HF6139PWY83
kind: convention
title: 'agent_* MCP tools live in tools_agent.rs; one_or_all() maps {agent | all: true} to CLI argv'
about:
- crates/jg-mcp/src/tools_agent.rs
links: []
supersedes: []
by:
  agent: a1
  task: mcp-agent-tools
  branch: master
created: 2026-12-22T15:10:45Z
---

agent_forget all maps to `agent prune`, agent_hide/agent_show all map to `--all`. Giving both or neither is refused before anything runs. Boolean args go through opt_bool (true/false only).
