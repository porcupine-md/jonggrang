---
id: 01MB836SZDZQF21SJZZ7AKRR7Z
kind: gotcha
title: 'Tunnel store temp files must be unique per call, not per pid: CLI and in-process daemon share a pid'
about:
- crates/jg-tunnel/src/store.rs
- crates/jg-tunnel/src/peer.rs
- crates/jg-cli/src/peer.rs
links: []
supersedes: []
by:
  agent: a102
  task: flaky-peer-scope-write
  branch: master
created: 2027-01-01T07:42:39Z
---

write_private_atomic used `.name.<pid>.tmp`; in tests (and in the in-process daemon) two threads writing peers.json at once stole each other's temp file, so a rename failed with ENOENT (CI flake in peer_invite_and_add_over_iroh_with_uri). It now uses pid+counter+nanos. Before the fix the test failed intermittently in CI; after it, 50/50 passes locally with 32 `yes` processes loading all 32 cores (~0.4s per run).
