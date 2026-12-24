---
id: 01MAFC954B16ACRAY62PADTVH3
kind: convention
title: 'Hook hints name tools via harness::tools_of(kind): extension → prefixed, MCP → bare, lease_request only on MCP'
about:
- crates/jg-hook/src/decide.rs
- crates/jg-hook/src/harness/mod.rs
links: []
supersedes: []
by:
  agent: a7
  task: harness-literals
  branch: master
created: 2026-12-22T17:20:12Z
---

Use harness::tools_of(kind).hint_name("task_wait") and .has_lease_request() in hook messages; never compare input.kind to a harness name. An unknown kind falls back to the MCP default.
