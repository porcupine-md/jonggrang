---
id: 01MATPMNMH34CR2W685X7H35JW
kind: module
title: 'Attach-side local MCP: remote/localmcp.rs (Live<R: Remote>) + localmcp/bridge.rs'
about:
- crates/jg-cli/src/remote/**
- crates/jg-cli/src/localmcp/bridge.rs
links: []
supersedes: []
by:
  agent: a42
  task: t15-2
  branch: master
created: 2026-12-27T02:52:54Z
---

Live::sync brings bridge, server registration and reverse forward in line with the registry; Live::poll re-reads local-mcp.toml (content compare) and retries a failed register for 120s. The Remote trait is faked in tests; the Chain test uses real forward::register_with + Proxy with a symlink as the -R forward. Every re-register makes a NEW server socket dir, so the old forward is cancelled and the new one added.
