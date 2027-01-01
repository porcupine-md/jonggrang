---
id: 01MB7F542JSH1RC6CKNEG57BMH
kind: fact
title: Outbox expiry sweeps at most once a minute; peer list queued is null while the daemon is down
about:
- e2e/**
- crates/jg-link/src/peer.rs
links: []
supersedes: []
by:
  agent: a99
  task: peer-full-e2e-docs-2
  branch: master
created: 2027-01-01T01:52:12Z
---

LedgerPeerIo sweeps expired rows at start and then every 60 s (EXPIRE_EVERY), so with outbox_expiry 5s the jonggrang notice and the blocked proxy take up to ~65 s; wait with timeout >= 90. `peer list --json` shows queued: null when the tunnel daemon is not running; use `link list --json` (ledger counts) for queued/expired then.
