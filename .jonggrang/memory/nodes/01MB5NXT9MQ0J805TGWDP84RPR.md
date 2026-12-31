---
id: 01MB5NXT9MQ0J805TGWDP84RPR
kind: decision
title: 'What a peer sees of our board is an allowlist in board_view: no agents, assignees, leases, goals, paths, gates'
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-cli/src/peer/**
links: []
supersedes: []
by:
  agent: a83
  task: peer-board-2
  branch: master
created: 2026-12-31T09:12:04Z
---

Assignee names reveal agents, so they go only with agents shared (no option exists yet). Proxy tasks/offers for status --peers come from the local ledger, never over the wire, so other peers' names never leak. Extend board_view (and its test) to show more.
