---
id: 01MB61FJ5H5YF713TZJYZNSQX5
kind: decision
title: Pane stream is allowed in read-only mode (viewing only)
about:
- crates/jg-tunnel/src/mode.rs
- docs/protocol.md
links: []
supersedes: []
by:
  agent: a91
  task: t23
  branch: master
created: 2026-12-31T12:34:00Z
---

mode::check_kind lets every paired mode open pane: it shows what pane_read already shows, live; typing stays in pane_send/pane_keys which the mode gates. Documented in docs/protocol.md 'pane stream'.
