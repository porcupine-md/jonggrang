---
id: 01MAX1DD56HGP7PM29BF9EA51H
kind: gotcha
title: Shell `echo $i > file` counters can be read empty mid-write; only trust newline-terminated values
about:
- candi/src/**
links: []
supersedes: []
by:
  agent: a51
  task: flaky-handoff-test
  branch: master
created: 2026-12-28T00:39:39Z
---

The shell truncates the file before writing, so a test polling such a counter can read '' (parse fails, falls back to 0) and see the value go backwards. Retry until the text ends in '\n', and use saturating_sub for deltas. See read_counter in candi/src/persist/restore.rs tests.
