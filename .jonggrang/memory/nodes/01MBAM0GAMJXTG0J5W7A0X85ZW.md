---
id: 01MBAM0GAMJXTG0J5W7A0X85ZW
kind: decision
title: 'A queued task never holds a lease: tx_set(Queued) releases held rows; only parked rows stay'
about:
- crates/jg-core/src/**
- crates/jg-cli/src/engine.rs
links: []
supersedes: []
by:
  agent: a121
  task: handoff-releases-leases
  branch: master
created: 2027-01-02T07:14:47Z
---

Every requeue path goes through tx_set, which deletes the task's non-parked lease rows when status is Queued. Handoff also parks the uncommitted files it touched (leases_park::tx_park). The board's engine.tick calls heal_queued_leases every round (event lease.healed), and task retry on a queued task with stale leases repairs it. Don't add code that keeps held leases on a queued task.
