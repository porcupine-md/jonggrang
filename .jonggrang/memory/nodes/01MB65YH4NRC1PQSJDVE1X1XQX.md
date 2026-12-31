---
id: 01MB65YH4NRC1PQSJDVE1X1XQX
kind: decision
title: 'machines.json `lite` list: lite addrs of an iroh host; clients fall back to them on Unreachable'
about:
- crates/jonggrang-sdk/src/**
- crates/jg-tunnel/src/client.rs
- crates/jg-tunnel/src/store.rs
links: []
supersedes: []
by:
  agent: a92
  task: t26
  branch: master
created: 2026-12-31T13:52:05Z
---

Both SDK device.rs Machine and jg-tunnel store.rs Machine have `lite: Vec<String>` (serde default, skipped when empty) and transport defaults to iroh. The lite host key is the iroh endpoint id. SDK Session's Target::Iroh holds an Option<LiteFallback> with a sticky `prefer` AtomicBool; jg-tunnel CLI uses client::resolve_route + dial_lite (operator stream only).
