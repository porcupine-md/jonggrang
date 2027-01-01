---
id: 01MB7XGQA9P2BX22MXJGNF3CHM
kind: gotcha
title: 'FakeCandi.calls() returns whole requests: read arguments at v["params"][...], not v[...]'
about:
- crates/jg-cli/src/**
links: []
supersedes: []
by:
  agent: a102
  task: prompt-queue-core
  branch: master
created: 2027-01-01T06:03:13Z
---

calls(method) yields {method, params,...}; asserting v["text"] silently gives Null/"".
