---
id: 01MB67J23B81HBA9MZ16BNSHGA
kind: gotcha
title: 'gen_api.py builds generated.rs imports from TYPED: a new typed result needs only its struct and a TYPED entry'
about:
- crates/jonggrang-sdk/gen/gen_api.py
- crates/jonggrang-sdk/src/api/**
- crates/jonggrang-sdk/tests/**
links: []
supersedes: []
by:
  agent: a94
  task: typed-results
  branch: master
created: 2026-12-31T14:20:13Z
---

The import line used to be hard-coded, so a new TYPED type failed to compile. typed_imports() now strips Vec<...> and sorts. Changing a tool to typed also changes its Rust return type: tests/api_host.rs calls that used Value methods (is_array) must change too.
