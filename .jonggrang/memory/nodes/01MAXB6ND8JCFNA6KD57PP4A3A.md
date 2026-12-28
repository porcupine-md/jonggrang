---
id: 01MAXB6ND8JCFNA6KD57PP4A3A
kind: fact
title: 'opencode V2: MCP servers live under mcp.servers.<name>; set codemode:false on ours'
about:
- crates/jg-hook/src/harness/opencode.rs
- crates/jg-hook/src/localmcp.rs
links: []
supersedes: []
by:
  agent: a52
  task: opencode-local-mcp-shape
  branch: master
created: 2026-12-28T03:30:44Z
---

opencode 2.x docs and schema: mcp.servers.<name> = {type:'local', command:[...], environment:{K:'{env:K}'}, disabled?, codemode?}; mcp.<name> is deprecated (still accepted by 2.6.7), and there is no 'enabled' key. Default Code Mode exposes a server's tools only through generated code (tools.<server>.<tool>()), which the hook cannot guard per tool, so jonggrang and local-* entries set codemode:false. Tool names stay <server>_<tool>.
