---
id: 01MAZQA3Z9DEWTT21KT5YPMBZN
kind: gotcha
title: jg-cli tunnel tests share attach_test::Sandbox; ids need a per-process counter
about:
- crates/jg-cli/src/tunnel/**
links: []
supersedes: []
by:
  agent: a56
  task: sdk-protocol
  branch: master
created: 2026-12-29T01:40:49Z
---

Tests run in parallel with the same pid and second, so Sandbox::new adds an atomic counter. Reuse the pub(super) helpers (built_binary, Sandbox, pair, wait_for).
