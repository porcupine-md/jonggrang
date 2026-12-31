---
id: 01MB631ETT49V8E5MQQDGF786S
kind: convention
title: 'New events_wait event kinds go in operator_spec::EVENTS; they render into docs/api.md #events and operator.events[]'
about:
- crates/jg-mcp/src/operator_spec.rs
- crates/jg-mcp/src/operator_events.rs
- crates/jg-cli/src/mcpspec.rs
- docs/api/**
- sdk/**
links: []
supersedes: []
by:
  agent: a90
  task: op-program-status-events
  branch: master
created: 2026-12-31T13:01:15Z
---

mcpspec.rs reads ops::events_spec() into spec()["operator"]["events"] and renders the Events table. Adding a kind means: EVENTS row, then JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec, then regenerate every client: crates/jonggrang-sdk/gen/gen_api.py, cd sdk/ts && npm run gen, python3 sdk/python/scripts/gen.py (each has --check).
