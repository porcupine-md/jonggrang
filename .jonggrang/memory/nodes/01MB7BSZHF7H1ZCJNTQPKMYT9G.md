---
id: 01MB7BSZHF7H1ZCJNTQPKMYT9G
kind: gotcha
title: 'Outbox::unacked is a hot path: never do ledger writes or config reads there unthrottled'
about:
- crates/jg-link/src/peer.rs
- crates/jg-link/src/peer/tests.rs
links: []
supersedes: []
by:
  agent: a99
  task: peer-outbox-expiry
  branch: master
created: 2027-01-01T00:53:42Z
---

LedgerPeerIo::unacked runs on every run_link loop turn, every 2 s dial_due tick per offline peer, and per peer in `peer list`. Any sweep there must go through expire_due (EXPIRE_EVERY = 60 s); tests that rely on a sweep in unacked must advance the injected clock by >= 60 s or call io.expire() directly.
