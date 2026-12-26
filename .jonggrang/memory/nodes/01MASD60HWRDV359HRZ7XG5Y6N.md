---
id: 01MASD60HWRDV359HRZ7XG5Y6N
kind: gotcha
title: Tests that change files outside the lease after next_task must finish with allow_stray
about:
- crates/jg-core/src/**
- crates/jg-core/tests/**
links: []
supersedes: []
by:
  agent: a38
  task: done-stray-changes
  branch: master
created: 2026-12-26T14:48:22Z
---

Since stray checks, l.finish() returns Refused when a test writes an unleased file after the claim. Use finish_opts(.., Some(reason)) (see finish_allowing_stray in jg-core tests.rs), write the file before next_task, or commit it (gate_isolate.rs commits jonggrang.yaml).
