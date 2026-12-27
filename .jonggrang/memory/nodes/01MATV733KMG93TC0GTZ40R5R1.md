---
id: 01MATV733KMG93TC0GTZ40R5R1
kind: decision
title: Host 'connected' = the forward socket answers a hello, not that the file exists
about:
- crates/jg-cli/src/localmcp/forward.rs
- crates/jg-cli/src/localmcp/proxy.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-signal-cleanup
  branch: master
created: 2026-12-27T04:12:52Z
---

forward::probe connects and sends hello with name "" (the bridge refuses, no server starts); any JSON line = connected. ECONNREFUSED removes the socket file (remove_dead_socket). mcp-proxy dial does the same removal.
