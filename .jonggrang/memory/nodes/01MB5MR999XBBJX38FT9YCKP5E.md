---
id: 01MB5MR999XBBJX38FT9YCKP5E
kind: gotcha
title: 'Peer pairing tests: the joiner must pass its own lite addrs (PeerJoin.lite) or the inviter can never dial it'
about:
- crates/jg-cli/src/tunnel/**
- crates/jg-tunnel/src/daemon/**
links: []
supersedes: []
by:
  agent: a81
  task: peer-daemon-wiring
  branch: master
created: 2026-12-31T08:51:34Z
---

PeerJoin.peer_lite is the inviter's address (B dials A); PeerJoin.lite is B's own, saved on A. Without it A's queued messages sit unacked forever (dial_due finds no address). The daemon tick is 2 s, so allow several seconds for delivery. See crates/jg-cli/src/tunnel/peer_test.rs for a two-daemon ledger test pattern.
