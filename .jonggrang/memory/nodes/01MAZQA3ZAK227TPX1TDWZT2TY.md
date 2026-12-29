---
id: 01MAZQA3ZAK227TPX1TDWZT2TY
kind: convention
title: Client protocol 1 is additive-only; breaking changes get a new /2 ALPN
about:
- crates/jg-tunnel/src/proto.rs
- crates/jg-tunnel/src/wire.rs
- crates/jg-tunnel/src/term.rs
- docs/protocol.md
links: []
supersedes: []
by:
  agent: a56
  task: sdk-protocol
  branch: master
created: 2026-12-29T01:40:49Z
---

docs/protocol.md promises only additive changes within /1; clients ignore unknown tags and fields. Update docs/protocol.md together with proto.rs, wire.rs and term.rs.
