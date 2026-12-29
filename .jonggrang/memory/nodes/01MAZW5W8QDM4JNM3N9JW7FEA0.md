---
id: 01MAZW5W8QDM4JNM3N9JW7FEA0
kind: fact
title: Operator review_approve from a tunnel device is logged as operator.call with data.device = "<name> (<id prefix 10>)"
about:
- e2e/**
- crates/jg-mcp/src/operator*.rs
links: []
supersedes: []
by:
  agent: a56
  task: sdk-e2e-2
  branch: master
created: 2026-12-29T03:05:53Z
---

The approval itself is recorded as review.approved by the pseudo-agent `operator`. To prove which device approved, match the operator.call event's `device`, as e2e/38-sdk.yaml does.
