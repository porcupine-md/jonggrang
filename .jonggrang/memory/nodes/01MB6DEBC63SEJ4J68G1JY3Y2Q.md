---
id: 01MB6DEBC63SEJ4J68G1JY3Y2Q
kind: gotcha
title: 'Release bump: edit sdk/esp32-iroh/Cargo.lock by hand, never `cargo update --offline` there'
about:
- sdk/esp32-iroh/Cargo.lock
- CHANGELOG.md
links: []
supersedes: []
by:
  agent: a98
  task: release-0-48-0-3
  branch: master
created: 2026-12-31T16:03:03Z
---

An offline cargo update in sdk/esp32-iroh downgrades unrelated crates (wasm-bindgen 0.2.131->0.2.130, js-sys, web-sys) to what the local index has. Bump only the six workspace package entries (esp32-iroh, jg-hook, jg-proto, jg-tunnel, jonggrang-sdk, jonggrang-sdk-core) with a targeted text edit. Root Cargo.lock: `cargo update -w --offline` is fine.
