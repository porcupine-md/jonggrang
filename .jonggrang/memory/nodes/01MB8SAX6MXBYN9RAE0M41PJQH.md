---
id: 01MB8SAX6MXBYN9RAE0M41PJQH
kind: gotcha
title: A new typed tool needs a recorded result in typed_results.json and bumped typed counts in the SDK tests
about:
- crates/jg-mcp/src/operator_schema.rs
- crates/jonggrang-sdk/tests/**
- sdk/ts/test/**
- sdk/python/tests/**
links: []
supersedes: []
by:
  agent: a108
  task: op-error-codes-ping
  branch: master
created: 2027-01-01T14:09:22Z
---

operator_spec output_schemas test asserts n, sdk/ts unit.test.mjs and sdk/python test_unit.py assert the count of typed tools, and api_coverage decodes a recorded result per typed tool from crates/jonggrang-sdk/tests/data/typed_results.json.
