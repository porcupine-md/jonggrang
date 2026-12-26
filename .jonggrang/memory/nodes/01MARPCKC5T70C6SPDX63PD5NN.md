---
id: 01MARPCKC5T70C6SPDX63PD5NN
kind: convention
title: Interactive question loops must stop at end of input; tests write to a capped writer
about:
- crates/jg-cli/src/wizard.rs
- crates/jg-cli/src/onboard/**
links: []
supersedes: []
by:
  agent: a27
  task: runaway-test-guard
  branch: master
created: 2026-12-26T08:10:01Z
---

A loop that re-asks after a validation error must check `inp.fill_buf()?.is_empty()` and bail, because at EOF ask() returns defaults and the loop repeats forever (a wizard test leaked 44 GB over 19 h). wizard tests use Capped (errors past 1 MiB) instead of Vec so any such loop fails fast.
