---
id: 01MBAM0GANJ5S2XM5DWNSY6Q5H
kind: gotcha
title: 'fresh::tx_avoid is only an ordering hint: never filter claimable tasks with it'
about:
- crates/jg-core/src/taskpick.rs
- crates/jg-core/src/fresh.rs
links: []
supersedes: []
by:
  agent: a121
  task: handoff-releases-leases
  branch: master
created: 2027-01-02T07:14:47Z
---

free() judges agents by status and load only (it ignores profile, and an idle agent may never claim), so excluding a task whenever another agent looks free left a handed-off task unclaimable. taskpick now sorts the giver's own handed-off tasks last.
