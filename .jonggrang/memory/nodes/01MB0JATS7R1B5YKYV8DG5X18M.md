---
id: 01MB0JATS7R1B5YKYV8DG5X18M
kind: gotcha
title: 'jonggrang-sdk must avoid 64-bit atomics: riscv32imac (ESP32-C6) has none'
about:
- crates/jonggrang-sdk/**
links: []
supersedes: []
by:
  agent: a59
  task: sdk-esp32-iroh
  branch: master
created: 2026-12-29T09:33:04Z
---

operator.rs used AtomicU64 for request ids; now AtomicU32 widened to u64. `cargo check` for riscv64/aarch64 in CI does not catch this; only a riscv32 build (sdk/esp32-iroh) does.
