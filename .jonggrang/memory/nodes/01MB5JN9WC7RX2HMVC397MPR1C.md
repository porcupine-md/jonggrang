---
id: 01MB5JN9WC7RX2HMVC397MPR1C
kind: module
title: 'jg_tunnel::peer API: store, link engine, outbox/inbox traits for peer-cli / peer-messages / t21'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jg-tunnel/src/lite.rs
- crates/jg-cli/src/**
- crates/jg-link/**
links: []
supersedes: []
by:
  agent: a80
  task: peer-core
  branch: master
created: 2026-12-31T08:14:59Z
---

peers_path(&TunnelDir) -> peers.json; PeerStore::{load,save,update(path, |s| ..),get,find(id|name|prefix),upsert (refuses duplicate name),remove}; Peer{id,name,iroh ticket?,lite addrs,transport?,granted,received,projects,added,expires,revoked_by_peer}; PeerMode read-only|control; clean_peer_name. PeerUri::parse/to_uri wraps sdk PairUri and adds &peer=1. Hello::local(host,name) + negotiate(). run_link(reader, writer, LinkCtx{local, peer, outbox: Arc<dyn Outbox>, inbox: Arc<dyn Inbox>, state: Arc<PeerState> (one per peer, keep across reconnects), wake: Arc<Notify>, close: watch rx, log: Option<tunnel.log>}) -> LinkEnd {Closed, Revoked (stop dialing), PeerClosed, Lost (redial with Backoff)}. The stream header is NOT written by run_link: open_iroh/accept_iroh (or write_header/read_header) do it.
