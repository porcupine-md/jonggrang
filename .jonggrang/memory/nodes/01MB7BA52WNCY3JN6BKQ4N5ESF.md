---
id: 01MB7BA52WNCY3JN6BKQ4N5ESF
kind: convention
title: Pending revokes live in peers.json removed rows; settle them only via PeerStore::settle_revoke(id, at, state)
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/**
- crates/jg-cli/src/peer.rs
links: []
supersedes: []
by:
  agent: a100
  task: peer-revoke-reach
  branch: master
created: 2027-01-01T00:45:03Z
---

PeerStore::remove stores the peer's iroh/lite/transport and revoke=Pending (None if it had revoked us). Daemon::revoke_due (called from tick_peers) dials pending_revokes() with Backoff::new(cfg.revoke_retry.first, max) and gives up after revoke_retry.window. settle_revoke matches id AND removal time, so a re-pair (upsert drops the row) or a newer removal is never settled by a stale delivery. Tests inject DaemonConfig.revoke_retry (short first/max, window 0 to test give-up).
