---
id: 01MB0FXFWZE6MMDGA76WMNMB4B
kind: convention
title: Operator tool changes must update operator_spec.rs and regenerate docs/api.md + docs/api/jonggrang-api.json
about:
- crates/jg-mcp/src/operator*.rs
- crates/jg-cli/src/mcpspec.rs
- docs/api.md
- docs/api/**
links: []
supersedes: []
by:
  agent: a61
  task: api-spec
  branch: master
created: 2026-12-29T08:50:50Z
---

Every operator tool needs exactly one ToolDoc in crates/jg-mcp/src/operator_spec.rs (group, result format/example, confirm, errors), or jg-mcp tests fail. After any change run `JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec`: the committed_spec_matches_the_server test fails on drift. Spec format 1 is additive-only (documented at the top of docs/api.md) because SDK codegen reads it.
