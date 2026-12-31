---
id: 01MB5KKCHXE1ZRDP5D8YM7EP2C
kind: module
title: 'Daemon peer API (daemon/peers.rs): pairing, serving, dialing peer links'
about:
- crates/jg-tunnel/src/daemon/**
- crates/jg-tunnel/src/daemon.rs
- crates/jg-cli/src/**
- crates/jg-link/**
links: []
supersedes: []
by:
  agent: a81
  task: t21
  branch: master
created: 2026-12-31T08:31:25Z
---

A: Daemon::offer_peer_pair(granted, projects, expires, ttl) -> PairOffer; requests arrive as Approval with peer=true and projects. B: Daemon::pair_peer_iroh(addr, &PeerJoin, decide) or pair_peer_lite(addr, host_id, ..). decide is an async FnOnce(Offered) -> Result<Decision{granted, projects}, String> (B's user prompt). Both write peers.json. Messages: Daemon::peer_send(peer_id, Envelope) queues it in cfg.peer_io.outbox and dials. Daemon::peer_online(id) gives the live transport. DaemonConfig.peer_io (PeerIo{outbox, inbox, wake}, default in memory: PeerIo::memory()) is where the ledger plugs in.
