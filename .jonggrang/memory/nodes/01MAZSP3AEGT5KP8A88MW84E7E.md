---
id: 01MAZSP3AEGT5KP8A88MW84E7E
kind: convention
title: 'Lite and iroh share device ids: use lite::device_key (iroh EndpointId Display), never hand-rolled hex'
about:
- crates/jg-tunnel/src/lite.rs
- crates/jg-tunnel/src/daemon.rs
- crates/jonggrang-sdk/**
links: []
supersedes: []
by:
  agent: a56
  task: tunnel-lite
  branch: master
created: 2026-12-29T02:22:19Z
---

devices.json keys are iroh EndpointId strings (lowercase hex in iroh 1.x). The lite listener maps the hello's ed25519 device id through jg_tunnel::lite::device_key so one key paired over either transport is the same device. Test: lite::tests::a_device_paired_over_iroh_is_the_same_device_over_lite.
