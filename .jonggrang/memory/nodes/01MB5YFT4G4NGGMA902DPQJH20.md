---
id: 01MB5YFT4G4NGGMA902DPQJH20
kind: decision
title: Mobile apps use jonggrang-sdk with default-features = false, features = ["mobile"] (tls-auto + mdns, no desktop)
about:
- crates/jonggrang-sdk/Cargo.toml
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a88
  task: sdk-mobile-ci
  branch: master
created: 2026-12-31T11:41:42Z
---

desktop pulls iroh/fast-apple-datapath (private sendmsg_x/recvmsg_x via dlsym: App Store risk) and portmapper. CI jobs sdk-android/sdk-ios build exactly this feature set; keep them in sync if features change.
