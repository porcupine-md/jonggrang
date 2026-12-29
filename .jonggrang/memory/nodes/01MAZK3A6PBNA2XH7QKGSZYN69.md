---
id: 01MAZK3A6PBNA2XH7QKGSZYN69
kind: convention
title: Tunnel access-granting commands refuse agents ($JG_AGENT)
about:
- crates/jg-cli/src/tunnel.rs
- crates/jg-hook/src/protected.rs
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-daemon
  branch: master
created: 2026-12-29T00:27:12Z
---

tunnel up/down/pair/join/revoke/mode bail when JG_AGENT is set; only the human grants access. The tunnel dir is also a jg-hook credential store (Kind::Tunnel), so edit scripts naming its paths are blocked; use Edit.
