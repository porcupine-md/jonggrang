---
id: 01MAESDGR9QRD7CS4J6VQC6441
kind: convention
title: Pi tools are prefixed jg_
about:
- crates/jg-hook/assets/pi-extension.ts
- crates/jg-mcp/src/lib.rs
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

The pi extension (crates/jg-hook/assets/pi-extension.ts) names its tools jg_task_next, jg_task_wait, jg_link_send… so they never clash with the user's own pi-link extension. Claude gets the same tools unprefixed over MCP (crates/jg-mcp). Keep both lists in sync.
