---
id: 01MATQCDF8YW3JVAN3SY0P3B1Y
kind: gotcha
title: Bridge reads agent lines on a separate thread (Gate) so a held call sees its stream close
about:
- crates/jg-cli/src/localmcp/bridge.rs
links: []
supersedes: []
by:
  agent: a42
  task: local-mcp-confirm-2
  branch: master
created: 2026-12-27T03:05:52Z
---

bridge.rs Gate::next() filters + holds; pipe_stdio/pipe_http take &mut Gate instead of a reader. The reader thread sets `closed` at EOF; Broker::ask polls it every 100ms to withdraw the request (op:gone).
