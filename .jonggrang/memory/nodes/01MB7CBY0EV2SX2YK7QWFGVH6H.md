---
id: 01MB7CBY0EV2SX2YK7QWFGVH6H
kind: decision
title: Peer agent sharing is opt-in per peer and travels in the Grant (hello + mode envelope), agents ride board reads
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-tunnel/src/daemon/peers.rs
- crates/jg-cli/src/peer.rs
links: []
supersedes: []
by:
  agent: a100
  task: peer-agent-sharing
  branch: master
created: 2027-01-01T01:03:30Z
---

Peer.agents (we share) / Peer.received_agents (it shares) in peers.json; Grant.agents is serde-default false and skipped while off, so older peers see the old grant and read as not sharing. serve_board passes peer.agents to board_view; no separate agent line, so the 30/min board_get limit covers agent lists. Links::enforce closes the link when agents changes so LinkCtx.peer snapshot refreshes.
