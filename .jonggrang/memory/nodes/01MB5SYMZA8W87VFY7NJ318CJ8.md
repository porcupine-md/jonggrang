---
id: 01MB5SYMZA8W87VFY7NJ318CJ8
kind: convention
title: board_view cleans every string it emits (redact + length cap) and recurses objects
about:
- crates/jg-tunnel/src/peer.rs
- crates/jg-cli/src/peer/**
links: []
supersedes: []
by:
  agent: a86
  task: peer-hardening
  branch: master
created: 2026-12-31T10:22:26Z
---

Approval lanes are arrays of objects ({lane,state}); dropping objects broke jg-cli board_test and the status_peers snapshot. Top-level unknown fields are still dropped by pick(); nested values are kept but redacted. Titles cut to BOARD_TITLE_MAX (200) with an ellipsis.
