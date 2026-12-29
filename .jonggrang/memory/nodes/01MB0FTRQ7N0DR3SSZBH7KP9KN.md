---
id: 01MB0FTRQ7N0DR3SSZBH7KP9KN
kind: fact
title: 'A pure-Rust interop test: cargo test -p jonggrang-sdk --no-default-features --features tls-rustcrypto'
about:
- crates/jonggrang-sdk/**
- .github/workflows/ci.yml
links: []
supersedes: []
by:
  agent: a59
  task: sdk-iroh-portable
  branch: master
created: 2026-12-29T08:49:21Z
---

The jg-tunnel dev-dep brings iroh with ring for the host, while the SDK client uses the rustcrypto provider (presets::Empty plus crypto_provider), so the daemon tests check rustcrypto against ring end to end. CI runs it. Examples/tests that need iroh declare required-features = ["iroh"].
