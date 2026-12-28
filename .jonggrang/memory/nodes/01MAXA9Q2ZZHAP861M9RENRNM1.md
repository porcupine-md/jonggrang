---
id: 01MAXA9Q2ZZHAP861M9RENRNM1
kind: gotcha
title: 'Pi names MCP tools mcp__local_<name>__<tool>: every non [A-Za-z0-9_] char becomes _, the ''-'' of the server name too'
about:
- crates/jg-hook/src/localmcp.rs
links: []
supersedes: []
by:
  agent: a52
  task: local-mcp-pi
  branch: master
created: 2026-12-28T03:14:56Z
---

localmcp::parse_tool reads the server's _ back as -. check() first resolves against the registered names (pi_resolve, longest match wins), so a name like a--b works. The allowlist is compared after pi_name(). Calls from codemode scripts still fire the extension's tool_call with the real mcp__ name, so the hook sees each one.
