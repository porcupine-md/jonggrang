---
id: 01MB6514HGSJ43RHCXKZ5C3M95
kind: gotcha
title: gen_api.py needs a mapping for every new JSON-schema arg type
about:
- crates/jonggrang-sdk/gen/gen_api.py
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a92
  task: op-layout-tree
  branch: master
created: 2026-12-31T13:36:02Z
---

A tool arg of a type gen_api.py does not know (it had no `number`) makes the generator exit. `number` now maps to Rust f64 and C double + has_<name>, written with snprintf %.6g. TS and Python gens already handle number.
