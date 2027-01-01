---
id: 01MB8QHZZ6TBHN3GFB4Z2VT5WB
kind: convention
title: Typed SDK results come from result.schema in the spec (operator_schema.rs), not hand-written types
about:
- crates/jg-mcp/src/operator_schema.rs
- crates/jg-mcp/src/operator_spec.rs
- crates/jonggrang-sdk/gen/**
- sdk/ts/scripts/**
- sdk/python/scripts/**
- crates/jonggrang-sdk/tests/data/**
links: []
supersedes: []
by:
  agent: a108
  task: op-typed-results
  branch: master
created: 2027-01-01T13:38:17Z
---

Add a tool's output JSON Schema to crates/jg-mcp/src/operator_schema.rs output_schema() (included from operator_spec.rs via #[path], since lib.rs is not needed). Every object needs a `title` (it names the type in Rust/TS/Python); required = always present; nullable = ["t","null"]; mixed types become Value/union. gen_api.py, sdk/ts/scripts/gen.mjs and sdk/python/scripts/gen.py generate the types; titles listed in gen_api.py HAND reuse hand types in src/api/mod.rs. Tests check spec examples and live tool output against the schema (schema::violation), and crates/jonggrang-sdk/tests/data/typed_results.json must hold a recorded result for every typed tool (Rust, TS and Python tests read it).
