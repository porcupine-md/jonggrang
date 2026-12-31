---
id: 01MB5J54F1VFVS9CABP9CJYRZJ
kind: fact
title: '`tunnel connect --operator` is iroh-only; mode/scope come from the host, logs only on the host'
about:
- docs/operator-mcp.md
- docs/protocol.md
- crates/jg-tunnel/**
links: []
supersedes: []
by:
  agent: a81
  task: operator-over-tunnel-docs
  branch: master
created: 2026-12-31T08:06:10Z
---

connect_blocking (crates/jg-tunnel/src/lib.rs) always binds iroh, never lite. The stream's mode is the device's paired mode on the host; scope is the host's `tunnel up --project/--session`. operator.call events carry device and client "<clientInfo> (tunnel device NAME (id10))"; the client side keeps no log. A `tunnel mode` change closes live streams.
