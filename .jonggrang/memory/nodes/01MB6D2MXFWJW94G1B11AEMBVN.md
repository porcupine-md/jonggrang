---
id: 01MB6D2MXFWJW94G1B11AEMBVN
kind: gotcha
title: e2e sdk scenario rewrites sdk/esp32-iroh/Cargo.lock when jonggrang-sdk deps change
about:
- crates/jonggrang-sdk/Cargo.toml
- sdk/esp32-iroh/**
- e2e/**
links: []
supersedes: []
by:
  agent: a97
  task: op-desktop-e2e-3
  branch: master
created: 2026-12-31T15:56:40Z
---

That lockfile is separate from the workspace one; a task that adds a dependency to crates/jonggrang-sdk should refresh and commit sdk/esp32-iroh/Cargo.lock too, or the next full e2e run leaves it as a stray change that task_done refuses.
