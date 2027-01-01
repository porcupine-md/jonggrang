---
id: 01MB89D2A7FVAY9GNT369EY1TA
kind: fact
title: 'Peer transport pinning has no CLI flag: `peer add --lite` pins lite via peers.json `transport`'
about:
- docs/peers.md
- docs/design/peers.md
- crates/jg-tunnel/src/daemon/peers.rs
links: []
supersedes: []
by:
  agent: a108
  task: docs-peers-pro
  branch: master
created: 2027-01-01T09:30:56Z
---

Older docs named a `--transport iroh|lite` flag that never existed. crates/jg-cli/src/peer.rs sets transport=Some("lite") for --lite; daemon/peers.rs dial order is the pinned transport, else iroh then lite when lite addrs are saved.
