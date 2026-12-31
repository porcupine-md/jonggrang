---
id: 01MB5MR9989MFNGNPCDQXJC5ET
kind: decision
title: tunnel up wires LedgerPeerIo over recent projects with a ledger, newest first, one per dir name
about:
- crates/jg-cli/src/tunnel.rs
- crates/jg-cli/Cargo.toml
- crates/jg-link/**
links: []
supersedes: []
by:
  agent: a81
  task: peer-daemon-wiring
  branch: master
created: 2026-12-31T08:51:34Z
---

crates/jg-cli/src/tunnel.rs ledger_peer_io(): LedgerPeerIo::new(roots) + spawn_poller(1s), cfg.peer_io = PeerIo{outbox, inbox, wake}. Roots = peer_roots_in(projects::global_path()): projects::list_in (newest first), skip roots without jg_core::db_path (.jonggrang/state.db), dedupe by directory name since a peer names a project by its dir name (peers.json projects, LedgerPeerIo::deliver matches project_name). jg-cli depends on jg-link with features ["peer"].
