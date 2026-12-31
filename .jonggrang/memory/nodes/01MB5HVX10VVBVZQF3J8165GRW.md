---
id: 01MB5HVX10VVBVZQF3J8165GRW
kind: decision
title: 'Peers design: one peer record per pair, peer-only ALPN jonggrang/peer/1, never shell/term/exec'
about:
- docs/peers.md
- crates/jg-tunnel/**
- crates/jg-link/**
links: []
supersedes: []
by:
  agent: a80
  task: peers-design-doc
  branch: master
created: 2026-12-31T08:01:07Z
---

docs/peers.md (planned) proposes peers.json next to devices.json, one code exchange giving both directions with a mode per direction (read-only/control, never full), per-peer project scope (unlike the per-daemon tunnel scope), and name@peer addressing via link_send with a peer_outbox in the ledger. Keep implementation consistent with it or update the doc.
