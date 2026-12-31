---
id: 01MB5JN9WEKCCQ2831VR9MD8W7
kind: convention
title: 'Peer Outbox/Inbox contract: seq assigned by Outbox::push, acks are final, drop_peer on revoke'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-link/**
- crates/jg-core/**
links: []
supersedes: []
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:14:59Z
---

Outbox::push gives seq (per peer, from 1), id (ULID via new_ulid) and at, and refuses bodies over 64 KiB; unacked() must return ascending seq; acked() gets delivered or a final refusal (unknown_agent/out_of_scope/mode/too_large/rate_limited) and should tell the sender; run_link calls drop_peer when the peer says bye with CLOSE_REVOKED. Inbox::deliver is called after size/rate/mode/scope checks and returns Delivered or UnknownAgent; make it idempotent on envelope id (in-memory seen ids are lost on restart). Wake the link through the Notify given in LinkCtx.wake after each push.
