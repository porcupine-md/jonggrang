---
id: 01MAJ2WMCEPP6388VNE0HQPC1H
kind: gotcha
title: '`agent register` cannot set a focus: tests call SqliteLedger::set_agent_model on the project root'
about:
- crates/jg-cli/tests/**
links: []
supersedes: []
by:
  agent: a11
  task: e2e-review-lane
  branch: master
created: 2026-12-23T18:33:48Z
---

Integration tests (tests/e2e_lane.rs) open jg_core::SqliteLedger on the project root to give a reviewer focus e2e. Without the focus the lane is not live and a passed gate goes straight to done.
