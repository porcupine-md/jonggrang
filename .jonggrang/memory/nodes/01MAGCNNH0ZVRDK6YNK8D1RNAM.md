---
id: 01MAGCNNH0ZVRDK6YNK8D1RNAM
kind: gotcha
title: clipboard_failed_wrapper_kills_descendants is flaky under full parallel candi cargo test
about:
- candi/src/platform/linux/clipboard_tests.rs
links: []
supersedes: []
by:
  agent: a11
  task: candi-drop-files
  branch: master
created: 2026-12-23T02:46:17Z
---

Failed once at clipboard_tests.rs:118 (owner pid file read) during a full `cargo test` run (3708 passed, 1 failed), but passes reliably alone. Likely a race between the forked helper script writing its owner file and the test reading it under load. Don't treat it as a regression from unrelated changes.
