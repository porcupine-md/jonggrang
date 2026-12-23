---
id: 01MAHK2RJ5S0RZV4C4C2GYFTH2
kind: gotcha
title: 'The ledger reads the review: block from meta `review.config`, never from jonggrang.yaml'
about:
- crates/jg-core/src/review.rs
- crates/jg-cli/src/reviewflow.rs
- crates/jg-cli/src/orchestrate.rs
links: []
supersedes: []
by:
  agent: a11
  task: review-lanes
  branch: master
created: 2026-12-23T13:57:32Z
---

SqliteLedger::set_review_config is called by `up` and by every reviewflow::tick (via sync_config). Tests that exercise lanes must call set_review_config themselves. Required lanes = task.reviews, or else config.required filtered by lane paths against touched paths (lease globs when nothing was touched), then kept only if a live reviewer with that focus exists.
