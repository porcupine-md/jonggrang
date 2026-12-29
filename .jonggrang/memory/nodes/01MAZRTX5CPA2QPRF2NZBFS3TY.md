---
id: 01MAZRTX5CPA2QPRF2NZBFS3TY
kind: fact
title: Lite handshake is standard Noise_IK, tested against snow; a pinned handshake hash guards changes
about:
- crates/jonggrang-sdk-core/src/lite.rs
- crates/jonggrang-sdk-core/tests/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-core
  branch: master
created: 2026-12-29T02:07:28Z
---

crates/jonggrang-sdk-core/tests/lite.rs checks our Initiator/Responder byte-for-byte against snow with fixed ephemerals and pins the handshake hash. Any change to the prologue, Hello/Reply encoding or key conversion changes PINNED_HASH and breaks deployed devices: it needs a new prologue/Hello version.
