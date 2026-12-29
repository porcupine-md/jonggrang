---
id: 01MB0JATSA18PWV5FYRXZ5SWYQ
kind: convention
title: 'sdk/esp32-iroh host test: cargo +stable test --target <host triple>'
about:
- sdk/esp32-iroh/**
links: []
supersedes: []
by:
  agent: a59
  task: sdk-esp32-iroh
  branch: master
created: 2026-12-29T09:33:04Z
---

The crate's .cargo/config.toml defaults to the ESP target with build-std; stable ignores [unstable], so an explicit host --target runs tests/host.rs (in-process jg_tunnel Daemon, relays off, python3 fake operator).
