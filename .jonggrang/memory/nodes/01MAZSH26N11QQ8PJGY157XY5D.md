---
id: 01MAZSH26N11QQ8PJGY157XY5D
kind: decision
title: 'tunnel up --lite: bare flag binds LAN/VPN IPv4 addresses on 7394, never 0.0.0.0; public binds only explicit + warning'
about:
- crates/jg-cli/src/tunnel.rs
- crates/jg-tunnel/src/lite.rs
links: []
supersedes: []
by:
  agent: a56
  task: tunnel-lite
  branch: master
created: 2026-12-29T02:19:34Z
---

resolve_lite() in crates/jg-cli/src/tunnel.rs maps the clap default_missing_value "lan" to jg_tunnel::lite::lan_addrs(); none -> error asking for an address. up_args() passes the raw spec to the service unit (bare --lite stays bare) so LAN addrs are re-resolved at each service start.
