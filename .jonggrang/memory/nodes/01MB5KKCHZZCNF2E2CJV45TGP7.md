---
id: 01MB5KKCHZZCNF2E2CJV45TGP7
kind: gotcha
title: Peer links live in daemon.inner.peers (Links), not in inner.conns
about:
- crates/jg-tunnel/src/daemon/**
- crates/jg-tunnel/src/lite.rs
links: []
supersedes: []
by:
  agent: a81
  task: t21
  branch: master
created: 2026-12-31T08:31:25Z
---

Status.connections and Daemon::enforce do not see peer links. Revoke and mode change for peers go through Daemon::reload_peers / enforce_peers (run on every tick when peers.json's mtime changes). Shutdown calls close_peer_links. Over lite, a peer stream's pump only carries bytes; the link's bye travels inside the stream.
