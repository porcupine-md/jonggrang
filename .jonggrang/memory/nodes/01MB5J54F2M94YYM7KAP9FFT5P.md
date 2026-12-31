---
id: 01MB5J54F2M94YYM7KAP9FFT5P
kind: fact
title: Claude team agents also load the project's .mcp.json (launched with --mcp-config, not strict)
about:
- crates/jg-cli/src/orchestrate.rs
- docs/operator-mcp.md
- docs/local-mcp.md
links: []
supersedes: []
by:
  agent: a81
  task: operator-over-tunnel-docs
  branch: master
created: 2026-12-31T08:06:10Z
---

orchestrate.rs passes --mcp-config without --strict-mcp-config to claude agents, and detect_dialog auto-answers the 'new MCP server found in .mcp.json' prompt. So a project/user-scope MCP entry (e.g. `jonggrang tunnel connect B --operator`) reaches team agents. Codex gets additive `-c mcp_servers.…`, opencode OPENCODE_CONFIG_CONTENT.
