---
id: 01MAZHWMWKWAJWKVHHFAG883F7
kind: decision
title: 'jg-tunnel: protocol layer (proto, keys) stays free of iroh'
about:
- crates/jg-tunnel/**
- docs/tunnel.md
links: []
supersedes: []
by:
  agent: a55
  task: tunnel-spike
  branch: master
created: 2026-12-29T00:06:05Z
---

The user wants embedded (ESP32) clients where iroh cannot run. StreamKind, STREAM_HEADER, key files, and later pairing/exec/fwd framing live in modules that do not use iroh, so a lightweight TCP/WebSocket+Noise transport can carry the same streams. See docs/tunnel.md#embedded-clients.
