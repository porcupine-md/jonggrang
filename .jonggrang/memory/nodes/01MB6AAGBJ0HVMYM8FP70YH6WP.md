---
id: 01MB6AAGBJ0HVMYM8FP70YH6WP
kind: convention
title: A new operator tool needs a ToolDoc and a FEATURES row in operator_spec.rs, then regenerate every SDK
about:
- crates/jg-mcp/src/operator*.rs
- crates/jg-mcp/src/tests_operator*.rs
- docs/api.md
- docs/api/**
links: []
supersedes: []
by:
  agent: a96
  task: api-rule-coverage-2
  branch: master
created: 2026-12-31T15:08:31Z
---

operator_spec tests fail when a tool has no ToolDoc or appears in no FEATURES row (the Feature → API table in docs/api.md). Then run JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec, python3 crates/jonggrang-sdk/gen/gen_api.py (Rust and C), cd sdk/ts && node scripts/gen.mjs, and python3 sdk/python/scripts/gen.py. tests_operator.rs read_only_lists_only_read_tools pins the full read-only tool list, so add new read tools there too.
