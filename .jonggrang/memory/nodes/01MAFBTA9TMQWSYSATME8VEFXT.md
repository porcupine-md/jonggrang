---
id: 01MAFBTA9TMQWSYSATME8VEFXT
kind: gotcha
title: 'Codex passes stdio MCP servers a minimal env: list JG_* in env_vars'
about:
- crates/jg-hook/src/harness/codex.rs
links: []
supersedes: []
by:
  agent: a7
  task: codex-adapter
  branch: master
created: 2026-12-22T17:12:06Z
---

Codex only forwards a small default environment to MCP servers, plus the names in `[mcp_servers.X] env_vars`. Without env_vars = [JG_AGENT, JG_ROLE, JG_KIND, JG_ROOT] the jonggrang MCP server has no identity. Hooks and shell commands inherit the full env.
