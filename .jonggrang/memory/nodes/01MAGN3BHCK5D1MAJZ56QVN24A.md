---
id: 01MAGN3BHCK5D1MAJZ56QVN24A
kind: gotcha
title: Endpoint results for a non-active server are dropped silently (boot_id mismatch), never delivered
about:
- candi/src/client/shell/**
links: []
supersedes: []
by:
  agent: a7
  task: auto-compact-endpoints
  branch: master
created: 2026-12-23T05:13:34Z
---

handle_endpoint_result removes the pending request and returns early when its boot_id differs from the active snapshot's. Code that waits for an outcome must not keep an 'in flight' flag; derive in-flight from pending_requests/jonggrang_jobs so a dropped request is resent. auto_compact.rs compact_off_in_flight does this.
