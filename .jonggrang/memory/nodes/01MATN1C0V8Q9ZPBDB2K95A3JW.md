---
id: 01MATN1C0V8Q9ZPBDB2K95A3JW
kind: convention
title: 'mcp-forward registration: forward::register_with takes confirm names; register() keeps the old signature for tests'
about:
- crates/jg-cli/src/localmcp/forward.rs
links: []
supersedes: []
by:
  agent: a43
  task: local-mcp-guard
  branch: master
created: 2026-12-27T02:24:53Z
---

State gained `confirm: Vec<String>` (serde default, skipped when empty), limited to forwarded names. A change in confirm counts as `changed` (agents restart). The CLI flag is `--confirm a,b`.
