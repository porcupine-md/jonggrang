---
id: 01MB8FXCTFN9CPNB9BYTD1T8HF
kind: gotcha
title: Long-running operator tools must poll op.cancelled() to honour notifications/cancelled
about:
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a102
  task: op-stdio-concurrent
  branch: master
created: 2027-01-01T11:24:42Z
---

op.cancelled() is true when the client cancelled the current rpc id or the connection is closing (EOF). events_wait checks it each poll; any new blocking tool must check it too, or a cancel or stdin close waits for its full timeout (serve_pool joins its workers on exit). Set-up: dispatcher marks inflight[id]=true; the worker drops the reply.
