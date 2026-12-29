---
id: 01MAZQXBAXPSQZFSQCEB5HDXV6
kind: decision
title: jonggrang-sdk speaks protocol 1 directly on iroh; no jonggrang crate deps (publishable)
about:
- crates/jonggrang-sdk/**
- crates/jg-tunnel/src/wire.rs
- crates/jg-tunnel/src/daemon.rs
- docs/protocol.md
links: []
supersedes: []
by:
  agent: a55
  task: sdk-rust
  branch: master
created: 2026-12-29T01:51:19Z
---

crates/jonggrang-sdk reimplements ticket decode, stream header, pair/term framing and the MCP client instead of using jg-tunnel, so it only depends on crates.io crates. jg-tunnel is a path dev-dependency (dropped on publish) for the in-process daemon tests; tests/ is excluded from the package. Keep it that way: a protocol change in jg-tunnel/wire.rs or daemon.rs must be mirrored in jonggrang-sdk/src/{wire,client,terminal}.rs.
