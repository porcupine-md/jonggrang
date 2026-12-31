---
id: 01MB5KKCHY0J9E0PFK74XJVQN3
kind: decision
title: 'Peer pairing = pair stream + `peer: true` in the request line; offer kind must match the request kind'
about:
- crates/jg-tunnel/src/daemon/**
- crates/jg-tunnel/src/lite.rs
- docs/peers.md
links: []
supersedes: []
by:
  agent: a81
  task: t21
  branch: master
created: 2026-12-31T08:31:25Z
---

A device offer's code never pairs a peer, and a peer invite's code never pairs a device: a mismatch counts as a wrong code (same limiter). The exchange is: request, PeerPairReply, PeerGrant, PeerSaved (one JSON line each). A writes its row before B does. It is documented in docs/peers.md under Wire protocol.
