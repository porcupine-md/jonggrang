---
id: 01MAP4YRN4QQZNJDJ4QCVR2WSC
kind: gotcha
title: The core commit logic is in jg-core lib.rs finish_with and gate.rs; there is no changeset*.rs
about:
- crates/jg-core/src/**
links: []
supersedes: []
by:
  agent: a11
  task: done-sweep-foreign-files
  branch: master
created: 2026-12-25T08:26:53Z
---

Plans that lease crates/jg-core/src/changeset*.rs miss the code: commits are built in SqliteLedger::finish_with (lib.rs) with helpers in gate.rs (changed_paths, tracked_paths, commit_paths). Lease those instead.
