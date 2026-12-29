---
id: 01MAZK3A6MZSMA8EAS5KWRASB6
kind: decision
title: Tunnel client hosts live in tunnel/machines.json, not candi's endpoint catalog
about:
- crates/jg-cli/src/tunnel.rs
- crates/jg-tunnel/src/store.rs
- candi/src/client/endpoint/**
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-daemon
  branch: master
created: 2026-12-29T00:27:12Z
---

candi/src/client/endpoint/catalog.rs is deny_unknown_fields and every connect path assumes ssh; adding a transport field breaks older binaries reading the catalog. Step 4 (ssh-shim) should merge tunnel machines into `jonggrang machine`.
