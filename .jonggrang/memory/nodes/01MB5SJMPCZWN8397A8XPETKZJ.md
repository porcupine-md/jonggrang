---
id: 01MB5SJMPCZWN8397A8XPETKZJ
kind: decision
title: 'Peer grants sync live: grant in the hello plus a `mode` envelope; received/received_projects in peers.json'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-cli/src/peer.rs
links: []
supersedes: []
by:
  agent: a86
  task: peer-mode-sync
  branch: master
created: 2026-12-31T10:15:52Z
---

jg_tunnel::peer: the Hello carries `grant` (the mode and projects we give the other side). peer mode/scope call reload_peers, which sends a `mode` envelope (announce_grants) and on receipt updates Peer.received and received_projects (LinkCtx::on_grant), logging mode_changed. A hello without a grant (old peer) leaves things unchanged. jg_core PeerRef does not carry received_projects: MCP/CLI read `received` straight from peers.json.
