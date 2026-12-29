---
id: 01MB0FTRQ5PCP1K8VGKGYFHC33
kind: decision
title: 'jonggrang-sdk features: tls-auto+desktop default; ring only on x86/Apple/Windows/Android via target table'
about:
- crates/jonggrang-sdk/**
links: []
supersedes: []
by:
  agent: a59
  task: sdk-iroh-portable
  branch: master
created: 2026-12-29T08:49:21Z
---

Cargo can't make features target-specific, and won't accept the same crate under two names (iroh-ring alias fails). So the ring targets' table re-declares `iroh` (same name) with tls-ring-ml-kem, and other targets add blake3 'pure'. Client::builder() picks the provider by cfg (tls-ring OR ring-target-without-tls-rustcrypto → presets::Minimal, else rustcrypto). Keep the target cfg list identical in Cargo.toml, client.rs and the docs.
