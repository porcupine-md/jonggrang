---
id: 01MB5JZRY5101KHWDGY6MM6MWD
kind: decision
title: 'Peer receive: a new envelope id at or below last_seq is a sender seq reset; re-sync and deliver'
about:
- crates/jg-tunnel/src/peer.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:20:43Z
---

PeerState::receive drops held envelopes, sets last_seq = seq-1 and delivers+acks it. Never drop a stale seq silently: the sender would resend it forever and hold an in-flight slot. Seen ids still dedupe first.
