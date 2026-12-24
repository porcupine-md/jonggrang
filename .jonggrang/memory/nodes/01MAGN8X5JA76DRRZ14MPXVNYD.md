---
id: 01MAGN8X5JA76DRRZ14MPXVNYD
kind: gotcha
title: A dropped jonggrang poll used to leave JonggrangJob.polling stuck; tick_jonggrang now re-polls when no Poll is pending
about:
- candi/src/client/shell/**
links: []
supersedes:
- 01MAGN3BHCK5D1MAJZ56QVN24A
by:
  agent: a7
  task: auto-compact-endpoints
  branch: master
created: 2026-12-23T05:16:36Z
---

Endpoint answers for a non-active server are dropped on boot mismatch (actions.rs handle_endpoint_result) with no callback. That covers Poll requests too, not only Start. tick_jonggrang treats polling && !jonggrang_poll_pending(job) as due. Any new 'request in flight' flag needs the same pending_requests check.
