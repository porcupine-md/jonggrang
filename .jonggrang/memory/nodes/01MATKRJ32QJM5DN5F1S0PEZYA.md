---
id: 01MATKRJ32QJM5DN5F1S0PEZYA
kind: convention
title: 'local-<name> MCP entries: claude gets an extra --mcp-config value, codex a -c override'
about:
- crates/jg-cli/src/orchestrate.rs
- docs/local-mcp.md
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-bridge
  branch: master
created: 2026-12-27T02:02:36Z
---

orchestrate::add_local_mcp inserts the JSON right after the existing `--mcp-config <path>` (claude's flag is variadic) and `-c mcp_servers.local-<n>={command=..,args=[..]}` for codex; command is `<bin> mcp-proxy <n> --session <S>`. agent_launch resolves the session from runtime.json (None = "default"); `up` uses agent_launch_in with its session. Other harnesses get nothing yet.
