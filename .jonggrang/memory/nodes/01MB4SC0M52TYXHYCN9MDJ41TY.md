---
id: 01MB4SC0M52TYXHYCN9MDJ41TY
kind: gotcha
title: build.rs must read CARGO_MANIFEST_DIR via std::env::var, never env!()
about:
- '**/build.rs'
links: []
supersedes: []
by:
  agent: a72
  task: jg-view-build-path
  branch: master
created: 2026-12-31T00:53:01Z
---

Gate copies (.git/jg-gate/<task>-…/) share one target/, so a cached build-script binary is reused from a deleted copy; env!() bakes that dead path in. Use std::env::var at run time for any file a build script reads.
