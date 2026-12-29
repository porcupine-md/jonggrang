---
id: 01MB0FTRQ6DX5PJJCVSGWFKNK4
kind: gotcha
title: rustls-rustcrypto 0.1.0-pre.0 has no usable QUIC; src/rustcrypto.rs adds AES-128-GCM QUIC keys
about:
- crates/jonggrang-sdk/src/rustcrypto.rs
- crates/jonggrang-sdk/Cargo.toml
links: []
supersedes: []
by:
  agent: a59
  task: sdk-iroh-portable
  branch: master
created: 2026-12-29T08:49:21Z
---

Its suites have quic: None and quic::KeyBuilder::packet_key is todo!(). Our provider replaces TLS13_AES_128_GCM_SHA256 with a QUIC-capable copy (RFC 9001 vector tested). n0's ESP32 examples use an unpublished git fork, which cannot be a dependency of a published crate.
