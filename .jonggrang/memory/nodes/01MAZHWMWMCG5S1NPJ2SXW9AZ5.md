---
id: 01MAZHWMWMCG5S1NPJ2SXW9AZ5
kind: fact
title: Linking iroh into jonggrang adds ~14 MB stripped (+33%), +10 s clean release build
about:
- crates/jg-tunnel/**
- crates/jg-cli/Cargo.toml
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-spike
  branch: master
created: 2026-12-29T00:06:05Z
---

Measured v0.43.0: 42.6 MB -> 56.5 MB stripped with iroh default features (54.9 MB lean). Proposal in docs/tunnel.md: a default-on 'tunnel' cargo feature on jg-cli. Measure in a copy under target/, not the /tmp scratchpad: a release target dir exceeds the tmp quota.
