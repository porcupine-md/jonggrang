---
id: 01MB836SZEKYEQKHNDG8Y5Y5M6
kind: convention
title: Every peers.json read-modify-write goes through PeerStore::update, which flocks .peers.json.lock
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-cli/src/peer.rs
- crates/jg-tunnel/src/store.rs
links: []
supersedes: []
by:
  agent: a102
  task: flaky-peer-scope-write
  branch: master
created: 2027-01-01T07:42:39Z
---

The CLI (peer mode/scope/rename/remove) and the daemon (pairing, mode sync, revoke state) both write peers.json. Never load+save by hand; use PeerStore::update so the lock (store::lock_beside) serialises writers across processes and threads. The .lock file is intentionally never deleted.
