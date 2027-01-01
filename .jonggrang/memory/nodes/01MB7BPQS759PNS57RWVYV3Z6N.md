---
id: 01MB7BPQS759PNS57RWVYV3Z6N
kind: decision
title: 'Peer outbox expiry: rows become `expired`; sweep runs in jg-link LedgerPeerIo (unacked pass, throttled poller)'
about:
- crates/jg-core/src/peermsg.rs
- crates/jg-core/src/peertask.rs
- crates/jg-link/src/peer.rs
links: []
supersedes: []
by:
  agent: a99
  task: peer-outbox-expiry
  branch: master
created: 2027-01-01T00:51:55Z
---

SqliteLedger::peer_expire_with(now, max_age, then) marks queued/sent rows with at <= now-max_age as expired (peer.expired) and runs `then` in the same tx; jg-link passes tell_expired to write the sender notice. Task offers: proxy status `expired` (is_final, maps to TaskStatus::Blocked). peer_counts counts rows past the limit as expired even before a sweep. Use LedgerPeerIo::with_clock / peer_counts_at / peer_expire_with for an injected clock in tests.
