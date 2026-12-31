---
id: 01MB5M904CJVRY73CCMT72VBWM
kind: module
title: 'Peer messages: jg_core::peermsg (outbox, addresses) + jg_link::peer::LedgerPeerIo (feature `peer`)'
about:
- crates/jg-core/src/peermsg.rs
- crates/jg-link/**
- crates/jg-cli/src/tunnel.rs
- crates/jg-mcp/src/tools_peer.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-messages
  branch: master
created: 2026-12-31T08:43:13Z
---

link_send/CLI write peer_outbox rows via SqliteLedger::peer_queue (redacts, 64 KiB). The daemon must use LedgerPeerIo::new(roots).{outbox(),inbox(),wake()} + spawn_poller(1s); roots = served project roots, a project's peer name = its dir name. Seq numbers are given lazily in unacked() and persisted (peer_number); acked() → peer_settle; refusals and drop_peer send a link message from `jonggrang` to the sender. Received messages land in `messages` with sender `name@peer` (deliver_peer, deduped by envelope id in peer_seen).
