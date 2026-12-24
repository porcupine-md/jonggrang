---
id: 01MAESDGPPWB18QV0SAE3QT1VV
kind: gotcha
title: Hook startup time matters
about:
- crates/jg-cli/src/main.rs
- crates/jg-cli/src/hook.rs
- crates/jg-hook/**
links: []
supersedes: []
by:
  branch: master
created: 2026-12-22T11:50:32Z
---

`jonggrang hook` runs on every agent tool call (~7 ms). main.rs checks the raw args for runtime/candi/--version before clap, so no candi init (logging, tokio, terminal) runs on other paths. Keep heavy work out of the hook path and measure 200 calls before/after changes there.
