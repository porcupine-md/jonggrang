---
id: 01MB6H8F8SHNK5TEFPM4VWS4K1
kind: convention
title: 'Peer refusal notices go in the settle transaction: use peer_settle_with / peer_drop_with'
about:
- crates/jg-link/src/peer.rs
- crates/jg-core/src/peermsg.rs
- crates/jg-link/src/lib.rs
links: []
supersedes: []
by:
  agent: a98
  task: flaky-peer-refusal-order
  branch: master
created: 2026-12-31T17:09:45Z
---

jg-core SqliteLedger::peer_settle_with(peer,id,status,&|conn,row|…) and peer_drop_with run the callback in the same IMMEDIATE transaction that flips the peer_outbox status. jg-link writes the `jonggrang` notice there with jg_link::send_in(conn, from, to, body), which needs the messages table to exist (SqliteInbox::open creates it; LedgerPeerIo opens one when it caches a ledger). So anyone who sees 'refused' also sees the notice. Don't go back to peer_settle followed by a separate inbox send.
