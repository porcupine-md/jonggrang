---
id: 01MAPJKGKZ4XQ9P49EX8EC45FE
kind: decision
title: Parked leases are rows in `leases` with holder `(parked)` and an exact file path as glob
about:
- crates/jg-core/src/**
- crates/jg-cli/src/{board,doctor,lease}.rs
- crates/jg-mcp/src/**
links: []
supersedes: []
by:
  agent: a11
  task: park-review-leases
  branch: master
created: 2026-12-25T12:25:24Z
---

jg_core::leases_park (PARKED_HOLDER, is_parked). They are made on review (failed gate) and blocked, for touched files still differing from HEAD. retry keeps them via tx_release_unparked; next_task drops them for the claiming task and prunes files back at HEAD; tx_release (done, cancel) deletes them. Code that iterates leases and assumes holder is an agent id must skip is_parked rows (doctor, lease_request and messaging do).
