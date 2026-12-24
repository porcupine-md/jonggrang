---
id: 01MAF4S1TSFAT56ACVQQSRKWH2
kind: decision
title: Lease request tools open jg_core::SqliteLedger on srv.ledger.root() instead of using the Ledger trait
about:
- crates/jg-mcp/**
- crates/jg-core/src/leasereq.rs
links: []
supersedes: []
by:
  agent: a4
  task: lease-requests
  branch: master
created: 2026-12-22T15:09:05Z
---

jg-mcp now depends on jg-core. tools_lease.rs opens SqliteLedger::open(srv.ledger.root()) because the requests table lives in jg-core and the Ledger trait (jg-proto) has no methods for it. Their tests therefore use a real SqliteLedger in a tempdir as the server ledger, not FakeLedger. Other feature tool modules can use the same pattern rather than growing the trait.
