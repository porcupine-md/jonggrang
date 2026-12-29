---
id: 01MAZMF6J02SJ55HZNR2YK1VTP
kind: gotcha
title: 'Tunnel stream refusals arrive as a connection close: report them via conn.close_reason()'
about:
- crates/jg-tunnel/src/client.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-ssh
  branch: master
created: 2026-12-29T00:51:10Z
---

The daemon refuses a stream kind by closing the whole connection with CLOSE_REFUSED and the reason. client::proxy maps a failed open/read through describe_close(conn.close_reason()), otherwise the user sees only a generic stream error.
