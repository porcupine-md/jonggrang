---
id: 01MB5M904EZN597F4S5HNVGZAN
kind: decision
title: 'name@peer without /project: the receiver picks the peer''s only project in scope (Peer::scope_project)'
about:
- crates/jg-tunnel/src/peer.rs
links: []
supersedes: []
by:
  agent: a80
  task: peer-messages
  branch: master
created: 2026-12-31T08:43:13Z
---

The sender cannot know the remote scope. PeerState::process resolves an empty env.project to the single scoped project, else out_of_scope.
