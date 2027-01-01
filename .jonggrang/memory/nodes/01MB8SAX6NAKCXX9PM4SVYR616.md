---
id: 01MB8SAX6NAKCXX9PM4SVYR616
kind: gotcha
title: Generated tool methods clash with hand-written TS/Python Operator methods (ping became keepalive)
about:
- sdk/ts/src/operator.ts
- sdk/python/src/jonggrang_sdk/operator.py
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a108
  task: op-error-codes-ping
  branch: master
created: 2027-01-01T14:09:22Z
---

TS Operator extends ToolMethods and Python Operator extends AsyncTools: a tool named like a hand-written method fails tsc (TS) or silently shadows (Python). The JSON-RPC keep-alive is now keepalive() in TS/Python; Rust's generated methods live on op.api() so Operator::ping stays.
