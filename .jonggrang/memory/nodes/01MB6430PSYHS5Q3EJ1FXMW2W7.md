---
id: 01MB6430PSYHS5Q3EJ1FXMW2W7
kind: gotcha
title: SDK api_host tests run a Python fake operator in tests/common/mod.rs, not the real server
about:
- crates/jonggrang-sdk/tests/**
- crates/jg-mcp/src/operator.rs
links: []
supersedes: []
by:
  agent: a88
  task: op-connection-info
  branch: master
created: 2026-12-31T13:19:35Z
---

New server behaviour (grant block, codes, confirm_pending notification, host_info) must be mirrored in SPEC_OPERATOR there or SDK tests see the old shape.
