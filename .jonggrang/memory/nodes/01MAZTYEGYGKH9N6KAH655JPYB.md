---
id: 01MAZTYEGYGKH9N6KAH655JPYB
kind: decision
title: SDK lite machines store the lite address in Machine.ticket with transport "lite"
about:
- crates/jonggrang-sdk/src/**
links: []
supersedes: []
by:
  agent: a55
  task: t18
  branch: master
created: 2026-12-29T02:44:21Z
---

jonggrang-sdk Machine has no address field; pair_lite stores LiteAddr text (HOST:PORT or ws://HOST:PORT/jonggrang-lite/1) in `ticket`. Machine::ticket() errors for lite; use Machine::lite_addr(). Client::connect dispatches on transport.
