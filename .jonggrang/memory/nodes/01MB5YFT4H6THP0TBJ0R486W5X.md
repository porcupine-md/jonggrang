---
id: 01MB5YFT4H6THP0TBJ0R486W5X
kind: convention
title: 'Local network discovery (mdns) in the SDK is best effort: failures only tracing::warn, never fail connect/pair'
about:
- crates/jonggrang-sdk/src/client.rs
links: []
supersedes: []
by:
  agent: a88
  task: sdk-mobile-ci
  branch: master
created: 2026-12-31T11:41:42Z
---

Client::add_mdns in client.rs. A cfg(test) field mdns_fail forces the failure; the unit test a_failed_mdns_start_never_fails_connect checks a real connection (NotPaired from an in-process jg-tunnel daemon) still works.
