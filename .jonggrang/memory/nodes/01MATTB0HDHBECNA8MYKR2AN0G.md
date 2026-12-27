---
id: 01MATTB0HDHBECNA8MYKR2AN0G
kind: gotcha
title: Killing `jonggrang attach --remote` (SIGTERM) leaves local MCP forwarding state behind
about:
- e2e/35-local-mcp.yaml
- docs/local-mcp.md
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-e2e-6
  branch: master
created: 2026-12-27T03:57:32Z
---

The Forwarding drop does not run on SIGTERM/pkill: bridge/confirm/ctl dirs stay under $XDG_RUNTIME_DIR/jonggrang/mcp locally and the host socket file stays, so `mcp-forward status` reports connected:true. Detach with ctrl+b q in tests; a signal handler is the real fix.
