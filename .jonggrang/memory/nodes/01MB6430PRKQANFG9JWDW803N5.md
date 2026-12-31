---
id: 01MB6430PRKQANFG9JWDW803N5
kind: convention
title: 'Operator extras live under a `jonggrang` key: initialize grant, tools/call `jonggrang.code` / `jonggrang.confirm`'
about:
- crates/jg-mcp/src/operator.rs
- crates/jonggrang-sdk/src/operator.rs
- sdk/ts/**
- sdk/python/**
links: []
supersedes: []
by:
  agent: a88
  task: op-connection-info
  branch: master
created: 2026-12-31T13:19:35Z
---

Keep MCP fields untouched; add machine-readable data under `jonggrang`. New refusal texts must map to a code in operator.rs error_code() (test refusal_texts_map_to_codes) or they read as `failed`. SDK reads them in operator.rs result_code().
