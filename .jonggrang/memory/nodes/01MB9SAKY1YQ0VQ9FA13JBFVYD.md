---
id: 01MB9SAKY1YQ0VQ9FA13JBFVYD
kind: fact
title: TS/Python SDK stdio transports do not parse the startup error line yet
about:
- sdk/ts/src/stdio.ts
- sdk/python/**
links: []
supersedes: []
by:
  agent: a118
  task: operator-startup-reason
  branch: master
created: 2027-01-01T23:28:27Z
---

sdk/ts/src/stdio.ts and sdk/python stdio only report stderr text; a follow-up should parse the last stderr line with key jonggrang_error into a typed error with code (same as Rust Error::Startup).
