---
id: 01MB6DEBC7CHAZFSS8X4VN7D5P
kind: gotcha
title: peer_tasks_offer_accept_refuse_auto_and_revoke_across_two_servers is flaky under load
about:
- crates/jg-cli/src/peer/tasks_test.rs
links: []
supersedes: []
by:
  agent: a98
  task: release-0-48-0-3
  branch: master
created: 2026-12-31T16:03:03Z
---

tasks_test.rs:261 unwraps proxy.result right after status becomes done; under machine load (load avg ~8) result can still be None. Passes alone. A fix would wait for result.is_some() in the until() predicate.
