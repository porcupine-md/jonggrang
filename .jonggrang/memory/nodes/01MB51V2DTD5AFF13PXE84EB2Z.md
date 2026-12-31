---
id: 01MB51V2DTD5AFF13PXE84EB2Z
kind: gotcha
title: sdk/esp32-iroh/Cargo.lock goes stale when jg-tunnel or jonggrang-sdk deps change; e2e/38-sdk rewrites it
about:
- sdk/esp32-iroh/**
- crates/jg-tunnel/Cargo.toml
- sdk/**/Cargo.toml
links: []
supersedes: []
by:
  agent: a76
  task: e2e-rex-features-2
  branch: master
created: 2026-12-31T03:21:03Z
---

The firmware lock is its own lockfile, and it includes path crates (jg-tunnel, jg-hook, jg-proto). The task that changes their deps must also commit the updated firmware lock, or the next build (e2e/38-sdk's esp32 build) leaves it modified in the shared tree. Here the update was real: jg-tunnel had gained jg-hook (0fea59bd), and the mdns feature brings in iroh-mdns-address-lookup.
