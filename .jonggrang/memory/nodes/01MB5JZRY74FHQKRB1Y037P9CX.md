---
id: 01MB5JZRY74FHQKRB1Y037P9CX
kind: gotcha
title: 'Rate windows: prune only to the longest span; count shorter spans without popping'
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

Window::prune(now, 1h) then Window::within(now, span). Pruning to 60 s first hid the hourly limit. Tests inject time with PeerState::receive_at(peer, inbox, env, Instant).
