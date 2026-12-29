---
id: 01MAZP7X668N1NMX6TNJ7V9J87
kind: gotcha
title: 'macOS: peer shutdown(Both) on an AF_UNIX stream does not make your writes fail (Linux gives EPIPE)'
about:
- crates/jg-cli/src/localmcp/**
- crates/jg-cli/src/remote/localmcp.rs
links: []
supersedes: []
by:
  agent: a56
  task: localmcp-macos-flake
  branch: master
created: 2026-12-29T01:22:08Z
---

Code that relies on a write error to notice that the bridge or peer is gone works on Linux but not on macOS: the write succeeds and you only learn at read EOF. mcp-proxy therefore answers requests still pending at EOF via offline_answer (tools/list from cache) instead of treating a successful write as delivered.
