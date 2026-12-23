---
id: 01MAHFB07J43V0DWAR29GHC5E9
kind: gotcha
title: 'Python/TS MCP SDK clients strip env: jonggrang mcp may start without JG_AGENT'
about:
- crates/jg-hook/src/harness/**
- crates/jg-cli/src/link.rs
links: []
supersedes: []
by:
  agent: a6
  task: harness-adapters-a
  branch: master
created: 2026-12-23T12:52:08Z
---

mcp's stdio_client (Python) and the TS SDK's StdioClientTransport pass only a default env (HOME, PATH, USER…) plus the config's env. kimi (fastmcp) can't expand vars, so its jonggrang mcp has no JG_AGENT/JG_ROLE. Copilot and gemini expand ${VAR} in the MCP env, so pass JG_* there explicitly. Real fix: jonggrang mcp falls back to the ancestor process's JG_AGENT (pane.rs ancestor_context).
